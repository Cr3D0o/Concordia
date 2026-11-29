# Research (checked 2026-11-29)

Repository pages and files were read through a web reader; nothing was cloned or run. Commit dates and release lists
were not visible, so maintenance status is **unknown** for all of them.

| Repository | Language | Licence | Use here |
|---|---|---|---|
| https://github.com/antangelo/xdvdfs | Rust | MIT | XDVDFS descriptor layout. Candidate dependency for directory listing later (read path in `xdvdfs-core`). |
| https://github.com/XboxDev/extract-xiso | C | BSD-style with an advertising clause | Facts only: partition offsets in full disc images. |
| https://github.com/emoose/xvdtool | C# | GPL-2.0 | XVD header layout only. It also decrypts and re-signs: none of that is used. |
| https://github.com/xboxoneresearch/XanaduXVD | C++ | GPL-2.0 | Reference only. Includes decryption and signature tools: out of scope. |
| https://github.com/blank-query/xverter | Python | MIT | Not used yet. A converter; possible reference for 360 containers. |
| https://github.com/WB2024/RustyBox | Rust | MIT | Not used: a web app for managing consoles, not a format library. |
| https://github.com/Deterous/ParseXboxMetadata | Python | **none** | Not used: no licence, so no code may be reused. |

## Format references

- XBE: https://xboxdevwiki.net/Xbe (little-endian). The certificate address is a memory address, not a file offset.
- XEX2: https://free60.org/System-Software/Formats/XEX/ (big-endian). The page's two header tables disagree; the
  24-byte one is used. XEX1 is not documented there.
- STFS: https://free60.org/System-Software/Formats/STFS/. Header size 0x340, content type 0x344, version 0x348. Byte
  order of these is not stated (big-endian assumed). The content type table lists 0x00005000 twice.
- XDBF: https://free60.org/System-Software/Formats/XDBF/. The reversed signature for little-endian files is inferred.
- XDVDFS: extract-xiso.c and xdvdfs-core `layout/volume.rs` agree: magic at sector 32 (0x10000) and again at +0x7EC;
  root sector at +0x14, size at +0x18. Partition offsets 0x0FD90000, 0x02080000, 0x18300000. Root sectors being
  partition-relative is assumed.
- XVD: xvdtool `XVDStructs.cs`. Magic after a 0x200-byte signature (file offset derived); byte order not stated.
- FATX: https://free60.org/System-Software/Systems/FATX/ gives `XTAF`; the page contradicts itself on byte order
  (big-endian used for XTAF). The original Xbox `FATX` signature was not verified here.

## RPF9 (GTA VI)

The Xbox Series package uses Rockstar's RPF9 container. Published measurements, all checked against
this package's 22 archives:

- 64-byte header at offset 0; on disk the magic is `39 46 50 52` (`9FPR`, RPF9 as a little-endian u32).
- `0x04` is the payload start and the end of table 2; `0x08` is the end of table 1 and the start of
  table 2; `0x0C` is the trailer size; `0x24` the declared record count; `0x2C` flags whose low byte
  selects 9- or 10-byte records; `0x40` is a 16-byte sentinel identical in every archive.
- Both tables are enciphered. No key is published, and this project does not search for one.
- The payload is plain zlib (`78 01`, `78 5E`, `78 9C`, `78 DA`), plus raw Bink 2 video, AWC audio
  and nested RPF9 archives on 4 KiB boundaries.

Sources: https://github.com/SentinelInteractive/0x52504639/blob/main/docs/rpf9-container.md,
https://github.com/nullbrik/RageForge/blob/master/docs/RPF9.md and
https://github.com/ProjectLeonida/mandy/blob/main/docs/rpf.md (container, header and carving).
Measured here: every one of the 22 headers passes all eight structural checks; a complete carve of
`data.rpf` finds 28,358 zlib streams (1.3 GiB inflated) and 41 nested headers, and `common.rpf`
accounts for all 6.3 MiB of payload.

## GTA VI payload streams

Measured on `data.rpf` (481,544,304 bytes, 28,358 carved zlib streams):

