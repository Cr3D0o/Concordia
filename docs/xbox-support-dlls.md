# Xbox support-DLL loading and export resolution — 2026-12-03

This note records the pass that made the GTA VI package's own DLLs loadable. Before it, every
import from `MSVCP140.dll`, `VCRUNTIME140.dll`, `Bink2Scarlett.dll` or `libHttpClient.GDK.dll` was
reported unresolved: the loader only knew the GDK host surface, so every import that named one of
those DLLs had no provider and the entry point could never be startable.

**Result on the mounted package:** the loader now maps seven shipped DLLs into the same guest
space, indexes 1,787 export entries and binds **354 of the title's imports** (up from 155), of which
**209 point at real guest code** in those DLLs. Unresolved imports fall from **428 to 229**. No
import in a shipped module is missing from that module's export table (zero `does not export`
cases), and no image is skipped.

This is a loader and execution milestone, not playability. The entry point is still blocked because
229 imports in the title and 278 in the support images name OS/GDK surface that neither ships a
file nor has a host implementation yet.

## What the loader does

1. Maps the title's sections and applies its relocations, exactly as before.
2. Parses the title's own export directory and inserts it into an `ExportIndex`.
3. Walks the title's import modules depth-first:
   - a module is answered by the host only when no file with that name exists;
   - a file is accepted only when it is a PE32+ x86-64 image with `IMAGE_FILE_DLL`;
   - the image is mapped inside a dedicated 256 MiB window that starts where the GPU
     virtual-memory reserve ends; its preferred base is used only when it falls inside that
     window, otherwise the next free 64 KiB run in the window is taken, and relocations are
     applied with the real delta. Every DLL in this package prefers `0x180000000`, which sits
     inside the 48 GiB D3D12 keeps for two 24 GiB reservations, so mapping there would split the
     reserve into runs too small to satisfy it;
   - its export table is parsed and indexed **before** its dependencies are walked, so an import
     cycle terminates;
   - its dependencies are loaded, then its own IAT is bound against the same providers;
   - its planned section protections are applied last, after the IAT writes.
4. Binds the title's IAT against the completed index.
5. Registers host handlers only for imports that really are host stubs.

Search order is the directory of the executable, then its `Game` folder. `--support-dir <dir>`
adds a directory and `--no-support-dlls` disables the pass. Module names from an import table are
reduced to a single path component; `..`, separators and drive letters are refused, so an import
name cannot become a path. Depth is capped at 8 and images at 64.

### A shipped image owns its module

`windows::is_module` already claimed `msvcp140`, `vcruntime140`, `concrt140` and the rest of the CRT
because a handful of their functions have host implementations. That claim is now subordinate to
reality: if the package ships the DLL, the DLL's export table is the ABI the title was built
against, and its exports win. Only a module with no shipped file falls back to the host table. This
is why the title's 112 `MSVCP140.dll` imports stopped being unresolved without a single new host
function.

### Two binding kinds

| Kind | IAT slot holds | Dispatch |
| --- | --- | --- |
| `HostStub` | a token in the loader's stub page | registers a host handler for the token |
| `GuestExport` | the export's real guest address | registers nothing; the guest executes that DLL's code |

`ImportReport::guest_exports` counts the second kind. `all_resolved()` still requires every import
to be bound, and `startable()` now requires it of **every loaded support image too**, because a DLL
whose own imports are unresolved would fault the moment the title called into it.

### Dynamic resolution

`LoadLibraryExW`/`LoadLibraryW`/`LoadLibraryA` and `GetModuleHandleW`/`GetModuleHandleA` accept a
module name when a loaded image publishes it, not only when the host table claims it.
`GetProcAddress` returns the export's real guest address from the index first, then a host token,
then `NULL` with `ERROR_PROC_NOT_FOUND`. Forwarded exports (`DllName.Function`, `DllName.#12`) are
followed through loaded images with a depth limit and cycle detection; a forwarder whose target is
not loaded is reported, never guessed.

## Measured result

`arcane xbox-load <exe> --probe-unresolved`, mounted package:

```
imports: 354 bound (209 to support-image exports), 4 partial, 229 unresolved, 68 module(s)
support images: 7 loaded, 319 import(s) bound, 2 partial, 278 unresolved, 6 missing module(s), 0 skipped
```

