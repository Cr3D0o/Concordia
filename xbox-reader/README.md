# Xbox File Reader (macOS)

Reads and identifies Xbox-related files on macOS. It never runs, modifies, decrypts or patches anything.

**Status: Phase 1 (foundation).** A Rust library and two command-line tools. No graphical app yet.

## Build and run

    cargo test
    cargo build --release
    ./target/release/xbox-inspect path/to/file ...
    ./target/release/xbox-scan [--files] [--archives] [--carve BYTES] path ...

Needs stable Rust (tested with 1.100 on Apple Silicon). One third-party crate: `flate2`, with its
pure-Rust backend, for reading zlib payload streams.

## What it does

- Opens files read-only and reads only the header bytes it needs, so size does not matter.
- Identifies formats from their contents, never from the file name, with a confidence level and the checks run.
- Shows the header fields it used, with offsets. Unknown files still show name, size and first bytes.
- For a Windows executable, reads its import table and says which imported modules only a console
  provides, which the build ships itself (found in the executable's folder or one level below it),
  and which are missing.
- For an RPF9 archive (the GTA VI container), reads the plaintext header: both table lengths, the
  record width, the declared entry count, the payload span and the trailer. The two tables are
  enciphered, so names and file extents are not available; the payload's zlib streams can be carved
  and measured without them.
- `xbox-scan` walks a game folder — every regular file in every subdirectory — and totals bytes by
  format, prints RPF9 geometry, and can carve each payload up to a byte budget.

## Limits

- Identification only for the Xbox disc and package formats: no directory listings, no metadata
  beyond a few header fields, no contents.
- Those formats are tested only against synthetic files built from published layouts, **not against
  real Xbox files**.
- RPF9 is the exception: the header reader and payload carver were also run against a real 22-archive
  package (all headers pass every structural check). Its table of contents is enciphered, so file
  names, extents and the directory tree cannot be read; carved streams are reported by offset.
- The carver cannot inflate what is not zlib. Raw shader, script, video and audio bytes are counted as
  unread, with Bink 2 signatures and nested RPF9 headers counted separately.
- Formats are in `docs/supported-formats.md`; sources and uncertainties in `docs/research.md`.
