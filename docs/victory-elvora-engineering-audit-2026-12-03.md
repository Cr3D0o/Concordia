# VIctory-macOS × Elvora engineering audit — 2026-12-03

Scope: the public `pragyaangaur/VIctory-macOS` repository and the current Elvora tree. This is an
engineering report, not a claim of playability and not legal advice.

## 0. State inspected

| Item | Evidence |
|---|---|
| Elvora branch / commit | `main` at `00f6cadc03b73e1155ba8abcc47061dc58021fca` (`Release Elvora 0.1.17 maintenance build`) |
| Elvora uncommitted work | Existing RPF/CRT changes in `arcane-cpu`, `arcane-xbox` and three runtime docs; preserved, not reset or overwritten |
| VIctory-macOS | `main` at `d6436a3cf84c40c4621619578fbc10235e1e5ef2`, 2026-12-03, read-only clone under `/tmp` |
| Upstream named by VIctory | `Marvisak/VIctory`; exact upstream commit is not pinned in the repository |
| VIctory license | GPL-3.0-or-later (`LICENSE`; `Cargo.toml` workspace license); BCPack table has a separate asset-policy exclusion |
| Elvora license | Source-available, not OSI open source; redistribution/commercial use is restricted (README §License); **not changed** in this pass |
| Game data | Read-only use of `/Volumes/T7 Shield/PS5/GTA6`; no game file modified |

Current live Elvora staged result at this commit:

```text
D IAT: PARTIAL — 155 bound, 4 partial, 428 unresolved across 68 module(s)
G GDK: BLOCKED — 159 host handler(s), 428 import(s) without a provider
H GFX: BLOCKED — 3 d3d12_xs import(s), 1 policy-only handler(s), 2 unresolved
I ASSET: PARTIAL — 22 RPF package(s), 17 PE file(s); no RPF decoder/stream exists
```

The real 150,000,000-instruction run still opens all twelve top-level archives and stops on the
instruction budget, not on a CPU, memory, lock or unresolved-import failure. It does **not**
prove complete RPF9 table-of-contents extraction, a graphics device, a frame or gameplay.

## A. VIctory architecture report

### A.1 Provenance and workspace

The macOS README states the project is built on Marvisak's VIctory and that the loader, console
runtime, GPU layer and shader recompiler come from upstream (`README.md:284-294`). GitHub records
the repository as standalone rather than a GitHub-network fork; no upstream SHA, tag or sync
manifest is present. The exact baseline therefore remains documentary, not reproducible from a
pinned commit.

Workspace members (`Cargo.toml:3-10`) include:

| Crate | Evidence-based responsibility |
|---|---|
| `victory-core` | config, paths, asset-policy guard, logging |
| `victory-pe` | read-only PE32+/COFF import-library parsing |
| `victory-loader` | prepare/map/bind/start the title image |
| `victory-hle` | console API surface, host pass-through, virtual drives |
| `victory-gpu` | D3D12.X objects/command streams translated to host D3D12 |
| `victory-shader` | DXBC/DXIL + GFX10 translation to host shaders |
| `victory-formats` | texture layouts, BCPack, XMA2, page tables |
| `victory-game` | GTA VI-specific containers, hashes, patches |
| `victory-pipeline` | content-addressed conversion cache |
| `victory-metal` | Wine/Rosetta bridge to Metal through DXMT `winemetal` |
| `victory-d3d12` / `victory-dxgi` | VIctory's own Windows D3D12/DXGI DLLs over Metal |
| `victorymsc` / `victorymsc-unix` | bridge to Apple Metal Shader Converter |
| `victoryfx` / `victoryfx-unix` | MetalFX frame-interpolation bridge |
| `victory-alloc` | mimalloc/Windows heap choice for Windows binaries |

### A.2 Execution model

VIctory does **not** contain an x86-64 interpreter or JIT. Its loader documentation states that
Xbox Series executables are ordinary x86-64 PE32+ images, so the machine code needs no translation
(`crates/victory-loader/src/lib.rs:1-5`). `prepare()` copies and patches the image into a DLL,
clears the entry/import/TLS-callback metadata, and the patched image is loaded by the real Windows
loader (`crates/victory-loader/src/prepare.rs:34-100`,
`crates/victory-loader/src/windows.rs:52-85`). The working macOS route is therefore x86-64 under
CrossOver Wine plus Rosetta 2, with D3DMetal providing D3D12 on Metal
(`README.md:105-111`; `docs/macos.md:99-115`). It is not native ARM64 execution.

