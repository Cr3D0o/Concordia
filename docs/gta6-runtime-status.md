# GTA VI Xbox runtime status — 2026-12-01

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
# unresolved import is named instead of being reported as a working binding.
cargo run -q -p arcane -- xbox-load \
  "/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe" \
  --probe-unresolved --execute 30000000

# Focused suites
cargo test -p arcane-cpu --lib
cargo test -p arcane-xbox --lib
cargo test -p xbox-detect --lib
```

Use a bounded process timeout when reproducing the execution trace. The current trace reaches a
guest CRT lock/event wait that has no producer thread and therefore does not terminate on its own.

## Current staged result

```text
A PARSE: READY — PE32+ accepted, 11 section(s)
B MAP: READY — base 0x140000000, image 0xb06d000, 120179340 mapped section byte(s)
C RELOC: READY — 598282 applied (0 HIGHLOW, 598282 DIR64), delta +0, 0 unsupported
D IAT: PARTIAL — 45 bound, 542 unresolved across 68 module(s)
E TLS: PARTIAL — index 0 at 0x146e08b2c, 5248 byte template, 2 callback(s), TEB slot block 0x14b073000
F ENTRY: BLOCKED — entry 0x1456a1ec8, executable=true, imports_resolved=false; this command does not execute
G GDK: BLOCKED — 45 host handler(s), 542 import(s) without a provider
H GFX: BLOCKED — 3 d3d12_xs import(s); no device exists and Metal device creation is not wired
I ASSET: NOT RUN — 0 RPF package(s) present; streaming is a separate read-only pipeline
J RENDER: BLOCKED — depends on H (graphics device) and a sustained guest run
```

`F ENTRY` is deliberately BLOCKED even though the entry is executable: 542 imports are unresolved,
so this runtime cannot claim a startable title. The real execution trace uses diagnostic probes to
get further and is not evidence that those imports work.

## What was independently exercised

| Check | Evidence |
| --- | --- |
| Map and relocate the real title | `xbox-stages`: 120,179,340 section bytes, 598,282 DIR64 relocations, zero unsupported |
| Import inventory and binding | 45 imports bound, 542 unresolved, 68 modules; every unresolved symbol is listed by `xbox-load` |
| TLS directory, zero-based index, TEB slot | 5,248-byte template, 2 callbacks, index 0, TEB TLS block installed |
| TLS callbacks | Both callbacks ran (`0x1455dd4f4`, `0x1455e2ebc`) before entry |
| Guest entry and CRT startup | Entry `0x1456a1ec8` begins; the trace reaches a Windows CRT API-set wait. An earlier instrumented run reached an initializer at `0x145c1b680`, but the current bounded trace does not print that progress |
| Windows providers | Time/profile/process/thread identity, last error, QPC/QPF, ticks, CRT initializer execution, TLS-backed globals, per-thread TEB/TLS for `CreateThread`, critical-section state, events, module-handle HLE, bounded memory primitives, empty registry |
| Interpreter additions | `movdqu`, VEX-128, YMM upper state and 256-bit moves/logical/add, `vzeroupper`/`vzeroall`, `ret imm16`, 16-bit `C7`, register `BT/BTS/BTR/BTC` |
| Regression suites | `arcane-cpu`: 35 passed; `arcane-xbox`: 59 passed; `xbox-detect`: 54 passed |

The test suites use synthetic PE/memory fixtures; the real-title checks use the installed package
read-only. No test writes to the game directory.

## Earliest blocker

The trace reaches CRT startup and then spins on `WaitForSingleObjectEx` for a guest event with a
100 ms timeout. The four API-set thread imports (`CreateThread`, `WaitForSingleObject`,
`CloseHandle`, `Sleep`) now bind, but the title does not create a producer thread before this
wait; zero live guest threads are observed. A diagnostic read of the CRT initialization flag
behind the wait (`0x1471b63b4`) is `-1` (in progress), and the event it waits on is unsignaled.
Each timeout loops back to the same wait. This is a CRT/TLS initialization-state and producer-path
gap, not a relocation or PE mapping failure. It must not be bypassed by treating the wait as
signalled.

After that, the next hard boundaries are the 542 unresolved imports (Windows CRT/API-set and
console modules), a real D3D12.X device implementation, Metal presentation, and RDNA decoding.

## Runtime dependency graph

```text
PE32+ parse
  -> section map
  -> DIR64/HIGHLOW relocations
  -> IAT bind (45 providers / 542 unresolved)
  -> TLS template, index 0, TEB slot array
  -> TLS callbacks (2/2 ran)
  -> guest entry
  -> CRT startup (_initterm/_initterm_e providers; exact initializer progress not established by the current trace)
  -> [BLOCKED] guest CRT lock/event wait with no producer thread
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
| IAT binding | PARTIAL | 45 bound, 542 unresolved; no dummy bindings |
| TLS/TEB | PARTIAL | Template, index 0, main TEB slot, per-thread worker TEB/TLS; attach/detach callbacks incomplete |
| x86-64 interpreter | PARTIAL | Documented subset; explicit unsupported-instruction errors |
| Windows CRT/API-set providers | PARTIAL | Only the exports in `docs/xbox-import-dispatch.md` |
| Xbox GDK modules | PARTIAL | `xgameruntime`, `xmem`, `d3d12_xs` only; most title imports missing |
| D3D12.X | BLOCKED | Device creation refused, not faked |
| Metal | BLOCKED | No device integration yet |
| RDNA2 translation | BLOCKED | No instruction decoder |
| Input/audio devices | PARTIAL | File/WAV backends only; no GameController/CoreAudio devices |
| Asset reading | PARTIAL | RPF9/read-only; no BCn/BCPack/TTPF/ADAT/AWC decode |

## Honest limits

- The title executes guest instructions through CRT startup, but it has not reached GDK service
  initialization, graphics initialization, asset loading, rendering, or gameplay.
- No result in this report relies on simulated Xbox services, a fake GPU device, or an invented
  successful initialization.
- The `--probe-unresolved` mode is diagnostic only. A probe stops execution and is never presented
  as a working import.
- The macOS SwiftUI application was not modified by this runtime pass. Release packaging and
  verification are a separate step from the runtime evidence above.
