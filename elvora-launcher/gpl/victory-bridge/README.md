# victory-bridge

A separate, read-only program that exposes VIctory's PE, COFF import-library
and shader-container parsers as JSON. It is licensed
**GPL-3.0-or-later** and is not part of Elvora's workspace or application.

```
ARCANE (Elvora licence)  --argv/stdout-->  victory-bridge (GPL-3.0-or-later)
                                             └─ victory-pe, victory-game
                                                (vendored, GPL-3.0-or-later)
```

No Elvora crate links this code. ARCANE spawns the executable, verifies the
licence and protocol it reports, and reads one JSON object.

## Build

```sh
cargo build --release --manifest-path elvora-launcher/gpl/victory-bridge/Cargo.toml
```

The binary lands in `elvora-launcher/gpl/victory-bridge/target/release/victory-bridge`.
ARCANE finds it there, beside itself, through `ELVORA_VICTORY_BRIDGE`, or via
`arcane victory ... --bridge <path>`.

Do **not** add this binary to `Package.swift` or copy it into `Elvora.app`.
Shipping it would distribute GPL-3.0-or-later code inside a package whose own
licence grants no distribution right; see `../../third_party/README.md`.

## Commands

| Command | Input | Report |
| --- | --- | --- |
| `info` | none | tool version, licence and the upstream revision recorded at vendoring (a constant, not a runtime proof; integrity is the SHA-256 manifest) |
| `pe <file>` | PE32+ x86-64 image | image header, sections, imports, delay imports, exports, TLS, CodeView, BLAKE3 and recognised build |
| `implib <file>` | COFF archive of short-format import objects | `dll!export` pairs, kinds, per-DLL counts, non-import members |
| `shader <file>` | a parsed SGD5 database or shader pack; a stray "SGD5" string is refused | stage counts, shader names/kinds/hashes, effects, pack driver/compiler/fingerprint; `pack_error` when a candidate pack failed but a database parsed |
| `runtime <file>` | PE32+ x86-64 image | BLAKE3, recognised build label, startup archive, and its watchdog patches with an in-file presence check; `build: null` when unrecognised |

Options: `--pretty`, `--max-bytes <n>` (default 2 GiB). `info` takes no
arguments.

## Protocol 1

Success writes one JSON object to stdout:

```json
{
  "protocol": 1,
  "tool": "victory-bridge",
  "tool_version": "0.1.0",
  "command": "pe",
  "input": {"path": "...", "bytes": 1536, "blake3": "..."},
  "known_build": null,
  "image": { "machine": 34404, "imports": [ ... ] }
}
```

Failure writes one JSON object to stderr and exits non-zero:

```json
{"protocol":1,"tool":"victory-bridge","tool_version":"0.1.0",
 "error":{"kind":"malformed","message":"export table: ..."}}
```

| Exit | Meaning |
| --- | --- |
| 0 | report written |
| 1 | the input is not a supported/valid file of that kind |
| 2 | usage error |
| 3 | I/O error or the file is over `--max-bytes` |

`kind` is one of `malformed`, `unsupported-format`, `too-large`, `usage`, `io`,
`internal`.

The protocol is strict and additive changes need a new `protocol` number.
Consumers reject unknown fields, so a mismatched build fails instead of being
half-read.

## Bounds

- Input cap: 2 GiB (`--max-bytes`).
- Shader lists: 4,000 shaders, 2,000 effects and 4,000 pack entries; every cap
  is reported as an `omitted` count. Truncation is never silent.
- Pack search is skipped for files over 512 MiB unless they start with the pack
  magic.
- Shader programs are never unpacked or emitted: metadata only.

## Tests

```sh
cd elvora-launcher/gpl/victory-bridge && cargo test
```

Twelve end-to-end tests run the binary against synthetic fixtures: a hand-built
PE32+ with imports, an export, TLS and CodeView; a COFF archive; an SGD5
database; a pack header; a stray `SGD5` magic; a database followed by a broken
pack header, which must still report the database and set `pack_error`; a
runtime report for an unrecognised image; and the failure and usage paths. No
game file is read.

Measured on the retail title image (114.6 MiB): 0.35 s wall, 0.05 s user in a
release build; 1.70 s in a debug build. Binary: 757 KiB.

## Licence

GPL-3.0-or-later. The full text is in `LICENSE` and in
`../../THIRD_PARTY_LICENSES/GPL-3.0-or-later.txt`. The vendored sources it links
are recorded in `../../third_party/victory-macos/ELVORA-PROVENANCE.md`. This is a
separately licensed component of Elvora; the scope note is in `../README.md`.
