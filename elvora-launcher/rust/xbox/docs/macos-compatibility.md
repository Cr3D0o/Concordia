# GTA VI files on macOS

## What is implemented now

`xbox-compat` is a read-only macOS compatibility preflight for an Xbox Series dump. It does not
launch the title or modify its files. (`--out` writes a separate report at the path you choose.)
The launcher runs the same preflight from an Xbox Series title's panel and shows the report there;
the commands below are for scripted runs. It reports:

- every recognised file format and its byte total;
- each RPF9 archive's generation, version, payload size and header checks;
- the Xbox Series executable, its imported modules, and how many functions the executable imports
  from each missing console module (not how many functions a provider supplies);
- the PE memory plan: preferred base, entry point, reservation size, section protections and
  TLS/relocation directory presence;
- game-local console files found by name; presence is reported, but their loadability is not tested;
- which parts of the file path already work on macOS;
- the runtime layers that are still missing, without inventing success.

```sh
cd elvora-launcher/rust
cargo build --release -p xbox-detect
./target/release/xbox-compat /path/to/your/dump
./target/release/xbox-compat /path/to/your/dump --out compatibility.txt
```

The existing readers remain available for actual asset work:

```sh
./target/release/xbox-scan /path/to/dump --archives --carve 0
./target/release/xbox-extract /path/to/dump/data.rpf --out ./extracted
./target/release/xbox-render /path/to/dump/data.rpf --out mesh.png
```

`xbox-compat` never maps or executes a PE image, never decrypts the RPF9 table of contents, and
never modifies game archives or game files. `--out` is an explicit report path; choose a location
outside the dump if you want the dump to remain untouched. It needs no keys and does not download
game files.

## Relationship to VIctory-NVIDIA

[VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) is a Windows compatibility
layer for an Xbox Series title. Its useful architectural split is:

| Layer | What it does | macOS consequence |
| --- | --- | --- |
| PE parser / import census | Reads the game image and its imports | Portable; already represented by this reader |
| Image loader | Maps the PE, applies relocations, sets up TLS, binds imports | Must be rewritten with Mach VM and an x86-64 helper |
| HLE | Reimplements Xbox GDK modules and services | Per-module rewrite; the preflight counts the missing set |
| GPU | D3D12.X objects and command streams | Needs a Metal backend, not D3D12 |
| Shader translator | Xbox RDNA shaders to host shaders | Needs an RDNA → Metal path; not a small parser |
| Input / audio | GameInput and XAudio | GameController and CoreAudio backends |

The upstream project is **GPL-3.0-or-later**. This reader is licensed under the **Elvora Source-Available Licence**, so no upstream code is copied into it. The upstream repository is used only as an architectural reference and a source of
public facts about the Windows layer. A future runtime must decide its own license boundary before
linking any GPL-3.0 code.

## Why the reader and the runtime are separate processes

The safe reader deliberately forbids `unsafe`. A title runtime cannot: mapping a PE at a preferred
base, changing page protections, setting up a guest TEB and entering x86-64 code all require
privileged operations. They are built into one app, but the runtime stays in its own process to
protect the reader and the Mac:

```text
safe arm64 reader (this crate)          x86-64 guest helper (future)
  scan / carve / decode / compat  ───►  map PE / HLE / guest call
                                              │
                                              ▼
                                       Metal / CoreAudio / GameController
```

The native arm64 process cannot host x86-64 guest code directly. The realistic first path is a
separate x86-64 helper running under Rosetta 2, with a small IPC boundary. A native arm64
recompiler is a later option, not a prerequisite for the first frame.

## Phases

1. **Preflight (done).** `xbox-compat` reads the executable and archives, lists missing console
   modules, and separates working file readers from missing runtime layers.
2. **File formats.** Add a real TTPF/BCPack texture decoder and ADAT/AWC audio decoder (the current
   reader only identifies TTDB/RDS5 pool headers), then export derived PNG/DDS/WAV/glTF files. This
   is CPU-only and remains safe Rust.

   The PE memory plan now records the guest contract. It still must be connected to a host mapper;
   [`docs/elvora-xbox-memory.md`](../../../../docs/elvora-xbox-memory.md) lists the 4 KiB/64 KiB versus
   16 KiB macOS gap and the next mapping gate.
3. **Guest loader.** Add a separate x86-64 process with a PE mapper, relocations, TLS, a TEB and
   import thunking. Boot a tiny synthetic probe before attempting the title.
4. **HLE slice.** Implement the boot-critical Xbox GDK modules named by the report, starting with
   `xgameruntime`, `xmem`, file/package services and the small `kernel32`-style surface.
5. **Metal and shaders.** Implement D3D12.X object semantics over Metal and an RDNA shader path.
   This is the largest phase and needs its own conformance corpus.
6. **Audio, input, packaging.** CoreAudio, GameController and a signed helper/app bundle.

## Boundaries

- No game dumps, decrypted images, saves, profiles or keys in this repository.
- No TOC decryption or key extraction in the reader.
- The report's "READY" means **read-only file compatibility**, never "the game runs".
- The preflight always reports runtime readiness as false until a separately tested helper exists.