Imports resolve through HLE, permitted host DLLs, title-DLL exports, or generated stubs; refusals
are explicit (`crates/victory-hle/src/lib.rs:1-12`). TLS-array loads and thread attach/detach are
redirected around the DLL conversion (`crates/victory-loader/src/tls.rs:1-8`,
`threads.rs:1-6`). This is a useful comparison for ARCANE's PE loader, but the Windows-loader
mechanism cannot be transplanted into a native runtime.

### A.3 Graphics and shaders

There are three distinct things called “Metal” in VIctory:

1. **Production route A:** `victory-gpu` → host D3D12 → Apple D3DMetal → Metal, under
   Wine/Rosetta (`README.md:99-111`; `docs/macos.md:97-111`).
2. **`VICTORY_HOST=metal`:** `victory-d3d12` is a Windows `d3d12.dll` implementing the D3D12
   subset VIctory uses, reaching Metal through DXMT `winemetal`; DXIL goes through Apple's Metal
   Shader Converter (`docs/backend.md:33-47`; `crates/victory-d3d12/src/lib.rs:1-29`). This is
   still Windows/Wine code.
3. **`victory-gpu::metal`:** a substantial trait-level scaffold selected only by tests; production
   host selection still logs “Metal backend is not wired yet; falling back to D3D12”
   (`crates/victory-gpu/src/metal.rs:3942-3972`;
   `crates/victory-gpu/src/host.rs:837-848`). It is not evidence of a native Metal runtime.

The own-D3D12 path has 77 explicit stub methods, including ray tracing, query heaps, tiled
resources and pipeline libraries (`crates/victory-d3d12/src/stubs.rs`). Descriptor heaps are flat
24-byte converter entries; root signatures use a custom `VRS1` serialization; submission batches
command lists into few Metal command buffers with fences and completion threads
(`docs/backend.md:37-43`).

The shader recompiler accepts a DXBC container with DXIL and Xbox `XDAT`, including zlib-compressed
GFX10 machine code (`crates/victory-shader/src/lib.rs:1-7`). It builds SSA, removes EXEC masks,
traces resources and emits SM 6.6 DXIL (`docs/architecture.md:88-112`). Apple's converter, not
VIctory, turns that DXIL into Metal. The important Apple-Silicon technique is wave64 handling:
a console wave64 runs as two 32-lane host waves; cross-half exchanges are allowed only at legal
group-wide points, and unsupported cases are refused rather than approximated
(`crates/victory-shader/src/emit/mod.rs:717-769,1191-1196`;
`emit/lower/halves.rs:1-55`). The macOS docs report remaining wave64 compute and ray-shadow
failures (`docs/macos.md:525-527`).

### A.4 HLE, memory, filesystem and RPF

`victory-hle` has modules for kernel, XGameRuntime, XMem, XAsync, DirectStorage, files,
GameInput, audio/APU, display, D3D12.X, networking, storage, saves, packages, users, stores,
speech, media, lifecycle, FidelityFX and RPC (`crates/victory-hle/src/modules/mod.rs:11-50`).
Unsupported areas fail explicitly; `QueryApiImpl` returns implemented provider/interface objects
rather than fake success (`modules/xgameruntime.rs:1-9,248-286`).

`xmem.dll` is implemented on host virtual memory: `XMemVirtualAlloc` maps console
address/alignment requirements to `VirtualAlloc2`, supports 2 MiB/64 KiB page flags and the
console address range, and uses pagefile-backed sections for physical pages
(`modules/xmem.rs:74-180,1062-1105`). These are Windows/Wine APIs; the design is reference
material, not a native Elvora memory manager.

