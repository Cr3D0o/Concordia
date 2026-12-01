# Xbox runtime: mapper, x86-64 execution, GDK HLE, graphics and audio/input

This document records what was implemented in the first runtime pass beyond the read-only
preflight, and — with equal weight — what is still missing. No `GTA6` folder exists in this
workspace, so no retail title image was mapped or executed. Every claim below is backed by a test
or by the command output quoted in it.

## Verified command output

```sh
cd elvora-launcher/rust
python3 /tmp/gen_pe.py            # a synthetic PE32+ dump in /tmp/elvora-xbox-fixture/GTA6
cargo run -q -p arcane -- xbox-map /tmp/elvora-xbox-fixture/GTA6 --execute 64
```

```text
image: /tmp/elvora-xbox-fixture/GTA6/game_scarlett_master.exe
mapped image: base 0x140000000, entry 0x140001000 (offset 0x1000), image 0x8000, reserved 0x10000
loaded 1280 file byte(s), zero-filled 3584 byte(s), 2 host page(s)
  headers 0x140000000-0x140000200 guest R -> host RX (512 file, 0 zero)
  .text 0x140001000-0x140002000 guest RX -> host RX (256 file, 0 zero)
  .data 0x140004000-0x140005000 guest RW -> host RW (512 file, 3584 zero)
host execution: granted
gdk: XGameRuntimeInitialize -> success (0 unimplemented call(s))
execute: entry=0x140001000 rip=0x140001008 rax=0x31 instructions=3
```

`rax=0x31` is 49 from the fixture's `mov eax, 42; add eax, 7; hlt`. The mapping, the section copy,
the BSS zero-fill, the host-page protections, the GDK bootstrap and the interpreter all ran. The
title is synthetic; nothing here implies GTA VI boots.

## 1. Host mapper (`arcane-xbox::mapper`)

`map(image_bytes, plan, options)` performs real host work:

1. Reserves one anonymous arena sized from the plan's 64 KiB-aligned `reservation_size`.
2. Translates guest addresses by subtracting the preferred image base, so the mapping does not
   depend on the host placing the reservation at that exact address.
3. Copies each region's file bytes (`file_offset`, `file_size`) and explicitly zero-fills the BSS
   tail, then verifies by re-reading every region: file bytes must match and everything past them
   must be zero.
4. Computes protection per **16 KiB host page** from the plan's **4 KiB guest pages** and applies
   it with `mprotect`.

Coalescing rules, all tested:

* A host page whose guest pages are all read-only becomes `R`.
* Any writable guest page makes the host page `RW` (and non-executable).
* An executable guest page with no writable guest page becomes `RX`.
* A host page that would need both write and execute is refused with `HostPageConflict` naming
  the sections; it is never mapped `RWX`. `MapOptions::allow_shared_wx` keeps it `RW`, records the
  conflict and reports execution as unavailable.
* If the OS refuses `PROT_EXEC`, the image still maps read/write and `execute_available()` is
  false. In this run macOS granted it.

The reported `headers … guest R -> host RX` line is the coalescing working as designed: the
headers and `.text` share one host page, and that page must stay executable.

## 2. x86-64 execution (`elvora-cpu::Interpreter`)

The interpreter now runs a documented subset with a real flags register:

| Area | Supported |
| --- | --- |
| Moves | `mov` r/r/m, imm8/imm32/imm64, `movzx`, `movsx`, `movsxd`, `lea` |
| ALU | `add`, `or`, `adc`, `sbb`, `and`, `sub`, `xor`, `cmp`, `test`, `inc`, `dec`, `not`, `neg` |
| Control | `jmp`, `jcc` (rel8/rel32), `call`, `ret`, `push`, `pop`, `hlt` |
| Multiply/divide | one- and two-operand `imul`, `mul`, `div`, `idiv` (32/64-bit) |
| Shifts | `shl`, `sal`, `shr`, `sar` (imm8 and `cl`) |
| SSE/SSE2 subset | `movups`, `movaps`, `movdqa`, `xorps`/`pxor`, `addps`, `ucomiss`/`comiss`; 16-byte XMM file |
| Strings | `movs`, `stos`, `lods`, `cmps`, `scas` in 8/16/32/64-bit forms, `REP`/`REPE`/`REPNE`, `CLD`/`STD` |
| Leaves | `cpuid` (virtual vendor, implemented feature bits, extended long-mode leaf), `rdtsc` (monotonic virtual nanoseconds shared by all interpreters in the process) |
| Addressing | ModR/M, SIB, RIP-relative, disp8/disp32, REX, high-byte registers |
| Boundary | host dispatch through a patched GOT/IAT token |

