# Architecture

    xbox-inspect (CLI)  ->  xbox-detect  ->  binary-reader  ->  file (read-only)

- `binary-reader`: every read is bounds-checked with checked arithmetic; only requested bytes are read; no write API.
  Refuses anything that is not a regular file (checked before opening, so a pipe cannot hang it).
- `xbox-detect`: one function per format (`Detector`), listed in `formats::detectors()`. Each returns the fields it
  read, the checks it ran, and notes about assumptions. Confidence: High = signature and all checks; Medium = signature
  only or a failed check, or an unverified layout; Low = a very weak signature.

## Decisions

- Two crates, not seven. `xbox-metadata`, `xbox360-metadata` and `xvd-metadata` split off when there is metadata to
  parse (Phase 2); integrity checks live with each detector until they are shared.
- No dependencies yet. `unsafe` is forbidden for the workspace.
- Swift bridge: not chosen. The Rust core works on its own first; UniFFI and a C interface are compared in Phase 3.

## Known limits

- A file replaced between the type check and the open is not guarded against beyond a second check on the open handle.
- Only one disc partition layout is reported per image, and FATX only at the start of a file.