| Image | Guest base | Exports | Own imports bound | Own unresolved |
| --- | ---: | ---: | ---: | ---: |
| `msvcp140.dll` | 0xd4b890000 | 1493 | 71 | 116 |
| `vcruntime140.dll` | 0xd4b920000 | 71 | 22 | 19 |
| `vcruntime140_1.dll` | 0xd4b940000 | 3 | 20 | 14 |
| `XboxBvhBuilder.dll` | 0xd4b950000 | 12 | 36 | 21 |
| `amd_fidelityfx_loader_xbox.dll` | 0xd4ba30000 | 5 | 17 | 5 |
| `libHttpClient.GDK.dll` | 0xd4bb40000 | 129 | 115 | 83 |
| `Bink2Scarlett.dll` | 0xd4bc30000 | 74 | 38 | 20 |

Every image is relocated: the window is outside the preferred base. The window itself is printed
by `xbox-load` as `support window: 0xd4b890000-0xd5b890000 (after the GPU virtual reserve)`. Two
tests protect that invariant: one asserts a completed load leaves the 48 GiB reserve entirely
unmapped, and the other asserts an image whose preferred base falls outside the window is
relocated into it rather than mapped at its preference.

Seven of the package's sixteen DLLs are reached through the static import closure. The other nine
(`concrt140`, `msvcp140_1/2/_atomic_wait/_codecvt_ids`, `vccorlib140`, `vcomp140`, `XCurl`,
`amd_fidelityfx_upscaler_xbox`) are not imported by any loaded image. Whether the title loads them
at run time is **not established**: no run has observed a `LoadLibraryExW` for them, and this
loader never maps a file on demand.

Modules with no image and no provider: `AcpHal.dll`, `CRYPT32.dll`, `XAudio2_9.dll`, `chad.dll`,
`xapu.dll`, `xg_xs.dll`.

## What remains unresolved (229)

| Category | Count |
| --- | ---: |
| UCRT API sets (`api-ms-win-crt-*`) | 95 |
| Windows core API sets (`api-ms-win-core-*`) | 49 |
| Networking (`WS2_32.dll`, `WINHTTP.dll`) | 38 |
| Xbox GDK system DLLs (`AcpHal`, `xmem`, `xapu`, `chad`, `xg_xs`, `d3d12_xs`) | 30 |
| Media (`MFPlat.DLL`, `MFReadWrite.dll`) | 7 |
| `ext-ms-win-rtcore-*` | 7 |
| `bcrypt.dll` | 3 |

None of these ships an image in the package, so no file can answer them. Closing them means host
implementations, not more loader work.

## Execution evidence

Real CRT code now runs. The title's `memset`, `strchr`, `memmove` and friends resolve into
`vcruntime140.dll` and execute there, which required interpreter coverage that did not exist:

- `66 0F 6E` / `66 0F 7E` — `MOVD`/`MOVQ` between XMM and a general register or memory;
- `66 0F 60` — `PUNPCKLBW`;
- `66 0F 70`, `F2 0F 70`, `F3 0F 70` — `PSHUFD`, `PSHUFLW`, `PSHUFHW`;
- `66 0F 74` — `PCMPEQB`;
- `66 0F D7` — `PMOVMSKB`;
- `66 0F EB` — `POR`;
- `66 0F 10/11/28/29` — `MOVUPD`/`MOVAPD` (pure 128-bit moves; double arithmetic is still refused);
- `0F BC` / `0F BD` — `BSF`/`BSR` (the F3 forms remain `TZCNT`/`LZCNT`).

Each form is prefix-checked: the MMX spelling without `66`, and the F2/F3 spellings that name a
form the interpreter does not model, are refused rather than mistranslated.

The first run to bind the shipped images stopped after 155 instructions: `msvcp140` static
initialisation called `rand_s`, which the title and the DLL both import from
`api-ms-win-crt-utility-l1-1-0.dll`. That import is now implemented in `windows.rs` with the UCRT
contract (`errno_t rand_s(unsigned int *)`, a distinct 32-bit word per call, `EINVAL` for a null
destination) and a unit test. With it the trace clears static initialisation and reaches the budget
with the DLL code still in the call path.

With those in place the 150M-instruction trace completes instead of stopping on an unsupported
instruction:

```
execute: stopped at entry=0x1456a1ec8: instruction limit of 150000000 reached (instructions=150000000)
astrix: load_ms=245 install_ms=0 tls_ms=0 execute_ms=15367 total_ms=15613 \
        instructions=150000000 instructions_per_second=9607005 guest_heap_peak=1245184
```

