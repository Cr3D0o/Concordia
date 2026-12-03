# ARCAS — Rust rebuild architecture

ARCAS is the Rust rebuild of the external Toolkit; its name and ARCAS/ARCANE boundary are defined
once in [README.md](../README.md#identity-and-boundary). The installed product keeps the name
**Toolkit** and the `ELVORA_TOOLKIT` contract.

Status: **Stage 1 audit and Stage 2 foundation only.** No relinker, CPU engine, graphics backend or
PS5 game execution has been rebuilt. The exact target source is absent.

## 1. What the target actually is

The application is **Elvora** in `/Users/kanishk/Documents/GitHub/Elvora`. Its launcher discovers a
`Toolkit` folder through `Toolkit.locate()`:

```text
relinker                 executable
libs/*.prx               host shim libraries
vulkan/                  libvulkan.1.dylib, libMoltenVK.dylib, MoltenVK_icd.json
patches/                 per-title patch descriptors
version.txt              toolkit version
toolkit.json             format 1 manifest with 419 SHA-256 entries
```

The installed target is:

```text
~/Library/Application Support/Elvora/Toolkits/
  0.2.42-arm-nightly.20261123.1-d035bffef36c
```

The `Toolkit` is the **unlock-time relinker and host shim bundle**. It is not the in-tree ARCANE
runtime:

| Layer | Owner | What it does |
| --- | --- | --- |
| SwiftUI launcher | Elvora app | Library, settings, game discovery, install orchestration, launching, logs, UI |
| `relinker` | External toolkit, closed source here | x86-64 PS5 ELF → x86-64 Mach-O conversion, module relinking, patch application |
| `libs/*.prx` | External toolkit | x86-64 Mach-O shim libraries used by the relinked title |
| Vulkan/MoltenVK | External toolkit | Universal x86-64/arm64 loader and MoltenVK driver |
| Per-title patches | External toolkit | Byte edits and resolution fields for specific builds |
| macOS | Host | Rosetta 2, process and file APIs, code signing, Metal/Audio/HID frameworks |
| ARCANE | Elvora Rust workspace | Separate native arm64 experimental runtime: ELF/PE loading, guest memory, x86-64 interpreter, HLE boundary, software platform services |

The mission text describes a CPU/JIT, graphics translation, audio, input and storage runtime. Those
are **ARCANE** responsibilities, not capabilities of the installed `Toolkit`. A Rust rewrite of the
`Toolkit` would replace a relinker plus x86-64 shims; it would not by itself make guest execution
native or produce a Metal renderer. Conversely, ARCANE is already Rust and already owns that runtime
spine, but is not wired into the unlock path.

This distinction must stay explicit in every later stage.

## 2. Target identity and source availability

Verified from the installed folder:

| Field | Value |
| --- | --- |
| Version | `0.2.42-arm-nightly.20261123.1-d035bffef36c` |
| Relinker CLI | `relinker v0.2.42-arm-nightly.20261123.1` |
| Manifest format | 1 |
| Engine commit | `c571d5b80a2fb040d0f22addce166ac38eb67882` |
| Upstream base | `null` |
| Build date | `2026-11-23T11:46:26Z` |
| Minimum launcher | `0.2.15` |
| Manifest files | 419, plus `toolkit.json` |
| `.prx` libraries | 413 |
| Installed size | 159 MB |
| Relinker architecture | Mach-O 64-bit x86-64 |
| Relinker size | 1,975,112 bytes |
| Relinker SHA-256 | `50970ae6a419075e965e269fea1e5448a13800eb955438a0529179c9c8a71741` |

The source tree is **not in the repository**. Before this report, no `0.2.42`, `d035bf` or
`20261123` reference existed in the checkout, and there is still no external source checkout.
`EngineCheckout` describes the external source shape and builds it with:

```text
cmake -S . -B build-mac -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=x86_64
```

No `CMakeLists.txt`, `core/relinker`, `core/libs` or `tools/macos/patches` source checkout exists in
this workspace. The manifest has no source URL and `upstreamBase` is null. Therefore the internals
of `relinker` cannot be inspected, ported, benchmarked for conversion throughput, or rebuilt
honestly from this checkout. Binary-only inspection explains the CLI and layout, not the source
architecture.

There is also a compatibility mismatch: the toolkit requires launcher `0.2.15`, while the current
app release is `0.1.16`. The installed copy is usable only because it was placed under Application
Support directly; `ToolkitStore.install` would refuse it. The app's `health` command reports no
toolkit because `Toolkit.locate()` looks for a bundled/custom folder, not the store.

## 3. Interface and deployment targets

The app does not link a toolkit library or speak a C ABI to it. During unlock, `Installer.run`
executes:

```text
$ELVORA_TOOLKIT/relinker --macos --to-rosetta [options] eboot.bin <out>/eboot
```

The Rust `elvora-unlocker` supervisor starts the same executable and translates its progress/error
output to NDJSON. The app then packages the relinker's `out/eboot` and `libs` into a game bundle.
At play time, the app launches the converted bundle with `NSWorkspace`; it does not start the
toolkit or ARCANE.

| Target | Value |
| --- | --- |
| App platform | macOS 14+, Apple silicon |
| Swift tools | 5.9 |
| ARCANE | Stable Rust, workspace `rust-version = 1.75`, native arm64 |
| Toolkit relinker | x86-64 Mach-O, runs under Rosetta 2 |
| Toolkit libraries | Sampled as x86-64 Mach-O dylibs |
| Toolkit's Vulkan loader | Universal x86-64/arm64, with universal MoltenVK dylib |

Rosetta is part of the existing conversion path, but not of the relinked game's CPU execution:
the relinker produces an x86-64 Mach-O title, and macOS/Rosetta runs it. ARCANE is the separate
native-arm64 execution path. A "native Toolkit" must state which of these two paths it is replacing.

## 4. Existing runtime facts, kept separate

These are ARCANE facts, not Toolkit facts:

- **CPU**: `arcane-cpu` is a correctness-first x86-64 interpreter. It is not a JIT, does not use
  Rosetta as its shipping architecture, and explicitly errors on unsupported instructions.
- **Memory**: `arcane-mem` reserves a `PROT_NONE` arena, commits pages lazily, and checks guest
  reads/writes. The Xbox path has no stack guard page yet.
- **Loader**: `arcane-loader` maps PS5 ELF `PT_LOAD`, handles BSS, RELA/JMPREL imports and HLE
  tokens; `arcane-xbox` implements PE loading, IAT binding, TLS and GDK services for the Xbox path.
- **HLE**: `arcane-hle` is an exact `(module, library, NID)` registry. Unknown imports fail; there is
  no silent success.
- **Graphics**: `arcane-platform::gpu` is a software clear/triangle reference. `gdk.rs` returns
  explicit `NotSupported` for D3D12.X device/queue/swap-chain creation. `translate_to_msl` refuses
  real RDNA instructions. There is no guest Metal path.
- **Audio/input**: bounded mixer and deterministic pad state; no CoreAudio/HID device backend.
- **Threads/storage**: ARCANE has guest host threads and a contained read-only game root, but no
  complete PS5 module graph or PFS/FIOS2 implementation.
- **Toolkit conversion** and **ARCANE execution** must not be used as benchmarks for one another.

## 5. Performance baseline

See [BASELINE.md](BASELINE.md) for commands and conditions. Summary:

- Old `relinker --version`: 10 runs, 4.689 ms min, 5.023 ms median, 26.634 ms max.
- Old `relinker --help`: 10 runs, 4.726 ms min, 4.815 ms median, 5.461 ms max.
- Old `relinker --version` maximum RSS: 3,399,680 bytes (one `/usr/bin/time -l` run).
- New validator, release build, light inspection: 1.5–1.9 ms per inspection within a 10-run batch
  after warmup (first observed 1.517 ms; independent rerun 1.887 ms).
- New validator, release build, full 419-file hashing: 338–349 ms per inspection over 3-run
  batches (first observed 338.373 ms; independent rerun 348.630 ms).

The old and new numbers are **not a speedup comparison**: the old row is process startup, the new
rows are manifest validation. No conversion workload was available. There is no PS5 executable or
source fixture in the workspace; the only real title present is an Xbox GTA VI PE, which the PS5
toolkit does not process. Conversion throughput, relink output correctness, CPU execution,
graphics, memory use and stability of the toolkit remain **unmeasured**.

## 6. ARCAS Rust architecture

The proposed 19-crate layout was intentionally not created. Most of those crates would be empty
interfaces with no measured requirement, and worse, they would imply that the installed toolkit
owns CPU/JIT/graphics code it does not contain. ARCAS uses two crates:

```text
arcas/
  crates/
    arcas-core/    bounded layout + manifest + version + hash validation
    arcas/         `arcas` JSON inspection and repeatable baseline CLI
  docs/
    ARCHITECTURE.md
    BASELINE.md
```

Design rules:

- One documented Unix `access(2)` call for effective executable permission; otherwise no unsafe
  code in the new crates.
- Stable Rust; workspace `rust-version = 1.75`.
- Bounded `version.txt` and manifest reads, a no-follow file descriptor for reads/hashes, and
  streaming SHA-256 for the 419-file check.
- Canonical root; reject absolute paths, traversal, empty components, backslashes and symlinks.
- Reject unlisted files, a missing manifest entry, a wrong hash and a newer minimum launcher.
- Report facts as JSON; exit status is explicit.

These crates do not execute the guest, call the relinker, or wrap the closed binary for conversion.
They are an independent implementation of the launcher's toolkit contract. They accept format 0
or 1, optional `engineCommit`, the launcher's nightly/git-describe ordering and an unreadable
launcher value. They do not validate metadata that the launcher also leaves unchecked.

`valid:true` is internal consistency, not authenticity. The CLI has no release-signature check;
run it only after a signed `SHA256SUMS` check. Verification also cannot protect a caller that keeps
using a path after another process replaces its target. The launcher must retain its signed-release
and install-time signature gates.

## 7. Migration plan from here

1. **Obtain the source/licence decision.** Supply the `c571d5b…` `Elvora-ARM` checkout or a toolkit
   source archive. Without it, only validation, diagnostics and callers can be rebuilt.
2. **Decide the target.** Replacing the relinker is an ELF→Mach-O and module-graph project.
   Replacing the game runtime is ARCANE's CPU/JIT/AGC/Metal project. They are not the same deliverable.
3. **Build a conversion corpus.** Use lawfully obtained PS5 fixtures with recorded hashes, inputs,
   patch files and expected structural output. Compare old relinker output to the Rust output:
   load commands, segments, entry, relocations, imports, TLS, permissions and patches.
4. **Implement the relinker pipeline.** Parse bare ELF/SELF, validate headers and segments, resolve
   modules and NIDs, apply relocations, plan Mach-O load commands, write output atomically, validate
   the produced file. Do not hardcode a title.
5. **Benchmark conversion.** Measure startup, wall time, peak RSS, output determinism and
   correctness against the old x86-64 relinker on the same Mac and corpus.
6. **Integrate only after differential tests.** Preserve `Toolkit.locate`, the folder contract and
   the installer interface; replace `relinker` only when the output is structurally and behaviourally
   equivalent.
7. **For runtime work, use ARCANE gates.** Module graph (M2), native CPU backend (M3), first frame
   (M4), bootable title (M5). Do not label ARCANE work as a Toolkit rebuild.

## 8. Implemented, tested, unsupported

| Item | State |
| --- | --- |
| Target/source/boundary reconnaissance | Implemented and documented |
| Installed toolkit manifest/layout/hash validation | Implemented |
| No-extra-file and no-symlink parity with Swift verifier | Implemented and tested |
| Launcher minimum-version gate | Implemented and tested against real toolkit |
| Real 419-file full hash verification | Tested |
| Format 0, optional engine metadata, nightly/build/dev version ordering | Implemented and tested |
| 27 core contract tests and 4 CLI tests | Passed |
| New relinker / ELF→Mach-O writer | **Not implemented** |
| CPU/JIT, graphics, audio, input, PS5 module graph | **Not implemented in the Toolkit** |
| Conversion benchmark and old/new output comparison | **Blocked: no toolkit source and no PS5 fixture** |
| App integration of the verifier | **Not done** (no Swift change) |
| Game compatibility claim | **None** |

## 9. Relevant existing files

- `elvora-launcher/Sources/ElvoraCore/Installer.swift` — toolkit layout and relocation invocation.
- `elvora-launcher/Sources/ElvoraCore/Engines.swift` — `ToolkitVerifier` and manifest contract.
- `elvora-launcher/Sources/ElvoraCore/EngineCheckout.swift` — external x86_64 CMake checkout.
- `elvora-launcher/rust/unlocker/src/relink.rs` — supervisor; not a relinker implementation.
- `elvora-launcher/rust/core/src/macho.rs` — post-relink patch/resolution edits; not ELF→Mach-O.
- `elvora-launcher/rust/engine/docs/REPLACEMENT.md` — ARCANE runtime scope and migration gates.
- `elvora-launcher/rust/engine/docs/ARCHITECTURE.md` — actual current runtime boundary.
- `arcas/crates/arcas-core/src/lib.rs` — independent validator.
- `arcas/crates/arcas-core/tests/catalog.rs` — 27 focused contract tests.
- `arcas/crates/arcas/tests/cli.rs` — 4 public CLI exit/JSON tests.
