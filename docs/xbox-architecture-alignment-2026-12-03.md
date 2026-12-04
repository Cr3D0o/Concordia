# Xbox architecture alignment — VIctory reference, 2026-12-03

Scope: bring ARCANE's execution architecture closer to the model that makes VIctory able to run
GTA VI, without copying GPL source and without claiming unmeasured compatibility. This document is
the engineering record of that pass. It is not a playability claim.

## 0. Reference-source status (important)

`https://github.com/pragyaangaur/VIctory-macOS` is **no longer publicly readable**. On
2026-12-03 GitHub returns HTTP 451 / clone error 403:

```
remote: Repository unavailable due to DMCA takedown.
remote: https://github.com/github/dmca/blob/master/2026/12/2026-12-03-take-two-6.md
```

No mirror was sought and no VIctory code was copied. The source-level map used here comes from a
read-only clone of the public repository made earlier the same day at commit
`d6436a3cf84c40c4621619578fbc10235e1e5ef2`, recorded with file and function references in
[`victory-elvora-engineering-audit-2026-12-03.md`](victory-elvora-engineering-audit-2026-12-03.md)
(§A). That document is the evidence trail; this one applies it.

Consequence: any statement below about VIctory is a statement about that recorded commit, not about
a repository that can be re-inspected today.

## 1. VIctory's actual execution model

The three-layer description (loader, console runtime, GPU) is accurate at the responsibility level
but **not** in the mechanism, and the mechanism is what matters for Elvora:

| Layer | What VIctory actually does (recorded source) |
|---|---|
| Loader | No x86-64 interpreter or JIT. `victory-loader::prepare` copies and patches the Xbox PE into a DLL, clears entry/import/TLS-callback metadata, and lets the **real Windows loader** map it (`crates/victory-loader/src/prepare.rs:34-100`, `windows.rs:52-85`). TLS-array loads and thread attach/detach are redirected around the conversion (`tls.rs:1-8`, `threads.rs:1-6`). |
| CPU | Native x86-64 under CrossOver Wine + Rosetta 2 on macOS (`README.md:105-111`, `docs/macos.md:99-115`). |
| Imports | HLE, permitted host DLLs, title-DLL exports, generated stubs; refusals are explicit (`crates/victory-hle/src/lib.rs:1-12`). |
| Console runtime | `victory-hle` modules for kernel, XGameRuntime, XMem, XAsync, DirectStorage, files, GameInput, audio/APU, display, D3D12.X, networking, storage, saves, packages, users, stores, speech, media, lifecycle, FidelityFX, RPC (`modules/mod.rs:11-50`). |
| Memory | `xmem.dll` over host `VirtualAlloc2`, 2 MiB/64 KiB page flags, pagefile-backed physical pages (`modules/xmem.rs:74-180,1062-1105`). This is Windows/Wine API usage, not a native allocator. |
| Filesystem | Virtual drives rewriting path-taking imports, `\\?\` long paths, DirectStorage worker pool with ordered completion (`modules/files.rs:1-8,49-99`; `modules/dstorage.rs:1-16,269-285,312-417`). |
| GPU | Production route D3D12 → **Apple D3DMetal** → Metal under Wine (`README.md:99-111`, `docs/macos.md:97-111`). A second route ships its own `d3d12.dll` over DXMT `winemetal` (`docs/backend.md:33-47`). The native `victory-gpu::metal` scaffold is **not wired in production** (`metal.rs:3942-3972`, `host.rs:837-848`). |
| Shaders | DXBC/DXIL + Xbox `XDAT` with zlib GFX10 → SSA → SM 6.6 DXIL → Apple Metal Shader Converter. Console wave64 runs as two 32-lane host waves; illegal cross-half exchange is refused (`emit/mod.rs:717-769,1191-1196`, `emit/lower/halves.rs:1-55`). |
| RPF | **No RPF/RPF9 TOC decoder or mounter.** Only an `appdata0.rpf` existence check and a `9FPR` magic check (`apps/victory/src/run.rs:451-480`, `crates/victory-game/src/lib.rs:19-20`). |
| Tests | ~2,600 test markers, Windows-only CI; macOS scripts build Windows targets and run them under Wine. |

The architectural lesson is therefore not "write a Wine shim" or "port the loader". It is:

1. one process-wide module environment, not per-DLL ad-hoc mapping;
2. imports resolved through a defined pipeline with explicit refusals;
3. per-module initialisation state that is observable;
4. a GPU path that translates the console API to a real host API, with a shader compiler, rather
   than a software stand-in;
5. measurements that cover each stage.

## 2. Loader comparison and what changed in ARCANE

### 2.1 Current lifecycle (title and support images)

`loader::load` (`arcane-xbox/src/loader.rs:765`) maps the title, relocates it, indexes its exports,
loads shipped DLLs, binds imports, installs TLS, builds the GDK heap and TEB, and applies section
protections. `support::load` (`support.rs:205`) resolves modules depth-first, indexes exports before
walking dependencies (so a cycle resolves), binds and protects each image, and rolls a failed image
back through `abandon` (`support.rs:548`) **before** unmapping it.

This pass adds the missing process-level pieces:

| Gap | Change |
|---|---|
| Every image used TLS index 0 | New `TlsRegistry` (`tls.rs`): each image with a TLS directory receives a distinct process index, written into its `AddressOfIndex` slot before protections. The title is the first layout, not a special case. |
| TEB only mapped the title's block | The loader now allocates one block per installed module and writes every slot (`loader.rs` TEB section); guest `CreateThread` does the same through `ThreadRuntime` (`dispatch.rs`), and releases every block at thread exit. |
| Title-only TLS callbacks | `LoadedXbox::run_tls_callbacks` iterates the registry and passes **each module's own image base** in `RCX`. Callback order is Windows' order: every shipped DLL first, the EXE last (`TlsRegistry::callbacks`, title marked by `install_title`), with table order preserved inside a module. |
| Support TLS was a boolean | `SupportImage` now records `tls_index`, `tls_template`, `tls_index_slot`, callback count and the module's dependency names; `SupportSkip` records the lifecycle stage that failed (`validate`, `map`, `relocate`, `exports`, `imports`, `protect`, `tls`), and `render()` prints the load order. |
| No machine-readable API state | New `arcane xbox-apis` command emits a stable TSV of every import: module, function/ordinal, slot, binding kind, state and provider, plus state totals and unresolved counts by module. |

### 2.2 Deliberately not changed

- **Ordinal imports** were already supported (`imports.rs:520-596`, `exports.rs:412-414`) and remain
  so.
- **Forwarded exports** were already followed with a depth cap and cycle detection (`exports.rs`).
- **Delay-loaded imports** are still not parsed. Measurement on the actual package: the delay-import
  data directory (index 13) is **absent in all 17 PEs** (title plus 16 shipped DLLs), so a binder
  would currently be unexercised infrastructure. It remains a known gap for other titles.
- **DllMain is not called.** Windows invokes TLS callbacks before `DllMain`; ARCANE now runs TLS
  callbacks for every module, but it does not call `DllMain`. The shipped images parsed so far
  report zero TLS callbacks each, so this pass adds no evidence about their `DllMain` behaviour.
- **No second loader or memory manager** was introduced. `LoadedXbox`, `GuestSpace`, `ExportIndex`
  and `Scheduler` remain the owners; the registry composes them.

### 2.3 Support-image TLS is opt-in, and why

`--support-tls` installs shipped DLL TLS. It is off by default because measurement shows a real,
unresolved interaction:

- no support TLS: 150,000,000 instructions complete (the run recorded below);
- TLS for `XboxBvhBuilder` alone: an earlier development probe completed, but that probe is not
  reproducible through the shipped CLI (the environment switches were removed);
- TLS for `libHttpClient.GDK` alone: the same historical probe, not reproducible today;
- TLS for both: the title stops at instruction 155 inside `_initterm`, jumping to a garbage pointer
  (`guest memory at 0x33f7… cannot supply 4 bytes`).

Only the default run was taken to 150M; the single-image probes are not a 150M result.

The two images receive distinct indices (1 and 2), distinct templates and valid index slots
(`XboxBvhBuilder` template `0x14b073000`, slot `0xd4ba276b4`; `libHttpClient` template
`0x14b076000`, slot `0xd4bb20004`); the title remains index 0 and its block is slot 0. The failure
is recorded rather than papered over with a mask, and support TLS is not claimed as working. A
later pass should isolate whether the second layout perturbs the title's CRT initializer through the
TEB slot array or through allocation placement; the default path is unaffected.

## 3. Console runtime comparison

| Area | VIctory | ARCANE now | Honest state |
|---|---|---|---|
| Module environment | Windows loader + redirected TLS/threads | One guest space, `LoadedXbox`, `ExportIndex`, `GuestSpace`, `Scheduler`, TEB per thread | Real; support TLS opt-in as above |
| Import pipeline | HLE/host/title-DLL/stub, explicit refusal | Guest export → host stub → partial → unresolved/missing, `BindingKind` + `ImportStatus`, probe tokens | Real; 354 bound, 4 partial, 229 unresolved |
| API inventory | HLE modules per area | `xbox-apis` TSV, 587 title imports with provider/state | Real, generated from the load |
| Memory | Host `VirtualAlloc2`, pagefile sections | Unified guest space, 64 KiB GDK heap, XMem default-heap subset only | Partial; physical/tools memory refused |
| Filesystem | Virtual drives, DirectStorage pool | Read-only package file handles and explicit-offset reads | Partial; no RPF decoder |
| Threads/sync | Win32 threads under Wine | Real host threads, TEB/TLS, mutex/event/semaphore waits | Real for modelled objects |
| Saves/users/audio/input | Broad HLE, some silent acknowledgements | Explicit refusals; no APU/GameInput/save store | Unsupported, not faked |
| Exceptions/SEH | Guest exceptions via Windows | No SEH/unwind model | Gap |

## 4. GPU and shader comparison

| Area | VIctory | ARCANE now |
|---|---|---|
| Device | D3D12 through D3DMetal (or own `d3d12.dll` over DXMT) | No device, queue, swapchain or descriptor heap. `graphics.rs` models a command list over a software backend; `d3d12_xs` handlers return structured `NotSupported`; stage H is `BLOCKED`. |
| Shaders | GFX10/DXIL → DXIL 6.6 → Metal Shader Converter; wave64 split with legal-point restrictions | RDNA blob parser stops at `s_endpgm`; scalar MSL emitter for a hand-written IR only; every real RDNA instruction refused |
| Frame | Production path renders under Wine | No frame |

The gap is not cosmetic. A native Metal device/queue/clear path and a real shader compiler are
separate, large projects; this pass deliberately does not fake either. The first honest milestone is
a Metal device that clears a swapchain with a measured frame, then DXIL/DXBC container parsing, then
translation with fail-closed unsupported instructions.

## 5. Host execution decision: stay native

**Decision: retain the native ARCANE architecture. Do not adopt Wine/D3DMetal now, and do not build
a hybrid.**

Evidence:

1. VIctory's macOS path is *not* native execution: it is Windows PE loading (`prepare` → Windows
   loader) plus Wine/Rosetta, with D3DMetal for graphics. Its own native Metal backend is not wired.
2. This machine is an Apple M3 with 8 GB unified memory. No Wine/CrossOver, no D3DMetal, no Apple
   Game Porting Toolkit is installed (`which wine` → none). A prototype would require installing a
   third-party Windows compatibility stack and a proprietary graphics layer, then re-testing the
   title under it. That is a major external dependency, not an isolated feasibility test.
3. ARCANE already executes real title code and real shipped-DLL code at ~9.5M guest
   instructions/second with a working PE mapper, relocator, import binder, TLS and a deterministic
   guest memory model. Replacing that with Wine would discard the part of the system that is
   measured working, and would not by itself provide a Metal backend.
4. A hybrid (native CPU + Wine GPU) would run two guest runtime models over the same load; the
   boundary (who owns the PE load, the IAT, TLS, threads and the address space) is not definable
   without a working Wine prototype, which is unavailable here.

Revisit only if: (a) a supported D3DMetal/Wine environment is present and licensed, (b) a Metal
device path is still absent, and (c) a minimal prototype loads a synthetic PE, resolves a dependent
DLL, executes an entry point and creates a D3D12 device under that environment. None of those
conditions holds today. This decision is recorded, not assumed.

### 5.1 Addendum, 2026-12-04: a labelled external play action

The native-execution decision above still governs ARCANE: no VIctory code is linked, no Wine is
used for ARCANE's loader/CPU, and the Metal/D3D12 device remains unfinished. The user then asked for
an actual playable path, accepting the Wine/VIctory branch if native rendering was out of scope. The
launcher briefly offered that as a separately labelled action, `Play via VIctory (Wine)`. On
2026-12-04 the Xbox action moved to ARCANE's read-only `xbox-stages` gate; this addendum records
the earlier decision, not the current Play path.

It starts the user's `/Users/kanishk/Documents/VIctory-macOS/tools/macos/victory.sh` (or the vendored
checkout) as a child process; it does not bundle VIctory into `Elvora.app`, does not link it, and
does not route ARCANE's CPU or graphics through it. The action states that the title runs under
Wine, not on the Elvora engine, and it checks the script, Wine, D3DMetal and the title before
starting. It enforces one run with a lock and stops through `VICTORY_QUIT_FILE`, with
`wineserver -k` only as the fallback. This is the separate-program aggregation
described in §6, not a reversal of the engine decision. The native first frame still requires the
Metal/D3D12.X device, shader translation, RPF9 stream and remaining imports described in §4 and §9.

## 6. Licensing

- VIctory-authored source: GPL-3.0-or-later (workspace `Cargo.toml`, `LICENSE`); BCPack tables have
  separate asset terms.
- Elvora: source-available, not OSI open source; redistribution/commercial use restricted. Not a
  GPL-compatible distribution model.
- Direct copying, porting, linking or adapting VIctory code would impose GPL obligations and
  conflict with Elvora's terms absent explicit approval and legal review. Renaming or translating
  code is not independent implementation.
- **No VIctory source was copied.** The repository is no longer available anyway. All changes in
  this pass were written against ARCANE's own APIs and the PE/Windows contracts.
- No Elvora licence change was made.

## 7. Changes in this pass

- `arcane-xbox/src/tls.rs` — `TlsRegistry` (per-module index, blocks, slots, Windows callback
  order with the title last), `install_at`/`install_title`, validated `from_layouts` (bounded and
  unique indices), slot-array bounds, template cleanup on failure, registry tests.
- `arcane-xbox/src/loader.rs` — title TLS through the registry, one TEB block per module, callbacks
  in load order with each module's base, `support_tls` option, `LoadedXbox::tls_modules`.
- `arcane-xbox/src/support.rs` — support TLS installation (opt-in) with `tls_index`,
  `tls_template`, `tls_index_slot`, `dependencies`, stage-tagged skips, load-order rendering.
- `arcane-xbox/src/dispatch.rs` — guest threads get blocks/slots for every module and release them;
  TLS registry instead of a single layout.
- `arcane/src/main.rs` — `--support-tls`, `xbox-apis` TSV inventory over the title **and** every
  shipped image with a provider class (`guest-dll`, `gdk-hle`, `windows-hle`, `host-stub`), every
  summary line `#`-prefixed so non-comment lines are strict 9-column TSV; tests.