Anything outside this subset — AVX/VEX, SSE3+, packed-double forms, x87, 16-bit operand size —
is a `CpuError::Unsupported` naming the instruction address and rejected opcode. The prefix pairs
that would name those forms (for example `F3 0F 10` for `movss`, `66 0F 28` for `movapd`) are
rejected rather than executed as their packed-single lookalike. `66` or `F2`/`F3` on any other
`0F` form is rejected (for example `66 0F B6` would be 16-bit `movzx` and `F3 0F B6` is not a
valid spelling of the 32-bit form); the one exception is the architectural `66`-prefixed
multi-byte NOP. Segment, address-size and `LOCK` prefixes are rejected everywhere because this
subset has no segment model and does not provide locked read-modify-write atomicity. Misaligned
`movaps`/`movdqa` is a `CpuError::Misaligned` with the guest address. Memory access goes through a
`Memory` trait, so the same core runs the PS5 ELF arena and the mapped Xbox image, and guest
protections are enforced by the arena rather than assumed.

## 3. Xbox GDK HLE (`arcane-xbox::gdk`)

| Module | Implemented | Deliberately not implemented |
| --- | --- | --- |
| `xgameruntime.dll` | initialize/uninitialize, initialized query, title id out-parameter, activate/deactivate, active query | Xbox Live, suspend/resume, user sign-in |
| `xmem.dll` | heap range reserved inside the loaded guest space, 64 KiB allocation granularity, fixed-address requests inside the heap, free, statistics | physical-page, GPU-memory and title-budget APIs |
| `d3d12_xs.dll` | call accounting and a structured refusal with a stable reason | device, queues, swap chains, root signatures |

`Gdk::call` returns a `GdkStatus`; unsupported exports are recorded, never returned as success.
An unknown module is an error instead of a silent success. Each call is logged with module,
function and status, so a startup trace can point at the exact import that stopped it.

The heap is not a second arena. `LoadedXbox` reserves a 64 KiB-aligned read-write heap region
inside the one guest space at load time and hands that range to `Gdk`; every `XMemVirtualAlloc`
result is therefore an ordinary guest address that x86-64 code can dereference. The `Gdk` slab is
a coalescing first-fit free list: freed blocks are reusable, allocations are zeroed before being
returned, and fixed-address requests only succeed inside a free run. The heap's end is a mapped
boundary, an allocation past it is `OutOfMemory`, and the region's protection is the one the guest
space records. `HeapStats` reports free fragments, largest free run, peak use, requests and
failures. The detached `xbox-map` path still uses the conventional base `0x7f00_0000_0000`.

## 4. D3D12.X → Metal and RDNA shaders (`arcane-xbox::graphics`)

Implemented and tested:

* A D3D12.X-shaped command list (`Clear`, `Draw`) lowers onto the engine's `GpuBackend`, so a
  translated stream produces real pixels on any backend (`lower` is covered by a rasterisation
  test).
* An RDNA program container parses up to `s_endpgm` (`0xBF81_0000`) with a bounded scan and
  explicit empty/unterminated/oversized errors.
* A scalar shader IR emits compilable Metal Shading Language, with balanced braces asserted.

Not implemented, and refused rather than approximated: decoding RDNA ALU instructions, resource
binding, root signatures and a `MTLDevice`. `translate_to_msl` therefore rejects any program with
real instructions and names the first word it cannot lower:

```text
RDNA instruction 0 (0x7e020a00) has no Metal lowering; this translator implements MSL emission
for the scalar IR, not RDNA decoding
```

