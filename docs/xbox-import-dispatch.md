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
   space). GDK exports go to [`Gdk::call`]; kernel32 thread exports go to the dispatch-level
   `ThreadRuntime`, which can allocate guest stacks, start host threads and wait on their handles.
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
| `xmem` | `XMemVirtualAlloc` | 4 | `GdkImport` | implemented in the loaded guest space, 64 KiB granularity | yes | unit + guest store to returned pointer |
| `xmem` | `XMemVirtualFree` | 3 | `GdkImport` | implemented | yes | unit |
| `xmem` | `XMemGetStats` | 1 | `GdkImport` | implemented; writes guest memory | no | unit |
| `kernel32` | `CreateThread` | 6 | `ThreadRuntime` | real host thread, guest stack and `hlt` return sentinel; parameter in `RCX` | yes for multithreaded titles | dispatch + thread body writes guest memory |
| `kernel32` | `WaitForSingleObject` | 2 | `ThreadRuntime` | joins the host thread; `INFINITE` and finite timeouts; `WAIT_OBJECT_0` / `WAIT_TIMEOUT` | yes | dispatch test |
| `kernel32` | `CloseHandle` | 1 | `ThreadRuntime` | releases the handle; a running thread is detached and frees its own memory | yes | dispatch test |
| `kernel32` | `GetCurrentThreadId` | 0 | `ThreadRuntime` | per-host-thread guest id, main thread 1 | sometimes | through `ThreadRuntime` |
| `kernel32` | `Sleep` | 1 | `ThreadRuntime` | real host sleep | sometimes | through `kernel32` binding |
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
- The GDK heap is a 64 KiB-aligned mapped region inside the loaded image's one guest space, not a
  second arena. `XMemVirtualAlloc` results are ordinary guest addresses; the CPU and every guest
  thread read and write them through the same protections. The heap range is fixed at load and
  exhausted with `OutOfMemory` rather than growing outside it. Freed blocks are coalesced and
  reused by a first-fit free list; reused blocks are zeroed before they are returned.
- A guest thread owns a stack and a one-byte `hlt` sentinel in that same space. Both are released
  after the thread stops; `WaitForSingleObject` cannot return before that cleanup.
- `CreateThread` arguments include the fifth and sixth stack arguments; the handler reads only the
  six the export defines.

## Tests

`arcane-xbox` runs these without a title:

- `install_registers_bound_tokens_and_skips_unresolved_imports`
- `a_handler_reads_registers_and_writes_guest_memory`
- `an_invalid_guest_pointer_fails_instead_of_writing_host_memory`
- `a_structured_refusal_is_an_error_not_a_silent_success`
- `arguments_come_from_the_first_four_registers`
- `a_guest_call_through_a_bound_token_reaches_the_host_handler` (full PE fixture: call → IAT →
  token → handler → `RAX` → `hlt`)
- `xmem_allocations_are_dereferenceable_inside_the_guest_space` (guest allocates, stores through
  the returned pointer, and the heap region is read-write and bounded)
- `kernel32_create_thread_runs_guest_code_and_wait_joins_it` (CreateThread → real host thread →
  guest store through the parameter → WaitForSingleObject → CloseHandle)

`arcane-mem` also has a regression test for the decommit bug this work exposed: unmapping a thread
stack must not decommit a neighbour that shares its 16 KiB host page.

## Remaining work

- D3D12.X device objects behind the currently explicit refusal.
- More kernel32 exports (`ExitThread`, `GetExitCodeThread`, events/mutexes as guest handles) and
  TEB/TLS attach callbacks for guest threads.
- The rest of the interpreter (AVX, SSE3+, x87, exceptions) and the RDNA decoder.
