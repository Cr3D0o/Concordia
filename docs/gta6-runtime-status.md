# GTA VI Xbox runtime status — 2026-12-02

This is an evidence report for the installed, read-only package at
`/Volumes/T7 Shield/PS5/GTA6`. It records what the runtime actually did and where it stopped. It
does not claim that GTA VI is playable, that Xbox services are emulated, or that a graphics device
exists.

## Reproduce

```sh
cd elvora-launcher/rust

# Staged, read-only report. This does not execute guest code.
cargo run -q -p arcane -- xbox-stages "/Volumes/T7 Shield/PS5/GTA6"

# Real execution trace. `--probe-unresolved` installs non-returning diagnostic probes, so an
# unresolved import is named instead of being reported as a working binding. Give this several
# minutes: one static initializer runs an embedded arithmetic decoder for tens of milliseconds of
# host time and tens of millions of guest instructions.
cargo run -q -p arcane -- xbox-load \
  "/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe" \
  --probe-unresolved --execute 30000000

# Focused suites
cargo test -p arcane-cpu --lib
cargo test -p arcane-xbox --lib
cargo test -p arcane-mem --lib
cargo test -p xbox-detect --lib
```

A single `_initterm` callback is allowed up to 500,000,000 guest instructions. The limit is a
runaway guard, not an execution budget: the current run reaches a real failure before it.

## Current staged result

```text
A PARSE: READY — PE32+ accepted, 11 section(s)
B MAP: READY — base 0x140000000, image 0xb06d000, 120179340 mapped section byte(s)
C RELOC: READY — 598282 applied (0 HIGHLOW, 598282 DIR64), delta +0, 0 unsupported
D IAT: PARTIAL — 112 bound, 475 unresolved across 68 module(s)
E TLS: PARTIAL — index 0 at 0x146e08b2c, 5248 byte template, 2 callback(s), TEB slot block 0x14b073000
F ENTRY: BLOCKED — entry 0x1456a1ec8, executable=true, imports_resolved=false; this command does not execute
G GDK: BLOCKED — 112 host handler(s), 475 import(s) without a provider
H GFX: BLOCKED — 3 d3d12_xs import(s), 1 policy-only handler(s), 2 unresolved; no device exists and Metal device creation is not wired
I ASSET: NOT RUN — 22 RPF package(s), 17 PE file(s) discovered read-only; streaming is a separate pipeline
J RENDER: BLOCKED — depends on H (graphics device) and a sustained guest run
```

`F ENTRY` is deliberately BLOCKED even though the entry is executable: 475 imports are unresolved,
so this runtime cannot claim a startable title. The real execution trace uses diagnostic probes to
get further and is not evidence that those imports work.

## What was independently exercised

