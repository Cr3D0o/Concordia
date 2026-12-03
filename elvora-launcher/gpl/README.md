# Separately licensed components

`victory-bridge/` is written for Elvora and released under
**GPL-3.0-or-later**, because it links the GPL-3.0-or-later VIctory crates in
`../third_party/`.

## Scope

Elvora's root licence defines "Software" as Elvora source excluding
Third-Party Material (§1.2), and Third-Party Material as material *owned by a
third party* (§1.7). The bridge is Elvora-authored, so those definitions do not
textually carve it out, while GPL-3.0 §10 forbids adding the root licence's
restrictions to it.

The intended reading is that this directory is a **separately licensed
component**: its own `LICENSE` and `README.md` govern it, it is not "Software"
under the root licence, and it is not built into `Elvora.app`.

That reading should be made textual by the licensor: add a "Separately Licensed
Component" category to §1.2/§1.7, or move this directory outside the Elvora
repository. This file records the boundary; it does not amend the licence.

## Rules

- No Elvora crate may depend on `victory-bridge` or the vendored crates.
- The bridge is not added to `Package.swift` and is not copied into the app
  bundle.
- A distributed copy of the bridge must carry its GPL text and the complete
  corresponding source: this workspace, its `Cargo.lock` and the vendored tree
  recorded in `../third_party/victory-macos/ELVORA-PROVENANCE.md`.
- The bridge links only `victory-pe` and `victory-game`. It never links Elvora
  code; ARCANE reaches it through argv, stdout and stderr.
