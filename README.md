# Concordia

Work on running PS5 and Xbox titles on macOS.

- `anyps5-converter/`: the AnyPS5 web converter as a native macOS app (Rust backend, original screens). `cargo test`, then `scripts/bundle.sh`. GPL-2.0, see its `LICENSE`.
- `docs/launcher-fixes.md`: three fixes for the AnyPS5 Swift launcher, with tests.
- `docs/findings-macos-address-space.md`: why Ghost of Yotei cannot map its heaps on macOS, with the experiments run.
- `patches/`: game patch descriptors (data only; no game files or executables are stored here).

Planned next: an Xbox-to-Mac tool in the spirit of Xbox2Windows.
