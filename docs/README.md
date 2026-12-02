# Documentation

Design notes, compatibility boundaries and investigations for Elvora. The [README](../README.md)
covers the project overview and build steps.

| Document | Contents |
| --- | --- |
| [elvora-xbox-runtime.md](elvora-xbox-runtime.md) | Xbox host mapper, x86-64 interpreter subset, GDK HLE modules, D3D12.X command lowering, Metal shader emission and the exact remaining gaps |
| [xbox-import-dispatch.md](xbox-import-dispatch.md) | Import token → host handler pipeline, coverage matrix and dispatch invariants |
| [elvora-xbox-memory.md](elvora-xbox-memory.md) | Xbox-to-Apple-silicon memory comparison, the implemented plan and the runtime boundary |
| [elvora-memory-review.md](elvora-memory-review.md) | Memory architecture investigation, option scores, the retain-and-harden decision and its evidence |
| [findings-macos-address-space.md](findings-macos-address-space.md) | Why some titles cannot map their heaps on macOS, with the experiments run |
| [launcher-fixes.md](launcher-fixes.md) | Three launcher fixes, with their tests |
| [theme-system.md](theme-system.md) | Theme model, appearance recipes, gallery previews, Studio, presets, persistence and accessibility |
| [elvora-overhaul-scorecard-2026-12.md](elvora-overhaul-scorecard-2026-12.md) | Compatibility scorecard and the work still outstanding |

The engine and Xbox documentation lives with the launcher's Rust workspace:

- [elvora-launcher/rust/engine/docs/ARCHITECTURE.md](../elvora-launcher/rust/engine/docs/ARCHITECTURE.md)
- [elvora-launcher/rust/engine/docs/REPLACEMENT.md](../elvora-launcher/rust/engine/docs/REPLACEMENT.md)
- [elvora-launcher/rust/xbox/docs/architecture.md](../elvora-launcher/rust/xbox/docs/architecture.md)
- [elvora-launcher/rust/xbox/docs/macos-compatibility.md](../elvora-launcher/rust/xbox/docs/macos-compatibility.md)
- [elvora-launcher/rust/xbox/docs/supported-formats.md](../elvora-launcher/rust/xbox/docs/supported-formats.md)
