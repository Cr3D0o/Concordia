# GTA VI import inventory — 2026-12-03

Generated from the unresolved-import list of the latest real-title run
(`ARCANE_TRACE=1 target/release/arcane xbox-load ... --probe-unresolved`). That run reported
> **Historical inventory (pre-support-DLL loading).** The live loader now reports **354 bound
> (209 bound to shipped-DLL export addresses), 4 partial / 229 unresolved** imports across 68
> modules after mapping the package's own DLLs. This table is retained for symbol/category
> classification; its 448 total and 139 bound count are the earliest run. Of the historical 448,
> **201 names are real exports of the shipped DLLs** and now bind to real guest code; the current
> 229 residual is entirely OS/GDK surface with no shipped image (`api-ms-win-*`, `WS2_32`,
> `WINHTTP`, `MFPlat`, `bcrypt`, `ext-ms-*`, `AcpHal`/`xmem`/`xapu`/`chad`/`xg_xs`/`d3d12_xs`).
> See `docs/xbox-support-dlls.md`.

**139 bound / 448 unresolved imports across 68 modules**. Every row below is an import discovered in
the mapped title for which no host handler was registered.

## Status and evidence rules

- `UNRESOLVED` means the import was discovered and bound to a diagnostic probe, not a provider.
- `not reached` means no call site or invocation count was observed before the current stop. It does
  not mean the import is unused; the run simply did not get far enough to call it.
- No unresolved import has a verified call site, invocation count, or dependency chain in this run,
  so those fields are reported as not established rather than guessed.
- The current run stops on a null file object produced by guest method (`0x140fc2490`) at
  `0x142237320`, not on an unresolved import, after 48.69–58.09 million completed guest instructions
  (the exact count varies). The RPF header read is byte-correct; the table of contents at header
  `+0x1f0` is still undecoded.
- Categories are classification aids, not proof of startup order.

## Counts by category

| Category | Unresolved |
| --- | ---: |
| CRT / C++ runtime | 238 |
| Network | 76 |
| Windows core | 56 |
| Xbox GDK | 32 |
| Media / audio | 30 |
| Graphics | 13 |
| Crypto | 3 |
| **Total** | **448** |

## Modules with unresolved imports

| Module | Unresolved | Category |
| --- | ---: | --- |
| `MSVCP140.dll` | 112 | CRT / C++ runtime |
| `libHttpClient.GDK.dll` | 38 | Network |
| `api-ms-win-crt-stdio-l1-1-0.dll` | 25 | CRT / C++ runtime |
| `api-ms-win-crt-string-l1-1-0.dll` | 23 | CRT / C++ runtime |
| `Bink2Scarlett.dll` | 23 | Media / audio |
| `WS2_32.dll` | 23 | Network |
| `api-ms-win-core-file-l1-1-0.dll` | 16 | Windows core |
| `VCRUNTIME140.dll` | 16 | CRT / C++ runtime |
| `api-ms-win-crt-math-l1-1-0.dll` | 15 | CRT / C++ runtime |
| `WINHTTP.dll` | 15 | Network |
| `api-ms-win-crt-runtime-l1-1-0.dll` | 13 | CRT / C++ runtime |
| `api-ms-win-crt-convert-l1-1-0.dll` | 12 | CRT / C++ runtime |
| `xmem.dll` | 11 | Xbox GDK |
| `AcpHal.dll` | 9 | Xbox GDK |
| `api-ms-win-crt-time-l1-1-0.dll` | 8 | CRT / C++ runtime |
| `api-ms-win-core-com-l1-1-0.dll` | 7 | Windows core |
| `XboxBvhBuilder.dll` | 7 | Graphics |
| `MFPlat.DLL` | 6 | Media / audio |
| `chad.dll` | 5 | Xbox GDK |
| `xapu.dll` | 5 | Xbox GDK |
| `amd_fidelityfx_loader_xbox.dll` | 4 | Graphics |
| `api-ms-win-crt-filesystem-l1-1-0.dll` | 4 | CRT / C++ runtime |
| `api-ms-win-crt-heap-l1-1-0.dll` | 4 | CRT / C++ runtime |
| `api-ms-win-crt-utility-l1-1-0.dll` | 4 | CRT / C++ runtime |
| `api-ms-win-core-memory-l1-1-0.dll` | 3 | Windows core |
| `api-ms-win-core-processthreads-l1-1-0.dll` | 3 | Windows core |
| `bcrypt.dll` | 3 | Crypto |
| `ext-ms-win-rtcore-ntuser-window-ansi-l1-1-0.dll` | 3 | Windows core |
| `api-ms-win-core-datetime-l1-1-1.dll` | 2 | Windows core |
| `api-ms-win-core-libraryloader-l1-2-0.dll` | 2 | Windows core |
| `api-ms-win-core-localization-l1-2-0.dll` | 2 | Windows core |
| `api-ms-win-core-namedpipe-l1-1-0.dll` | 2 | Windows core |
| `api-ms-win-core-sysinfo-l1-1-0.dll` | 2 | Windows core |
| `api-ms-win-core-timezone-l1-1-0.dll` | 2 | Windows core |
| `d3d12_xs.dll` | 2 | Graphics |
| `ext-ms-win-rtcore-ntuser-message-ansi-l1-1-0.dll` | 2 | Windows core |
| `xg_xs.dll` | 2 | Xbox GDK |
| `api-ms-win-core-debug-l1-1-0.dll` | 1 | Windows core |
| `api-ms-win-core-file-l2-1-0.dll` | 1 | Windows core |
| `api-ms-win-core-heap-l2-1-0.dll` | 1 | Windows core |
| `api-ms-win-core-processthreads-l1-1-1.dll` | 1 | Windows core |
| `api-ms-win-core-rtlsupport-l1-1-0.dll` | 1 | Windows core |
| `api-ms-win-core-string-obsolete-l1-1-0.dll` | 1 | Windows core |
| `api-ms-win-core-synch-l1-2-1.dll` | 1 | Windows core |
| `api-ms-win-core-windowserrorreporting-l1-1-0.dll` | 1 | Windows core |
| `api-ms-win-crt-locale-l1-1-0.dll` | 1 | CRT / C++ runtime |
| `ext-ms-win-rtcore-ntuser-message-l1-1-0.dll` | 1 | Windows core |
| `ext-ms-win-rtcore-ntuser-window-l1-1-0.dll` | 1 | Windows core |
| `MFReadWrite.dll` | 1 | Media / audio |
| `VCRUNTIME140_1.dll` | 1 | CRT / C++ runtime |

## Full unresolved inventory

All rows share: status **UNRESOLVED**; reached before stop **no**; call site, invocation count and
dependencies **not established**. The last column is a category-level hypothesis only.

