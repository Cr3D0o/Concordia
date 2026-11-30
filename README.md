# Elvora

Work on running PS5 and Xbox titles on macOS. Made by Credo.

- `elvora-launcher/`: the Elvora SwiftUI launcher (PS5-style home screen). `scripts/bundle.sh` builds `dist/Elvora.app`; `swift run Elvora` runs it in development. GPL-2.0, see its `LICENSE`.
- `elvora-launcher/rust/unlocker/`: the Rust relink supervisor the launcher's unlock pipeline uses (`scripts/build-rust.sh`). It owns the relinker run, progress, failed-module retry, option fallback, pause/resume/cancel and background priority; Swift keeps the UI and bundle assembly.
- `elvora-launcher/rust/core/`: the Rust conversion backend (`elvora-backend`). It unwraps SELF/fSELF containers into clean ELFs for the relinker; Swift calls it and keeps the interface and app bundle.
- `elvora-engine/`: the clean-room native Rust engine foundation. It currently provides NID/ABI types, a safe guest-memory arena, a `PT_LOAD` loader, a tiny interpreter fixture, and a PS5 ELF library/NID import inspector; it is not yet a playable engine.
- `docs/launcher-fixes.md`: three fixes for the launcher, with tests.
- `docs/findings-macos-address-space.md`: why Ghost of Yotei cannot map its heaps on macOS, with the experiments run.
- `xbox-reader/`: read-only identification, decoding and extraction of Xbox files on macOS (Rust). See its `README.md`.
- `patches/`: game patch descriptors (data only; no game files or executables are stored here).

The launcher boots to its own home screen. Unlocking games currently needs an engine toolkit (relinker, libraries, Vulkan/MoltenVK), which is not built or bundled here; choose one with Settings → Engine. The separate `elvora-engine/` workspace is the native Rust replacement under development, currently at the loader/ABI vertical-slice stage rather than a full runtime.

Planned next: an Xbox-to-Mac tool in the spirit of Xbox2Windows.
