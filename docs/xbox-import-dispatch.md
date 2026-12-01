# Xbox import dispatch

How a bound Xbox import becomes a running host function, and exactly which exports are covered.
The short version: IAT binding alone was not execution. The dispatch layer now registers one host
handler per bound stub token, gives it the guest memory the instruction is running against, and
applies the Microsoft x64 calling convention.

## Pipeline

1. `imports::bind` walks the PE import directory, resolves each name through `gdk::resolve_export`,
   writes a 16-byte stub token into a read-only guest page and stores its address in the IAT slot.
   An unresolved import keeps a zero slot with its reason.
2. `dispatch::XboxDispatch::install` registers a `GdkImport` handler with the interpreter for every
   `ImportStatus::Bound` token. Unresolved imports are reported and left unregistered.
3. Guest code calls through the IAT slot. The interpreter sees `rip` equal to a registered token,
   pops the return address and calls `HostCall::call_with_memory`.
4. The handler reads arguments (`RCX`, `RDX`, `R8`, `R9`; later ones behind the 32-byte shadow
   space), calls the GDK layer with the guest `Memory`, writes the result to `RAX`, and returns.
5. A bound export with a structured refusal (`D3D12X*`) fails with a `CpuError::Host` naming the
   module, function and reason. It never reports a silent success.

## Coverage matrix

| Module | Export | Arguments | Handler | Status | Startup need | Tested |
| --- | --- | ---: | --- | --- | --- | --- |
| `xgameruntime` | `XGameRuntimeInitialize` | 0 | `GdkImport` | implemented | yes | unit + guest call |
| `xgameruntime` | `XGameRuntimeUninitialize` | 0 | `GdkImport` | implemented | yes | through `Gdk` tests |
| `xgameruntime` | `XGameRuntimeIsInitialized` | 0 | `GdkImport` | implemented | yes | through `Gdk` tests |
| `xgameruntime` | `XGameGetXboxTitleId` | 1 | `GdkImport` | implemented; writes guest memory | yes | unit + guest memory |
| `xgameruntime` | `XGameIsCurrentGameActive` | 0 | `GdkImport` | implemented | no | through `Gdk` tests |
| `xgameruntime` | `XGameActivate` | 0 | `GdkImport` | implemented | no | through `Gdk` tests |
| `xgameruntime` | `XGameDeactivate` | 0 | `GdkImport` | implemented | no | through `Gdk` tests |
| `xmem` | `XMemVirtualAlloc` | 4 | `GdkImport` | implemented over a bounded heap | yes | unit |
| `xmem` | `XMemVirtualFree` | 3 | `GdkImport` | implemented | yes | unit |
| `xmem` | `XMemGetStats` | 1 | `GdkImport` | implemented; writes guest memory | no | unit |
| `d3d12_xs` | `D3D12X*` | 3 | `GdkImport` | bound, then explicit `NotSupported` | yes for graphics | refusal test |

Everything else in `xgameruntime` or `xmem` is `Unresolved` at load time rather than bound to a
guess. Modules outside the GDK surface are `MissingModule`; a Windows module imported by mistake is
never silently zero-filled with a different function.

## Invariants enforced

- A handler exists only for a token the loader actually bound.
- Arguments come only from real registers/stack slots; the loader does not read arbitrary stack
  bytes for an export that takes no arguments.
- Guest pointers are read and written through `Memory`, so image protections and bounds apply.
  An invalid pointer is a `CpuError::Host` naming the address, not a host write.
- Unsupported exports stop execution with their reason instead of returning zero.
- The GDK heap remains a separate arena; a guest pointer returned by `XMemVirtualAlloc` is not yet
  dereferenceable by guest x86-64 code. That remains a known boundary.

## Tests

`arcane-xbox` runs these without a title:

- `install_registers_bound_tokens_and_skips_unresolved_imports`
- `a_handler_reads_registers_and_writes_guest_memory`
- `an_invalid_guest_pointer_fails_instead_of_writing_host_memory`
- `a_structured_refusal_is_an_error_not_a_silent_success`
- `arguments_come_from_the_first_four_registers`
- `a_guest_call_through_a_bound_token_reaches_the_host_handler` (full PE fixture: call → IAT →
  token → handler → `RAX` → `hlt`)

## Remaining work

- Dispatch beyond the GDK table: `kernel32` and other system modules the runtime may import.
- A unified pointer space so `XMemVirtualAlloc` results are guest-dereferenceable.
- D3D12.X device objects behind the currently explicit refusal.
- Guest-facing thread creation and wait exports.