| Kind | Streams | Inflated |
|---|---|---|
| page directory (`0DRP` at +0x10) | 15,767 | 383.6 MiB |
| mesh blob (`0x4042` at +0x00) | 3,131 | 379.3 MiB |
| PSIN | 2,241 | 35.1 MiB |
| RBF0 | 1,262 | 8.6 MiB |
| other | 5,957 | 524.1 MiB |

Published counts for the same file are a little higher (15,768 page directories, 2,281 PSIN, 1,263
RBF0). The shortfall is consistent with streams stored as raw deflate without a zlib header and
streams inside nested RPF9 archives; this carver claims neither. `common.rpf` (954 streams) and
`script.rpf` (1,057, of which 1,012 PSIN) match an independent Python zlib walk exactly.

Decoded samples (real data):

- mesh blob at `0x9CCAB0`: 5.8 KiB stored, 22.0 KiB inflated, 178 vertices, slot 0 format 0x42 at
  0x80, axis 0, base (-0.072, -0.032, -0.032), bounds (-0.032, -0.032, -0.048)..(0.032, 0.032, 0.042).
- RBF0 at `0x9E98000`: 782 B stored, 3.7 KiB inflated, wide layout, 91 elements, 43 attributes,
  106 values, 23 texts, 13 descriptors, root `CMovieSubtitleContainer` (a subtitle event list).

Graphics pages carry their topology after the vertex blobs: one 16-byte-aligned meshlet buffer per
blob, starting `u16 meshlets, u16 0x8000, u32 triangles, u32 remap`, then 16-byte meshlet records
(`u32 ?, u16 remap start, u16 triangle start, u32 ?, 2 x f16`), one u32 per triangle (three 7-bit
corners, meshlet index from bit 21) and the u16 remap table. Measured on `data.rpf`: 3,366 page blobs
with topology (3,131 mesh streams), 34 in resources spanning 2 zero-gap chunks, every index in range
on all five buffers of the first page. Rendering the largest page (13,764 vertices, 17,168 triangles)
and the largest two-chunk page (3,401 vertices, 4,458 triangles) gives a suppressor-like part and a
complete gun stock. Sources:
- https://github.com/luizwidmer/palmetto/blob/main/docs/rbf0.md (RBF0 grammar)
- https://github.com/TrinitronClient/GTA6-Asset-Info/blob/main/formats/07-models.md (mesh blob
  `0x4042`, slot table, position decode, and section 7.3 meshlet index buffer)
- https://github.com/nineforge0/forge9/blob/main/docs/drawable_format.md (graphics page overview and
  clustered index layout)
The 16-zero-byte stored-resource form and the page-directory offsets come from the same pages.

## PortWatch toolkit (https://portwatch-vi.xyz/)

A GTA VI reverse-engineering index. Repositories worth reading, with licence and what was taken here:

| Repository | Language | Licence | Use here |
|---|---|---|---|
| https://github.com/4lwayz/portwatch-vi | TypeScript | not stated on the page | The index itself; facts only. |
| https://github.com/luizwidmer/palmetto | C++/docs | not stated on the page | `docs/rbf0.md`: RBF0 grammar (descriptors, types, wide prologue). Facts only. |
| https://github.com/TrinitronClient/GTA6-Asset-Info | docs | GPL-3.0 | `formats/07-models.md`: mesh-blob layout. Facts only, no code. |
| https://github.com/nineforge0/forge9 | Rust | MIT | RPF9 and `0x4042` notes. Facts only; its code was not copied. |
| https://github.com/SixNG/SixNG | C++ | GPL-3.0 | RBF0→XML and model notes. Facts only, no code (licence incompatible with reuse here). |
| https://github.com/SentinelInteractive/0x52504639 | Rust/docs | MIT | RPF9 container notes (already used above). |

No repository code was cloned, compiled or copied; these pages supplied layouts and constants that
were then measured against the package.

## Not yet verified

XPR, XACT wave banks, XEX1, XVD/XVC type values.
