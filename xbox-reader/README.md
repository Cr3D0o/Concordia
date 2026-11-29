# Xbox File Reader (macOS)

Reads and identifies Xbox-related files on macOS. It never runs, modifies, decrypts or patches anything.

**Status: Phase 1 (foundation).** A Rust library and a command-line tool. No graphical app yet.

## Build and run

    cargo test
    cargo build --release
    ./target/release/xbox-inspect path/to/file ...

Needs stable Rust (tested with 1.100 on Apple Silicon). No third-party crates.

## What it does

- Opens files read-only and reads only the header bytes it needs, so size does not matter.
- Identifies formats from their contents, never from the file name, with a confidence level and the checks run.
- Shows the header fields it used, with offsets. Unknown files still show name, size and first bytes.

## Limits

- Identification only: no directory listings, no metadata beyond a few header fields, no contents.
- Tested only against synthetic files built from published layouts, **not against real Xbox files**.
- Formats are in `docs/supported-formats.md`; sources and uncertainties in `docs/research.md`.