Virtual drives rewrite path-taking Windows/CRT imports, resolve `.`/`..` with the drive root as
the floor, and use `\\?\` long paths (`modules/files.rs:1-8,49-99`). DirectStorage has a weighted
worker pool, ordered completion, first-failure reporting, zlib/BCPack inflation, and several
handle/overlapped I/O modes (`modules/dstorage.rs:1-16,269-285,312-417`). This is strong
reference material for Elvora's file provider, but it is GPL code and Windows-specific.

**Critical negative finding: VIctory has no RPF/RPF9 table-of-contents decoder or archive
mounter.** Its only archive logic checks that the startup archive exists, rejects a nested
`appdata0/appdata0.rpf` layout, and verifies the first four bytes are `9FPR`
(`apps/victory/src/run.rs:451-480`; `crates/victory-game/src/lib.rs:19-20`). It cannot solve the
GTA VI RPF9 TOC blocker. This conclusion is based on source search and the HLE/storage code, not
on its README.

### A.5 Audio, input, services and tests

The APU implements an XMA decoder, SHAPE context arrays and output rings; `xapu` implements Opus
with worker/result queues (`modules/audio.rs:1-14`; `modules/apu.rs:1-12,193-235`). SHAPE rate
conversion, EQ, filters and flowgraph mixing are not emulated; unsupported SHAPE commands are
acknowledged as completed, and non-Opus processing returns `E_NOTIMPL`
(`audio.rs:10-12,974-985`; `apu.rs:36,228-235`). That is a real silent-failure risk worth avoiding
in Elvora.

Input supports XInput slots 0–3, a keyboard fallback, polling, callbacks, rumble and radial
deadzone (`modules/gameinput.rs:1-12,50-70,138-151`). Trigger motors, haptics, battery, raw input,
dispatcher/aggregate devices and online services are absent or return `E_NOTIMPL`
(`gameinput.rs:1049-1097,1164-1187`; `modules/xnetworking.rs:1-4`). Save handling has atomic
`v<N>.new` directory renames, hard-link reuse and crash-consistency tests
(`modules/xgamesave.rs:1-17,64-66,293-327`).

The checked-in workspace has roughly 2,600 `#[test]`/`#[ignore]` markers and 57 integration-test
files; CI runs Clippy and `cargo test --workspace` on Windows only (`.github/workflows/ci.yml:18-33`).
macOS/Wine scripts build Windows targets and run under Wine (`tools/macos/test-wine.sh:1-60`).
README performance/test counts are self-reported and were not reproduced here.

## B. Elvora comparison

| Area | Elvora now | VIctory | Evidence / gap |
|---|---|---|---|
| CPU execution | Rust x86-64 interpreter with instruction-limit and diagnostic probes; extensive instruction tests | Native x86-64 under Wine/Rosetta; no interpreter/JIT | ARCANE is the native path; VIctory cannot provide its execution engine |
| PE loading | PE32+ map/relocate/TLS/IAT, guest memory, GDK/Windows/CRT HLE (`arcane-xbox`) | Windows loader after image-to-DLL preparation | ARCANE lacks support-DLL loading and dynamic export resolution |
| Imports | 155 bound, 4 partial, 428 unresolved across 68 modules | HLE/host/title-DLL/stub resolution | Four default XMem exports are explicitly `Partial`, not fully bound; support DLLs remain the large gap |
| RPF9 | Header/TOC path reached; title opens all 12 top-level archives; host has no TOC decoder (`xbox-detect/src/rpf.rs`) | Only `9FPR` layout check; no TOC decoder | Neither project has an RPF9 TOC solution |
| Graphics | Software contract; structured D3D12 refusals; no device/queue/swapchain | D3D12→D3DMetal or D3D12-on-Metal DLLs under Wine | No native Metal backend in either project |
| Shaders | RDNA `s_endpgm` parser / minimal scalar-to-MSL scaffold | GFX10→DXIL→Metal Shader Converter; wave64 halves | ARCANE has no ALU decode or shader cache |
| Memory | Unified guest space, 64 KiB GDK heap, CRT arena | Windows `VirtualAlloc2`/pagefile-backed physical pages | Default XMem heap subset classified partial; physical pages/tools memory remain |
| Storage | Read-only package provider, explicit offsets, DirectStorage wrapper/refusal | Virtual drives, DirectStorage queues, BCPack/XMA | ARCANE's archive/TOC support is the blocker |
| Tests | 469 workspace tests; Clippy clean; real-title read-only run | ~2,600 markers; Windows/Wine/Metal test scripts | Test methodology is useful; counts not comparable |
| Performance | ASTRIX-style phase timing now output by `xbox-load`; no JIT/GPU benchmark | Frame benchmark JSON, A/B switch comparison, fleet reports | ASTRIX needs versioned, reproducible metrics, not just elapsed time |

