# Elvora Engine architecture

## Scope

The engine is the native PS5 compatibility runtime for macOS on Apple silicon. It is not a
frontend and not a repackaging of AnyPS5. The launcher remains the UI and orchestrator; the engine
is built into it and runs as its own signed process that receives an image, a contained game root
and settings.

The full replacement target is described in [REPLACEMENT.md](REPLACEMENT.md). This document
records the architectural decisions and the current verified boundary.

## Current boundary

```text
SELF/ELF -> loader -> relocations -> HLE registry -> guest call -> native host -> guest return
                              |                              |
                              +-- exact missing-import error |
                                                             v
                                            software GPU / audio / input reference services
```

The engine does **not** invoke a downloaded C++ relinker, AnyPS5 library or MoltenVK dylib. The
existing Rust conversion backend and the engine share `elvora-self`; the backend still owns the
archive/PFS conversion path, which is packaging rather than guest runtime.

## Decisions

### One runtime process

The launcher spawns the engine rather than linking it. This isolates GPU device loss, JIT faults
and guest crashes from SwiftUI. The protocol is typed and versioned; a control-channel EOF becomes
a shutdown signal when fd transport lands.

### Own resolver, not the host dynamic linker

Guest imports are resolved by `(module code, library code, NID)`. The loader writes reserved host
tokens into the guest GOT and the CPU dispatches those tokens into the Rust HLE registry. Guest
code never executes a Mach-O address, and a missing import fails with its exact identity. This
avoids tying compatibility to `dlopen` and host symbol namespaces.

### Native arm64

Guest x86-64 is translated to AArch64. Rosetta is only an optional differential-test oracle, never
the shipping architecture. The correctness interpreter is the reference; the JIT will implement
the same `CpuBackend` contract.

### Guest memory

One large `PROT_NONE` reservation, lazily committed in host pages. The loader maps `PT_LOAD`,
zeroes BSS, validates entry and applies page protections. Alias/MMIO tracking and guest stacks/TLS
are later layers. The engine never assumes a fixed macOS address is free; it reserves first.

### Platform services

`arcane-platform` owns the platform contracts:

- `fs::GameRoot`: read-only, canonical containment and symlink escape rejection.
- `gpu::GpuBackend`: reference software clear/triangle and a readable RGBA frame; Metal/wgpu
  presenter later.
- `audio::AudioMixer`: bounded sample queue with drop accounting; CoreAudio callback later.
- `input::PadState`: deterministic button/stick/trigger merging and clamping; HID/remote backends
  later.

These reference implementations make the runtime testable without a display, sound device or
controller. They do not claim PS5 hardware semantics.

### Graphics and shaders

The AGC/PM4 command processor and RDNA shader translation are the long pole. Start with a Metal
presenter and deterministic command/state tests; do not promise a playable commercial title before
resource aliasing, synchronization and shader numerics have tests. Vulkan/KosmicKrisp is a later
backend option, not a shortcut around the command processor.

### HLE

HLE libraries are normal Rust modules registered by exact import identity. Each implementation is
a contract with tests for arguments, sizes, error ordering and state transitions. Unknown
functions fail; no silent success stub is permitted in a compatibility path.

### Licensing and clean room

The Elvora Source-Available Licence (see the root `LICENSE`). Dependencies are licence-audited. No copied NID tables, compatibility-runtime source, SDK
headers, firmware, decrypted executables or game data. Public behavior claims are recorded with
sources; unknown behavior remains unknown.

## Current crates

| Crate | Responsibility |
| --- | --- |
| `arcane-nid` | clean-room NID encoding and debug name index |
| `arcane-abi` | addresses, import keys, host registry, alignment |
| `elvora-self` | SELF/fSELF unwrap and structural validation |
| `arcane-elf` | bounded ELF64, PS5 imports, RELA/JMPREL |
| `arcane-mem` | reserved guest arena and checked protections |
| `arcane-loader` | PT_LOAD/BSS, entry/protection validation, import extraction/binding |
| `arcane-cpu` | interpreter, stack/call/ret, host token dispatch |
| `arcane-hle` | exact import registry and HLE installation |
| `arcane-platform` | filesystem, software GPU, audio, input |
| `arcane-runtime` | image/session orchestration and frame production |
| `arcane-protocol` | versioned launcher messages |
| `arcane-xbox` | read-only Xbox/GTA VI compatibility and memory-plan bridge |
| `arcane-victory` | client for the separate GPL-3.0-or-later `victory-bridge` process; links no VIctory code |
| `arcane` | `ARCANE` executable |
| `arcane-inspect`, `arcane-run` | development probes |

## Milestones and exit criteria

See [REPLACEMENT.md](REPLACEMENT.md#milestones). The next gate is M2: load a real `sce_module`
graph. SELF handling moved into `elvora-self`; M1's relocation/HLE spine is present and tested.

The Xbox path is intentionally separate from the PS5 loader. `arcane xbox <dump>` runs
`xbox-detect` read-only and reports the PE image's preferred base, entry, protections, TLS and
relocations. It does not map a PE, execute x86-64, or provide GDK/D3D12.X services. See
[`docs/elvora-xbox-memory.md`](../../../../docs/elvora-xbox-memory.md).

## Risks

1. **HLE breadth and signature archaeology.** Largest long-term effort; coverage must be driven
   by exact imports and contract tests.
2. **Graphics/shader fidelity.** AGC/PM4, resource aliasing, synchronization and RDNA numeric
   behavior dominate.
3. **CPU translation correctness.** TSO, SSE/AVX, x87, faults, TLS, fibers and self-modifying code.
4. **macOS address space and JIT entitlements.** Reserve, probe and sign deliberately.
5. **Rosetta is temporary.** Keep it out of the shipping path.
6. **Performance is unproven.** Measure against the old engine on identical hardware/title.
