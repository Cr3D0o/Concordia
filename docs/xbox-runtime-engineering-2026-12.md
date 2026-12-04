# Xbox runtime engineering report — 2026-12-03

This report records what the Elvora Xbox runtime does with the read-only
`/Volumes/T7 Shield/PS5/GTA6` package, what changed in the loader/interpreter/thread hardening
pass, and what remains unimplemented. The package was mounted for the 2026-12-03 rerun below. This
is not a playability claim.

> **Support-DLL and export-resolution pass (2026-12-03) — supersedes the import counts below.**
> The loader maps the package's own DLLs into the unified guest space, parses their export
> directories and binds imports to real guest addresses (`GuestExport`) instead of diagnostic
> tokens. Live counts: **354 bound (209 guest exports), 4 partial, 229 unresolved** across 68
> modules, from 155/428 before the pass. Seven images load depth-first with relocations applied
> (`msvcp140`, `vcruntime140`, `vcruntime140_1`, `XboxBvhBuilder`, `amd_fidelityfx_loader_xbox`,
> `libHttpClient.GDK`, `Bink2Scarlett`); `GetProcAddress`/`LoadLibraryExW` resolve against the same
> index, including forwarded exports. The shipped images' own imports are 319 bound / 278
> unresolved, so the entry point stays blocked (507 unresolved across the title and its images).
> Executing real `vcruntime140` `memset`/`strchr` required eight SSE2 encodings; with them the
> 150M-instruction trace completes: 150,000,000 instructions, 15,367–16,320 ms and 9.06–9.61M
> instructions/s across repeated runs.
> Workspace tests **499 passed**, Clippy clean. Mechanism, evidence and limits:
> `docs/xbox-support-dlls.md`.
>
> **Previous 2026-12-03 RPF mount pass — supersedes the header-only block below.** The real-title trace
> now advances past the RPF header/TOC read: it reads `appdata0.rpf` at explicit offsets `0`, `0x1000` and `0x22b0`, opens all twelve
> top-level archives (`anim`, `appdata0`, `audio`, `common`, `data`, `levels`, `movies`, `navmeshes`,
> `packs`, `script`, `shaders`, `textures`) and continues into large explicit reads up to
> `0x222588000`. It stops on the `--execute 150000000` budget, not on an instruction, memory, lock
> or unresolved-import failure. A guest dump of `0x94ce30000` at the stop contains the decoded
> directory names (`common.rpf`, `data.rpf`, `levels.rpf`, `navmeshes.rpf`, `audio.rpf`,
> `packs.rpf`, `textures.rpf`, `anim.rpf`, `movies.rpf`, `script.rpf`, `shaders.rpf`) and
> `platform:/`/`common:/`/`story000:/` namespaces beside `9FPR`, proving decoded directory
> enumeration. Entry offsets/sizes were not separately dumped; complete extraction, a graphics
> device and a frame are still unverified. See
> `docs/gta6-runtime-status.md` for the full evidence. The live `xbox-stages` count is **155 bound,
> 4 partial / 428 unresolved** after four default XMem heap exports were classified partial;
> 150M runs report 14,538–14,996 ms total across four runs, 10,002,167–10,317,671 instructions/s,
> and a 1,245,184-byte guest-heap peak. Tests now stand at `arcane-cpu` 93, `arcane-xbox` 191 and
> **469 across the workspace**, with workspace Clippy clean.
>
> **Header-only 2026-12-03 status — superseded by the pass above; retained only as history.** `docs/gta6-runtime-status.md` is the
> canonical report. The superseded real run reported **139 bound / 448 unresolved** imports, invoked the
> legacy v0 `GameInputCreate`/`RegisterDeviceCallback` path, obtains the DirectStorage factory,
> allocates a real 32 MiB staging buffer, opens `G:\\appdata0.rpf` through `OpenFile` and a real
> read-only `CreateFileW`, and reads the RPF header block at explicit offset 0 after the host
> position reached 0x1000; the assembled header is now byte-correct. It still stops on a null file
> object at `0x142237320` (method `0x140fc2490` on the object created at `0x140fc21c0`) after
> **48.69–58.09 million** guest instructions; the RPF table of contents remains undecoded. No
> graphics device, frame, asset stream or gameplay exists. The 129/458 and DirectStorage-stop text
> below is historical pre-correction evidence.

## Verdict

**GTA VI is not playable and has not reached a graphics frame.**