- `docs/xbox-support-dlls.md`, this document, `docs/README.md` — current state, limits and links.

## 8. Verification and measurements

- `cargo test --workspace`: **513 passed, 0 failed** (`arcane-xbox` 217, `arcane` 10).
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `xbox-load --probe-unresolved --execute 150000000`:
  `instructions=150000000 execute_ms=15485 instructions_per_second=9633326
  guest_heap_peak=1245184`, exit 0; imports `354 bound (209 guest exports), 4 partial, 229
  unresolved`; support `7 images, 319 bound, 2 partial, 278 unresolved, 6 missing`.
- `xbox-apis`: **1,186 rows** (587 title + 599 from the 7 shipped images), 0 ragged rows; summary
  `bound 673 / partial 6 / unresolved 481 / missing-module 26 / invalid 0`. Provider class splits the
  673 bound rows into 315 `guest-dll`, 348 `windows-hle`, 3 `gdk-hle` and 7 `host-stub`. Title-only
  counts remain `354 / 4 / 229 / 21` as printed by `xbox-load`.
- `xbox-stages`: `F ENTRY BLOCKED … unresolved=507`; `H GFX BLOCKED`; `J RENDER BLOCKED`.
- `--support-tls --execute 2000`: stops at instruction 155 as described in §2.3. This is a measured
  limitation, not a pass.

