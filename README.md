# Elvora

Work on running PS5 and Xbox titles on macOS. Made by Credo.

- `elvora-launcher/`: the Elvora SwiftUI launcher (PS5-style home screen). `scripts/bundle.sh` builds `dist/Elvora.app`; `swift run Elvora` runs it in development. GPL-2.0, see its `LICENSE`.
- `elvora-launcher/rust/unlocker/`: the Rust relink supervisor the launcher's unlock pipeline uses (`scripts/build-rust.sh`). It owns the relinker run, progress, failed-module retry, option fallback, pause/resume/cancel and background priority; Swift keeps the UI and bundle assembly.
- `elvora-launcher/rust/core/`: the Rust conversion backend (`elvora-backend`). It unwraps SELF/fSELF containers into clean ELFs for the relinker (sharing `elvora-engine/crates/elvora-self`); Swift calls it and keeps the interface and app bundle.
- `elvora-engine/`: **ARCANE** (Advanced Runtime for Compatibility And Native Execution), the clean-room native Rust engine replacement. It now owns the loader, RELA/NID import binding, HLE boundary, CPU spine, contained filesystem, software GPU, audio mixer, pad state, runtime and launcher protocol; it is still early in compatibility and is not yet a playable engine.
- `docs/launcher-fixes.md`: three fixes for the launcher, with tests.
- `docs/findings-macos-address-space.md`: why Ghost of Yotei cannot map its heaps on macOS, with the experiments run.
- `xbox-reader/`: read-only identification, decoding and extraction of Xbox files on macOS (Rust). `xbox-compat` reports the macOS compatibility boundary for a GTA VI/Xbox Series dump, including PE memory plans. See its `README.md` and `docs/macos-compatibility.md`.
- `docs/elvora-xbox-memory.md`: the Xbox-to-Apple-silicon memory comparison, implemented plan and remaining runtime boundary.
- `docs/elvora-xbox-runtime.md`: the implemented host mapper, x86-64 interpreter subset, GDK HLE modules, D3D12.X command lowering, Metal shader emission and audio/input backends, with the exact remaining gaps.
- `arcane xbox <dump>`: the engine's read-only GTA VI/Xbox preflight and memory-plan entry point.
- `arcane xbox-map <dump> [--execute <n>]`: maps the title image for real (section bytes, BSS zero-fill, host-page protections) and can run guest instructions from its entry through the interpreter.
- `arcane xbox-load <dump> [--execute <n>]`: loads through the unified guest space — sections, HIGHLOW/DIR64 relocations, IAT binding with a resolved/unresolved report, and the TLS template and index — then runs the entry with a guest stack. See `docs/elvora-xbox-runtime.md`.
- `patches/`: game patch descriptors (data only; no game files or executables are stored here).

The launcher boots to its own home screen. Unlocking games currently needs an engine toolkit (relinker, libraries, Vulkan/MoltenVK), which is not built or bundled here; choose one with Settings → Engine. The `elvora-engine/` workspace is the native Rust replacement under active construction: SELF/ELF loading, relocation/NID binding, the HLE execution spine, hash-verified session and platform contracts are implemented, while the module graph, commercial HLE coverage, AGC/PM4 shaders and the launcher switch remain future phases.

The `xbox-reader` boundary is available through `arcane xbox`, and the engine loads Xbox PE images through one guest address space: sections are mapped and protected at the 4 KiB guest / 16 KiB host page boundary (a page that would be writable and executable is never made so), IAT slots are bound to per-symbol stub tokens or reported unresolved with a reason, HIGHLOW and DIR64 relocations are applied with a non-zero-delta test, and the TLS template and index are installed. Guest threads are host threads over the shared space with join, TLS cleanup and mutex/event/semaphore waits. The x86-64 interpreter includes CMOVcc, SETcc, SHLD/SHRD and BSWAP on top of its earlier subset. Still missing: dispatching bound import tokens to the GDK host table, a D3D12.X device, RDNA decoding, TLS callback invocation, guest-side thread creation exports and a CoreAudio/GameController device path. No GTA VI startup is claimed without the actual files and a runtime trace.