| Check | Evidence |
| --- | --- |
| Map and relocate the real title | `xbox-stages`: 120,179,340 section bytes, 598,282 DIR64 relocations, zero unsupported |
| Import inventory and binding | 112 imports bound, 475 unresolved, 68 modules; every unresolved symbol is listed by `xbox-load`; ws2_32 ordinal 115 resolves through the provider's stable ordinal table to `WSAStartup` |
| TLS directory, zero-based index, TEB slot | 5,248-byte template, 2 callbacks, index 0, TEB TLS block installed |
| TLS callbacks | Both callbacks ran (`0x1455dd4f4`, `0x1455e2ebc`) before entry; the entry then registers a per-thread exit callback through the CRT |
| Guest entry and CRT startup | Entry `0x1456a1ec8` begins; `_initterm_e` completes; `_initterm` executes the static constructors, including `0x14271a3f0`, which previously trapped in the heap allocator and now completes. CRT startup continues through `GetStartupInfoW`, SRW locks, `GetModuleFileNameW`, `LoadLibraryExW`, `wcsrchr`, one app-state and one app-constrained-change notification registration, `__p___argv`/`__p___argc`, Winsock startup, `CreateSemaphoreW`, and `LoadLibraryW`. The heap reports 12 requests, 0 failures, 327,680 bytes used |
| GDK API-impl resolver | The six documented `xgameruntime.dll` entry points (`InitializeApiImpl`, `InitializeApiImplEx`, `InitializeApiImplEx2`, `QueryApiImpl`, `UninitializeApiImpl`, `XErrorReport`) are provided with their documented signatures. The real title called `InitializeApiImplEx2` with `gdk=0x633600002712`, `gs=0x65f400001edd`, `flags=2`, `options=0`, the values observed in the real-title trace. The Ex2 options record is parsed as the documented `{ unknown = 1, isInline, gameConfig }`: the default null/non-inline record is accepted, while inline or file configuration returns `ERROR_NOT_SUPPORTED` instead of a false `S_OK`. `UninitializeApiImpl` and the high-level `XGameRuntimeUninitialize` invalidate the COM object, and a later `QueryApiImpl` returns `ERROR_NOT_SUPPORTED`; the high-level `XGameRuntimeInitialize` enables the same resolver state. Only `XThreadingImpl` is modelled, and every task-queue/time-sensitive COM method validates its `this` argument against the real object. Uninitialize also clears the process task queue and retires every queue handle. |
| XThreading object | `QueryApiImpl` returned a real guest object for `XThreadingImpl` (`073b7dcb-1fcf-4030-94be-e3c9eb623428`); its vtable stores host-call tokens, so IUnknown and the modelled methods execute without synthesized guest code. The title called `XThreadAssertNotTimeSensitive`, `Release`, queried the interface again, and created a task queue with modes (1, 1), exactly as documented |
| Honest GDK refusals | A later `QueryApiImpl` for `XNetworkingImpl` (`37e56907-2f10-41e8-b72f-36edb185331a`, interface `bf2346b2`) returned the documented `HRESULT_FROM_WIN32(ERROR_NOT_SUPPORTED)` (`0x80070032`) and a null object; the title handled the failure and continued. Task-queue callback submission and unmodelled `XThreadingImpl` methods stop with an explicit unsupported message rather than a silent success |
| Resolved int3 root cause | The trap at `0x1422106e0` was the allocator's out-of-memory path. The allocator (`0x140069d80`) loaded the two qwords at `+0x1238`/`+0x1240` with `vmovdqu`, moved the low lane with `vmovq %xmm0, %rcx`, and extracted the high lane with `vpextrq`. The interpreter implemented `VEX.128.66.0F.W1 7E /r` (`VMOVQ r/m64, xmm`) as a load into xmm instead of a store to the r/m operand, so `vmovq` overwrote xmm0 with the object's first qword and left `rcx` stale. The allocator then compared the rounded request against a corrupted counter and took its OOM path, which calls the `+0x30` trap slot. Fixing the instruction direction makes the counters advance correctly; the runtime no longer reaches `0x1422106e0` |
| Current blocker | CRT wide formatted output calls `__stdio_common_vswprintf_s` from the wrapper at `0x145b8a5c0`; the runtime implements the narrow `__stdio_common_vsprintf` but not the wide form. The guest return address is `0x145b8a604`. This is an unimplemented wide CRT formatter, not an interpreter or loader defect |
| Windows providers | Time/profile/process/thread identity, last error, QPC/QPF, ticks, CRT initializer execution, TLS-backed globals, per-thread TEB/TLS for `CreateThread`, critical-section state, events, module-handle HLE, bounded memory primitives, synthetic registry with a guest-accepted OEM `ConsoleMode`, recursive mutexes, `IsProcessorFeaturePresent`, `RtlCaptureContext`, `RtlLookupFunctionEntry`, `_time64`, `std::_Random_device`, `__stdio_common_vsprintf` |
| Interpreter additions | 16-bit `XCHG`/`TEST`/`DEC`/`MUL`/`DIV`, `BEXTR`, `BZHI`, `VPINSRW`/`VPEXTRW`, `VCVTSD2SS`/`VCVTSS2SD`, `VRSQRTSS`, `VINSERTF128`, `VMASKMOVPS`, 128-bit `VPSUBD`/`VPSUBW`/`VPSUBB`, scalar-SS and packed 128/256-bit FMA in all three operand orders, `VPTEST`, `ROL`/`ROR` for 8/16/32/64-bit operands with x86 flag rules, correct 8/16-bit `SAR`, FS and GS segment bases, locked `ADD` with a byte/word/dword/qword immediate, `RDFSBASE`/`RDGSBASE`/`WRFSBASE`/`WRGSBASE`, 16-bit `CMOVcc` including the memory-source form, and the corrected `VMOVQ r/m64, xmm` store direction |
| HLE additions | `_register_thread_local_exe_atexit_callback` (recorded separately from the process-exit list), `GetStartupInfoW` (zeroed console-less `STARTUPINFOW`, `cb = 104`), `_get_narrow_winmain_command_line` (program name removed), SRW lock exclusive/shared acquire/release/try with real ownership state, `GetModuleFileNameA/W`, `LoadLibraryExW` for provider modules, and `wcsrchr` |
| Regression suites | `arcane-cpu`: 74 passed; `arcane-xbox`: 123 passed; `arcane-mem`: 16 passed; workspace: 377 passed; `cargo clippy --workspace --all-targets -- -D warnings` clean |

The test suites use synthetic PE/memory fixtures; the real-title checks use the installed package
read-only. No test writes to the game directory.

## CRT initialization progress

