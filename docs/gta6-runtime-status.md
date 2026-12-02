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

Use a bounded process timeout when reproducing the execution trace. With the ConsoleMode
registry value returning success, the trace now completes CRT startup (`_initterm` and
`_initterm_e`) without the event-wait fallback. The event handle 0x1000 is still created
by the `_initterm_e` callback at 0x1455dd354 but is no longer waited on.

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
| Guest entry and CRT startup | Entry `0x1456a1ec8` begins; the `_initterm` 1115-entry table (one non-null callback ran) and the `_initterm_e` 4-entry table (three callbacks ran) complete. The synthetic registry answers the OEM `ConsoleMode` probe, so the fallback event 0x1000 is created but not waited on |
| Windows providers | Time/profile/process/thread identity, last error, QPC/QPF, ticks, CRT initializer execution, TLS-backed globals, per-thread TEB/TLS for `CreateThread`, critical-section state, events, module-handle HLE, bounded memory primitives, synthetic registry with OEM `ConsoleMode` |
| Interpreter additions | `movdqu`, VEX-128, YMM upper state and 256-bit moves/logical/add, `vzeroupper`/`vzeroall`, `ret imm16`, 16-bit `C7`, register `BT/BTS/BTR/BTC` |
| Regression suites | `arcane-cpu`: 35 passed; `arcane-xbox`: 66 passed; `xbox-detect`: 54 passed |

The test suites use synthetic PE/memory fixtures; the real-title checks use the installed package
read-only. No test writes to the game directory.

## CRT initialization progress

The trace now completes CRT startup (`_initterm` and `_initterm_e`) without blocking. The
root cause was a missing registry value: the CRT queries `ConsoleMode` under
`Software\Microsoft\Windows NT\CurrentVersion\OEM` (HKEY_LOCAL_MACHINE). When this query
returns an error (value not found), the CRT falls back to a condition-variable emulation
path that creates a manual-reset, initially unsignaled event (handle 0x1000) and waits on
it in a 100 ms loop. No producer exists for this event, so the wait never resolves.

The `_initterm_e` callback at 0x1455dd354 first attempts `GetModuleHandleW`/`GetProcAddress`
for `SleepConditionVariableCS` and `WakeAllConditionVariable`; when those return null (as in
this runtime), it falls back to `CreateEventW`. Implementing the condition-variable APIs
would be the fully semantic fix; returning success for the `ConsoleMode` value is an
experimental compatibility change that lets the CRT take the path that does not wait.

The event handle 0x1000 is still created but is no longer waited on. The synthetic registry now
resolves each opened key to its own handle, and `RegQueryValueExW` writes DWORD-sized outputs
(`lpType`, `lpcbData` and the value) within the caller's buffer.

After that, the next hard boundaries are the 540 unresolved imports (Windows CRT/API-set and
console modules), a real D3D12.X device implementation, Metal presentation, and RDNA decoding.

## Runtime dependency graph

```text
PE32+ parse
  -> section map
  -> DIR64/HIGHLOW relocations
  -> IAT bind (47 providers / 540 unresolved)
  -> TLS template, index 0, TEB slot array
  -> TLS callbacks (2/2 ran)
  -> guest entry
  -> CRT startup (_initterm/_initterm_e providers; both complete with ConsoleMode registry fix)
  -> [PARTIAL] guest CRT initialization (event wait avoided; further GDK initialization depends on unresolved imports)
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