That is one run; repeated runs of the same budget measured **15,367–16,320 ms** and
**9,050,000–9,680,000 instructions/s** with a 1,245,184-byte guest-heap peak, and no stop on an
import, memory fault or unsupported opcode. Reaching the requested budget is the run's intended
stop and exits zero; a stop on an unresolved import, a memory fault or an unsupported encoding
exits non-zero.

Beyond the eight SSE2 families listed above, the interpreter also gained VEX byte/dword shifts,
`ANDN`, `MOVBE`, fences, `VBROADCASTI128`, `VPERMIL`, `VEXTRACTD`, `VPMADDWD`, `VPSADBW` and a
key-schedule byte sequence while this trace was being driven to the budget. The runtime records no
per-opcode hit counts, so this note does not claim each of those was executed by the title; what is
verified is that the final run completes at 150,000,000 instructions with the DLL code in the call
path and never stops on an unsupported encoding. It is not a speedup claim: the same budget is now spent
inside real DLL code rather than host stubs, so it is not directly comparable with the pre-pass
10.0–10.3M instructions/s figures.

## Verification

- `cargo test --workspace`: **502 passed, 0 failed** (`arcane-cpu` 104, `arcane-xbox` 213).
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `arcane xbox-stages <exe>`: `D IAT PARTIAL — 354 bound (209 to shipped-DLL exports), 4 partial,
  229 unresolved; support: 7 image(s), 319 bound, 278 unresolved`; `F ENTRY BLOCKED — unresolved=507
  across the title and its support images`.
- `arcane xbox-load <exe> --probe-unresolved --execute 150000000`: 150,000,000 instructions as above.
- `cargo fmt --all -- --check`: the changed files are formatted. Four files that were already
  unformatted at `HEAD` (`graphics.rs`, `pe_view.rs`, `relocations.rs`, `tls.rs`) still are, and
  were not touched for formatting alone.

## Limits, stated plainly

- **Untrusted input is bounded, not trusted.** A support image over 256 MiB is refused before
  mapping (`MAX_SUPPORT_IMAGE`); section bytes are copied into the already-mapped guest range
  instead of a host buffer the size of the declared virtual section; and a failed image is removed
  from the export index before its ranges are unmapped, so no binding can point at freed guest
  memory. A second name for one export is carried by ordinal, which stays correct when a zero-RVA
  hole compacts the address table. Tests cover the hole case, the rollback, and the rule that a
  guest export is never registered as a host call.
- **The entry point is still blocked.** 229 title imports and 278 support-image imports have no
  provider. `startable()` is false and the stage verdict is unchanged.
- **Support TLS is opt-in and currently exposed as a measured stop.** `XboxBvhBuilder.dll` and
  `libHttpClient.GDK.dll` declare TLS directories. `arcane xbox-load … --support-tls` installs them: each gets
  a distinct process index (1 and 2), a template and its `AddressOfIndex` slot, and every guest
  thread receives blocks for all modules. With **both** installed the retail title stops at
  instruction 155 inside `_initterm`. An earlier development pass ran each image alone to a
  5,000-instruction probe; that switch was removed and is not reproducible through the shipped
  CLI. With the default (no support TLS) the 150,000,000-instruction trace completes; the single
  image configurations were never taken to 150M. The default is therefore off, the report says
  `TLS directory present, not initialised (pass --support-tls)`, and the interaction is recorded in
  [xbox-architecture-alignment-2026-12-03.md](xbox-architecture-alignment-2026-12-03.md) §2.3
  rather than claimed as working.
- **No `DllMain`.** Support images are mapped, relocated and bound, but their entry points are not
  called with `DLL_PROCESS_ATTACH`.
- **No run-time loading of new files.** `LoadLibraryExW` hands out a handle only for a module that
  is already mapped; it never maps a file on demand.
- **No delay-load, SEH registration or C++ exception unwinding** for the new images.
- Nothing here is a playability claim: there is still no graphics device, frame, audio, input or
  save path.

## Reproduce

```sh
cd elvora-launcher/rust
cargo build --release -p arcane
./target/release/arcane xbox-stages '/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe'
./target/release/arcane xbox-load \
  '/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe' \
  --probe-unresolved --execute 150000000
```
