# Supported formats

"Identification only" means the format is recognised from its signature and header, and contents are not inspected.
Unless a row says otherwise, tests use synthetic files.

| Format | Identification | Metadata | Structure | Status |
|---|---|---|---|---|
| XBE (original Xbox executable) | magic, header sanity | header sizes and addresses only | no | Identification only |
| XEX2 (Xbox 360 executable) | magic, header sanity | module flags, offsets, header count | no | Identification only |
| STFS (CON, LIVE, PIRS) | magic, header sanity | content type number (byte order assumed) | no | Identification only |
| XDBF | magic, table sanity | version, counts | no | Identification only (little-endian form: Medium) |
| XDVDFS / XISO | magic at trimmed and three full-disc offsets | root directory location | no | Identification only |
| XVD / XVC | magic at 0x200 | version and type numbers | no | Identification only; XVD and XVC not told apart |
| FATX / XTAF partition | magic at file start | id, cluster fields | no | Identification only (original Xbox form: Medium) |
| ZIP, 7-Zip, RAR, ELF, PE | magic (PE also its second header) | none | no | Identification only |
| REGF (Windows registry hive), PRI (MRM index), PNG, XML | magic | none | no | Identification only |
| RPF9 (GTA VI / Rockstar) | magic, 64-byte header, table geometry, 0x40 sentinel | table lengths, record width, declared entries, payload span, trailer | payload streams carved and indexed; graphics pages decoded with meshlet indices and rendered; RBF0 decoded | Header: High on the real package. Names and extents unavailable: both tables are enciphered |
| TTDB texture pool (RDS5) | magic, 16-byte header | none | no | Identification only |
| XEX1, XPR, XACT wave banks (XWB/XSB), TTDB contents | none | none | no | Unsupported (not yet verified) |
| PS5 files, Mach-O | none | none | no | Unsupported (reported as unknown) |

## RPF9 payload streams

These are not files: they are the zlib streams carved out of an RPF9 payload. The kind comes from the
first bytes of each stream's inflated data, so it describes the stream at its start, not a logical
resource that may span several streams.

| Kind | Signature | Decoded here | Status |
|---|---|---|---|
| mesh blob / graphics page | `42 40 00 00` at +0x00 | vertex count, slot table, position base/step, bounds, positions, triangles | Measured; rendered |
| meshlet index buffer | `u16 meshlets, u16 0x8000, u32 triangles, u32 remap` after the blobs | meshlet records, triangle words, remap table, vertex indices | Measured; rendered |
| RBF0 resource | `RBF0` at +0x00 | descriptor tree, attributes, values, texts, XML | Measured; read-only |
| PSIN | `PSIN` at +0x00 | no | Identified only |
| page directory | `0DRP` at +0x10 | no | Identified only |
| data page | `15 00 01 00` at +0x14 | no | Identified only |
| Bink 2, TTDB pool, XML | `KB2`, `RDS5`, `<?xml` at +0x00 | no | Identified only |