The runtime gets through the console-mode gate that previously blocked `_initterm`. The synthetic
registry still answers the OEM `ConsoleMode` query with `0x60`, the lowest value whose status the
caller accepts, and the condition-variable exports needed by the console loop are dynamically
resolvable, so the callback no longer waits forever on event `0x1000`.

Later static constructors create two real recursive mutexes through `CreateMutexW` (`0x101e`,
`0x101f`), query `IsProcessorFeaturePresent(23)` (`PF_RDWRFSGSBASE_AVAILABLE`, reported true
because `RDFSBASE`/`RDGSBASE`/`WRFSBASE`/`WRGSBASE` are implemented), and run an embedded
arithmetic decoder for tens of millions of guest instructions. The decoder's caller performs a
real stack-cookie check at `0x1455ea040`; implementing `ROL`/`ROR` made that check pass without
touching the check or `__security_cookie`.

### The heap-allocator int3: evidence and fix

Initializer `0x14271a3f0` previously reached a virtual call through vtable slot `+0x30`
(`0x142219be0`) that lands on an `int3; ret` stub at `0x1422106e0`. The stub is a deliberate
"must never happen" assertion in the heap's out-of-memory path, called when the allocator at
`0x140069d80` believes the request cannot fit. It is not a normal function and was not patched.

The allocator's prologue rounds the request and compares it with the 64-bit counter at
`[heap + 0x1240]`; a request above it takes the out-of-memory path. On the successful path it
loads the two qwords at `+0x1238` and `+0x1240` with `vmovdqu 0x1238(%rdi), %xmm0`, adds the
request to the low lane with `vmovq %xmm0, %rcx`, and subtracts it from the high lane extracted
by `vpextrq`. The interpreter decoded
`VEX.128.66.0F.W1 7E /r` (`VMOVQ r/m64, xmm`) as a **load into xmm**, the mirror of what the
instruction means. In the real trace at `0x14006a068`, `vmovq %xmm0, %rcx` therefore overwrote
xmm0 with the qword at `[rcx]` and left `rcx` stale; the following `movq %rcx, 0x1240(%rdi)`
stored a value unrelated to the free counter. Later allocations compared the rounded request
against the corrupted counter, took the out-of-memory branch, and invoked the trap slot.

Two regression tests pin the behavior down: a synthetic allocator epilogue that must advance the
low-lane counter and shrink the high-lane counter, and direct `vmovq` register and memory store
tests. With the
direction corrected, the same real-title run completes the initializer, reports `requests=10`,
`failures=0`, `used=196608`, and never reaches `0x1422106e0`. This is an interpreter fix, not a
game patch: no guest byte was modified.

### The GDK API-impl resolver, from miss to real objects

The six `xgameruntime.dll` entry points are the GDK static library's runtime interface, not
ordinary GDK functions: the library loads the DLL, resolves them with `GetProcAddress`, calls
`InitializeApiImplEx2`, and then obtains COM-style objects with
`QueryApiImpl(classId, interfaceId, &object)`. Their signatures and class IDs are public in the
clean-room `xgameruntime` documentation. The resolver is implemented with those contracts:
initialization records the requested versions, `QueryApiImpl` matches a class and interface
against the classes the layer actually models, and every other class returns the documented
`0x80070032` with a null object.

The real title proves the ABI: it initialized with `gdk=0x633600002712`, `gs=0x65f400001edd`,
`flags=2` and no options, then queried `XThreadingImpl` twice. The first query returned a guest
object whose vtable entries are host-call tokens; the title called
`XThreadAssertNotTimeSensitive`, then `Release`; a second query returned the same object. The second query
created a task queue with work and completion modes `(1, 1)`, matching the documented
`ThreadPool`/`ThreadPool` startup route. A later query for `XNetworkingImpl` was refused with
`0x80070032` and a null object, and the title continued rather than treating a placeholder as a
working service.

The task-queue lifecycle is implemented for what the runtime can honestly provide: creation,
port handles, duplicate, close, dispatch, terminate, and the process-queue accessors. A created
queue is empty, dispatch returns false, and callback submission or a termination callback is an
explicit unsupported error. There is no worker pool, so nothing pretends to run a callback.

After the resolver, startup registers app-state and app-constrained-change notifications (the
registrations are stored; a desktop runtime has no suspend/constrained transition to fire),
materialises `__p___argv`/`__p___argc`, calls `WSAStartup(2, &WSADATA)`, creates a
`CreateSemaphoreW`, and loads a module with `LoadLibraryW`. Ordinal-only imports are no longer
unbindable: `ws2_32!#115` resolves through the provider's stable ordinal table to `WSAStartup`,
and the loader reports any ordinal without a provider mapping as unresolved instead of guessing.