- The mounted 2026-12-03 rerun parses, maps and relocates the title, installs TLS, and reports
  **129 bound / 458 unresolved imports across 68 modules**. The previous thread-hardening run
  passed 100,000,000 guest instructions without an instruction, memory or stack fault; this run
  stops earlier at DirectStorage. `xbox-stages` reports stage D as `PARTIAL` and stages F/G/H as
  `BLOCKED`.
- The diagnostic path enters guest code, runs both TLS callbacks, completes `_initterm_e`, passes
  the CRT stack-cookie check, completes initializer `0x14271a3f0`, resolves the GDK API-impl table,
  creates a real `XThreadingImpl` task queue, starts Winsock, and exercises the new thread/affinity,
  priority-boost, precise-time and locale/geo startup path plus `strtok_s` and `strchr`. It invokes
  `GameInputCreate`, `AddRef`, `Release` and one callback registration on the empty-device object,
  then reaches `XCRDAPI.dll!DStorageGetFactory` (guest return `0x141d8e4f5`). The callback
  arguments identify the legacy v0 `RegisterDeviceCallback` slot; the provider now exposes the
  correct 22-slot v0 interface and real callback tokens. Focused tests pass, but the corrected
  build was not rerun because the external game volume disappeared. No DirectStorage factory or
  queue exists, so the import stays unresolved; no dummy factory is returned. The wide formatter
  has expanded UCRT integer, float, `%a`/`%A`, wide-string precision and C-locale coverage in
  focused tests.
- No result in this report relies on a simulated Xbox service, a fake graphics device or controller,
  a dummy import binding, or a successful initialization that did not happen.

## Stage result

Current binding/stage summary (from the latest `xbox-stages` run):

```text
D IAT: PARTIAL — 155 bound, 4 partial, 428 unresolved across 68 module(s)
F ENTRY: BLOCKED — entry 0x1456a1ec8, executable=true, imports_resolved=false
G GDK: BLOCKED — 159 host handler(s), 428 import(s) without a provider
H GFX: BLOCKED — 3 d3d12_xs import(s), 1 policy-only handler(s), 2 unresolved
I ASSET: PARTIAL — 22 RPF package(s), 17 PE file(s); no RPF decoder/stream
J RENDER: BLOCKED — depends on H and a sustained guest run
```

Historical diagnostic execution (100M, pre-correction; not the current result):

```text
imports: 129 bound, 458 unresolved, 68 module(s)
execute: stopped at entry=0x1456a1ec8: host call failed: unresolved import XCRDAPI.dll!DStorageGetFactory (guest return 0x141d8e4f5)
```

The current real run installs the legacy v0 empty-device `IGameInput`, opens all twelve top-level
archives and reaches the 150M instruction budget with no unresolved-import stop. The historical
probe above is retained only to show how the earlier DirectStorage stop was diagnosed.

## Implemented in this pass

### PE32+ loader and untrusted-input bounds

- `PeView` has section-bounded multi-byte reads and name reads. A relocation header, import
  descriptor, thunk, or TLS template that starts near a section's raw end cannot consume the next
  section's bytes.
- Import descriptors and thunk tables are bounded by the declared directory and the containing
  section. A global 65,536-symbol cap prevents a small malicious PE from amplifying into millions
  of host allocations. Truncated tables cannot make `all_resolved()` or `startable()` true.
- IAT slots must be wholly inside the image and outside executable sections. PE fixups happen
  before final protections, so an IAT in read-only `.rdata` is valid; writing an IAT into code is
  rejected. All slot and stub arithmetic is checked.
- Relocations reject unaligned page RVAs, targets outside `SizeOfImage`, and address overflow.
  HIGHLOW and DIR64 add the actual-base delta with checked arithmetic.
- TLS rejects a complete template-plus-zero-fill block over 16 MiB, a non-writable TLS index, a
  callback table outside one image section, non-executable callback targets, and an unterminated
  or oversized callback table. Every callback-table entry is range-checked, not just the first.
- The PE scanner rejects a PE32 optional header that claims machine `0x8664`, short optional
  headers, excessive/oversized directory tables, and overflowing thunk-name RVAs.
- A full loader fixture now loads at an alternate base and verifies entry, DIR64 target, IAT and
  the TLS index; TLS block addresses are covered by the default-base fixture. Tests also reject an
  IAT in code and a TLS index in read-only code.

### x86-64 interpreter correctness