That is the current hard boundary of the shader path: the emission half exists, the decoder does
not.

## 5. Audio and input backends (`elvora-platform`)

* `WavSink` writes real 16-bit PCM RIFF/WAVE files (header, clipped conversion, size patching),
  so mixed audio can be captured and inspected on a headless machine.
* `Resampler` is a deterministic linear 48 kHz↔44.1 kHz converter.
* `FilePadSource` reads a small `key=value` pad state file, which is how an external controller
  bridge or a harness drives the engine; `MergedSource` merges several sources without a
  disconnected one erasing a live one.
* `input::xbox::xinput_buttons` maps a pad state onto the XInput mask the GDK gamepad API uses.

These are file-backed backends, not CoreAudio/IOKit device backends. A CoreAudio output unit and
a GameController HID source are still to be written behind the same traits.

## Launcher recognition

The launcher now finds and identifies an Xbox Series title on its own, so a dump shows up in the
library instead of being skipped:

- `elvora-launcher/Sources/ElvoraCore/XboxDump.swift` reads the PE32+ header with every access
  bounded by the file's length: machine `0x8664`, preferred base, entry RVA, image size, subsystem,
  the section table with each section's protection, and the import table's module names. A
  truncated or non-PE file is `nil`, never a crash.
- `XboxDetect.title(in:)` identifies a folder by the known title executable
  (`game_scarlett_master.exe` → **GTA VI**), else by a PE32+ that imports a GDK module
  (`xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll`, …). A Windows program that imports
  `kernel32.dll` is not taken for one.
- `GameLibrary.inspect` returns such a title as `Game.Executable.xbox` with a stable identifier
  derived from the image (base, entry, size), so the same dump in two folders is one game. It is
  never treated as a PS5 dump: the branch only runs when there is no `eboot.bin`.
- `GameState.xbox` shows it with an Xbox mark in the grid, and Play reports that the Xbox runtime
  is not implemented yet (`xboxNotSupported`) instead of trying to unlock or start it. The phone's
  game list shows it as unavailable.

Recognising a dump is not running it. Everything in “What still blocks a GTA VI boot” below stays
true; the library entry is the honest surface for that gap until those gates are met.

## Loader, unified memory, threads and the wider decoder

### One guest address space (`elvora-mem::GuestSpace`)

Every subsystem now maps into one reserved guest space. Regions carry a label, length, protection
and kind (image, heap, stack, TLS, stub). The space owns a first-fit allocator, translates guest
addresses to arena offsets, refuses overlapping mappings and re-applies protections per **host**
page: a 16 KiB page that would need to be writable and executable stays writable, and the conflict
is recorded instead of silently executed. `SharedSpace` wraps it in a mutex for guest threads.
Mapping and protection changes are transactional for validation and bookkeeping: a failed host
`mprotect` rolls back the region/free-run state and restores neighbour protections best-effort,
but a host that fails the restoring call as well cannot be made atomic. `GuestSpace::diagnostics`
reports region count, free runs, largest hole, fragmentation and W^X conflicts without adding
work to individual guest reads. Every instruction-stream byte uses `Memory::fetch`, which requires
the guest region to be RX; data/heap/stack bytes remain readable but cannot be executed by the
interpreter, and an instruction cannot run off the end of an RX section into data.

### IAT binding (`arcane-xbox::imports`)

Import descriptors, lookup thunks and IAT slots are parsed with every read bounded by the file.
Each import gets one 16-byte stub token in a read-only page and an 8-byte IAT slot:

* a GDK export this runtime implements → the slot holds the token address;
* a GDK export it does not implement → the slot holds zero and the report says
  `unresolved` with the reason;
* a module that is not part of the GDK surface → `missing-module`;
* an ordinal import → `unresolved`: the GDK is matched by name, not by an ordinal table.

No unresolved slot is pointed at a different function. The interpreter dispatches a call by
seeing guest `rip` reach a registered token, so a zero slot faults in the guest.

### Host dispatch (`arcane-xbox::dispatch`)