The TLS registry does not claim a speedup or a regression: the recorded 150M runs span
15,358–16,158 ms / 9.13–9.63M instructions-per-second, overlapping the previous
15,367–16,320 ms / 9.05–9.68M band. Choosing one best run as “the” number would hide that
spread; the last run measured 16,158 ms / 9.13M after a 272 ms load.
- `--no-support-dlls --execute 400`: 155 bound / 4 partial / 428 unresolved, 0 support images,
  reaches only the 400-instruction limit. This is the control showing the support pass is what
  adds the 199 bindings above.

## 9. Current GTA VI progress and blockers

Working: PE parse/map/relocate (598,282 DIR64), 7 shipped DLLs mapped and relocated, 1,787 exports
indexed, 209 title imports bound to real DLL code, 315 title imports bound to host code, 348 title
and support imports bound to Windows HLE handlers, 3 to GDK HLE handlers,
real DLL code (not host stubs) in the 150M-instruction path, one coherent guest space, process TLS
for the title, per-module diagnostics and a machine-readable import inventory.

Still blocking, in order:

1. **507 imports have no provider** (229 title + 278 support): UCRT API sets, Windows core,
   WS2_32/WINHTTP, GDK system, media, bcrypt. `startable()` is false; execution proceeds only with
   `--probe-unresolved`.