Current real-run output (this pass):

```text
run 1: astrix: load_ms=44 install_ms=0 tls_ms=0 execute_ms=14716 total_ms=14761 instructions=150000000 instructions_per_second=10161576 guest_heap_peak=1245184
run 2: astrix: load_ms=153 install_ms=0 tls_ms=0 execute_ms=14601 total_ms=14755 instructions=150000000 instructions_per_second=10165389 guest_heap_peak=1245184
run 3: astrix: load_ms=151 install_ms=0 tls_ms=0 execute_ms=14845 total_ms=14996 instructions=150000000 instructions_per_second=10002167 guest_heap_peak=1245184
execute: stopped at entry=0x1456a1ec8: instruction limit of 150000000 reached (instructions=150000000)
gdk heap: used=1245184 free=7143424 largest_free=7143424 fragments=1 peak=1245184 requests=26 failures=0
```

An independent audit repeat of the same workload measured `total_ms=14538` and
`instructions_per_second=10317671`; the spread across the four runs is 14,538–14,996 ms.

These are reproducible instruction-rate measurements on this machine, not a speedup claim. The
host instruction budget, not a guest fault, ends the run.

## C. Licensing assessment

VIctory-authored source is GPL-3.0-or-later. Elvora is source-available, not OSI open source: its
README says redistribution, repackaging, resale and commercial distribution require prior written
permission, and it is not OSI-approved. Those terms are not a GPL-compatible distribution model.
Direct copying, porting, linking or adapting VIctory code into Elvora would therefore create GPL
obligations and conflict with Elvora's distribution terms unless both were changed with explicit
approval and legal review. Renaming variables, translating Rust into another language, or moving
code between crates does not make it independent. This is engineering analysis, not legal advice.

| VIctory area | Classification | Action |
|---|---|---|
| Loader / PE mapping / TLS redirection | Direct reuse candidate only with GPL approval; otherwise reference-only | Do not copy; keep ARCANE loader |
| HLE resolution, virtual drives, missing-import policy | Reference-only | Independent ARCANE design already exists |
| DirectStorage scheduler / I/O modes | Reference-only | Independent file-provider work only |
| XMem host virtual-memory strategy | Reference-only; Windows-specific | Do not transplant; implement native guest-space semantics |
| D3D12/D3DMetal/Wine bridge | Incompatible for native Elvora | Do not add Wine/CrossOver dependency |
| Shader GFX10→DXIL and wave64 lowering | Reference-only; major independent project | Clean-room Metal backend after evidence/legal review |
| Test fixtures and methodology | Reference-only | Independent synthetic fixtures |
| RPF handling | Not relevant | No decoder exists upstream |
| BCPack table / third-party notices | Separate terms; legal review | Do not copy the table or decoder |

No VIctory source was copied into Elvora in this pass. The new Elvora code was written from the
existing Elvora APIs and public Xbox API signatures. The XMem default-heap behaviour is deliberately
limited to the zero/default attribute set; unsupported memory classes return an explicit
`NotSupported` result.

## D. Four-system integration map

The repository currently has an `arcane-*` runtime and a separate `arcas` toolkit workspace; it
does not contain complete ASTRIX or VECTRA implementations. Do not invent them as new competing
subsystems.

| System | Current owner | Responsibility | Shared boundary |
|---|---|---|---|
| ARCANE | `elvora-launcher/rust/engine/crates/arcane-*` | PE loading, guest execution, GDK/Windows HLE, diagnostics | `LoadedXbox`, `GuestSpace`, `XboxDispatch`, `Gdk` |
| ASTRIX | runtime measurement points in `arcane` (+ future crate) | phase timing, instruction throughput, heap/I/O metrics, regression comparison | `RunMetrics` output; stable JSON later |
| VECTRA | existing launcher/toolchain code (not replaced) | conversion orchestration, relinker invocation, artifact/manifest validation | versioned artifact metadata; no duplicate cache |
| ARCAS | `arcas/` separate workspace | independent validation of manifests/artifacts and, next, runtime fixtures | does not trust ARCANE/ VECTRA claims |