- Scalar FMA reads XMM/YMM source registers instead of GPRs, preserves the old destination's upper
  lanes, and uses `mul_add` for one-rounding fused semantics.
- `RDFSBASE` returns `fs_base`; FSGSBASE write/read round-trips.
- 256-bit `VPTEST` checks both 128-bit halves instead of discarding the high half's upper bits.
- `push imm32` sign-extends to 64 bits.
- 16-bit `C7` RIP-relative stores account for the actual immediate width.
- Immediate and two-operand `IMUL` set CF/OF on signed overflow.
- VEX RIP-relative decoding includes the following immediate for the decoded immediate-bearing
  forms.

### Provider and reporting truthfulness

- `D3D12XboxCreateDevice` and `D3D12SerializeVersionedRootSignature` are no longer reported as
  bound. `D3D12ConfigureVirtualMemoryX` is bound only for its real policy validation. No device
  handle is fabricated and a direct unsupported graphics call returns an explicit refusal.
- `printf` width, precision and padding are bounded; guest-controlled `%*d`/`%.*f` values cannot
  force gigabyte host allocations.
- GDK call history and freed-allocation history are bounded while live allocations and counters
  remain accurate. GPU virtual reservations no longer inflate the GDK heap's peak-used statistic.
- The shader translator no longer emits a pass-through placeholder for a terminator-only program;
  it reports that there is no shader body. RDNA decoding is still not implemented.
- `xbox-stages` now scans the package's versioned subdirectory for RPF packages and support PE
  files without reading payloads, and states that graphics has one policy-only handler and two
  unresolved D3D12 imports.

## Provider matrix

The installed package contains one title executable and 16 support DLLs, not three additional
support executables. Static imports of the title:

| Module | Imports | Bound/implemented | Remaining state |
| --- | ---: | ---: | --- |
| `xmem.dll` | 12 | 1 complete + 4 partial | `XMemVirtualAlloc` is complete; the four default `XMemAlloc`/`XMemFree` exports are explicit partials for the zero/default attribute word only. Physical-page, working-set, tools-memory and transfer exports remain unresolved. |
| `d3d12_xs.dll` | 3 | 1 | Policy-only `D3D12ConfigureVirtualMemoryX`; device creation and root-signature serialization are unresolved. |
| `chad.dll` | 5 | 0 | No `XDsp*` provider. |
| `xg_xs.dll` | 2 | 0 | No texture/swizzle provider. |
| `XCRDAPI.dll` | 1 | 1 | `DStorageGetFactory` is provided; the real trace uses its factory/staging/file path. This is not a complete DirectStorage queue implementation. |
| `xapu.dll` | 5 | 0 | No `XApu*` provider. |
| `AcpHal.dll` | 9 | 0 | No `AcpHal*`/`Apu*` provider. |
| `GameInput.dll` | 1 ordinal | 1 | The ordinal maps to `GameInputCreate`, which returns a real per-process empty-device `IGameInput` object. |

Game-local support DLLs (`Bink2Scarlett`, `libHttpClient.GDK`, `XboxBvhBuilder`, FidelityFX,
`XCurl`, …) are not loaded by the runtime. The live run leaves 428 unresolved (plus 4 partial)
imports; a support-PE loader and dynamic export resolution are a prerequisite for a real boot. The Windows/CRT coverage is real but narrow: CRT math and basic string/memory/synchronization
work, while file I/O, C++ exception handling, `MSVCP140`, networking, media and COM do not.

## Dependency graph

```text
PE parse / plan / section protection                 READY
  -> map into GuestSpace                              READY
  -> 598,282 DIR64 relocations                        READY
  -> TLS template/index/process callbacks             PARTIAL (main thread)
  -> IAT binding                                      PARTIAL (live count 155 bound / 4 partial / 428 unresolved)
       -> support-PE loader + dynamic exports         MISSING
       -> remaining GDK/Windows/CRT providers         PARTIAL
  -> guest entry under diagnostic probes               REACHED
       -> CRT initializers                            COMPLETED (0x14271a3f0 fixed)
            -> xgameruntime API-impl resolver          IMPLEMENTED (XThreading object)
            -> app state, argv, WSAStartup, semaphore REACHED
            -> __stdio_common_vswprintf_s             IMPLEMENTED
            -> strtok_s / strchr                      IMPLEMENTED
            -> GameInputCreate empty-device object     IMPLEMENTED
            -> XCRDAPI!DStorageGetFactory              IMPLEMENTED (factory/staging; no queue)
            -> GDK service initialization             PARTIAL (XNetworking refused)
                 -> D3D12.X device                    BLOCKED
                      -> Metal device/queue/present   MISSING
                      -> RDNA decode/resources        MISSING
                           -> resource streaming      PARTIAL (RPF9 read-only)
                                -> frame loop         NOT REACHED
```