Every token the loader bound is registered with the interpreter as a host call. A handler gets the
guest register file and the same `Memory` the CPU is executing against, reads arguments with the
Microsoft x64 convention (`RCX`, `RDX`, `R8`, `R9`, then the stack behind the 32-byte shadow
space), calls the GDK layer and writes the result to `RAX`. An invalid guest pointer is an error
naming the address; a bound export with no implementation (`D3D12X*`) stops the run with its
reason instead of returning zero. The full coverage matrix is in
[`xbox-import-dispatch.md`](xbox-import-dispatch.md).

### Base relocations (`arcane-xbox::relocations`)

| type | name | implemented |
| --- | --- | --- |
| 0 | `IMAGE_REL_BASED_ABSOLUTE` | yes (padding) |
| 3 | `IMAGE_REL_BASED_HIGHLOW` | yes (32-bit add of the delta) |
| 10 | `IMAGE_REL_BASED_DIR64` | yes (64-bit add of the delta) |
| any other | — | refused by default, listed with kind and guest address; `--allow-unsupported-relocations` keeps the image and reports it |

The delta is `actual_base - preferred_base`; a test maps the image a 64 KiB slot higher and
checks both widths. Malformed blocks, overflows and truncated directories are errors.

### TLS (`arcane-xbox::tls`)

The PE32+ TLS directory is read (template range, index address, callbacks, zero fill). The template
is copied into the guest space, the shared index is written to 1, and callbacks are translated to
guest addresses. `TlsLayout::new_thread_block` gives every guest thread its own copy initialised
from the template; joining a thread releases it. The block address is passed to the thread start
routine — the guest's TEB is not modelled.

`LoadedXbox::run_tls_callbacks` runs the callbacks in table order before the entry point, with
`DLL_PROCESS_ATTACH` (1): `RCX` is the image base, `RDX` the reason, `R8` zero, on a 16-byte
aligned stack with shadow space. A one-instruction `hlt` page stands in for the return address, so
a callback's `ret` ends it; a callback that faults stops the run with its address. Callbacks are
run once per load, and the driver prints each one (`tls callback: 0x… rax=… instructions=…`).

### Threads (`arcane-xbox::threads` and `dispatch::ThreadRuntime`)

A guest thread is a real host thread running its own interpreter over `SharedSpace`. It has its
own stack, optional TLS block, instruction budget and exit result (`rax` at `hlt`). A failure is
recorded as `failed` with the interpreter's message. Mutexes, manual and auto-reset events and
semaphores block the calling host thread on a condition variable with a deadline; priority is
recorded but not applied, because the guest classes do not map one-to-one and no title has yet
shown it depends on them.

Guest code can now create threads through the kernel32 imports:

* `CreateThread(attributes, stack_size, start, parameter, flags, thread_id)` allocates the
  requested stack (default 1 MiB, bounded) and a one-byte `hlt` return page inside the guest
  space. The start routine receives `parameter` in `RCX`; `ret` lands on the sentinel and ends the
  thread normally, and its `RAX` becomes the exit value.
* `WaitForSingleObject(handle, milliseconds)` joins the host thread and returns `WAIT_OBJECT_0`
  (0) or `WAIT_TIMEOUT` (0x102); `INFINITE` waits without a deadline. The thread's stack and
  sentinel are released before the wait can return.
* `CloseHandle`, `GetCurrentThreadId` and `Sleep` are implemented. A closed running handle is
  detached, and the thread still frees its own memory when it stops.
* Every bound token is replayed into the new thread's interpreter, so an import called from a
  guest thread reaches the same GDK state and can itself create further threads.

Not modelled yet: the guest TEB, per-thread TLS attach callbacks (the TLS block exists but is not
installed in a TEB), `ExitThread`, APC delivery and priority scheduling.

### Verified loader output

```sh
cd elvora-launcher/rust
cargo run -q -p arcane -- xbox-load /tmp/elvora-xbox-fixture/GTA6 --execute 8
```

