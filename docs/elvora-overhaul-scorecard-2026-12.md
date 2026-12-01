# Elvora overhaul scorecard — 2026-12

This is a measured snapshot, not a production-complete claim. The GTA VI package is present and the
retail image was executed read-only through CRT startup; a playable startup milestone still cannot
be scored because execution stops in an unsignaled CRT initialization wait and no frame is reached.

| Area | Score | Evidence | Remaining gap |
| --- | ---: | --- | --- |
| Xbox PE inspection | 7/10 | Preferred base, entry, sections, TLS/relocations, imports, 83 workspace tests | No exports, load-config, exception/unwind or relocation application |
| Xbox memory contract | 6/10 | 4 KiB/64 KiB/W^X/overlap plan, engine bridge, synthetic output | Plan is not a host mapper; no commit/decommit, aliasing, budget or 16 KiB protection emulation |
| Engine guest memory | 7/10 | Reserved/committed/writable/page statistics, runtime tests | No Xbox-specific host backing, pressure handling or GPU shared-resource accounting |
| Xbox/Elvora integration | 6/10 | `arcane xbox <dump>`, shared sanitizer, no duplicate title read | No launcher UI panel or automatic engine launch |
| GTA VI startup | 0/10 | Not exercised; no title files | PE mapping, x86-64 execution, GDK HLE, Metal and shader translation absent |
| Browser controller | Not changed | Existing WebSocket pad sends state per animation frame and measures latency | No new latency benchmark or WebTransport path |
| GUI/UX | Not changed | Existing SwiftUI launcher has a large tested surface | No redesign in this pass; 25 pre-existing XCTest failures remain |
| Release/install | Blocked | No new app bundle or signed helper built | Must not replace the installed app without a verified GTA VI startup path and explicit authorization |

## Verification

- The launcher's Xbox crates: 83 tests pass; `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `arcane`: 118 tests pass; clippy passes; `arcane selftest` succeeds and reports guest memory.
- `elvora-launcher`: 1,660 XCTest cases run, 66 skipped and 25 pre-existing failures (2 unexpected); no launcher code was changed in this pass.
- Synthetic GTA VI-style fixture: `arcane xbox` prints the title, RPF9 header, missing
  `d3d12_xs`/`xmem` providers, memory base, entry, reservation and section protections.
- Fixture timing (including Cargo process startup, not a throughput benchmark): selftest 0.12 s,
  Xbox preflight 0.09 s on this Apple-silicon host.

## Next priority

1. Obtain the actual `GTA6` folder path and run `xbox-compat`/`arcane xbox` against it.
2. Record the real PE base/entry/sections/imports and compare them with the synthetic plan.
3. Build a separate x86-64 mapping probe and fail on the first unsupported host operation.
4. Implement HLE only from observed import identities; do not add guessed stubs.