# Elvora Engine architecture

## Scope

The engine is a native PS5 compatibility runtime for macOS on Apple silicon. It is not a
frontend and not a repackaging of AnyPS5. The launcher remains the UI and orchestrator; the
engine is a separate runtime that receives a prepared image and a game-data root.

The first goal is a small, correct vertical slice:

```text
clean ELF -> loader -> NID binding -> interpreter -> tiny host libraries -> exit
```

Only after that vertical slice works should the project grow a JIT, graphics, audio, and
commercial-title compatibility.

## Decisions

### Native arm64, not a Rosetta product

Guest x86-64 code is translated to AArch64. The shipping process must be arm64-native because
Apple has put a finite lifetime on general-purpose Rosetta and because a Rosetta process cannot
mix native arm64 host libraries into the same address space. An x86-64/Rosetta build may exist as
a test oracle, behind the same `CpuBackend` interface, but it is not the product.

### Pluggable CPU backend

```text
CpuBackend
├── Interpreter       correctness reference, first bring-up
├── CraneliftJit      production tier, iced-x86 -> Cranelift IR -> AArch64
└── RosettaOracle     optional differential build only
```

`iced-x86` is the decoder. Cranelift is the code generator; it has an explicit macOS AArch64
calling convention and is permissively licensed. The JIT uses one `MAP_JIT` arena, writes through
Apple's JIT callback, and invalidates the instruction cache after publishing a block. Guest code
pages are data, not executable host pages; writes to them invalidate translated blocks.

Start with integer and SSE2. Add SSE4/AVX/AVX2, x87, FMA and BMI only as titles demand. x86's
strong memory ordering is a correctness requirement; fast paths that elide barriers must be
opt-in per title and documented.

### Guest memory

One large `PROT_NONE` reservation, lazily committed in 16 KiB pages. Guest addresses are offsets
into that arena, and the loader's mappings stay inside it. This avoids macOS's blocked fixed
ranges, especially the `0x10_0000_0000`–`0x70_0000_0000` hole documented in
`../../docs/findings-macos-address-space.md`.

Fast paths may identity-map ordinary guest RAM. Aliases, MMIO, and uncommitted pages go through a
soft-TLB/helper path. Every host boundary validates the guest range before dereferencing it.
`mprotect` ranges are page-rounded; macOS arm64 page size is read at runtime.

### Loader and NID binding

The loader currently parses a bare ELF64, maps `PT_LOAD` at 16 KiB alignment, zeroes BSS and
applies page protections. **Future work:** SELF containers, relocations, and import resolution by
`(module, library, NID)`. It will not use macOS `dlopen` for PS5 modules. `sceKernelLoadStartModule`
and `sceKernelDlsym` will be host services backed by the loader's own module graph.

Missing imports install a logging stub that returns a defined failure. This lets a title boot far
enough to produce a useful coverage report instead of aborting at load. The import inventory tool
in `crates/elvora-inspect` is the first version of that feedback loop.

### Graphics

Use `wgpu` + Metal for the first window, clear, triangle, texture, and 2D work. It avoids
MoltenVK and gives a native Metal path. Define a `GpuBackend` boundary from the start.

Commercial fidelity will likely need a Vulkan-class surface. On macOS 26+ Apple silicon, prefer
`ash` + KosmicKrisp (Vulkan 1.4 conformant, Metal 4) over the deprecated MoltenVK. The AGC/PM4
command processor and RDNA shader translation are the dominant engineering cost; they are not
"just another library shim." Do not promise a playable commercial title before those paths have
deterministic tests.

### Audio and input

`cpal` for CoreAudio, a preallocated wait-free ring (`rtrb`) between the guest mixer and the
real-time callback, and `rubato` for sample-rate conversion. The callback never allocates, locks,
or waits. `gilrs`/CoreHID can feed the pad layer, but PS5 `libScePad` semantics and DualSense
features still need explicit tests.

### Licensing and clean room

The engine is GPL-2.0-only, matching the launcher. Dependencies must be license-audited. Prefer
MIT/Apache-2.0 dual-licensed crates and take the MIT option where GPL-2.0 compatibility matters.
Do not copy GPL-incompatible or unlicensed NID tables, emulator source, SDK headers, firmware, or
game data. Per-title patches remain data; no copyrighted executables are stored here.

## Boundaries

```text
Elvora launcher (SwiftUI)
        │ prepared image + game root + settings
        ▼
Elvora engine (Rust)
  ├── image loader / NID resolver
  ├── CPU backend
  ├── guest memory
  ├── host libraries (libkernel, libc, VideoOut, AudioOut, Pad, ...)
  ├── GPU backend (Metal first)
  └── diagnostics + compatibility probes
```

The launcher must not link engine internals directly. The first CLI boundary is a process; later
the same API can be a dynamic library or an XPC service. This keeps crashes and JIT faults out of
the UI process.

## Milestones and exit criteria

| Phase | Deliverable | Exit criterion |
| --- | --- | --- |
| 0 | NID, ABI, guest arena, ELF import inventory | `cargo test` passes; a real clean ELF reports its imported libraries |
| 1 | `PT_LOAD` loader + NID import inventory + tiny interpreter fixture | A synthetic PS5-style ELF loads, executes `mov`/`hlt`, and returns the expected register value; a real clean ELF exposes its NID imports |
| 2 | Native JIT + threads/TLS | The same fixture runs as native arm64 without Rosetta |
| 3 | Metal window + minimal AGC/PM4 + audio | A simple homebrew or 2D title runs at a stable frame rate |
| 4 | Commercial-title compatibility | A named, legally tested title boots, renders, and plays with tracked regressions |

## Risks

1. **Graphics is the long pole.** AGC/PM4 state and RDNA shader semantics dominate; a Rust rewrite
   does not remove that work.
2. **CPU translation correctness.** x86 TSO, SSE/AVX, x87, exceptions and self-modifying code are
   correctness hazards. The interpreter is the reference.
3. **macOS address space.** Fixed mappings must be probed inside a reservation, never assumed.
4. **Rosetta is temporary.** Keep it out of the shipping architecture.
5. **Legal scope.** Clean-room provenance and per-title testing need review; no decryption or
   copyrighted payloads belong in this tree.
6. **Performance is unproven.** Compare against the current engine on identical titles, settings
   and hardware; publish measurements, not adjectives.

## Current tree

- `elvora-nid`: clean-room NID algorithm, known-answer test, debug name table.
- `elvora-abi`: guest addresses, exact import keys, host registry, page alignment.
- `elvora-elf`: bounded ELF64 reader with SCE import-library and NID-level import inventory.
- `elvora-mem`: reserved guest arena with tracked commits and safe read/write checks.
- `elvora-loader`: `PT_LOAD` mapping and BSS zeroing.
- `elvora-cpu`: CPU boundary plus a tiny correctness-first interpreter.
- `elvora-inspect`: CLI for the import inventory.
- `elvora-run`: CLI for the loader/interpreter fixture.
