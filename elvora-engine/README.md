# Elvora Engine

The native Rust runtime for Elvora. This is the replacement program for the external
AnyPS5/AnyPS5-ARM C++ runtime, not a wrapper around it. The `elvora-engine` binary owns its
loader, guest execution, import boundary and platform services; it does not invoke a downloaded
relinker, MoltenVK dylib or C++ engine.

> **Status: the replacement workspace and verified execution spine are here; compatibility is not.**
>
> The verified spine is: clean ELF → relocations → NID/GOT binding → native HLE call → guest
> return, plus a launcher protocol, contained game-root filesystem, software GPU, audio mixer and
> pad state. SELF/fSELF containers are unwrapped in-tree before the ELF loader runs, and the
> session verifies the image SHA-256 the launcher supplied. The current bring-up interpreter
> executes the instruction subset needed to exercise that spine. A real title still stops at the
> first unsupported instruction or unbound library. The full module graph, commercial HLE
> coverage, AGC/PM4, RDNA shaders, a Metal presenter, CoreAudio, HID and the native JIT are the
> remaining implementation phases. Nothing below claims those are complete.

## What "the whole engine" means here

| Layer | Owned by this workspace | Current state |
| --- | --- | --- |
| NID identity | `elvora-nid` | Clean-room algorithm, canonical vector, name index |
| Guest ABI | `elvora-abi` | Addresses, import keys, host registry, page math |
| Container | `elvora-self` | Decrypted SELF/fSELF unwrap with layout/entropy checks; shared with the conversion backend |
| ELF inspection | `elvora-elf` | ELF64, PS5 dynamic tags, import libraries, NID symbols and RELA/JMPREL relocations |
| Guest memory | `elvora-mem` | Reserved arena, tracked commits, checked read/write |
| Image loading | `elvora-loader` | PT_LOAD/BSS, entry/protection validation, relocation-import extraction, GOT binding |
| CPU | `elvora-cpu` | Correctness interpreter with stack, call/return, indirect GOT calls and host dispatch; JIT is next |
| HLE boundary | `elvora-hle` | Exact `(module, library, NID)` registry, token binding, explicit missing-import errors |
| Platform services | `elvora-platform` | Contained game root, software GPU, bounded mixer, pad state/merge |
| Runtime | `elvora-runtime` | Session lifecycle, container/ELF loading, HLE wiring, frame production |
| Launcher protocol | `elvora-protocol` | Versioned typed NDJSON messages, hash-bearing Initialize and limits |
| Xbox bridge | `elvora-xbox` | Read-only GTA VI/Xbox report and guest memory plan |
| Executable | `elvora-engine` | `hello`, `inspect`, `xbox`, `run`, `session`, `selftest` |

The Rust conversion backend in `elvora-launcher/rust/core` now depends on the engine's
`elvora-self` crate, so there is one SELF implementation rather than a second copy. The runtime
accepts either a bare ELF or a decrypted SELF container.

## Verified commands

```sh
cd elvora-engine
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cargo run -p elvora-engine-driver -- hello
cargo run -p elvora-engine-driver -- selftest
cargo run -p elvora-engine-driver -- inspect /tmp/gta5-eboot.elf
cargo run -p elvora-engine-driver -- xbox /path/to/GTA6
# One control-channel job: send Initialize on stdin; paths and SHA-256 come from it.
printf '%s\n' '{"protocol_version":1,"session_id":"s","nonce":"n","game_root":"/tmp","image":"/tmp/elvora-tiny.elf","image_sha256":"<64 hex chars>","width":64,"height":64,"max_frames":2}' \
  | cargo run -p elvora-engine-driver -- session
```

`selftest` builds a tiny ELF in memory and runs it through the real runtime; it is expected to
print `rax = 42`. `inspect` on the real GTA V image reports 14 program headers, 52 `DT_NEEDED`
libraries, 55 SCE import libraries, 1,411 NID imports and its relocation table. `run` on that image
currently fails deliberately with the first unbound import identity—the runtime never installs a
silent zero for a missing host implementation.

## Runtime contract

The launcher starts the signed `elvora-engine` process, reads one `engine.hello` line, sends a
versioned `Initialize` (including `game_root`, `image` and `image_sha256`), and observes
`Ready`/`LogLine`/`Progress`/`Finished` events. The engine loads exactly those Initialize paths,
resolves the image below the contained root when relative, and rejects a hash mismatch before
parsing. The protocol module defines the messages, version gate and 1 MiB line limit. A future
Swift integration should also pass game-root/image/session file descriptors; the current CLI uses
the Initialize paths for development and diagnostics.

The engine is a separate process so a GPU device loss, JIT fault or guest crash cannot take down
the SwiftUI launcher. It must never orphan: a control-channel EOF will become a shutdown signal
when the fd transport lands.

## Implementation rules

- Clean-room only. No copied AnyPS5, Kyty, shadPS4, RPCSX, SDK, firmware or game code/data.
- A missing import is an error with its exact identity, not a guessed success.
- Guest code pages are data. The CPU backend reads them; a JIT will publish its own executable
  arena and invalidate translated blocks when guest pages change.
- No game dumps, decrypted executables, saves, profiles or keys belong in this repository.
- Performance claims require measurements against the old engine on the same title and Mac.
  Rust alone is not a speedup.

## Next phases

1. **Module graph**: load `sce_module` `.prx` files, build the module graph, resolve exports and
   relocations across modules, and establish initialization order. SELF/fSELF unwrapping is now
   in `elvora-self`.
2. **CPU**: replace the interpreter with `iced-x86` + Cranelift AArch64, add TSO barriers, TLS,
   threads and exception/unwind boundaries; keep the interpreter as the oracle.
3. **HLE**: implement boot-critical `libkernel`/`libc`, then filesystem, time, sync, threads and
   service libraries in coverage order. Every export gets a contract test.
4. **Graphics**: Metal/wgpu presenter, AGC/PM4 command processing, RDNA shader IR → SPIR-V/Metal,
   pipeline/resource caches.
5. **Audio/input**: CoreAudio callback and DualSense/HID backends behind the existing traits.
6. **Launcher switch**: bundle the signed engine, pass fds, verify image/module hashes, and make
   toolkit downloads data-only. Only then is the external engine removed from the product.

The detailed subsystem map and migration rules are in
[docs/REPLACEMENT.md](docs/REPLACEMENT.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).