| # | Module | Import | Category / likely startup group |
| ---: | --- | --- | --- |
| 1 | `AcpHal.dll` | `AcpHalAllocateShapeContexts` | Xbox GDK; not proven |
| 2 | `AcpHal.dll` | `AcpHalCreate` | Xbox GDK; not proven |
| 3 | `AcpHal.dll` | `AcpHalReleaseShapeContexts` | Xbox GDK; not proven |
| 4 | `AcpHal.dll` | `ApuAlloc` | Xbox GDK; not proven |
| 5 | `AcpHal.dll` | `ApuCreateHeap` | Xbox GDK; not proven |
| 6 | `AcpHal.dll` | `ApuFree` | Xbox GDK; not proven |
| 7 | `AcpHal.dll` | `ApuIsVirtualAddressValid` | Xbox GDK; not proven |
| 8 | `AcpHal.dll` | `ApuMapApuAddress` | Xbox GDK; not proven |
| 9 | `AcpHal.dll` | `ApuMapVirtualAddress` | Xbox GDK; not proven |
| 10 | `amd_fidelityfx_loader_xbox.dll` | `ffxCreateContext` | Graphics; not proven |
| 11 | `amd_fidelityfx_loader_xbox.dll` | `ffxDestroyContext` | Graphics; not proven |
| 12 | `amd_fidelityfx_loader_xbox.dll` | `ffxDispatch` | Graphics; not proven |
| 13 | `amd_fidelityfx_loader_xbox.dll` | `ffxQuery` | Graphics; not proven |
| 14 | `api-ms-win-core-com-l1-1-0.dll` | `CoCreateGuid` | Windows core; not proven |
| 15 | `api-ms-win-core-com-l1-1-0.dll` | `CoCreateInstance` | Windows core; not proven |
| 16 | `api-ms-win-core-com-l1-1-0.dll` | `CoInitializeEx` | Windows core; not proven |
| 17 | `api-ms-win-core-com-l1-1-0.dll` | `CoTaskMemFree` | Windows core; not proven |
| 18 | `api-ms-win-core-com-l1-1-0.dll` | `CoUninitialize` | Windows core; not proven |
| 19 | `api-ms-win-core-com-l1-1-0.dll` | `PropVariantClear` | Windows core; not proven |
| 20 | `api-ms-win-core-com-l1-1-0.dll` | `StringFromGUID2` | Windows core; not proven |
| 21 | `api-ms-win-core-datetime-l1-1-1.dll` | `GetDateFormatEx` | Windows core; not proven |
| 22 | `api-ms-win-core-datetime-l1-1-1.dll` | `GetTimeFormatEx` | Windows core; not proven |
| 23 | `api-ms-win-core-debug-l1-1-0.dll` | `OutputDebugStringA` | Windows core; not proven |
| 24 | `api-ms-win-core-file-l1-1-0.dll` | `CreateDirectoryW` | Windows core; not proven |
| 25 | `api-ms-win-core-file-l1-1-0.dll` | `DeleteFileW` | Windows core; not proven |
| 26 | `api-ms-win-core-file-l1-1-0.dll` | `FileTimeToLocalFileTime` | Windows core; not proven |
| 27 | `api-ms-win-core-file-l1-1-0.dll` | `FindClose` | Windows core; not proven |
| 28 | `api-ms-win-core-file-l1-1-0.dll` | `FindFirstFileW` | Windows core; not proven |
| 29 | `api-ms-win-core-file-l1-1-0.dll` | `FindNextFileW` | Windows core; not proven |
| 30 | `api-ms-win-core-file-l1-1-0.dll` | `FlushFileBuffers` | Windows core; not proven |
| 31 | `api-ms-win-core-file-l1-1-0.dll` | `GetDiskFreeSpaceExW` | Windows core; not proven |
| 32 | `api-ms-win-core-file-l1-1-0.dll` | `GetFileAttributesA` | Windows core; not proven |
| 33 | `api-ms-win-core-file-l1-1-0.dll` | `GetFileAttributesExW` | Windows core; not proven |
| 34 | `api-ms-win-core-file-l1-1-0.dll` | `LocalFileTimeToFileTime` | Windows core; not proven |
| 35 | `api-ms-win-core-file-l1-1-0.dll` | `RemoveDirectoryW` | Windows core; not proven |
| 36 | `api-ms-win-core-file-l1-1-0.dll` | `SetEndOfFile` | Windows core; not proven |
| 37 | `api-ms-win-core-file-l1-1-0.dll` | `SetFileAttributesW` | Windows core; not proven |
| 38 | `api-ms-win-core-file-l1-1-0.dll` | `SetFileTime` | Windows core; not proven |
| 39 | `api-ms-win-core-file-l1-1-0.dll` | `WriteFile` | Windows core; not proven |
| 40 | `api-ms-win-core-file-l2-1-0.dll` | `MoveFileExW` | Windows core; not proven |
| 41 | `api-ms-win-core-heap-l2-1-0.dll` | `LocalFree` | Windows core; not proven |
| 42 | `api-ms-win-core-libraryloader-l1-2-0.dll` | `FreeLibrary` | Windows core; not proven |
| 43 | `api-ms-win-core-libraryloader-l1-2-0.dll` | `LoadLibraryExA` | Windows core; not proven |
| 44 | `api-ms-win-core-localization-l1-2-0.dll` | `FormatMessageA` | Windows core; not proven |
| 45 | `api-ms-win-core-localization-l1-2-0.dll` | `LocaleNameToLCID` | Windows core; not proven |
| 46 | `api-ms-win-core-memory-l1-1-0.dll` | `VirtualAlloc` | Windows core; not proven |
| 47 | `api-ms-win-core-memory-l1-1-0.dll` | `VirtualFree` | Windows core; not proven |
| 48 | `api-ms-win-core-memory-l1-1-0.dll` | `VirtualQueryEx` | Windows core; not proven |
| 49 | `api-ms-win-core-namedpipe-l1-1-0.dll` | `SetNamedPipeHandleState` | Windows core; not proven |
| 50 | `api-ms-win-core-namedpipe-l1-1-0.dll` | `WaitNamedPipeW` | Windows core; not proven |
| 51 | `api-ms-win-core-processthreads-l1-1-0.dll` | `GetProcessId` | Windows core; not proven |
| 52 | `api-ms-win-core-processthreads-l1-1-0.dll` | `SuspendThread` | Windows core; not proven |
| 53 | `api-ms-win-core-processthreads-l1-1-0.dll` | `TerminateProcess` | Windows core; not proven |
| 54 | `api-ms-win-core-processthreads-l1-1-1.dll` | `GetCurrentThreadStackLimits` | Windows core; not proven |
| 55 | `api-ms-win-core-rtlsupport-l1-1-0.dll` | `RtlVirtualUnwind` | Windows core; not proven |
| 56 | `api-ms-win-core-string-obsolete-l1-1-0.dll` | `lstrcmpW` | Windows core; not proven |
| 57 | `api-ms-win-core-synch-l1-2-1.dll` | `WaitForMultipleObjects` | Windows core; not proven |
| 58 | `api-ms-win-core-sysinfo-l1-1-0.dll` | `GetLocalTime` | Windows core; not proven |
| 59 | `api-ms-win-core-sysinfo-l1-1-0.dll` | `GlobalMemoryStatusEx` | Windows core; not proven |
| 60 | `api-ms-win-core-timezone-l1-1-0.dll` | `FileTimeToSystemTime` | Windows core; not proven |
| 61 | `api-ms-win-core-timezone-l1-1-0.dll` | `SystemTimeToFileTime` | Windows core; not proven |
| 62 | `api-ms-win-core-windowserrorreporting-l1-1-0.dll` | `WerRegisterFile` | Windows core; not proven |
| 63 | `api-ms-win-crt-convert-l1-1-0.dll` | `_itoa` | CRT / C++ runtime; not proven |
| 64 | `api-ms-win-crt-convert-l1-1-0.dll` | `_strtoi64` | CRT / C++ runtime; not proven |
| 65 | `api-ms-win-crt-convert-l1-1-0.dll` | `_strtoui64` | CRT / C++ runtime; not proven |
| 66 | `api-ms-win-crt-convert-l1-1-0.dll` | `atof` | CRT / C++ runtime; not proven |
| 67 | `api-ms-win-crt-convert-l1-1-0.dll` | `atoi` | CRT / C++ runtime; not proven |
| 68 | `api-ms-win-crt-convert-l1-1-0.dll` | `atoll` | CRT / C++ runtime; not proven |
| 69 | `api-ms-win-crt-convert-l1-1-0.dll` | `strtod` | CRT / C++ runtime; not proven |
| 70 | `api-ms-win-crt-convert-l1-1-0.dll` | `strtof` | CRT / C++ runtime; not proven |
| 71 | `api-ms-win-crt-convert-l1-1-0.dll` | `strtol` | CRT / C++ runtime; not proven |
| 72 | `api-ms-win-crt-convert-l1-1-0.dll` | `strtoll` | CRT / C++ runtime; not proven |
| 73 | `api-ms-win-crt-convert-l1-1-0.dll` | `strtoul` | CRT / C++ runtime; not proven |
| 74 | `api-ms-win-crt-convert-l1-1-0.dll` | `strtoull` | CRT / C++ runtime; not proven |
| 75 | `api-ms-win-crt-filesystem-l1-1-0.dll` | `_lock_file` | CRT / C++ runtime; not proven |
| 76 | `api-ms-win-crt-filesystem-l1-1-0.dll` | `_unlock_file` | CRT / C++ runtime; not proven |
| 77 | `api-ms-win-crt-filesystem-l1-1-0.dll` | `_wstat64` | CRT / C++ runtime; not proven |
| 78 | `api-ms-win-crt-filesystem-l1-1-0.dll` | `remove` | CRT / C++ runtime; not proven |
| 79 | `api-ms-win-crt-heap-l1-1-0.dll` | `calloc` | CRT / C++ runtime; not proven |
| 80 | `api-ms-win-crt-heap-l1-1-0.dll` | `free` | CRT / C++ runtime; not proven |
| 81 | `api-ms-win-crt-heap-l1-1-0.dll` | `malloc` | CRT / C++ runtime; not proven |
| 82 | `api-ms-win-crt-heap-l1-1-0.dll` | `realloc` | CRT / C++ runtime; not proven |
| 83 | `api-ms-win-crt-locale-l1-1-0.dll` | `localeconv` | CRT / C++ runtime; not proven |
| 84 | `api-ms-win-crt-math-l1-1-0.dll` | `__setusermatherr` | CRT / C++ runtime; not proven |
| 85 | `api-ms-win-crt-math-l1-1-0.dll` | `_dtest` | CRT / C++ runtime; not proven |
| 86 | `api-ms-win-crt-math-l1-1-0.dll` | `_fdsign` | CRT / C++ runtime; not proven |
| 87 | `api-ms-win-crt-math-l1-1-0.dll` | `_fdtest` | CRT / C++ runtime; not proven |
| 88 | `api-ms-win-crt-math-l1-1-0.dll` | `cbrtf` | CRT / C++ runtime; not proven |
| 89 | `api-ms-win-crt-math-l1-1-0.dll` | `erff` | CRT / C++ runtime; not proven |
| 90 | `api-ms-win-crt-math-l1-1-0.dll` | `exp2` | CRT / C++ runtime; not proven |
| 91 | `api-ms-win-crt-math-l1-1-0.dll` | `log2` | CRT / C++ runtime; not proven |
| 92 | `api-ms-win-crt-math-l1-1-0.dll` | `lroundf` | CRT / C++ runtime; not proven |
| 93 | `api-ms-win-crt-math-l1-1-0.dll` | `modf` | CRT / C++ runtime; not proven |
| 94 | `api-ms-win-crt-math-l1-1-0.dll` | `modff` | CRT / C++ runtime; not proven |
| 95 | `api-ms-win-crt-math-l1-1-0.dll` | `nextafterf` | CRT / C++ runtime; not proven |
| 96 | `api-ms-win-crt-math-l1-1-0.dll` | `nexttowardf` | CRT / C++ runtime; not proven |
| 97 | `api-ms-win-crt-math-l1-1-0.dll` | `remainderf` | CRT / C++ runtime; not proven |
| 98 | `api-ms-win-crt-math-l1-1-0.dll` | `sinhf` | CRT / C++ runtime; not proven |
| 99 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_c_exit` | CRT / C++ runtime; not proven |
| 100 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_cexit` | CRT / C++ runtime; not proven |
| 101 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_errno` | CRT / C++ runtime; not proven |
| 102 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_exit` | CRT / C++ runtime; not proven |
| 103 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_get_errno` | CRT / C++ runtime; not proven |
| 104 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_initialize_onexit_table` | CRT / C++ runtime; not proven |
| 105 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_invalid_parameter_noinfo` | CRT / C++ runtime; not proven |
| 106 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_invalid_parameter_noinfo_noreturn` | CRT / C++ runtime; not proven |
| 107 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_seh_filter_exe` | CRT / C++ runtime; not proven |
| 108 | `api-ms-win-crt-runtime-l1-1-0.dll` | `_set_errno` | CRT / C++ runtime; not proven |
| 109 | `api-ms-win-crt-runtime-l1-1-0.dll` | `abort` | CRT / C++ runtime; not proven |
| 110 | `api-ms-win-crt-runtime-l1-1-0.dll` | `exit` | CRT / C++ runtime; not proven |
| 111 | `api-ms-win-crt-runtime-l1-1-0.dll` | `terminate` | CRT / C++ runtime; not proven |
| 112 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__acrt_iob_func` | CRT / C++ runtime; not proven |
| 113 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__stdio_common_vfprintf` | CRT / C++ runtime; not proven |
| 114 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__stdio_common_vfwprintf` | CRT / C++ runtime; not proven |
| 115 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__stdio_common_vsnwprintf_s` | CRT / C++ runtime; not proven |
| 116 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__stdio_common_vsprintf_s` | CRT / C++ runtime; not proven |
| 117 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__stdio_common_vsscanf` | CRT / C++ runtime; not proven |
| 118 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__stdio_common_vswprintf` | CRT / C++ runtime; not proven |
| 119 | `api-ms-win-crt-stdio-l1-1-0.dll` | `__stdio_common_vswscanf` | CRT / C++ runtime; not proven |
| 120 | `api-ms-win-crt-stdio-l1-1-0.dll` | `_fseeki64` | CRT / C++ runtime; not proven |
| 121 | `api-ms-win-crt-stdio-l1-1-0.dll` | `_get_stream_buffer_pointers` | CRT / C++ runtime; not proven |
| 122 | `api-ms-win-crt-stdio-l1-1-0.dll` | `_wfopen` | CRT / C++ runtime; not proven |
| 123 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fclose` | CRT / C++ runtime; not proven |
| 124 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fflush` | CRT / C++ runtime; not proven |
| 125 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fgetc` | CRT / C++ runtime; not proven |
| 126 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fgetpos` | CRT / C++ runtime; not proven |
| 127 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fopen` | CRT / C++ runtime; not proven |
| 128 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fputc` | CRT / C++ runtime; not proven |
| 129 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fread` | CRT / C++ runtime; not proven |
| 130 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fseek` | CRT / C++ runtime; not proven |
| 131 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fsetpos` | CRT / C++ runtime; not proven |
| 132 | `api-ms-win-crt-stdio-l1-1-0.dll` | `ftell` | CRT / C++ runtime; not proven |
| 133 | `api-ms-win-crt-stdio-l1-1-0.dll` | `fwrite` | CRT / C++ runtime; not proven |
| 134 | `api-ms-win-crt-stdio-l1-1-0.dll` | `rewind` | CRT / C++ runtime; not proven |
| 135 | `api-ms-win-crt-stdio-l1-1-0.dll` | `setvbuf` | CRT / C++ runtime; not proven |
| 136 | `api-ms-win-crt-stdio-l1-1-0.dll` | `ungetc` | CRT / C++ runtime; not proven |
| 137 | `api-ms-win-crt-string-l1-1-0.dll` | `_wcsicoll` | CRT / C++ runtime; not proven |
| 138 | `api-ms-win-crt-string-l1-1-0.dll` | `_wcsnicmp` | CRT / C++ runtime; not proven |
| 139 | `api-ms-win-crt-string-l1-1-0.dll` | `isalnum` | CRT / C++ runtime; not proven |
| 140 | `api-ms-win-crt-string-l1-1-0.dll` | `isalpha` | CRT / C++ runtime; not proven |
| 141 | `api-ms-win-crt-string-l1-1-0.dll` | `isdigit` | CRT / C++ runtime; not proven |
| 142 | `api-ms-win-crt-string-l1-1-0.dll` | `islower` | CRT / C++ runtime; not proven |
| 143 | `api-ms-win-crt-string-l1-1-0.dll` | `isspace` | CRT / C++ runtime; not proven |
| 144 | `api-ms-win-crt-string-l1-1-0.dll` | `isxdigit` | CRT / C++ runtime; not proven |
| 145 | `api-ms-win-crt-string-l1-1-0.dll` | `strcat` | CRT / C++ runtime; not proven |
| 146 | `api-ms-win-crt-string-l1-1-0.dll` | `strcat_s` | CRT / C++ runtime; not proven |
| 147 | `api-ms-win-crt-string-l1-1-0.dll` | `strcpy` | CRT / C++ runtime; not proven |
| 148 | `api-ms-win-crt-string-l1-1-0.dll` | `strcpy_s` | CRT / C++ runtime; not proven |
| 149 | `api-ms-win-crt-string-l1-1-0.dll` | `strncat` | CRT / C++ runtime; not proven |
| 150 | `api-ms-win-crt-string-l1-1-0.dll` | `strncpy` | CRT / C++ runtime; not proven |
| 151 | `api-ms-win-crt-string-l1-1-0.dll` | `strncpy_s` | CRT / C++ runtime; not proven |
| 152 | `api-ms-win-crt-string-l1-1-0.dll` | `strpbrk` | CRT / C++ runtime; not proven |
| 153 | `api-ms-win-crt-string-l1-1-0.dll` | `strtok` | CRT / C++ runtime; not proven |
| 154 | `api-ms-win-crt-string-l1-1-0.dll` | `tolower` | CRT / C++ runtime; not proven |
| 155 | `api-ms-win-crt-string-l1-1-0.dll` | `toupper` | CRT / C++ runtime; not proven |
| 156 | `api-ms-win-crt-string-l1-1-0.dll` | `wcscat_s` | CRT / C++ runtime; not proven |
| 157 | `api-ms-win-crt-string-l1-1-0.dll` | `wcscmp` | CRT / C++ runtime; not proven |
| 158 | `api-ms-win-crt-string-l1-1-0.dll` | `wcscoll` | CRT / C++ runtime; not proven |
| 159 | `api-ms-win-crt-string-l1-1-0.dll` | `wcsncpy` | CRT / C++ runtime; not proven |
| 160 | `api-ms-win-crt-time-l1-1-0.dll` | `_difftime64` | CRT / C++ runtime; not proven |
| 161 | `api-ms-win-crt-time-l1-1-0.dll` | `_ftime64` | CRT / C++ runtime; not proven |
| 162 | `api-ms-win-crt-time-l1-1-0.dll` | `_gmtime64` | CRT / C++ runtime; not proven |
| 163 | `api-ms-win-crt-time-l1-1-0.dll` | `_gmtime64_s` | CRT / C++ runtime; not proven |
| 164 | `api-ms-win-crt-time-l1-1-0.dll` | `_localtime64_s` | CRT / C++ runtime; not proven |
| 165 | `api-ms-win-crt-time-l1-1-0.dll` | `_mkgmtime64` | CRT / C++ runtime; not proven |
| 166 | `api-ms-win-crt-time-l1-1-0.dll` | `_mktime64` | CRT / C++ runtime; not proven |
| 167 | `api-ms-win-crt-time-l1-1-0.dll` | `strftime` | CRT / C++ runtime; not proven |
| 168 | `api-ms-win-crt-utility-l1-1-0.dll` | `bsearch` | CRT / C++ runtime; not proven |
| 169 | `api-ms-win-crt-utility-l1-1-0.dll` | `qsort` | CRT / C++ runtime; not proven |
| 170 | `api-ms-win-crt-utility-l1-1-0.dll` | `rand` | CRT / C++ runtime; not proven |
| 171 | `api-ms-win-crt-utility-l1-1-0.dll` | `srand` | CRT / C++ runtime; not proven |
| 172 | `bcrypt.dll` | `BCryptCloseAlgorithmProvider` | Crypto; not proven |
| 173 | `bcrypt.dll` | `BCryptGenRandom` | Crypto; not proven |
| 174 | `bcrypt.dll` | `BCryptOpenAlgorithmProvider` | Crypto; not proven |
| 175 | `Bink2Scarlett.dll` | `BinkClose` | Media / audio; not proven |
| 176 | `Bink2Scarlett.dll` | `BinkDoFrame` | Media / audio; not proven |
| 177 | `Bink2Scarlett.dll` | `BinkDoFrameAsyncMulti` | Media / audio; not proven |
| 178 | `Bink2Scarlett.dll` | `BinkDoFrameAsyncWait` | Media / audio; not proven |
| 179 | `Bink2Scarlett.dll` | `BinkFreeGlobals` | Media / audio; not proven |
| 180 | `Bink2Scarlett.dll` | `BinkGetFrameBuffersInfo` | Media / audio; not proven |
| 181 | `Bink2Scarlett.dll` | `BinkGetKeyFrame` | Media / audio; not proven |
| 182 | `Bink2Scarlett.dll` | `BinkGetPlatformInfo` | Media / audio; not proven |
| 183 | `Bink2Scarlett.dll` | `BinkGoto` | Media / audio; not proven |
| 184 | `Bink2Scarlett.dll` | `BinkNextFrame` | Media / audio; not proven |
| 185 | `Bink2Scarlett.dll` | `BinkOpenWithOptions` | Media / audio; not proven |
| 186 | `Bink2Scarlett.dll` | `BinkPause` | Media / audio; not proven |
| 187 | `Bink2Scarlett.dll` | `BinkRegisterFrameBuffers` | Media / audio; not proven |
| 188 | `Bink2Scarlett.dll` | `BinkRequestStopAsyncThreadsMulti` | Media / audio; not proven |
| 189 | `Bink2Scarlett.dll` | `BinkSetMemory` | Media / audio; not proven |
| 190 | `Bink2Scarlett.dll` | `BinkSetOSFileCallbacks` | Media / audio; not proven |
| 191 | `Bink2Scarlett.dll` | `BinkSetSoundSystem` | Media / audio; not proven |
| 192 | `Bink2Scarlett.dll` | `BinkSetVolume` | Media / audio; not proven |
| 193 | `Bink2Scarlett.dll` | `BinkSetWillLoop` | Media / audio; not proven |
| 194 | `Bink2Scarlett.dll` | `BinkShouldSkip` | Media / audio; not proven |
| 195 | `Bink2Scarlett.dll` | `BinkStartAsyncThread` | Media / audio; not proven |
| 196 | `Bink2Scarlett.dll` | `BinkWait` | Media / audio; not proven |
| 197 | `Bink2Scarlett.dll` | `BinkWaitStopAsyncThreadsMulti` | Media / audio; not proven |
| 198 | `chad.dll` | `XDspActivate` | Xbox GDK; not proven |
| 199 | `chad.dll` | `XDspConnectWithMaximumStreamLimit` | Xbox GDK; not proven |
| 200 | `chad.dll` | `XDspDeactivate` | Xbox GDK; not proven |
| 201 | `chad.dll` | `XDspDisconnect` | Xbox GDK; not proven |
| 202 | `chad.dll` | `XDspSubmitCommand` | Xbox GDK; not proven |
| 203 | `d3d12_xs.dll` | `D3D12SerializeVersionedRootSignature` | Graphics; not proven |
| 204 | `d3d12_xs.dll` | `D3D12XboxCreateDevice` | Graphics; not proven |
| 205 | `ext-ms-win-rtcore-ntuser-message-ansi-l1-1-0.dll` | `DispatchMessageA` | Windows core; not proven |
| 206 | `ext-ms-win-rtcore-ntuser-message-ansi-l1-1-0.dll` | `PeekMessageA` | Windows core; not proven |
| 207 | `ext-ms-win-rtcore-ntuser-message-l1-1-0.dll` | `TranslateMessage` | Windows core; not proven |
| 208 | `ext-ms-win-rtcore-ntuser-window-ansi-l1-1-0.dll` | `CreateWindowExA` | Windows core; not proven |
| 209 | `ext-ms-win-rtcore-ntuser-window-ansi-l1-1-0.dll` | `DefWindowProcA` | Windows core; not proven |
| 210 | `ext-ms-win-rtcore-ntuser-window-ansi-l1-1-0.dll` | `RegisterClassExA` | Windows core; not proven |
| 211 | `ext-ms-win-rtcore-ntuser-window-l1-1-0.dll` | `ShowWindow` | Windows core; not proven |
| 212 | `libHttpClient.GDK.dll` | `HCCleanupAsync` | Network; not proven |
| 213 | `libHttpClient.GDK.dll` | `HCHttpCallCloseHandle` | Network; not proven |
| 214 | `libHttpClient.GDK.dll` | `HCHttpCallCreate` | Network; not proven |
| 215 | `libHttpClient.GDK.dll` | `HCHttpCallDuplicateHandle` | Network; not proven |
| 216 | `libHttpClient.GDK.dll` | `HCHttpCallGetRequestUrl` | Network; not proven |
| 217 | `libHttpClient.GDK.dll` | `HCHttpCallPerformAsync` | Network; not proven |
| 218 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetHeaderAtIndex` | Network; not proven |
| 219 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetNumHeaders` | Network; not proven |
| 220 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetRequestBodyBytes` | Network; not proven |
| 221 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetRetryAllowed` | Network; not proven |
| 222 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetRetryCacheId` | Network; not proven |
| 223 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetRetryDelay` | Network; not proven |
| 224 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetTimeout` | Network; not proven |
| 225 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetTimeoutWindow` | Network; not proven |
| 226 | `libHttpClient.GDK.dll` | `HCHttpCallRequestGetUrl` | Network; not proven |
| 227 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetHeader` | Network; not proven |
| 228 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetRequestBodyBytes` | Network; not proven |
| 229 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetRequestBodyString` | Network; not proven |
| 230 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetRetryAllowed` | Network; not proven |
| 231 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetRetryCacheId` | Network; not proven |
| 232 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetRetryDelay` | Network; not proven |
| 233 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetTimeout` | Network; not proven |
| 234 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetTimeoutWindow` | Network; not proven |
| 235 | `libHttpClient.GDK.dll` | `HCHttpCallRequestSetUrl` | Network; not proven |
| 236 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetHeader` | Network; not proven |
| 237 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetHeaderAtIndex` | Network; not proven |
| 238 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetNetworkErrorCode` | Network; not proven |
| 239 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetNumHeaders` | Network; not proven |
| 240 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetPlatformNetworkErrorMessage` | Network; not proven |
| 241 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetResponseBodyBytes` | Network; not proven |
| 242 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetResponseBodyBytesSize` | Network; not proven |
| 243 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetResponseString` | Network; not proven |
| 244 | `libHttpClient.GDK.dll` | `HCHttpCallResponseGetStatusCode` | Network; not proven |
| 245 | `libHttpClient.GDK.dll` | `HCHttpCallSetTracing` | Network; not proven |
| 246 | `libHttpClient.GDK.dll` | `HCInitialize` | Network; not proven |
| 247 | `libHttpClient.GDK.dll` | `HCSettingsGetTraceLevel` | Network; not proven |
| 248 | `libHttpClient.GDK.dll` | `HCTraceImplMessage` | Network; not proven |
| 249 | `libHttpClient.GDK.dll` | `HCTraceSetEtwEnabled` | Network; not proven |
| 250 | `MFPlat.DLL` | `MFCreateAttributes` | Media / audio; not proven |
| 251 | `MFPlat.DLL` | `MFCreateMediaType` | Media / audio; not proven |
| 252 | `MFPlat.DLL` | `MFCreateSourceResolver` | Media / audio; not proven |
| 253 | `MFPlat.DLL` | `MFGetSystemTime` | Media / audio; not proven |
| 254 | `MFPlat.DLL` | `MFShutdown` | Media / audio; not proven |
| 255 | `MFPlat.DLL` | `MFStartup` | Media / audio; not proven |
| 256 | `MFReadWrite.dll` | `MFCreateSourceReaderFromMediaSource` | Media / audio; not proven |
| 257 | `MSVCP140.dll` | `??0?$basic_ios@DU?$char_traits@D@std@@@std@@IEAA@XZ` | CRT / C++ runtime; not proven |
| 258 | `MSVCP140.dll` | `??0?$basic_iostream@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@@Z` | CRT / C++ runtime; not proven |
| 259 | `MSVCP140.dll` | `??0?$basic_iostream@_WU?$char_traits@_W@std@@@std@@QEAA@PEAV?$basic_streambuf@_WU?$char_traits@_W@std@@@1@@Z` | CRT / C++ runtime; not proven |
| 260 | `MSVCP140.dll` | `??0?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@_N@Z` | CRT / C++ runtime; not proven |
| 261 | `MSVCP140.dll` | `??0?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@_N@Z` | CRT / C++ runtime; not proven |
| 262 | `MSVCP140.dll` | `??0?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAA@XZ` | CRT / C++ runtime; not proven |
| 263 | `MSVCP140.dll` | `??0?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@IEAA@XZ` | CRT / C++ runtime; not proven |
| 264 | `MSVCP140.dll` | `??0_Locinfo@std@@QEAA@HPEBD@Z` | CRT / C++ runtime; not proven |
| 265 | `MSVCP140.dll` | `??0_Lockit@std@@QEAA@H@Z` | CRT / C++ runtime; not proven |
| 266 | `MSVCP140.dll` | `??0ios_base@std@@IEAA@XZ` | CRT / C++ runtime; not proven |
| 267 | `MSVCP140.dll` | `??1?$basic_ios@DU?$char_traits@D@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 268 | `MSVCP140.dll` | `??1?$basic_ios@_WU?$char_traits@_W@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 269 | `MSVCP140.dll` | `??1?$basic_iostream@DU?$char_traits@D@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 270 | `MSVCP140.dll` | `??1?$basic_iostream@_WU?$char_traits@_W@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 271 | `MSVCP140.dll` | `??1?$basic_istream@DU?$char_traits@D@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 272 | `MSVCP140.dll` | `??1?$basic_ostream@DU?$char_traits@D@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 273 | `MSVCP140.dll` | `??1?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 274 | `MSVCP140.dll` | `??1?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 275 | `MSVCP140.dll` | `??1_Locinfo@std@@QEAA@XZ` | CRT / C++ runtime; not proven |
| 276 | `MSVCP140.dll` | `??1_Lockit@std@@QEAA@XZ` | CRT / C++ runtime; not proven |
| 277 | `MSVCP140.dll` | `??1ios_base@std@@UEAA@XZ` | CRT / C++ runtime; not proven |
| 278 | `MSVCP140.dll` | `??4?$_Yarn@D@std@@QEAAAEAV01@PEBD@Z` | CRT / C++ runtime; not proven |
| 279 | `MSVCP140.dll` | `??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAH@Z` | CRT / C++ runtime; not proven |
| 280 | `MSVCP140.dll` | `??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@H@Z` | CRT / C++ runtime; not proven |
| 281 | `MSVCP140.dll` | `??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@I@Z` | CRT / C++ runtime; not proven |
| 282 | `MSVCP140.dll` | `??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@J@Z` | CRT / C++ runtime; not proven |
| 283 | `MSVCP140.dll` | `??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@M@Z` | CRT / C++ runtime; not proven |
| 284 | `MSVCP140.dll` | `??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@PEBX@Z` | CRT / C++ runtime; not proven |
| 285 | `MSVCP140.dll` | `??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@_K@Z` | CRT / C++ runtime; not proven |
| 286 | `MSVCP140.dll` | `??Bid@locale@std@@QEAA_KXZ` | CRT / C++ runtime; not proven |
| 287 | `MSVCP140.dll` | `??_7?$basic_ios@DU?$char_traits@D@std@@@std@@6B@` | CRT / C++ runtime; not proven |
| 288 | `MSVCP140.dll` | `??_7?$basic_ios@_WU?$char_traits@_W@std@@@std@@6B@` | CRT / C++ runtime; not proven |
| 289 | `MSVCP140.dll` | `??_7ios_base@std@@6B@` | CRT / C++ runtime; not proven |
| 290 | `MSVCP140.dll` | `?_Fiopen@std@@YAPEAU_iobuf@@PEBDHH@Z` | CRT / C++ runtime; not proven |
| 291 | `MSVCP140.dll` | `?_Fiopen@std@@YAPEAU_iobuf@@PEB_WHH@Z` | CRT / C++ runtime; not proven |
| 292 | `MSVCP140.dll` | `?_Getcat@?$codecvt@DDU_Mbstatet@@@std@@SA_KPEAPEBVfacet@locale@2@PEBV42@@Z` | CRT / C++ runtime; not proven |
| 293 | `MSVCP140.dll` | `?_Getcat@?$ctype@_W@std@@SA_KPEAPEBVfacet@locale@2@PEBV42@@Z` | CRT / C++ runtime; not proven |
| 294 | `MSVCP140.dll` | `?_Getgloballocale@locale@std@@CAPEAV_Locimp@12@XZ` | CRT / C++ runtime; not proven |
| 295 | `MSVCP140.dll` | `?_Gninc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAPEADXZ` | CRT / C++ runtime; not proven |
| 296 | `MSVCP140.dll` | `?_Id_cnt@id@locale@std@@0HA` | CRT / C++ runtime; not proven |
| 297 | `MSVCP140.dll` | `?_Init@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXXZ` | CRT / C++ runtime; not proven |
| 298 | `MSVCP140.dll` | `?_Init@locale@std@@CAPEAV_Locimp@12@_N@Z` | CRT / C++ runtime; not proven |
| 299 | `MSVCP140.dll` | `?_Ios_base_dtor@ios_base@std@@CAXPEAV12@@Z` | CRT / C++ runtime; not proven |
| 300 | `MSVCP140.dll` | `?_Ipfx@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA_N_N@Z` | CRT / C++ runtime; not proven |
| 301 | `MSVCP140.dll` | `?_Lock@?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAAXXZ` | CRT / C++ runtime; not proven |
| 302 | `MSVCP140.dll` | `?_Lock@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@UEAAXXZ` | CRT / C++ runtime; not proven |
| 303 | `MSVCP140.dll` | `?_Makeloc@_Locimp@locale@std@@CAPEAV123@AEBV_Locinfo@3@HPEAV123@PEBV23@@Z` | CRT / C++ runtime; not proven |
| 304 | `MSVCP140.dll` | `?_New_Locimp@_Locimp@locale@std@@CAPEAV123@_N@Z` | CRT / C++ runtime; not proven |
| 305 | `MSVCP140.dll` | `?_Osfx@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAXXZ` | CRT / C++ runtime; not proven |
| 306 | `MSVCP140.dll` | `?_Osfx@?$basic_ostream@_WU?$char_traits@_W@std@@@std@@QEAAXXZ` | CRT / C++ runtime; not proven |
| 307 | `MSVCP140.dll` | `?_Pninc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAPEADXZ` | CRT / C++ runtime; not proven |
| 308 | `MSVCP140.dll` | `?_Pninc@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@IEAAPEA_WXZ` | CRT / C++ runtime; not proven |
| 309 | `MSVCP140.dll` | `?_Syserror_map@std@@YAPEBDH@Z` | CRT / C++ runtime; not proven |
| 310 | `MSVCP140.dll` | `?_Throw_C_error@std@@YAXH@Z` | CRT / C++ runtime; not proven |
| 311 | `MSVCP140.dll` | `?_Unlock@?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAAXXZ` | CRT / C++ runtime; not proven |
| 312 | `MSVCP140.dll` | `?_Unlock@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@UEAAXXZ` | CRT / C++ runtime; not proven |
| 313 | `MSVCP140.dll` | `?_Winerror_map@std@@YAHH@Z` | CRT / C++ runtime; not proven |
| 314 | `MSVCP140.dll` | `?_Xbad_alloc@std@@YAXXZ` | CRT / C++ runtime; not proven |
| 315 | `MSVCP140.dll` | `?_Xbad_function_call@std@@YAXXZ` | CRT / C++ runtime; not proven |
| 316 | `MSVCP140.dll` | `?_Xinvalid_argument@std@@YAXPEBD@Z` | CRT / C++ runtime; not proven |
| 317 | `MSVCP140.dll` | `?_Xlength_error@std@@YAXPEBD@Z` | CRT / C++ runtime; not proven |
| 318 | `MSVCP140.dll` | `?_Xout_of_range@std@@YAXPEBD@Z` | CRT / C++ runtime; not proven |
| 319 | `MSVCP140.dll` | `?_Xruntime_error@std@@YAXPEBD@Z` | CRT / C++ runtime; not proven |
| 320 | `MSVCP140.dll` | `?always_noconv@codecvt_base@std@@QEBA_NXZ` | CRT / C++ runtime; not proven |
| 321 | `MSVCP140.dll` | `?classic@locale@std@@SAAEBV12@XZ` | CRT / C++ runtime; not proven |
| 322 | `MSVCP140.dll` | `?clear@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXH_N@Z` | CRT / C++ runtime; not proven |
| 323 | `MSVCP140.dll` | `?flush@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@XZ` | CRT / C++ runtime; not proven |
| 324 | `MSVCP140.dll` | `?flush@?$basic_ostream@_WU?$char_traits@_W@std@@@std@@QEAAAEAV12@XZ` | CRT / C++ runtime; not proven |
| 325 | `MSVCP140.dll` | `?getloc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEBA?AVlocale@2@XZ` | CRT / C++ runtime; not proven |
| 326 | `MSVCP140.dll` | `?getloc@ios_base@std@@QEBA?AVlocale@2@XZ` | CRT / C++ runtime; not proven |
| 327 | `MSVCP140.dll` | `?good@ios_base@std@@QEBA_NXZ` | CRT / C++ runtime; not proven |
| 328 | `MSVCP140.dll` | `?id@?$codecvt@DDU_Mbstatet@@@std@@2V0locale@2@A` | CRT / C++ runtime; not proven |
| 329 | `MSVCP140.dll` | `?id@?$ctype@_W@std@@2V0locale@2@A` | CRT / C++ runtime; not proven |
| 330 | `MSVCP140.dll` | `?imbue@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAA?AVlocale@2@AEBV32@@Z` | CRT / C++ runtime; not proven |
| 331 | `MSVCP140.dll` | `?imbue@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAXAEBVlocale@2@@Z` | CRT / C++ runtime; not proven |
| 332 | `MSVCP140.dll` | `?imbue@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAXAEBVlocale@2@@Z` | CRT / C++ runtime; not proven |
| 333 | `MSVCP140.dll` | `?in@?$codecvt@DDU_Mbstatet@@@std@@QEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEAD3AEAPEAD@Z` | CRT / C++ runtime; not proven |
| 334 | `MSVCP140.dll` | `?init@?$basic_ios@DU?$char_traits@D@std@@@std@@IEAAXPEAV?$basic_streambuf@DU?$char_traits@D@std@@@2@_N@Z` | CRT / C++ runtime; not proven |
| 335 | `MSVCP140.dll` | `?out@?$codecvt@DDU_Mbstatet@@@std@@QEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEAD3AEAPEAD@Z` | CRT / C++ runtime; not proven |
| 336 | `MSVCP140.dll` | `?read@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@PEAD_J@Z` | CRT / C++ runtime; not proven |
| 337 | `MSVCP140.dll` | `?sbumpc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHXZ` | CRT / C++ runtime; not proven |
| 338 | `MSVCP140.dll` | `?seekg@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@V?$fpos@U_Mbstatet@@@2@@Z` | CRT / C++ runtime; not proven |
| 339 | `MSVCP140.dll` | `?seekg@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@_JH@Z` | CRT / C++ runtime; not proven |
| 340 | `MSVCP140.dll` | `?setbuf@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAPEAV12@PEAD_J@Z` | CRT / C++ runtime; not proven |
| 341 | `MSVCP140.dll` | `?setbuf@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAPEAV12@PEA_W_J@Z` | CRT / C++ runtime; not proven |
| 342 | `MSVCP140.dll` | `?setstate@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXH_N@Z` | CRT / C++ runtime; not proven |
| 343 | `MSVCP140.dll` | `?setstate@?$basic_ios@_WU?$char_traits@_W@std@@@std@@QEAAXH_N@Z` | CRT / C++ runtime; not proven |
| 344 | `MSVCP140.dll` | `?showmanyc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JXZ` | CRT / C++ runtime; not proven |
| 345 | `MSVCP140.dll` | `?showmanyc@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA_JXZ` | CRT / C++ runtime; not proven |
| 346 | `MSVCP140.dll` | `?sputc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHD@Z` | CRT / C++ runtime; not proven |
| 347 | `MSVCP140.dll` | `?sputc@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@QEAAG_W@Z` | CRT / C++ runtime; not proven |
| 348 | `MSVCP140.dll` | `?sync@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ` | CRT / C++ runtime; not proven |
| 349 | `MSVCP140.dll` | `?sync@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAHXZ` | CRT / C++ runtime; not proven |
| 350 | `MSVCP140.dll` | `?tellg@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA?AV?$fpos@U_Mbstatet@@@2@XZ` | CRT / C++ runtime; not proven |
| 351 | `MSVCP140.dll` | `?tellp@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAA?AV?$fpos@U_Mbstatet@@@2@XZ` | CRT / C++ runtime; not proven |
| 352 | `MSVCP140.dll` | `?uflow@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ` | CRT / C++ runtime; not proven |
| 353 | `MSVCP140.dll` | `?uflow@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAGXZ` | CRT / C++ runtime; not proven |
| 354 | `MSVCP140.dll` | `?uncaught_exception@std@@YA_NXZ` | CRT / C++ runtime; not proven |
| 355 | `MSVCP140.dll` | `?unshift@?$codecvt@DDU_Mbstatet@@@std@@QEBAHAEAU_Mbstatet@@PEAD1AEAPEAD@Z` | CRT / C++ runtime; not proven |
| 356 | `MSVCP140.dll` | `?widen@?$ctype@_W@std@@QEBA_WD@Z` | CRT / C++ runtime; not proven |
| 357 | `MSVCP140.dll` | `?write@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@PEBD_J@Z` | CRT / C++ runtime; not proven |
| 358 | `MSVCP140.dll` | `?xsgetn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JPEAD_J@Z` | CRT / C++ runtime; not proven |
| 359 | `MSVCP140.dll` | `?xsgetn@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA_JPEA_W_J@Z` | CRT / C++ runtime; not proven |
| 360 | `MSVCP140.dll` | `?xsputn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JPEBD_J@Z` | CRT / C++ runtime; not proven |
| 361 | `MSVCP140.dll` | `?xsputn@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA_JPEB_W_J@Z` | CRT / C++ runtime; not proven |
| 362 | `MSVCP140.dll` | `_Mtx_destroy_in_situ` | CRT / C++ runtime; not proven |
| 363 | `MSVCP140.dll` | `_Mtx_init_in_situ` | CRT / C++ runtime; not proven |
| 364 | `MSVCP140.dll` | `_Mtx_lock` | CRT / C++ runtime; not proven |
| 365 | `MSVCP140.dll` | `_Mtx_unlock` | CRT / C++ runtime; not proven |
| 366 | `MSVCP140.dll` | `_Query_perf_counter` | CRT / C++ runtime; not proven |
| 367 | `MSVCP140.dll` | `_Query_perf_frequency` | CRT / C++ runtime; not proven |
| 368 | `MSVCP140.dll` | `_Xtime_get_ticks` | CRT / C++ runtime; not proven |
| 369 | `VCRUNTIME140.dll` | `_CxxThrowException` | CRT / C++ runtime; not proven |
| 370 | `VCRUNTIME140.dll` | `__C_specific_handler` | CRT / C++ runtime; not proven |
| 371 | `VCRUNTIME140.dll` | `__CxxFrameHandler3` | CRT / C++ runtime; not proven |
| 372 | `VCRUNTIME140.dll` | `__RTDynamicCast` | CRT / C++ runtime; not proven |
| 373 | `VCRUNTIME140.dll` | `__current_exception` | CRT / C++ runtime; not proven |
| 374 | `VCRUNTIME140.dll` | `__current_exception_context` | CRT / C++ runtime; not proven |
| 375 | `VCRUNTIME140.dll` | `__intrinsic_setjmp` | CRT / C++ runtime; not proven |
| 376 | `VCRUNTIME140.dll` | `__std_exception_copy` | CRT / C++ runtime; not proven |
| 377 | `VCRUNTIME140.dll` | `__std_exception_destroy` | CRT / C++ runtime; not proven |
| 378 | `VCRUNTIME140.dll` | `__std_terminate` | CRT / C++ runtime; not proven |
| 379 | `VCRUNTIME140.dll` | `__std_type_info_compare` | CRT / C++ runtime; not proven |
| 380 | `VCRUNTIME140.dll` | `_purecall` | CRT / C++ runtime; not proven |
| 381 | `VCRUNTIME140.dll` | `longjmp` | CRT / C++ runtime; not proven |
| 382 | `VCRUNTIME140.dll` | `memchr` | CRT / C++ runtime; not proven |
| 383 | `VCRUNTIME140.dll` | `strrchr` | CRT / C++ runtime; not proven |
| 384 | `VCRUNTIME140.dll` | `strstr` | CRT / C++ runtime; not proven |
| 385 | `VCRUNTIME140_1.dll` | `__CxxFrameHandler4` | CRT / C++ runtime; not proven |
| 386 | `WINHTTP.dll` | `WinHttpAddRequestHeaders` | Network; not proven |
| 387 | `WINHTTP.dll` | `WinHttpCloseHandle` | Network; not proven |
| 388 | `WINHTTP.dll` | `WinHttpConnect` | Network; not proven |
| 389 | `WINHTTP.dll` | `WinHttpCrackUrl` | Network; not proven |
| 390 | `WINHTTP.dll` | `WinHttpOpen` | Network; not proven |
| 391 | `WINHTTP.dll` | `WinHttpOpenRequest` | Network; not proven |
| 392 | `WINHTTP.dll` | `WinHttpQueryDataAvailable` | Network; not proven |
| 393 | `WINHTTP.dll` | `WinHttpQueryHeaders` | Network; not proven |
| 394 | `WINHTTP.dll` | `WinHttpReadData` | Network; not proven |
| 395 | `WINHTTP.dll` | `WinHttpReceiveResponse` | Network; not proven |
| 396 | `WINHTTP.dll` | `WinHttpSendRequest` | Network; not proven |
| 397 | `WINHTTP.dll` | `WinHttpSetOption` | Network; not proven |
| 398 | `WINHTTP.dll` | `WinHttpSetStatusCallback` | Network; not proven |
| 399 | `WINHTTP.dll` | `WinHttpSetTimeouts` | Network; not proven |
| 400 | `WINHTTP.dll` | `WinHttpWriteData` | Network; not proven |
| 401 | `WS2_32.dll` | `#10` | Network; not proven |
| 402 | `WS2_32.dll` | `#11` | Network; not proven |
| 403 | `WS2_32.dll` | `#13` | Network; not proven |
| 404 | `WS2_32.dll` | `#16` | Network; not proven |
| 405 | `WS2_32.dll` | `#17` | Network; not proven |
| 406 | `WS2_32.dll` | `#18` | Network; not proven |
| 407 | `WS2_32.dll` | `#19` | Network; not proven |
| 408 | `WS2_32.dll` | `#20` | Network; not proven |
| 409 | `WS2_32.dll` | `#21` | Network; not proven |
| 410 | `WS2_32.dll` | `#22` | Network; not proven |
| 411 | `WS2_32.dll` | `#23` | Network; not proven |
| 412 | `WS2_32.dll` | `#57` | Network; not proven |
| 413 | `WS2_32.dll` | `#6` | Network; not proven |
| 414 | `WS2_32.dll` | `#7` | Network; not proven |
| 415 | `WS2_32.dll` | `#9` | Network; not proven |
| 416 | `WS2_32.dll` | `__WSAFDIsSet` | Network; not proven |
| 417 | `WS2_32.dll` | `accept` | Network; not proven |
| 418 | `WS2_32.dll` | `bind` | Network; not proven |
| 419 | `WS2_32.dll` | `closesocket` | Network; not proven |
| 420 | `WS2_32.dll` | `connect` | Network; not proven |
| 421 | `WS2_32.dll` | `freeaddrinfo` | Network; not proven |
| 422 | `WS2_32.dll` | `getaddrinfo` | Network; not proven |
| 423 | `WS2_32.dll` | `gethostbyname` | Network; not proven |
| 424 | `xapu.dll` | `XApuConnect` | Xbox GDK; not proven |
| 425 | `xapu.dll` | `XApuDequeueResult` | Xbox GDK; not proven |
| 426 | `xapu.dll` | `XApuDisconnect` | Xbox GDK; not proven |
| 427 | `xapu.dll` | `XApuEnqueueCommand` | Xbox GDK; not proven |
| 428 | `xapu.dll` | `XApuGetResultCount` | Xbox GDK; not proven |
| 429 | `XboxBvhBuilder.dll` | `??0XboxBvhBuilder@@QEAA@PEAUID3D12Device11@@_N@Z` | Graphics; not proven |
| 430 | `XboxBvhBuilder.dll` | `??1XboxBvhBuilder@@QEAA@XZ` | Graphics; not proven |
| 431 | `XboxBvhBuilder.dll` | `?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList6@@IPEBUD3D12XBOX_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_BATCHED_DESC2@@@Z` | Graphics; not proven |
| 432 | `XboxBvhBuilder.dll` | `?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList4@@_K1W4D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE@@@Z` | Graphics; not proven |
| 433 | `XboxBvhBuilder.dll` | `?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@QEAAXPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS@@PEBUD3D12XBOX_XDXR_STREAM_DESC@@PEAUD3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO@@@Z` | Graphics; not proven |
| 434 | `XboxBvhBuilder.dll` | `?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@QEAAJPEAUID3D12GraphicsCommandList8@@IPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@PEB_K@Z` | Graphics; not proven |
| 435 | `XboxBvhBuilder.dll` | `?Set64BitMortonCodes@XboxBvhBuilder@@QEAAX_N@Z` | Graphics; not proven |
| 436 | `xg_xs.dll` | `XGCreateTextureComputer` | Xbox GDK; not proven |
| 437 | `xg_xs.dll` | `XGSuggestSwizzleMode` | Xbox GDK; not proven |
| 438 | `xmem.dll` | `XMemAlloc` | Xbox GDK; not proven |
| 439 | `xmem.dll` | `XMemAllocDefault` | Xbox GDK; not proven |
| 440 | `xmem.dll` | `XMemAllocatePhysicalPages` | Xbox GDK; not proven |
| 441 | `xmem.dll` | `XMemFree` | Xbox GDK; not proven |
| 442 | `xmem.dll` | `XMemFreeDefault` | Xbox GDK; not proven |
| 443 | `xmem.dll` | `XMemFreePhysicalPages` | Xbox GDK; not proven |
| 444 | `xmem.dll` | `XMemGetWorkingSetStatistics` | Xbox GDK; not proven |
| 445 | `xmem.dll` | `XMemIsToolsMemAvailable` | Xbox GDK; not proven |
| 446 | `xmem.dll` | `XMemMapPhysicalPages` | Xbox GDK; not proven |
| 447 | `xmem.dll` | `XMemMapPhysicalPagesScatter` | Xbox GDK; not proven |
| 448 | `xmem.dll` | `XMemTransferMemory` | Xbox GDK; not proven |

## Startup-critical conclusion

This historical table's 448 imports are not the current count: the live run has 428 unresolved
plus four explicit partial XMem exports. The next work should
follow the guest object construction at `0x142237320`; implementing imports only to reduce this
count would not be evidence of startup progress. The groups most likely to matter once that guest
path is understood are Windows core/CRT, Xbox GDK (`xmem`, `xg_xs`, `chad`, `XCRDAPI`, `xapu`,
`AcpHal`), graphics (`d3d12_xs`, FidelityFX, BVH builder), and media/audio. That ordering is a
module-name hypothesis, not a measured call order.