## Final review hardening

A second read-only review found four regressions that were fixed and covered by tests:

- TLS callback entries are resolved against the image's actual base only. A non-preferred image
  must relocate the table; the previous preferred-base fallback could resolve the wrong address
  when the actual base was lower (`a_relocated_callback_below_the_preferred_base_is_resolved_once`, `a_relocated_callback_is_not_translated_twice`).
- A non-empty import directory shorter than one 20-byte descriptor is `Malformed` instead of an
  empty success, so `startable()` stays false (`a_short_import_directory_is_malformed_not_empty`).
- `__stdio_common_vsprintf` now follows UCRT return/termination semantics for the internal
  options-0, legacy `_snprintf` (0x1) and standard `vsnprintf` (0x2) modes: zero-capacity returns
  `-1`, `-1` or the required length respectively, truncation differs per mode, and terminator
  addresses use checked addition (`printf_zero_capacity_returns_the_mode_specific_result`,
  `printf_distinguishes_standard_truncation_from_legacy_truncation`). A legacy or options-0
  destination also stops producing output once non-empty output has filled its buffer: later
  conversions neither consume `va_list` arguments nor store through `%n`, an oversized field after
  the stop reports the truncation result instead of a bound error, and skipping `%n` (which writes
  no destination bytes) does not turn an exact fit into truncation. A later conversion whose text
  would have been empty (an empty `%s`, for example) cannot be known to be empty without reading
  its argument, so it counts as truncation. Standard `vsnprintf` keeps formatting because it
  reports the untruncated length
  (`printf_stops_a_full_legacy_buffer_before_later_n_and_arguments`,
  `printf_stops_a_full_options_zero_buffer_before_later_n_and_arguments`,
  `printf_standard_truncation_still_formats_and_stores_the_count`,
  `printf_n_writes_the_count_without_padding_text`).
- Thread/service calls record `failure` when the API contract reports failure (null handle,
  `WAIT_FAILED`) rather than always recording `success` (`thread_call_status_follows_the_api_contract`).

## Not implemented

- Loading the shipped support DLLs, export lookup, and the file/package/network APIs they need.
- DirectStorage: the factory and staging path exist; no complete queue/IO backend exists. The old
  `DStorageGetFactory` unresolved stop is historical.
- GDK classes beyond `XThreadingImpl`: `XNetworkingImpl` is refused with the documented `0x80070032`; user, save, display, system and store classes are not modelled. Task queues have no worker pool and refuse callback submission; app-state notifications never fire; Winsock startup succeeds but no socket provider exists.
- Per-thread TLS attach/detach callbacks, `ExitThread`, APC delivery and a general exception model.
- D3D12.X device, Metal-backed resources and DIRECT/COMPUTE/COPY command queues exist; command-list
  execution, root signatures, fences and swap chains are still missing.
- RDNA2 decoding, resource binding and real shader pipeline creation.
- CoreAudio output and GameController input backends; only WAV/file-backed backends exist.
- TTDB/RDS5 TTPF/ADAT/AWC/BCn/BCPack decoding and streaming resource extraction.

## Reproducible checks

```sh
cd elvora-launcher/rust

cargo test -p arcane-cpu --lib          # 93 passed
cargo test -p arcane-xbox --lib         # 191 passed
cargo test -p arcane-mem --lib          # 18 passed
cargo test -p xbox-detect --lib         # 60 passed
cargo clippy --workspace --all-targets -- -D warnings

cargo run -q -p arcane -- xbox-stages "/Volumes/T7 Shield/PS5/GTA6"

cargo build --release -p arcane
/usr/bin/time -p target/release/arcane xbox-load \
  "/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe" \
  --probe-unresolved --execute 1000000

/usr/bin/time -p target/release/arcane xbox-load \
  "/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe" \
  --probe-unresolved --execute 100000000
```

The staged command is read-only. The diagnostic execution uses only the installed image and guest
memory; it does not write to the game directory. No proprietary game file is required by the
synthetic loader/interpreter tests, and none is committed as a fixture.