```text
image: /tmp/elvora-xbox-fixture/GTA6/game_scarlett_master.exe
loaded image: base 0x140000000 (preferred 0x140000000), entry 0x140001000, image 0x8000
mapped 1280 section byte(s) into a 196608 byte space
  headers 0x140000000-0x140001000 R
  .text 0x140001000-0x140002000 RX
  .data 0x140004000-0x140005000 RW
relocations: 0 applied (0 HIGHLOW, 0 DIR64), 0 absolute, delta +0
imports: 0 bound, 0 unresolved, 0 module(s)
tls: none
host execution: granted
startable: yes
execute: entry=0x140001000 rip=0x140001008 rax=0x31 instructions=3
```

The fixture has no imports or TLS directory. The loader's unit tests build a full PE with three
imports (two GDK exports and `kernel32!Sleep`), a DIR64 entry and a TLS template, and check the
bound tokens, the zero unbound slot, the relocated pointer, the TLS index and block, the applied
`RX`/`RW` protections, and execution from the entry.

### Instruction coverage after this pass

The interpreter now decodes a verified SSE/SSE2 subset with an XMM register file, the five x86
string operations with `REP`/`REPE`/`REPNE` and the direction flag, `CLD`/`STD`, `CPUID` and
`RDTSC`. Every encoding is exercised by an exact-byte test, including misaligned `movaps`, the
REPE early-exit count, the rejected `movss`/`movapd`/VEX forms and the rejected `66 0F B6` /
`F3 0F B6` prefix combinations. `CPUID` advertises only features this CPU implements (TSC, CX8,
CMOV, SSE, SSE2, long mode) and returns a virtual vendor string; it does not claim AVX or x87.
`RDTSC` reads one process-wide monotonic virtual nanosecond counter, so guest threads and nested
interpreters cannot observe contradictory timelines; it is not the host TSC. Still absent: AVX,
SSE3+, packed double precision, x87, `SYSCALL`, exceptions and 16-bit operand-size semantics
generally.

### What this can and cannot do

* A PE that imports only implemented GDK/kernel32 exports, has supported relocations and a TLS
  directory loads completely, runs its TLS callbacks, dispatches its imports, allocates from its
  own guest heap and can start guest threads — until it needs an unimplemented instruction, the
  GPU, or an export outside the covered surface.
* `startable` now means the interpreter can enter: the entry is in a guest RX region and every
  import is bound. `execute_available` separately reports whether the host granted `PROT_EXEC`
  for a future JIT. On a 16 KiB host page shared by code and data the interpreter can still run
  through `Memory::fetch`; a JIT would not be able to.
* The guest heap, thread stacks and the stub page are all regions of the same guest space, so a
  pointer from one subsystem is valid in another and protections apply uniformly.
* D3D12.X and RDNA remain unimplemented (below).
* AVX/SSE3+/x87 remain unsupported; the interpreter stops with the exact encoding.
* No retail title image is present in this workspace, so end-to-end game behavior is unverified.

## What still blocks a GTA VI boot

1. The interpreter still covers a small subset; a real title will stop at the first AVX, SSE3+,
   x87 or system instruction it needs. Every stop is an explicit error with its address.
2. No TEB, per-thread TLS attach callbacks, `ExitThread` or APC delivery exists yet.
3. `d3d12_xs` has no device, so no frame is ever produced by the title.
4. RDNA decoding and resource binding do not exist, so no title shader can be translated.
5. No GTA VI files are present in this workspace; the retail path is untested.

## Next gates

1. Extend the interpreter toward the instruction mix an actual startup trace shows, in the order
   the trace demands (next likely: AVX/SSE3+ and the remaining integer forms).
2. Add a TEB with per-thread TLS attach callbacks, `ExitThread`/exit-code exports and APC delivery.
3. Replace the `d3d12_xs` refusal with a device object and a command-queue translation onto the
   existing `GpuBackend`, then add a real Metal backend behind that trait.
4. Decode the RDNA instruction subset needed by the first translated shader with an authoritative
   ISA reference, then bind resources and root signatures.
5. Wire output audio to `WavSink` and a CoreAudio unit, and poll a GameController source in the
   engine loop.