### What comes next

CRT wide formatted output now calls `__stdio_common_vswprintf_s` from the wrapper at
`0x145b8a5c0` (guest return `0x145b8a604`). The runtime has a real narrow formatter but no wide one. A correct wide
formatter, or the precise sub-formats this call site uses, is the next implementation step; the
current stop is a missing CRT export, not a fabricated failure.

## Honest limits

- The title has not completed CRT startup and has not reached graphics initialization, asset
  loading, rendering, or gameplay. It now reaches a wide-format CRT call, well past the former
  GDK resolver failure.
- The GDK resolver provides only `XThreadingImpl`. `XNetworkingImpl`, the user, save, display,
  system, and store classes are refused with the documented error; the title has not yet shown
  which of them it needs next.
- Task queues have no worker pool and accept no callbacks; duplicate handles share one queue
  object and refcount. App-state and constrained-change notifications are recorded but never
  fire; Winsock startup succeeds but no socket provider exists, so socket calls stay unresolved.
  Time-sensitive and Winsock last-error state are runtime-global rather than per-thread, and the
  COM object's vtable page is guest-writable (the guest can corrupt its own object, but only
  registered host tokens dispatch, so host execution is not exposed). No result in this report
  relies on simulated Xbox services, a fake GPU device, or an invented successful initialization.
- `_register_thread_local_exe_atexit_callback` records the callback but the runtime has no
  thread-exit hook, so the callback is not invoked. It is deliberately kept out of the
  process-exit list.
- `RtlLookupFunctionEntry` currently returns the documented leaf/no-entry answer because this
  runtime does not publish a `RUNTIME_FUNCTION` table for the guest image. Stack unwinding through
  guest frames is therefore incomplete; the captured `CONTEXT` itself contains the real register
  state.
- The `--probe-unresolved` mode is diagnostic only. A probe stops execution and is never presented
  as a working import.
- The macOS SwiftUI application was not modified by this runtime pass. Release packaging and
  verification are a separate step from the runtime evidence above.

## Runtime dependency graph

```text
PE32+ parse
  -> section map
  -> DIR64/HIGHLOW relocations
  -> IAT bind (112 providers / 475 unresolved; ws2_32 ordinals mapped)
  -> TLS template, index 0, TEB slot array
  -> TLS callbacks (2/2 ran)
  -> guest entry
  -> CRT startup (_initterm_e completes; _initterm executes static constructors)
  -> static initializers, including 0x14271a3f0, complete
  -> xgameruntime API-impl resolver (six exports, XThreading object, task queue lifecycle)
  -> app-state notifications, CRT argv, WSAStartup, CreateSemaphoreW, LoadLibraryW
  -> [BLOCKED] __stdio_common_vswprintf_s (wide CRT formatting)
       -> remaining CRT startup
       -> GDK service initialization
       -> D3D12.X device (currently structured refusal)
       -> Metal device / command submission
       -> RDNA shader decode and resource binding
       -> asset streaming (RPF9 separately usable read-only)
       -> sustained frame loop
```

## Provider matrix (implemented status, not percentage)

| Area | Status | Notes |
| --- | --- | --- |
| PE32+ map/relocations | READY | Tests plus real title |
| IAT binding | PARTIAL | 112 bound, 475 unresolved; ws2_32 ordinal table; no dummy bindings |
| TLS/TEB | PARTIAL | Template, index 0, main TEB slot, per-thread worker TEB/TLS; attach/detach callbacks incomplete |
| x86-64 interpreter | PARTIAL | Large documented subset; explicit unsupported-instruction errors |
| Windows CRT/API-set providers | PARTIAL | Only the exports in `docs/xbox-import-dispatch.md` and this report; startup now includes `GetStartupInfoW`, `GetModuleFileNameA/W`, `LoadLibraryExW/W/A`, SRW locks, `wcsrchr`, `RegisterAppStateChangeNotification`, `RegisterAppConstrainedChangeNotification`, `__p___argv`/`__p___argc`, `WSAStartup`/`WSACleanup`/last-error, and `CreateSemaphoreW` |
| Xbox GDK modules | PARTIAL | `xgameruntime` now includes the six API-impl exports, an `XThreadingImpl` object and task-queue lifecycle; `xmem` and the `d3d12_xs` virtual-memory policy remain; most title imports missing |
| D3D12.X | BLOCKED | Device creation refused, not faked |
| Metal | BLOCKED | No device integration yet |
| RDNA2 translation | BLOCKED | No instruction decoder |
| Input/audio devices | PARTIAL | File/WAV backends only; no GameController/CoreAudio devices |
| Asset reading | PARTIAL | RPF9/read-only; no BCn/BCPack/TTPF/ADAT/AWC decode |
