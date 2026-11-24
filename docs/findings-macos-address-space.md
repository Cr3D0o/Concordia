# Why some PS5 titles cannot run on macOS: the blocked address range

## The block
macOS keeps `0x10_0000_0000` up to `0x70_0000_0000` (384 GiB, max protection none) unusable for every process, native arm64 and
x86_64 under Rosetta alike. Checked on macOS 27.2.1 (Apple M3) with a 20-line C program: `mmap(MAP_FIXED)` at `0x1000000000`
fails with `EACCES`, `mach_vm_allocate` with `VM_FLAGS_FIXED` returns `KERN_NO_SPACE`, while `0x7000000000` works.
Concordia documents the same in `docs/dev/debt/libc.md`. The engine's guest arena reserves `0x70_0000_0000` to `0xFC_0000_0000` (560 GiB).

## Ghost of Yotei (PPSA26344, 02.002.000)
The game's own allocator lays its heaps out from a fixed base of `0x10_0000_0000`. Boundaries (a table in the executable):
`0, 64 GiB, 256 GiB, 384 GiB, 448 GiB, 512 GiB, 944 GiB` from the base, six kinds. The base appears as a 64-bit immediate at 16 places
(`+base`: `0x1411104f3 0x1411105ec 0x140952dec 0x1408d77d1 0x1408d78e5 0x1408d7978 0x140b8fad7 0x140f4d56d`;
`-base`: `0x140951510 0x140952947 0x140b8facd 0x140fd0975 0x141110510 0x1412699b1 0x141275636 0x1413ed1da`, Mach-O addresses of the relinked executable).
Unmodified, the engine stops with: `fixed guest mapping 0x1000000000+0x26c00000 overlaps a host region in the guest arena`.

Experiments (see `patches/PPSA26344-heap-base-experiment.json` for the 16 edits at base `0x7000000000`):
- Base `0x7000000000`: startup completes (graphics device, window, trophies), then `SIGBUS` at `eboot+0x9564ee` reading a free-list table at
  `0x8000008000`. That table holds GPU shader code: the game's file loader (`sceKernelAprSubmitCommandBufferAndGetResult`, destination chosen by the game)
  wrote a shader file onto the allocator's bookkeeping, so the game still decodes addresses by the old layout somewhere.
- Base `0x9000000000` (keeps address bits 36 to 38 identical to the original): `SIGSEGV`, a virtual call on a zeroed object at `eboot+0x15b8bbc`.
  Widening the engine's arena end in `libc.prx` (`0xfc00000000` to `0x17c00000000`, seven `movabs` at file offsets
  `0x973c9 0x97542 0x975cb 0x978ff 0x97929 0x97967 0x97b3c`) took effect (8538 reserved 128 MiB chunks) and did not change the crash.

Conclusion: not fixable as a binary patch to the game; it needs address translation in the engine. Memory size is not the cause.

## Debugging recipe (Rosetta processes)
`lldb` can debug the x86_64 `eboot`: break on `__cxa_throw` for the engine's exceptions, on `sceKernelBatchMap2` to log mappings
(entries are `{address, physicalOffset, length, type}`), `process handle SIGBUS -s true`, and `memory region --all` for the live address map.
A page can be write-protected from lldb with `expression -- (int)mprotect((void*)0x..., 0x1000, 1)` to catch the first writer.

## Relinker (GTA V, PPSA04264): not recovered
Cause, from the earlier session: a 4-byte AVX `vmovups` store is too short for a `jmp rel32`; its stub placement moved the neighbouring
`66 66 66 64 48 8b 04 25` `%fs` TLS read into the AMD stub, and the macOS writer could not rewrite TLS reads inside stubs
("AMD-only instruction is also a guest TLS access", `core/relinker/elfpatcher/src/macos/MacOsImage.cpp`). The source change was lost; only the built relinker survives.
