# Supported formats

"Identification only" means the format is recognised from its signature and header, and contents are not inspected.
All tests use synthetic files.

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
| XEX1, XPR, XACT wave banks (XWB/XSB) | none | none | no | Unsupported (not yet verified) |
| PS5 files, Mach-O | none | none | no | Unsupported (reported as unknown) |
