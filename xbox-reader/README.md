# Xbox File Reader (macOS)

Reads and identifies Xbox-related files on macOS. It never runs, modifies, decrypts or patches anything.

**Status: Phase 3 (rendering).** A Rust library and four command-line tools. No graphical app yet.

## Build and run

    cargo test
    cargo build --release
    ./target/release/xbox-inspect path/to/file ...
    ./target/release/xbox-scan [--files] [--archives] [--carve BYTES] [--index PATH] path ...
    ./target/release/xbox-stream archive.rpf [--index FILE] [--limit BYTES]
                                             [--first mesh|rbf0] [--mesh N] [--offset HEX] [--xml FILE]
    ./target/release/xbox-render archive.rpf [--out mesh.png] [--mesh N] [--list]
                                             [--width N] [--height N] [--limit BYTES]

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
- Carving always builds a per-stream index: archive offset, stored (compressed) size, inflated size
  and kind. `--index PATH` writes it as TSV (offset in hex; header comments record the archive, its
  payload span and how much was read). A directory scan mirrors archive paths under `PATH` as
  `<name>.streams.tsv`; a single-file scan writes exactly `PATH`. Rows are zlib streams, not logical
  files: a resource stored as several chunks appears as several rows.
- `xbox-stream` carves one archive, optionally writes its index, and decodes the first graphics page
  (the `0x4042` mesh blobs plus their meshlet index buffers: vertex count, triangles, bounds) or the
  first `RBF0` resource (descriptor tree, attributes, values, texts, XML via `--xml`). A resource that
  spans zero-gap continuation chunks is inflated and joined before parsing; `--offset HEX` targets a
  specific resource. Both decoders are read-only and checked against synthetic tests.
- `xbox-render` finds the graphics page with the most triangles, rasterizes its positions with the
  decoded meshlet indices, flat shading and a depth buffer, and writes a PNG. `--mesh N` renders a
  specific page, `--list` prints every page with its stream, blob, vertex, triangle and chunk counts.
- The whole pipeline streams: the archive is carved with 1 MiB buffers, one resource is inflated at
  a time, and only the best page is kept. Measured peak RSS on the real 459 MiB `data.rpf` is 12.5 MiB
  to scan and decode all 3,366 pages, and about 51 MiB to render one at 1100x1100 with 2x supersampling.

## Limits

- Identification only for the Xbox disc and package formats: no directory listings, no metadata
  beyond a few header fields, no contents.
- Those formats are tested only against synthetic files built from published layouts, **not against
  real Xbox files**.
- RPF9 is the exception: the header reader and payload carver were also run against a real 22-archive
  package (all headers pass every structural check). Its table of contents is enciphered, so file
  names, extents and the directory tree cannot be read; carved streams are reported by offset.
- The carver cannot inflate what is not zlib. Raw shader, script, video and audio bytes are counted as
  unread, with Bink 2 signatures and nested RPF9 headers counted separately. Streams stored as raw
  deflate (no zlib header) and streams inside nested RPF9 archives are not carved; published counts
  are a little higher because they include some of those.
- The renderer uses positions and indices only: no UVs, normals, colours, textures, skinning or
  materials, and flat shading with a fixed camera. Index buffers are expected after the vertex blobs
  on 16-byte boundaries with the measured `u16 meshlets, u16 0x8000, u32 triangles, u32 remap` header;
  a page whose layout differs is skipped rather than guessed.
- Formats are in `docs/supported-formats.md`; sources and uncertainties in `docs/research.md`.