Data ownership stays with the component that creates it: ARCANE owns guest memory/runtime state;
ASTRIX owns measurements, not guest state; VECTRA owns conversion artifacts; ARCAS owns validation
results. The existing `arcas/` workspace is a toolkit validator today, not a second runtime. Do not copy large guest buffers across process boundaries.

## E. Prioritised roadmap

| Priority | Task | Files / dependency | Acceptance criteria | Complexity | Licensing |
|---|---|---|---|---|---|
| P0 | Reconcile live import/stage counts and run metrics in docs | this report + three status docs | every current claim matches a reproducible command; historical counts labelled | S | none |
| P0 | Add independent stage/import regression fixture | `arcas/` or `arcane` tests | exact 155 bound / 4 partial / 428 unresolved counts and stage labels asserted; no game fixture | S | independent |
| P1 | Explicit partial default XMem heap (done this pass) | `gdk.rs`, `imports.rs`, `dispatch.rs` | alloc/free/aliases for attributes=0, explicit refusal otherwise, partial status never counted as resolved, tests | S | independent |
| P1 | Support-DLL loader and dynamic export resolution | extend `arcane-xbox/src/loader.rs`, PE reader | load game-local PE DLLs, resolve their exports, no second loader/memory manager | L | independent |
| P1 | Remaining XMem surface (`XMemVirtualQuery`, working-set, physical pages) | `gdk.rs` + public API docs | requires documented layouts/semantics; otherwise explicit refusal | M/L | independent |
| P1 | RPF9 TOC evidence and decoder | `xbox-detect/src/rpf.rs`, real trace | establish codec/key from evidence; decode real entry offsets/sizes; no guessed entries | L | independent |
| P1 | D3D12.X device/queue/swapchain scaffold | `arcane-platform`, new graphics owner | real Metal device creation and clear frame; no fake success | XL | independent |
| P2 | ASTRIX versioned metrics + A/B benchmark harness | `arcane` metrics, future `astrix` | JSON with commit/build/backend/hardware, warm-up, percentiles, input hash | M | independent |
| P2 | Instruction/JIT throughput work | `arcane-cpu` | measured instruction-rate improvement with identical trace outcome | XL | independent |
| P2 | Shader ALU decode/cache | graphics crate | synthetic shader tests, cache hit/miss metrics, fail-closed unsupported ops | XL | independent |
| P3 | ARCAS independent compatibility checks | `arcas/` | loader/import/RPF-header/stage tests; no reliance on runtime claims | M | independent |
| P3 | VECTRA artifact manifest validation | existing VECTRA/toolchain | deterministic validation, no second cache/relinker | M | independent |
| P4 | Native ARM64 JIT / native Metal / advanced shader recompiler | new architecture | measured, tested, fail-closed; never claim before evidence | XL | independent |

The support-DLL loader is the highest-value P1 because the import audit shows most remaining
game-local support imports are not loaded at all. The RPF9 TOC remains a separate evidence problem:
VIctory provides no decoder, and the current Elvora host reads only the plaintext header. No key
or codec is established, so no speculative decryption is appropriate.

## F. Implementation in this pass

### F.1 ASTRIX phase measurement

`elvora-launcher/rust/engine/crates/arcane/src/metrics.rs` owns the record and formatter;
`main.rs` only supplies phase timings. It measures:

- `load`: `load_path` mapping/relocation/import/TLS setup.
- `install`: `XboxDispatch::install`.
- `tls`: TLS callback execution.
- `execute`: guest interpreter execution.
- `total_ms`, `instructions`, integer `instructions_per_second`, and `guest_heap_peak`.

The output is a stable one-line `astrix:` record on both success and CPU-failure paths. Two unit
tests cover throughput arithmetic and the zero-duration case. This is instrumentation, not a
performance optimisation; no speedup is claimed.

### F.2 Explicit partial XMem heap

`elvora-launcher/rust/engine/crates/arcane-xbox/src/gdk.rs` adds a real but deliberately
narrow `XMemAlloc`/`XMemFree` path and classifies it honestly:

- `XMemAlloc`/`XMemAllocDefault` with the zero/default attribute word are real allocations from
  the existing loader-reserved GDK heap, with 64 KiB granularity and zeroed pages.
