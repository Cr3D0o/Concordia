# Elvora Engine

A clean-room Rust runtime for PS5 titles, built for Elvora instead of depending on the
AnyPS5/AnyPS5-ARM C++ engine.

> **Status: Phase 1 vertical slice.** This is not yet a playable engine. It loads a clean PS5
> ELF into a checked guest arena and executes a tiny interpreter fixture (`nop`, `hlt`,
> `mov-immediate`). It also inventories libraries and NID-level imports from real images. The
> next milestone is relocation parsing, import binding to host stubs, and a real homebrew
> fixture, then the arm64 JIT and graphics stack.

## Why a separate engine

AnyPS5 is not an emulator and not a small dependency. It is a relinker plus a large native
runtime: roughly 172k lines of C++ system libraries, including a ~102k-line AGC/PM4 graphics
driver and a ~50k-line RDNA shader recompiler. Rewriting that in Rust is a long project. A clean
workspace lets the launcher keep working while the native engine earns compatibility one layer at
a time.

Rust is chosen for memory safety, explicit ownership at the guest/host boundary, and easy
fault isolation. Rust does **not** make a PS5 runtime faster by itself; performance claims will be
measured against the current engine on the same title, build, and Mac.

## Layout

| Crate | Purpose |
| --- | --- |
| `elvora-nid` | Clean-room PS5 NID encoding and debug-name index |
| `elvora-abi` | Guest addresses, exact `(module, library, NID)` import keys, host export registry |
| `elvora-elf` | Bounded ELF64 reader, program headers, `DT_NEEDED` and SCE import-library names |
| `elvora-mem` | One reserved guest arena, tracked 16 KiB commits, safe checked reads/writes |
| `elvora-loader` | Maps `PT_LOAD` segments into the arena and copies file/BSS bytes |
| `elvora-cpu` | CPU backend boundary and correctness-first tiny interpreter |
| `elvora-inspect` | CLI that inventories a clean PS5 ELF before attempting to load it |
| `elvora-run` | CLI that loads a fixture and runs the interpreter |

## Try it

```sh
cd elvora-engine
cargo test
cargo run -p elvora-inspect -- /path/to/eboot.elf
cargo run -p elvora-run -- /path/to/tiny-fixture.elf
```

`elvora-inspect` needs a bare, decrypted ELF. The launcher's existing backend can unwrap a SELF
container first:

```sh
cd elvora-launcher
rust/core/target/release/elvora-backend unwrap-self "/path/to/eboot.bin" /tmp/eboot.elf
cd ../elvora-engine
cargo run -p elvora-inspect -- /tmp/eboot.elf
```

The inspector reports the program-header count, standard `DT_NEEDED` libraries, the PS5
`DT_SCE_IMPORT_LIB_NAME` libraries, and the undefined NID symbols from `DT_SYMTAB`. That
inventory drives which host libraries are worth implementing first.

## Roadmap

1. **Phase 0 — inspect and reserve** (done): NID encoding, import inventory, safe guest arena.
2. **Phase 1 — load and step** (this tree): `PT_LOAD` mapping, BSS zeroing, NID-level import
   inventory, a tiny interpreter fixture, plus the loader/CPU boundary. Relocations, host-stub
   binding and a real homebrew fixture remain.
3. **Phase 2 — native execution**: `iced-x86` decoder plus Cranelift AArch64 JIT, block chaining,
   TLS, threads, and a first Metal/wgpu window.
4. **Phase 3 — first playable**: minimal AGC/PM4 command processing, RDNA shader translation,
   `cpal` audio, and a homebrew or simple 2D title running without Rosetta.
5. **Phase 4 — compatibility**: per-title import coverage, GPU state/resource fidelity, exception
   unwinding, memory-model correctness, and measured performance.

The detailed decisions and risks are in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Rules

- Clean-room only: no copied AnyPS5, Kyty, shadPS4, RPCSX, SDK, firmware or game code/data.
- No game dumps, decrypted executables, saves, profiles or keys in this repository.
- Per-title behavior is driven by tests and lawful observations, not guessed compatibility.
- The engine must be able to run without Rosetta; Rosetta is only an optional differential-test
  oracle while the native translator is brought up.