2. **No graphics device or frame**; no D3D12.X device/queue/swapchain/PSO/root signature and no
   Metal backend. Stage H/J blocked.
3. **No shader decoder/compiler** beyond the blob parser and scalar scaffold.
4. **No RPF9 TOC decoder**, and VIctory has none either; the archive is an opaque byte stream.
5. **Support-image TLS** is implemented but opt-in because of the measured two-image stop (§2.3).
6. **No `DllMain`, no per-thread TLS callbacks (`DLL_THREAD_ATTACH`/`DETACH`), no SEH/unwind,
   audio, input, saves, users or network behaviour** on the native path. Thread creation allocates
   per-thread TLS blocks but does not notify module callbacks.
7. **Two thread/TLS implementations remain:** `ThreadRuntime` is the production path, while the unused
   `Scheduler` in `threads.rs` still owns a parallel thread/TLS model. It is not reachable from
   `dispatch.rs`; removing or rebasing it is a separate refactor.

## 10. Next priorities

1. Isolate the two-image TLS interaction and make support TLS the default; then call `DllMain` with
   `DLL_PROCESS_ATTACH`/`DETACH` in dependency order.
2. Implement the imports that the *measured* initialisation path calls, one stop at a time, using
   `xbox-apis` to prove which provider changed; do not bulk-bind stubs.
3. Metal device → swapchain → clear frame, measured by ASTRIX, then DXBC/DXIL parsing.
4. RPF9 TOC evidence from the real archive (read-only), then a decoder; no guessed entries.
5. Delay-load parsing once a title that uses it is in scope.