- Any non-zero attribute word is refused with `GdkStatus::NotSupported`; no graphics/physical
  allocation is disguised as a heap pointer. The default hook path is used; `XMemSetAllocationHooks`
  is not modelled, so a title that installs custom hooks is not claimed as supported.
- `XMemFree`/`XMemFreeDefault` free the pointer through the existing allocation bookkeeping;
  invalid pointers return `InvalidParameter`.
- `dispatch.rs` declares the two-argument calling convention for all four exports.

Because the contract is broader than the implemented default path, `imports.rs` now has an
explicit `ImportStatus::Partial`: the handler token is installed so the subset can run, but the
import is not counted as bound and `all_resolved()`/`startable()` remain false. The live stage
result is therefore **155 bound, 4 partial, 428 unresolved**, not the earlier 159/428. This is
intentionally less flattering and prevents a partial export from being treated as a completed
provider. Physical-page, working-set, tools-memory and transfer APIs remain unresolved.

### F.3 Preserved work

The pre-existing uncommitted RPF/CRT changes were not reset, overwritten or reformatted. This pass
adds to them; no destructive Git operation was performed and nothing was committed.

## G. Final engineering report

### Files changed in this pass

- `elvora-launcher/rust/engine/crates/arcane/src/metrics.rs` — ASTRIX record, formatter and tests.
- `elvora-launcher/rust/engine/crates/arcane/src/main.rs` — phase timing and metric emission.
- `elvora-launcher/rust/engine/crates/arcane-xbox/src/gdk.rs` — default XMem allocation/free,
  `partial_export` and tests.
- `elvora-launcher/rust/engine/crates/arcane-xbox/src/imports.rs` — explicit partial-import status.
- `elvora-launcher/rust/engine/crates/arcane-xbox/src/loader.rs` — render-contract and
  synthetic partial-binding tests.
- `elvora-launcher/rust/engine/crates/arcane-xbox/src/dispatch.rs` — XMem argument counts and
  partial-token registration.
- `docs/gta6-runtime-status.md`, `docs/elvora-xbox-runtime.md`,
  `docs/xbox-runtime-engineering-2026-12.md`, `docs/gta6-import-inventory-2026-12-03.md`,
  `docs/xbox-import-dispatch.md`, `docs/README.md` — current counts, metrics, historical labels
  and the report link.
- This report.

### Verification

- `cargo test --workspace`: **469 passed**, 0 failed (including 191 `arcane-xbox` and 93
  `arcane-cpu` tests).
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `xbox-stages` on the real package: 155 bound / 4 partial / 428 unresolved; stages F/G/H
  blocked; no execution claimed by the static command.
- Real `xbox-load --probe-unresolved --execute 150000000`: reaches the instruction budget with
  all twelve top-level archives opened; `astrix` line above; no CPU, memory, lock, or unresolved
  import stop; no graphics device or frame.
- No full game copy, graphics test, audio test, or playability test was performed.

### Remaining blockers

1. **RPF9 TOC:** the real run reaches header/TOC reads and decoded directory names, but no host
   TOC decoder or verified key/codec exists; entry offsets/sizes were not independently dumped.
   VIctory does not contain an RPF implementation and cannot help.
2. **Support DLLs:** the bulk of the 428 unresolved imports belong to game-local DLLs; ARCANE
   needs a support-PE loader and dynamic export resolution. The four XMem exports are partial,
   not counted as resolved.
3. **Graphics:** no D3D12.X device, queue, swapchain, resource binding or Metal backend; the
   current graphics path is an explicit refusal, not a frame.
4. **Audio/input/services:** no APU, GameInput v2/haptics, saves/users/network implementation on
   the native path; do not report them as supported.
5. **Performance:** the new line measures four repeated runs on this host (14,538–14,996 ms
   total); it is not a before/after benchmark or proof of an optimisation. A versioned ASTRIX
   report and A/B runs are required before claiming improvements.

### Licensing / next recommended action

No GPL code was copied. The highest-value next implementation is a **native support-DLL loader**
that maps the game-local PE files into the existing guest space and resolves their exports, followed
by an **evidence-driven RPF9 TOC parser** only when the codec/key and entry layout are established.
Neither should be replaced with guessed success or forced fields.
