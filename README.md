# Concordia

Work on running PS5 and Xbox titles on macOS.

- `anyps5-launcher/`: the AnyPS5 SwiftUI launcher (PS5-style home screen). `scripts/bundle.sh` builds `dist/AnyPS5.app`; `swift run AnyPS5` runs it in development. GPL-2.0, see its `LICENSE`.
- `anyps5-launcher/rust/unlocker/`: the Rust relink supervisor the launcher's unlock pipeline uses (`scripts/build-rust.sh`). It owns the relinker run, progress, failed-module retry, option fallback, pause/resume/cancel and background priority; Swift keeps the UI and bundle assembly.
- `docs/launcher-fixes.md`: three fixes for the launcher, with tests.
- `docs/findings-macos-address-space.md`: why Ghost of Yotei cannot map its heaps on macOS, with the experiments run.
- `patches/`: game patch descriptors (data only; no game files or executables are stored here).

The launcher boots to its own home screen. Unlocking games needs the AnyPS5 engine toolkit (relinker, libraries, Vulkan/MoltenVK), which is not built or bundled here; choose one with Settings → Engine.

Planned next: an Xbox-to-Mac tool in the spirit of Xbox2Windows.
