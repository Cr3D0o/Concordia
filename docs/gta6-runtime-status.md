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
D IAT: PARTIAL — 47 bound, 540 unresolved across 68 module(s)
E TLS: PARTIAL — index 0 at 0x146e08b2c, 5248 byte template, 2 callback(s), TEB slot block 0x14b073000
F ENTRY: BLOCKED — entry 0x1456a1ec8, executable=true, imports_resolved=false; this command does not execute
G GDK: BLOCKED — 47 host handler(s), 540 import(s) without a provider
H GFX: BLOCKED — 3 d3d12_xs import(s); no device exists and Metal device creation is not wired
I ASSET: NOT RUN — 0 top-level RPF package(s) present; streaming is a separate read-only pipeline
J RENDER: BLOCKED — depends on H (graphics device) and a sustained guest run
```

`F ENTRY` is deliberately BLOCKED even though the entry is executable: 540 imports are unresolved,
so this runtime cannot claim a startable title. The real execution trace uses diagnostic probes to
get further and is not evidence that those imports work.

## What was independently exercised

| Check | Evidence |
| --- | --- |
| Map and relocate the real title | `xbox-stages`: 120,179,340 section bytes, 598,282 DIR64 relocations, zero unsupported |
| Import inventory and binding | 47 imports bound, 540 unresolved, 68 modules; every unresolved symbol is listed by `xbox-load` |
| TLS directory, zero-based index, TEB slot | 5,248-byte template, 2 callbacks, index 0, TEB TLS block installed |
| TLS callbacks | Both callbacks ran (`0x1455dd4f4`, `0x1455e2ebc`) before entry |
| Guest entry and CRT startup | Entry `0x1456a1ec8` begins; `_initterm_e` completes; `_initterm` now passes the embedded decoder and its stack-cookie check, then reaches initializer `0x14271a3f0`. Earlier initializers created two guest mutexes (`0x101e`, `0x101f`) and ran the decoder |
| Current blocker | Initializer `0x14271a3f0` reaches a virtual call through vtable slot `+0x30` (`0x142219be0`) that lands on an `int3; ret` stub at `0x1422106e0`. The stub is already `int3` in the image and is not patched by anything executed so far, so the runtime reports it rather than treating it as a valid return. The call site is guarded by a byte flag at `+0x18` of the object at `0x1471c1560`; that object's vtable (`0x1462fc060`) has the same stub in its `+0x30` slot |
| Windows providers | Time/profile/process/thread identity, last error, QPC/QPF, ticks, CRT initializer execution, TLS-backed globals, per-thread TEB/TLS for `CreateThread`, critical-section state, events, module-handle HLE, bounded memory primitives, synthetic registry with a guest-accepted OEM `ConsoleMode`, recursive mutexes, `IsProcessorFeaturePresent`, `RtlCaptureContext`, `RtlLookupFunctionEntry`, `_time64`, `std::_Random_device`, `__stdio_common_vsprintf` |
| Interpreter additions | 16-bit `XCHG`/`TEST`/`DEC`/`MUL`/`DIV`, `BEXTR`, `BZHI`, `VPINSRW`/`VPEXTRW`, `VCVTSD2SS`/`VCVTSS2SD`, `VRSQRTSS`, `VINSERTF128`, `VMASKMOVPS`, 128-bit `VPSUBD`/`VPSUBW`/`VPSUBB`, scalar-SS and packed 128/256-bit FMA in all three operand orders, `VPTEST`, `ROL`/`ROR` for 8/16/32/64-bit operands with x86 flag rules, correct 8/16-bit `SAR`, FS and GS segment bases, locked `ADD` with a byte/word/dword/qword immediate, and `RDFSBASE`/`RDGSBASE`/`WRFSBASE`/`WRGSBASE` |
| Regression suites | `arcane-cpu`: 56 passed; `arcane-xbox`: 67 passed; `arcane-mem`: 16 passed |

The test suites use synthetic PE/memory fixtures; the real-title checks use the installed package
read-only. No test writes to the game directory.

## CRT initialization progress

The runtime now gets through the console-mode gate that previously blocked `_initterm`. The
synthetic registry still answers the OEM `ConsoleMode` query with `0x60`, the lowest value whose
status the caller accepts, and the condition-variable exports needed by the console loop are
dynamically resolvable, so the callback no longer waits forever on event `0x1000`.

Later static constructors:

- create two real recursive mutexes through `CreateMutexW` (`0x101e`, `0x101f`);
- query `IsProcessorFeaturePresent(23)` (`PF_RDWRFSGSBASE_AVAILABLE`), which is reported true
  because `RDFSBASE`/`RDGSBASE`/`WRFSBASE`/`WRGSBASE` are implemented;
- run an embedded arithmetic decoder (LZMA-style range decoding) for tens of millions of guest
  instructions.

The decoder's caller then performs a stack-cookie check. The check is real guest code, not an HLE
shortcut: `0x1455ea040` compares the reconstructed cookie with `__security_cookie`, rotates the
cookie to validate its high half, and only then returns. The interpreter previously had no
`ROL`/`ROR` implementation, so the rotate was a no-op and every correctly reconstructed cookie
failed. Implementing the rotate makes this check pass without touching either the check or
`__security_cookie`. The next initializer, `0x14271a3f0`, now runs far enough to make a virtual
call whose slot is an `int3` stub; the runtime stops there.

## Honest limits

- The title has not completed CRT startup and has not reached GDK service initialization,
  graphics initialization, asset loading, rendering, or gameplay.
- The `int3` virtual-thunk stop above is unresolved. No result in this report relies on simulated
  Xbox services, a fake GPU device, or an invented successful initialization.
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
  -> IAT bind (47 providers / 540 unresolved)
  -> TLS template, index 0, TEB slot array
  -> TLS callbacks (2/2 ran)
  -> guest entry
  -> CRT startup (_initterm_e completes; _initterm executes static constructors)
  -> [BLOCKED] int3 virtual thunk reached by initializer 0x14271a3f0
       -> GDK runtime initialization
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
| IAT binding | PARTIAL | 47 bound, 540 unresolved; no dummy bindings |
| TLS/TEB | PARTIAL | Template, index 0, main TEB slot, per-thread worker TEB/TLS; attach/detach callbacks incomplete |
| x86-64 interpreter | PARTIAL | Large documented subset; explicit unsupported-instruction errors |
| Windows CRT/API-set providers | PARTIAL | Only the exports in `docs/xbox-import-dispatch.md` and this report |
| Xbox GDK modules | PARTIAL | `xgameruntime`, `xmem`, `d3d12_xs` only; most title imports missing |
| D3D12.X | BLOCKED | Device creation refused, not faked |
| Metal | BLOCKED | No device integration yet |
| RDNA2 translation | BLOCKED | No instruction decoder |
| Input/audio devices | PARTIAL | File/WAV backends only; no GameController/CoreAudio devices |
| Asset reading | PARTIAL | RPF9/read-only; no BCn/BCPack/TTPF/ADAT/AWC decode |
