# Provenance of the vendored VIctory-macOS source

This file and `ELVORA-SHA256SUMS` are the only files under this directory that
Elvora added. Every other file is the upstream tree, byte for byte.

## What this is

VIctory for macOS: a GPL-3.0-or-later runtime that runs the Xbox Series build
of Grand Theft Auto VI on Apple Silicon through Wine and Metal. Elvora vendors
its source as **third-party material** for read-only format analysis. Elvora
does not link it, does not ship it inside `Elvora.app`, and does not relicense
it. See `../README.md` and `docs/victory-integration-2026-12-04.md`.

## Origin

| Field | Value |
| --- | --- |
| Upstream repository | `https://github.com/pragyaangaur/VIctory-macOS` |
| Recorded commit | `d6436a3cf84c40c4621619578fbc10235e1e5ef2` |
| Commit date in that clone | 2026-12-03 |
| Imported into Elvora | 2026-12-04 |
| Files imported | 576 (459 Rust sources) |
| Size | 17 MiB |
| Licence | `GPL-3.0-or-later` (`Cargo.toml`), GNU GPL version 3 text in `LICENSE` |
| Upstream status at import | The origin returns HTTP 451 with Take-Two notice `2026/12/2026-12-03-take-two-6.md`. The import is from a complete pre-takedown clone, not from the live origin. |

The tree includes upstream's `README.md`, `CONTRIBUTING.md`, `.github/`,
`.githooks/`, `.gitignore` and `.gitattributes`. The clone's `.git` directory,
`.DS_Store` files and all build outputs are excluded.

## Integrity

`ELVORA-SHA256SUMS` holds one SHA-256 per file (576 entries, paths relative to
this directory):

```
109e245fbac54665422a850bfbc688262ecae47ed15ec55fe3d579cb53355c57  ELVORA-SHA256SUMS
3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986  LICENSE
```

To verify a copy:

```sh
cd elvora-launcher/third_party/victory-macos
shasum -a 256 -c ELVORA-SHA256SUMS
```

## Modifications

**None.** No upstream source file was edited for Elvora. The bridge that uses
this tree lives outside it, at `elvora-launcher/gpl/victory-bridge/`, and
depends on `crates/victory-pe` and `crates/victory-game` by path, so the
vendored files stay exactly as upstream wrote them. If a future change must
patch this tree, record the patch, its reason and its date here, and regenerate
the sums.

## Notices preserved

The tree's own `LICENSE` is the GPL version 3 text, unmodified. Copyright
notices inside individual files are preserved, including:

- `crates/victory-shader/src/gfx10/opcodes.rs`: `Copyright (c) 2018 Valve Corporation`.
- `crates/victory-formats/src/texture.rs`: `Copyright (C) 2007-2026 Advanced Micro Devices, Inc. All rights reserved.`

Those notices and any others in the tree remain in force. Elvora claims no
copyright in this material.

## What is not here

No game executable, game archive, extracted asset, shader dump, save, profile
or cache is part of this tree or of Elvora's repository. The parsers read files
the user supplies at run time; nothing game-derived is stored.

## Build status recorded at import

Only `crates/victory-pe` and `crates/victory-game` are built, by the bridge
workspace, on macOS. The Windows-only crates (`victory-metal`, `victory-d3d12`,
`victory-dxgi`, `victory-hle`, `victory-loader`, the `victorymsc`/`victoryfx`
pairs) are not built, not tested and not used by Elvora. Their state is
upstream's; this import makes no claim about them.
