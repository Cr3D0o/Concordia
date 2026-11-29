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

## Not yet verified

XPR, XACT wave banks, XEX1, XVD/XVC type values.
