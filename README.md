# Concordia

Work on running PS5 and Xbox titles on macOS.

- `anyps5-launcher/`: the AnyPS5 Swift launcher (PS5-style home screen), imported from `AnyTogether/AnyPS5-ARM`. This is the app: `cd anyps5-launcher && swift run AnyPS5`. GPL-2.0, see its `LICENSE`.
- `docs/launcher-fixes.md`: three fixes for the launcher, with tests.
- `docs/findings-macos-address-space.md`: why Ghost of Yotei cannot map its heaps on macOS, with the experiments run.
- `patches/`: game patch descriptors (data only; no game files or executables are stored here).

The launcher boots to its own home screen. Unlocking games needs the AnyPS5 engine toolkit (relinker, libraries, Vulkan/MoltenVK), which is not built or bundled here; choose one with Settings → Engine.

Planned next: an Xbox-to-Mac tool in the spirit of Xbox2Windows.
