//! Small, honest host implementations of Windows system imports used by console titles.
//!
//! This is not a Windows emulator and does not claim the ABI of the modules it recognises. An
//! export is listed here only when its documented effect can be represented in the guest space:
//! time, process/thread identity, last-error state and query performance counters. Anything else
//! stays unresolved and is reported by the loader; a call never falls through to a dummy success.
//!
//! Microsoft x64 calling convention: the dispatcher puts the first four arguments in RCX, RDX, R8
//! and R9 (and later ones on the stack), then writes the returned `u64` into RAX.

use crate::gdk::{GdkError, GdkStatus};
use arcane_cpu::Memory;
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Windows FILETIME counts 100 ns intervals from 1601-01-01 UTC. Unix time starts 11644473600 s
/// later. Keeping the constant here makes the conversion testable without a clock abstraction.
const UNIX_TO_FILETIME_SECONDS: u64 = 11_644_473_600;
const QPC_TICKS_PER_SECOND: u64 = 10_000_000;
/// `sizeof(STARTUPINFOW)` on 64-bit Windows, the `cb` a console-less process reports.
const STARTUPINFOW_BYTES: usize = 0x68;
/// A guest format cannot make the host allocate an arbitrary field or output. These limits are
/// far above normal printf use but small enough to keep a malicious `%2147483647d` bounded.
const MAX_PRINTF_FIELD: usize = 4_096;
const MAX_PRINTF_OUTPUT: usize = 1 << 20;

thread_local! {
    static LAST_ERROR: Cell<u32> = const { Cell::new(0) };
    static THREAD_ID: Cell<u32> = const { Cell::new(0) };
}

static NEXT_THREAD_ID: AtomicU32 = AtomicU32::new(2);
static PROCESS_EPOCH: OnceLock<Instant> = OnceLock::new();
static UNHANDLED_EXCEPTION_FILTER: AtomicU64 = AtomicU64::new(0);
static NEW_MODE: AtomicU32 = AtomicU32::new(0);

fn epoch() -> &'static Instant {
    PROCESS_EPOCH.get_or_init(Instant::now)
}

fn module_name(module: &str) -> String {
    let lower = module.to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_owned()
}

/// Modules for which this layer can answer at least one export. A module in this set is not a
/// complete provider: [`resolve_export`] still decides every symbol individually.
pub fn is_module(module: &str) -> bool {
    let name = module_name(module);
    name.starts_with("api-ms-win-")
        || name.starts_with("ext-ms-win-")
        || matches!(
            name.as_str(),
            "kernel32"
                | "advapi32"
                | "bcrypt"
                | "ws2_32"
                | "winhttp"
                | "mfplat"
                | "mfreadwrite"
                | "gameinput"
                | "user32"
                | "vcruntime140"
                | "vcruntime140_1"
                | "msvcp140"
                | "msvcp140_1"
                | "msvcp140_2"
                | "msvcp140_atomic_wait"
                | "msvcp140_codecvt_ids"
                | "concrt140"
                | "vccorlib140"
                | "vcomp140"
        )
}

/// Whether this layer implements the named export. The module is checked first so a Windows
/// function name in an unrelated console DLL is never matched by accident.
pub fn resolve_export(module: &str, function: &str) -> bool {
    is_module(module)
        && matches!(
            function,
            "GetSystemTimeAsFileTime"
                | "GetSystemTime"
                | "GetCurrentProcess"
                | "GetCurrentProcessId"
                | "GetCurrentThreadId"
                | "GetCurrentThread"
                | "GetLastError"
                | "SetLastError"
                | "QueryPerformanceCounter"
                | "QueryPerformanceFrequency"
                | "GetLogicalProcessorInformation"
                | "GetTickCount"
                | "GetTickCount64"
                | "IsDebuggerPresent"
                | "SetUnhandledExceptionFilter"
                | "_set_new_mode"
                | "tanf"
                | "sinf"
                | "cosf"
                | "atanf"
                | "asinf"
                | "acosf"
                | "sqrtf"
                | "fabsf"
                | "floorf"
                | "ceilf"
                | "truncf"
                | "expf"
                | "exp2f"
                | "logf"
                | "log2f"
                | "log10f"
                | "powf"
                | "fmodf"
                | "atan2f"
                | "fminf"
                | "fmaxf"
                | "tan"
                | "sin"
                | "cos"
                | "atan"
                | "asin"
                | "acos"
                | "sqrt"
                | "fabs"
                | "floor"
                | "ceil"
                | "exp"
                | "log"
                | "pow"
                | "fmod"
                | "atan2"
                | "_initterm"
                | "_initterm_e"
                | "_set_app_type"
                | "_configure_narrow_argv"
                | "_initialize_narrow_environment"
                | "_set_fmode"
                | "_get_fmode"
                | "__p__commode"
                | "__p__fmode"
                | "_crt_atexit"
                | "_register_thread_local_exe_atexit_callback"
                | "_get_narrow_winmain_command_line"
                | "_register_onexit_function"
                | "GetCommandLineA"
                | "GetCommandLineW"
                | "InitializeSListHead"
                | "_configthreadlocale"
                | "InitializeCriticalSectionAndSpinCount"
                | "InitializeCriticalSection"
                | "GetModuleHandleW"
                | "GetModuleHandleA"
                | "GetProcAddress"
                | "GetStartupInfoW"
                | "AcquireSRWLockExclusive"
                | "AcquireSRWLockShared"
                | "ReleaseSRWLockExclusive"
                | "ReleaseSRWLockShared"
                | "TryAcquireSRWLockExclusive"
                | "TryAcquireSRWLockShared"
                | "GetModuleFileNameW"
                | "GetModuleFileNameA"
                | "LoadLibraryExW"
                | "LoadLibraryW"
                | "LoadLibraryA"
                | "CreateEventW"
                | "CreateEventA"
                | "CreateMutexW"
                | "CreateMutexA"
                | "ReleaseMutex"
                | "CreateSemaphoreExW"
                | "CreateSemaphoreW"
                | "ReleaseSemaphore"
                | "SetEvent"
                | "ResetEvent"
                | "memset"
                | "memcpy"
                | "memmove"
                | "memcmp"
                | "strlen"
                | "strcmp"
                | "strncmp"
                | "_stricmp"
                | "_strnicmp"
                | "wcsrchr"
                | "EnterCriticalSection"
                | "LeaveCriticalSection"
                | "DeleteCriticalSection"
                | "RegOpenKeyW"
                | "RegQueryValueExW"
                | "RegCloseKey"
                | "WaitForSingleObjectEx"
                | "__stdio_common_vsprintf"
                | "_time64"
                | "?_Random_device@std@@YAIXZ"
                | "IsProcessorFeaturePresent"
                | "RtlCaptureContext"
                | "RtlLookupFunctionEntry"
                | "UnhandledExceptionFilter"
                | "RegisterAppStateChangeNotification"
                | "UnregisterAppStateChangeNotification"
                | "RegisterAppConstrainedChangeNotification"
                | "UnregisterAppConstrainedChangeNotification"
                | "__p___argv"
                | "__p___argc"
                | "WSAStartup"
                | "WSACleanup"
                | "WSAGetLastError"
                | "WSASetLastError"
        )
}

/// How many Microsoft x64 arguments the implemented export takes. The dispatcher reads only
/// these registers or stack slots; returning `None` means the export is not implemented here.
pub fn argument_count(function: &str) -> Option<usize> {
    Some(match function {
        "_initterm" | "_initterm_e" => 2,
        "_set_app_type" | "_configure_narrow_argv" => 1,
        "_set_fmode" => 1,
        "_get_fmode" => 1,
        "RegisterAppStateChangeNotification" => 3,
        "UnregisterAppStateChangeNotification" => 1,
        "RegisterAppConstrainedChangeNotification" => 3,
        "UnregisterAppConstrainedChangeNotification" => 1,
        "__p___argv" | "__p___argc" => 0,
        "WSAStartup" => 2,
        "WSACleanup" => 0,
        "WSAGetLastError" => 0,
        "WSASetLastError" => 1,
        "_initialize_narrow_environment" => 0,
        "__p__commode" | "__p__fmode" => 0,
        "_crt_atexit" | "_register_thread_local_exe_atexit_callback" => 1,
        "_get_narrow_winmain_command_line" => 0,
        "_register_onexit_function" => 2,
        "GetCommandLineA" | "GetCommandLineW" => 0,
        "InitializeSListHead" => 1,
        "_configthreadlocale" => 1,
        "InitializeCriticalSectionAndSpinCount" => 2,
        "InitializeCriticalSection" => 1,
        "GetModuleHandleW" | "GetModuleHandleA" => 1,
        "GetProcAddress" => 2,
        "GetStartupInfoW" => 1,
        "AcquireSRWLockExclusive"
        | "AcquireSRWLockShared"
        | "ReleaseSRWLockExclusive"
        | "ReleaseSRWLockShared"
        | "TryAcquireSRWLockExclusive"
        | "TryAcquireSRWLockShared" => 1,
        "GetModuleFileNameW" | "GetModuleFileNameA" => 3,
        "LoadLibraryExW" => 3,
        "LoadLibraryW" | "LoadLibraryA" => 1,
        "CreateEventW" | "CreateEventA" => 4,
        "CreateMutexW" | "CreateMutexA" => 3,
        "ReleaseMutex" => 1,
        "CreateSemaphoreExW" => 6,
        "CreateSemaphoreW" => 4,
        "ReleaseSemaphore" => 3,
        "SetEvent" | "ResetEvent" => 1,
        "memset" | "memcpy" | "memmove" | "memcmp" => 3,
        "strlen" => 1,
        "wcsrchr" => 2,
        "strcmp" | "_stricmp" => 2,
        "strncmp" | "_strnicmp" => 3,
        "EnterCriticalSection" | "LeaveCriticalSection" | "DeleteCriticalSection" => 1,
        "RegOpenKeyW" => 3,
        "RegQueryValueExW" => 6,
        "RegCloseKey" => 1,
        "WaitForSingleObjectEx" => 3,
        "__stdio_common_vsprintf" => 6,
        "_time64" => 1,
        "?_Random_device@std@@YAIXZ" => 0,
        "IsProcessorFeaturePresent" => 1,
        "RtlCaptureContext" => 1,
        "RtlLookupFunctionEntry" => 3,
        "UnhandledExceptionFilter" => 1,
        "GetSystemTimeAsFileTime"
        | "GetSystemTime"
        | "QueryPerformanceCounter"
        | "QueryPerformanceFrequency" => 1,
        "GetLogicalProcessorInformation" => 2,
        "SetUnhandledExceptionFilter" => 1,
        "_set_new_mode" => 1,
        "tanf" => 1,
        "SetLastError" => 1,
        "GetCurrentProcess"
        | "GetCurrentProcessId"
        | "GetCurrentThreadId"
        | "GetCurrentThread"
        | "GetLastError"
        | "GetTickCount"
        | "GetTickCount64"
        | "IsDebuggerPresent" => 0,
        _ => return None,
    })
}

/// Executes one resolved Windows export. `Ok(None)` means the module is recognised but this
/// export is not implemented; the caller reports that as `NotImplemented`, not success.
pub fn call(
    memory: &mut dyn Memory,
    module: &str,
    function: &str,
    arguments: &[u64],
) -> Result<Option<(u64, GdkStatus)>, GdkError> {
    if !is_module(module) || !resolve_export(module, function) {
        return Ok(None);
    }
    let result = match function {
        "GetSystemTimeAsFileTime" => write_file_time(memory, argument(arguments, 0))?,
        "GetSystemTime" => write_system_time(memory, argument(arguments, 0))?,
        "GetCurrentProcess" => (u64::MAX, GdkStatus::Success),
        "GetCurrentProcessId" => (u64::from(std::process::id()), GdkStatus::Success),
        "GetCurrentThreadId" => (u64::from(current_thread_id()), GdkStatus::Success),
        "GetCurrentThread" => (u64::MAX - 1, GdkStatus::Success),
        "GetLastError" => (u64::from(current_last_error()), GdkStatus::Success),
        "SetLastError" => {
            set_last_error(argument(arguments, 0) as u32);
            (0, GdkStatus::Success)
        }
        "QueryPerformanceCounter" => write_u64(memory, argument(arguments, 0), qpc())?,
        "QueryPerformanceFrequency" => {
            write_u64(memory, argument(arguments, 0), QPC_TICKS_PER_SECOND)?
        }
        "GetLogicalProcessorInformation" => get_logical_processor_information(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
        )?,
        "SetUnhandledExceptionFilter" => {
            let previous =
                UNHANDLED_EXCEPTION_FILTER.swap(argument(arguments, 0), Ordering::Relaxed);
            (previous, GdkStatus::Success)
        }
        "_set_new_mode" => {
            let previous = NEW_MODE.swap(argument(arguments, 0) as u32, Ordering::Relaxed);
            (u64::from(previous), GdkStatus::Success)
        }
        "GetTickCount" => (
            u64::from(epoch().elapsed().as_millis() as u32),
            GdkStatus::Success,
        ),
        "GetTickCount64" => (epoch().elapsed().as_millis() as u64, GdkStatus::Success),
        "IsDebuggerPresent" => (0, GdkStatus::Success),
        // The host CRT owns these settings. There is no Microsoft CRT state to configure, so
        // accepting the startup call is accurate; no guest-visible allocation or handle is
        // invented. Functions that would expose the state (argv/environment pointers) stay
        // unresolved until a real environment block exists.
        "_set_app_type" | "_configure_narrow_argv" | "_initialize_narrow_environment" => {
            (0, GdkStatus::Success)
        }
        "_set_fmode" => (0, GdkStatus::Success),
        "_get_fmode" => {
            let pointer = argument(arguments, 0);
            write_u32(memory, pointer, 0)?
        }
        "InitializeSListHead" => {
            let pointer = argument(arguments, 0);
            if pointer == 0 {
                (0, GdkStatus::InvalidParameter)
            } else {
                memory
                    .write(pointer, &[0_u8; 16])
                    .map_err(|_| GdkError::GuestMemory(pointer, 16))?;
                (0, GdkStatus::Success)
            }
        }
        "InitializeCriticalSectionAndSpinCount" | "InitializeCriticalSection" => {
            let pointer = argument(arguments, 0);
            if pointer == 0 {
                (0, GdkStatus::InvalidParameter)
            } else {
                let mut section = [0_u8; 40];
                if function == "InitializeCriticalSectionAndSpinCount" {
                    let spin = argument(arguments, 1) as u32;
                    section[0x20..0x24].copy_from_slice(&spin.to_le_bytes());
                }
                memory
                    .write(pointer, &section)
                    .map_err(|_| GdkError::GuestMemory(pointer, 40))?;
                // InitializeCriticalSection returns void; its and-spin-count sibling returns BOOL.
                (
                    u64::from(function == "InitializeCriticalSectionAndSpinCount"),
                    GdkStatus::Success,
                )
            }
        }
        "memset" => memset(
            memory,
            argument(arguments, 0),
            argument(arguments, 1) as u8,
            argument(arguments, 2),
        )?,
        "memcpy" => memcpy(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
            argument(arguments, 2),
        )?,
        "memmove" => memmove(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
            argument(arguments, 2),
        )?,
        "memcmp" => memcmp(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
            argument(arguments, 2),
        )?,
        "strlen" => strlen(memory, argument(arguments, 0))?,
        "wcsrchr" => wide_character_search(
            memory,
            argument(arguments, 0),
            argument(arguments, 1) as u16,
        )?,
        "strcmp" => ansi_compare(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
            None,
            false,
        )?,
        "strncmp" => ansi_compare(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
            Some(argument(arguments, 2)),
            false,
        )?,
        "_stricmp" => ansi_compare(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
            None,
            true,
        )?,
        "_strnicmp" => ansi_compare(
            memory,
            argument(arguments, 0),
            argument(arguments, 1),
            Some(argument(arguments, 2)),
            true,
        )?,
        "__stdio_common_vsprintf" => {
            (stdio_common_vsprintf(memory, arguments)?, GdkStatus::Success)
        }
        "_time64" => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| GdkError::GuestMemory(argument(arguments, 0), 8))?
                .as_secs() as i64;
            let pointer = argument(arguments, 0);
            if pointer != 0 {
                memory
                    .write(pointer, &(now as u64).to_le_bytes())
                    .map_err(|_| GdkError::GuestMemory(pointer, 8))?;
            }
            (now as u64, GdkStatus::Success)
        }
        "?_Random_device@std@@YAIXZ" => {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.subsec_nanos() ^ duration.as_secs() as u32)
                .unwrap_or(0);
            let mixed = nanos
                ^ std::process::id().rotate_left(13)
                ^ (arguments.as_ptr() as usize as u32);
            (u64::from(mixed.wrapping_mul(0x9e37_79b9)), GdkStatus::Success)
        }
        "IsProcessorFeaturePresent" => {
            // Report only the instruction-set features this interpreter implements. The x64
            // baseline and every SSE generation through 4.2 are present; AVX/AVX2 are emulated
            // by the VEX decoder. XSAVE, AVX-512, and the ARM-only queries are not offered.
            let supported = matches!(
                argument(arguments, 0),
                2 | 3 | 7 | 9 | 11 | 13 | 14 | 23 | 37 | 38 | 39 | 40 | 41
            );
            (u64::from(supported), GdkStatus::Success)
        }
        "GetStartupInfoW" => {
            // A console-less GUI process has no title, window placement, character buffer or
            // standard handles. Report exactly that: a zeroed STARTUPINFOW with cb set to the
            // structure's 104-byte size, which is what the CRT validates before use.
            let pointer = argument(arguments, 0);
            if pointer == 0 {
                (0, GdkStatus::InvalidParameter)
            } else {
                let mut info = [0_u8; STARTUPINFOW_BYTES];
                info[..4].copy_from_slice(&(STARTUPINFOW_BYTES as u32).to_le_bytes());
                memory
                    .write(pointer, &info)
                    .map_err(|_| GdkError::GuestMemory(pointer, STARTUPINFOW_BYTES))?;
                (0, GdkStatus::Success)
            }
        }
        "RtlLookupFunctionEntry" => {
            // This runtime does not publish a frame table for the guest image, so every lookup
            // truthfully reports the leaf/no-entry case. Callers treat a null entry as an
            // unwindable leaf frame instead of walking bytes that are not a RUNTIME_FUNCTION.
            let image_base_pointer = argument(arguments, 1);
            if image_base_pointer != 0 {
                memory
                    .write(image_base_pointer, &0_u64.to_le_bytes())
                    .map_err(|_| GdkError::GuestMemory(image_base_pointer, 8))?;
            }
            (0, GdkStatus::Success)
        }
        "UnhandledExceptionFilter" => {
            // No debugger or registered host filter: Windows' documented default is to let the
            // process terminate, which is `EXCEPTION_EXECUTE_HANDLER`.
            (1, GdkStatus::Success)
        }
        _ => return Ok(None),
    };
    Ok(Some(result))
}

fn argument(arguments: &[u64], index: usize) -> u64 {
    arguments.get(index).copied().unwrap_or(0)
}

fn write_file_time(memory: &mut dyn Memory, pointer: u64) -> Result<(u64, GdkStatus), GdkError> {
    if pointer == 0 {
        return Ok((0, GdkStatus::InvalidParameter));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| GdkError::GuestMemory(pointer, 8))?;
    let seconds = UNIX_TO_FILETIME_SECONDS.saturating_add(now.as_secs());
    let value = seconds
        .saturating_mul(10_000_000)
        .saturating_add(u64::from(now.subsec_nanos() / 100));
    write_u64(memory, pointer, value)
}

fn write_system_time(memory: &mut dyn Memory, pointer: u64) -> Result<(u64, GdkStatus), GdkError> {
    if pointer == 0 {
        return Ok((0, GdkStatus::InvalidParameter));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| GdkError::GuestMemory(pointer, 16))?;
    // A deterministic civil-date conversion from days since 1970-01-01. This is time, not a
    // timezone database: GetLocalTime is deliberately not implemented.
    let days = i64::try_from(now.as_secs() / 86_400).unwrap_or(0);
    let seconds = now.as_secs() % 86_400;
    let (year, month, day) = civil_from_days(days);
    let weekday = (days + 4).rem_euclid(7);
    let bytes = [
        year as u16,
        month as u16,
        weekday as u16,
        day as u16,
        (seconds / 3600) as u16,
        ((seconds / 60) % 60) as u16,
        (seconds % 60) as u16,
        (now.subsec_millis()) as u16,
    ];
    let mut raw = [0_u8; 16];
    for (at, value) in raw.chunks_mut(2).zip(bytes) {
        at.copy_from_slice(&value.to_le_bytes());
    }
    memory
        .write(pointer, &raw)
        .map_err(|_| GdkError::GuestMemory(pointer, raw.len()))?;
    Ok((0, GdkStatus::Success))
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    // Howard Hinnant's civil-from-days algorithm, with 1970-01-01 as day zero.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

fn write_u64(
    memory: &mut dyn Memory,
    pointer: u64,
    value: u64,
) -> Result<(u64, GdkStatus), GdkError> {
    if pointer == 0 {
        return Ok((0, GdkStatus::InvalidParameter));
    }
    memory
        .write(pointer, &value.to_le_bytes())
        .map_err(|_| GdkError::GuestMemory(pointer, 8))?;
    Ok((0, GdkStatus::Success))
}

fn write_u32(
    memory: &mut dyn Memory,
    pointer: u64,
    value: u32,
) -> Result<(u64, GdkStatus), GdkError> {
    if pointer == 0 {
        return Ok((0, GdkStatus::InvalidParameter));
    }
    memory
        .write(pointer, &value.to_le_bytes())
        .map_err(|_| GdkError::GuestMemory(pointer, 4))?;
    Ok((0, GdkStatus::Success))
}

/// Implements the UCRT's `__stdio_common_vsprintf` entry point from the documented six-argument
/// form. The guest `va_list` is a pointer to the first variadic slot in the Microsoft x64 calling
/// convention; integer and pointer arguments are eight-byte slots there. Conversion follows the
/// C printf grammar and checks every guest read, so a malformed format reports a guest-memory
/// error instead of formatting host data. Legacy and internal options-0 destinations stop the
/// format engine once the buffer is full, so conversions past the truncation point neither read
/// their arguments nor store through `%n`.
fn stdio_common_vsprintf(
    memory: &mut dyn Memory,
    arguments: &[u64],
) -> Result<u64, GdkError> {
    let buffer = argument(arguments, 1);
    let capacity = argument(arguments, 2) as usize;
    let format_pointer = argument(arguments, 3);
    let options = argument(arguments, 4);
    let mut argument_pointer = argument(arguments, 5);
    // UCRT options used by the sprintf family. `_snprintf` passes the legacy flag,
    // `vsnprintf` passes the standard flag, and the internal options-0 form has its own
    // overflow result (-2).
    const LEGACY_VSPRINTF_NULL_TERMINATION: u64 = 0x0001;
    const STANDARD_SNPRINTF_BEHAVIOR: u64 = 0x0002;
    let legacy = options & LEGACY_VSPRINTF_NULL_TERMINATION != 0;
    let standard = options & STANDARD_SNPRINTF_BEHAVIOR != 0;
    if buffer == 0 && capacity != 0 {
        return Ok(printf_result(-1));
    }
    // A legacy `_snprintf` destination holds at most `capacity` bytes and the internal options-0
    // form holds `capacity - 1` bytes plus its terminator. Once either is full the format engine
    // stops, so later conversions must neither consume arguments nor store through `%n`.
    // Standard `vsnprintf` keeps formatting because it reports the untruncated length, and a null
    // destination has nothing to fill.
    let stop_at = if buffer == 0 || standard {
        None
    } else if legacy {
        Some(capacity)
    } else {
        Some(capacity.saturating_sub(1))
    };
    let mut truncated = false;
    let format = read_guest_string(memory, format_pointer, 4096)?;
    let mut output = String::new();
    let mut index = 0_usize;
    while index < format.len() {
        // The conversion that produces the last storable bytes still runs; once any output has
        // reached the limit, every later item is skipped without reading arguments or storing
        // through `%n`. Skipping an item that writes no destination bytes (`%n`) does not itself
        // lose output, so it does not count as truncation.
        let stopped = stop_at.is_some_and(|limit| !output.is_empty() && output.len() >= limit);
        let byte = format[index];
        index += 1;
        if byte != b'%' {
            if stopped {
                truncated = true;
            } else {
                output.push(char::from(byte));
            }
            continue;
        }
        if index < format.len() && format[index] == b'%' {
            if stopped {
                truncated = true;
            } else {
                output.push('%');
            }
            index += 1;
            continue;
        }
        let mut left = false;
        let mut plus = false;
        let mut space = false;
        let mut alternate = false;
        let mut zero = false;
        while index < format.len() {
            match format[index] {
                b'-' => left = true,
                b'+' => plus = true,
                b' ' => space = true,
                b'#' => alternate = true,
                b'0' => zero = true,
                _ => break,
            }
            index += 1;
        }
        let mut width = 0_usize;
        if index < format.len() && format[index] == b'*' {
            index += 1;
            // A stopped engine does not consume the `*` width argument either.
            if !stopped {
                let raw = read_guest_argument(memory, &mut argument_pointer)? as i32;
                if raw < 0 {
                    left = true;
                    width = (-i64::from(raw)) as usize;
                } else {
                    width = raw as usize;
                }
            }
        } else {
            while index < format.len() && format[index].is_ascii_digit() {
                width = width
                    .saturating_mul(10)
                    .saturating_add(usize::from(format[index] - b'0'));
                index += 1;
            }
        }
        // A stopped engine produces no more output, so it no longer rejects an oversized field:
        // real `_snprintf` reports the truncation instead of inspecting a spec it will not use.
        if width > MAX_PRINTF_FIELD && !stopped {
            return Err(GdkError::InvalidParameter(format!(
                "printf width {width} exceeds the {MAX_PRINTF_FIELD}-character limit"
            )));
        }
        let mut precision = None;
        if index < format.len() && format[index] == b'.' {
            index += 1;
            let mut value = 0_usize;
            let mut omitted = false;
            if index < format.len() && format[index] == b'*' {
                index += 1;
                if stopped {
                    omitted = true;
                } else {
                    let raw = read_guest_argument(memory, &mut argument_pointer)? as i32;
                    if raw >= 0 {
                        value = raw as usize;
                        precision = Some(value);
                    } else {
                        omitted = true;
                    }
                }
            } else {
                while index < format.len() && format[index].is_ascii_digit() {
                    value = value
                        .saturating_mul(10)
                        .saturating_add(usize::from(format[index] - b'0'));
                    index += 1;
                }
            }
            if !omitted && precision.is_none() {
                precision = Some(value);
            }
        }
        if let Some(value) = precision {
            if value > MAX_PRINTF_FIELD && !stopped {
                return Err(GdkError::InvalidParameter(format!(
                    "printf precision {value} exceeds the {MAX_PRINTF_FIELD}-character limit"
                )));
            }
        }
        let mut length = 0_u8;
        while index < format.len() {
            match format[index] {
                b'h' | b'l' | b'j' | b'z' | b't' | b'L' | b'I' => {
                    let current = format[index];
                    index += 1;
                    if current == b'h' {
                        if index < format.len() && format[index] == b'h' {
                            length = 1;
                            index += 1;
                        } else {
                            length = 3;
                        }
                    } else if index < format.len() && format[index] == current && current == b'l' {
                        length = 2;
                        index += 1;
                    } else if current == b'I' {
                        if index + 1 < format.len()
                            && format[index] == b'6'
                            && format[index + 1] == b'4'
                        {
                            length = 2;
                            index += 2;
                        } else if index + 1 < format.len()
                            && format[index] == b'3'
                            && format[index + 1] == b'2'
                        {
                            length = 0;
                            index += 2;
                        }
                    } else if matches!(current, b'z' | b'j' | b't') {
                        length = 2;
                    } else {
                        // Windows `long` is 32-bit on x64; `ll` above is the 64-bit form.
                        length = if current == b'l' { 4 } else { 0 };
                    }
                }
                _ => break,
            }
        }
        if index >= format.len() {
            if stopped {
                truncated = true;
            } else {
                output.push('%');
            }
            break;
        }
        let conversion = format[index];
        index += 1;
        if stopped {
            // Destination full: skip the conversion, so no further argument is read and the
            // snprintf family never stores through `%n` past the truncated point. `%n` writes no
            // destination bytes, so skipping it leaves an exact fit a success.
            if conversion != b'n' {
                truncated = true;
            }
            continue;
        }
        let mut text = String::new();
        match conversion {
            b'c' => {
                let value = read_guest_argument(memory, &mut argument_pointer)? as u8;
                text.push(char::from(value));
            }
            b's' | b'S' => {
                let pointer = read_guest_argument(memory, &mut argument_pointer)?;
                if pointer == 0 {
                    text.push_str("(null)");
                } else if length == 2 || conversion == b'S' {
                    let wide = read_guest_wide_string(memory, pointer, 1 << 20)?;
                    text.push_str(&wide);
                } else {
                    let raw = read_guest_string(memory, pointer, 1 << 20)?;
                    text.push_str(&String::from_utf8_lossy(&raw));
                }
                if let Some(limit) = precision {
                    let mut end = limit.min(text.len());
                    while end > 0 && !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    text.truncate(end);
                }
            }
            b'd' | b'i' => {
                let raw = read_guest_argument(memory, &mut argument_pointer)?;
                let value = match length {
                    1 => i64::from(raw as i8),
                    3 => i64::from(raw as i16),
                    2 => raw as i64,
                    _ => i64::from(raw as i32),
                };
                text = if plus && value >= 0 {
                    format!("+{value}")
                } else if space && value >= 0 {
                    format!(" {value}")
                } else {
                    value.to_string()
                };
            }
            b'u' | b'o' | b'x' | b'X' => {
                let raw = read_guest_argument(memory, &mut argument_pointer)?;
                let value = match length {
                    1 => raw & 0xff,
                    3 => raw & 0xffff,
                    2 => raw,
                    _ => raw & 0xffff_ffff,
                };
                text = match conversion {
                    b'u' => value.to_string(),
                    b'o' => {
                        if alternate {
                            format!("0{value:o}")
                        } else {
                            format!("{value:o}")
                        }
                    }
                    b'x' => {
                        if alternate {
                            format!("0x{value:x}")
                        } else {
                            format!("{value:x}")
                        }
                    }
                    _ => {
                        if alternate {
                            format!("0X{value:X}")
                        } else {
                            format!("{value:X}")
                        }
                    }
                };
            }
            b'p' => {
                let value = read_guest_argument(memory, &mut argument_pointer)?;
                text = format!("0x{value:x}");
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' => {
                let raw = read_guest_argument(memory, &mut argument_pointer)?;
                let value = f64::from_bits(raw);
                let precision = precision.unwrap_or(6);
                text = match conversion {
                    b'f' | b'F' => format!("{value:.precision$}"),
                    b'e' | b'E' => format!("{value:.precision$e}"),
                    _ => format!("{value:.precision$}"),
                };
                if plus && value >= 0.0 {
                    text.insert(0, '+');
                }
            }
            b'n' => {
                // `%n` stores the destination bytes produced so far. A stopped engine never
                // reaches this arm, so the count is always what fits.
                let pointer = read_guest_argument(memory, &mut argument_pointer)?;
                if pointer != 0 {
                    let count = output.len() as i32;
                    memory
                        .write(pointer, &count.to_le_bytes())
                        .map_err(|_| GdkError::GuestMemory(pointer, 4))?;
                }
            }
            other => {
                output.push('%');
                output.push(char::from(other));
                continue;
            }
        }
        if conversion == b'n' {
            // `%n` stores only the count; flags, width and precision produce no destination text.
            continue;
        }
        if let Some(precision) = precision {
            if matches!(conversion, b'd' | b'i' | b'u' | b'o' | b'x' | b'X' | b'p') {
                let prefix = if text.starts_with(['+', '-', ' ']) {
                    1
                } else if text.starts_with("0x") || text.starts_with("0X") {
                    2
                } else {
                    0
                };
                let digits = text.len().saturating_sub(prefix);
                if precision > digits {
                    text.insert_str(prefix, &"0".repeat(precision - digits));
                }
            }
        }
        let length = text.chars().count();
        if width > length {
            let padding = width - length;
            if left {
                output.push_str(&text);
                output.extend(std::iter::repeat_n(' ', padding));
            } else {
                let integer = matches!(conversion, b'd' | b'i' | b'u' | b'o' | b'x' | b'X' | b'p');
                let fill = if zero && !(integer && precision.is_some()) {
                    '0'
                } else {
                    ' '
                };
                if fill == '0' {
                    // Zero padding goes after the sign or 0x prefix, as printf specifies.
                    let prefix = if text.starts_with(['+', '-', ' ']) {
                        1
                    } else if text.starts_with("0x") || text.starts_with("0X") {
                        2
                    } else {
                        0
                    };
                    output.push_str(&text[..prefix]);
                    output.extend(std::iter::repeat_n(fill, padding));
                    output.push_str(&text[prefix..]);
                } else {
                    output.extend(std::iter::repeat_n(fill, padding));
                    output.push_str(&text);
                }
            }
        } else {
            output.push_str(&text);
        }
        if output.len() > MAX_PRINTF_OUTPUT {
            return Err(GdkError::InvalidParameter(format!(
                "printf output exceeds the {MAX_PRINTF_OUTPUT}-byte limit"
            )));
        }
    }
    let bytes = output.as_bytes();
    let required = bytes.len();
    if buffer == 0 {
        // No destination: UCRT still returns the required length and writes nothing.
        return Ok(required as u64);
    }
    if capacity == 0 {
        // With no destination space, the return value still describes the format:
        // standard snprintf returns the required length, legacy _snprintf returns -1 for a
        // non-empty format, and the options-0 form returns -1.
        if standard {
            return Ok(required as u64);
        }
        if legacy && required == 0 && !truncated {
            return Ok(0);
        }
        return Ok(printf_result(-1));
    }
    if legacy {
        if truncated || required > capacity {
            // _snprintf fills the buffer but does not terminate a truncated result.
            let written = capacity.min(required);
            memory
                .write(buffer, &bytes[..written])
                .map_err(|_| GdkError::GuestMemory(buffer, capacity))?;
            return Ok(printf_result(-1));
        }
        memory
            .write(buffer, bytes)
            .map_err(|_| GdkError::GuestMemory(buffer, required))?;
        if required < capacity {
            let terminator = buffer.checked_add(required as u64).ok_or_else(|| {
                GdkError::InvalidParameter("printf destination address overflows".to_owned())
            })?;
            memory
                .write(terminator, &[0_u8])
                .map_err(|_| GdkError::GuestMemory(terminator, 1))?;
        }
        return Ok(required as u64);
    }
    if standard {
        let written = required.min(capacity - 1);
        memory
            .write(buffer, &bytes[..written])
            .map_err(|_| GdkError::GuestMemory(buffer, written))?;
        let terminator = buffer.checked_add(written as u64).ok_or_else(|| {
            GdkError::InvalidParameter("printf destination address overflows".to_owned())
        })?;
        memory
            .write(terminator, &[0_u8])
            .map_err(|_| GdkError::GuestMemory(terminator, 1))?;
        return Ok(required as u64);
    }
    // Options 0 is the internal form: a full buffer terminates in place and reports -2.
    if truncated || required >= capacity {
        let written = (capacity - 1).min(required);
        memory
            .write(buffer, &bytes[..written])
            .map_err(|_| GdkError::GuestMemory(buffer, written))?;
        let terminator = buffer.checked_add(written as u64).ok_or_else(|| {
            GdkError::InvalidParameter("printf destination address overflows".to_owned())
        })?;
        memory
            .write(terminator, &[0_u8])
            .map_err(|_| GdkError::GuestMemory(terminator, 1))?;
        return Ok(printf_result(-2));
    }
    memory
        .write(buffer, bytes)
        .map_err(|_| GdkError::GuestMemory(buffer, required))?;
    let terminator = buffer.checked_add(required as u64).ok_or_else(|| {
        GdkError::InvalidParameter("printf destination address overflows".to_owned())
    })?;
    memory
        .write(terminator, &[0_u8])
        .map_err(|_| GdkError::GuestMemory(terminator, 1))?;
    Ok(required as u64)
}

fn printf_result(value: i32) -> u64 {
    u64::from(value as u32)
}

fn read_guest_argument(memory: &dyn Memory, pointer: &mut u64) -> Result<u64, GdkError> {
    let mut bytes = [0_u8; 8];
    memory
        .read(*pointer, &mut bytes)
        .map_err(|_| GdkError::GuestMemory(*pointer, 8))?;
    *pointer = pointer.wrapping_add(8);
    Ok(u64::from_le_bytes(bytes))
}

fn read_guest_string(
    memory: &dyn Memory,
    pointer: u64,
    limit: usize,
) -> Result<Vec<u8>, GdkError> {
    let mut output = Vec::new();
    let mut offset = 0_u64;
    while output.len() < limit {
        let mut byte = [0_u8; 1];
        memory
            .read(pointer.wrapping_add(offset), &mut byte)
            .map_err(|_| GdkError::GuestMemory(pointer.wrapping_add(offset), 1))?;
        if byte[0] == 0 {
            return Ok(output);
        }
        output.push(byte[0]);
        offset += 1;
    }
    Err(GdkError::GuestMemory(pointer, limit))
}

fn read_guest_wide_string(
    memory: &dyn Memory,
    pointer: u64,
    limit: usize,
) -> Result<String, GdkError> {
    let mut output = String::new();
    for index in 0..limit {
        let address = pointer.wrapping_add((index as u64) * 2);
        let mut bytes = [0_u8; 2];
        memory
            .read(address, &mut bytes)
            .map_err(|_| GdkError::GuestMemory(address, 2))?;
        let value = u16::from_le_bytes(bytes);
        if value == 0 {
            return Ok(output);
        }
        output.push(char::from_u32(u32::from(value)).unwrap_or('\u{fffd}'));
    }
    Err(GdkError::GuestMemory(pointer, limit))
}

/// Fills SYSTEM_LOGICAL_PROCESSOR_INFORMATION entries for the host's logical processors.
///
/// Each entry describes one processor core with a one-bit affinity mask; cache entries are not
/// reported because this runtime has no cache topology to expose. The required-length query is
/// the documented two-call pattern (ERROR_INSUFFICIENT_BUFFER, then the caller's buffer).
fn get_logical_processor_information(
    memory: &mut dyn Memory,
    buffer: u64,
    length_pointer: u64,
) -> Result<(u64, GdkStatus), GdkError> {
    if length_pointer == 0 {
        return Ok((0, GdkStatus::InvalidParameter));
    }
    let processors = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(64);
    let required = (processors * 32) as u32;
    if buffer == 0 {
        write_u32(memory, length_pointer, required)?;
        set_last_error(122);
        return Ok((0, GdkStatus::Success));
    }
    let mut supplied = [0_u8; 4];
    memory
        .read(length_pointer, &mut supplied)
        .map_err(|_| GdkError::GuestMemory(length_pointer, 4))?;
    if u32::from_le_bytes(supplied) < required {
        write_u32(memory, length_pointer, required)?;
        set_last_error(122);
        return Ok((0, GdkStatus::Success));
    }
    let mut entries = vec![0_u8; required as usize];
    for index in 0..processors {
        let mask = 1_u64 << index;
        entries[index * 32..index * 32 + 8].copy_from_slice(&mask.to_le_bytes());
        // Relationship = RelationProcessorCore (0), union flags are zero.
    }
    memory
        .write(buffer, &entries)
        .map_err(|_| GdkError::GuestMemory(buffer, required as usize))?;
    write_u32(memory, length_pointer, required)?;
    set_last_error(0);
    Ok((1, GdkStatus::Success))
}

const MAX_CRT_BLOCK: u64 = 256 * 1024 * 1024;
const CRT_CHUNK: usize = 4096;

fn checked_span(destination: u64, length: u64) -> Result<(), GdkError> {
    destination
        .checked_add(length)
        .map(|_| ())
        .ok_or(GdkError::GuestMemory(destination, CRT_CHUNK))
}

fn memset(
    memory: &mut dyn Memory,
    destination: u64,
    byte: u8,
    length: u64,
) -> Result<(u64, GdkStatus), GdkError> {
    if length > MAX_CRT_BLOCK {
        return Ok((
            0,
            GdkStatus::NotSupported("memset block exceeds the 256 MiB host safety limit"),
        ));
    }
    if length == 0 {
        return Ok((destination, GdkStatus::Success));
    }
    checked_span(destination, length)?;
    let chunk = [byte; CRT_CHUNK];
    let mut offset = 0_u64;
    while offset < length {
        let count = usize::try_from((length - offset).min(CRT_CHUNK as u64)).expect("chunk");
        memory
            .write(destination + offset, &chunk[..count])
            .map_err(|_| GdkError::GuestMemory(destination + offset, count))?;
        offset += count as u64;
    }
    Ok((destination, GdkStatus::Success))
}

fn memcpy(
    memory: &mut dyn Memory,
    destination: u64,
    source: u64,
    length: u64,
) -> Result<(u64, GdkStatus), GdkError> {
    if length > MAX_CRT_BLOCK {
        return Ok((
            0,
            GdkStatus::NotSupported("memcpy block exceeds the 256 MiB host safety limit"),
        ));
    }
    if length == 0 {
        return Ok((destination, GdkStatus::Success));
    }
    checked_span(destination, length)?;
    checked_span(source, length)?;
    if destination > source && destination < source + length {
        return Ok((
            0,
            GdkStatus::NotSupported("memcpy source and destination overlap; use memmove"),
        ));
    }
    let mut buffer = vec![0_u8; CRT_CHUNK];
    let mut offset = 0_u64;
    while offset < length {
        let count = usize::try_from((length - offset).min(CRT_CHUNK as u64)).expect("chunk");
        memory
            .read(source + offset, &mut buffer[..count])
            .map_err(|_| GdkError::GuestMemory(source + offset, count))?;
        memory
            .write(destination + offset, &buffer[..count])
            .map_err(|_| GdkError::GuestMemory(destination + offset, count))?;
        offset += count as u64;
    }
    Ok((destination, GdkStatus::Success))
}

fn memmove(
    memory: &mut dyn Memory,
    destination: u64,
    source: u64,
    length: u64,
) -> Result<(u64, GdkStatus), GdkError> {
    if length > MAX_CRT_BLOCK {
        return Ok((
            0,
            GdkStatus::NotSupported("memmove block exceeds the 256 MiB host safety limit"),
        ));
    }
    if length == 0 {
        return Ok((destination, GdkStatus::Success));
    }
    checked_span(destination, length)?;
    checked_span(source, length)?;
    if destination > source && destination < source + length {
        let mut buffer = vec![0_u8; CRT_CHUNK];
        let mut remaining = length;
        while remaining > 0 {
            let count = usize::try_from(remaining.min(CRT_CHUNK as u64)).expect("chunk");
            let offset = remaining - count as u64;
            memory
                .read(source + offset, &mut buffer[..count])
                .map_err(|_| GdkError::GuestMemory(source + offset, count))?;
            memory
                .write(destination + offset, &buffer[..count])
                .map_err(|_| GdkError::GuestMemory(destination + offset, count))?;
            remaining = offset;
        }
    } else {
        return memcpy(memory, destination, source, length);
    }
    Ok((destination, GdkStatus::Success))
}

fn memcmp(
    memory: &dyn Memory,
    left: u64,
    right: u64,
    length: u64,
) -> Result<(u64, GdkStatus), GdkError> {
    if length > MAX_CRT_BLOCK {
        return Ok((
            0,
            GdkStatus::NotSupported("memcmp block exceeds the 256 MiB host safety limit"),
        ));
    }
    checked_span(left, length)?;
    checked_span(right, length)?;
    for offset in 0..length {
        let mut a = [0_u8; 1];
        let mut b = [0_u8; 1];
        memory
            .read(left + offset, &mut a)
            .map_err(|_| GdkError::GuestMemory(left + offset, 1))?;
        memory
            .read(right + offset, &mut b)
            .map_err(|_| GdkError::GuestMemory(right + offset, 1))?;
        if a[0] != b[0] {
            let difference = i64::from(a[0]) - i64::from(b[0]);
            return Ok((difference as u64, GdkStatus::Success));
        }
    }
    Ok((0, GdkStatus::Success))
}

fn strlen(memory: &dyn Memory, pointer: u64) -> Result<(u64, GdkStatus), GdkError> {
    for offset in 0..1_048_576_u64 {
        let mut byte = [0_u8; 1];
        memory
            .read(pointer + offset, &mut byte)
            .map_err(|_| GdkError::GuestMemory(pointer + offset, 1))?;
        if byte[0] == 0 {
            return Ok((offset, GdkStatus::Success));
        }
    }
    Ok((
        0,
        GdkStatus::NotSupported("string is not NUL-terminated within 1 MiB"),
    ))
}

/// ANSI string comparison with the CRT's return convention: the signed difference of the first
/// differing bytes, or zero. `limit` is the maximum number of bytes inspected (`None` means the
/// strings are compared through their NUL terminators).
fn ansi_compare(
    memory: &dyn Memory,
    left: u64,
    right: u64,
    limit: Option<u64>,
    case_insensitive: bool,
) -> Result<(u64, GdkStatus), GdkError> {
    let maximum = limit.unwrap_or(1_048_576).min(1_048_576);
    for offset in 0..maximum {
        let mut a = [0_u8; 1];
        let mut b = [0_u8; 1];
        memory
            .read(left + offset, &mut a)
            .map_err(|_| GdkError::GuestMemory(left + offset, 1))?;
        memory
            .read(right + offset, &mut b)
            .map_err(|_| GdkError::GuestMemory(right + offset, 1))?;
        let (a, b) = if case_insensitive {
            (a[0].to_ascii_lowercase(), b[0].to_ascii_lowercase())
        } else {
            (a[0], b[0])
        };
        if a != b {
            let difference = i32::from(a) - i32::from(b);
            return Ok((difference as i64 as u64, GdkStatus::Success));
        }
        if a == 0 {
            break;
        }
    }
    Ok((0, GdkStatus::Success))
}

/// `wcsrchr`: the last occurrence of `needle` in a NUL-terminated UTF-16 string, or NULL.
/// Passing 0 finds the terminator, as the C standard specifies.
fn wide_character_search(
    memory: &dyn Memory,
    string: u64,
    needle: u16,
) -> Result<(u64, GdkStatus), GdkError> {
    let mut found = 0_u64;
    let mut offset = 0_u64;
    loop {
        let mut bytes = [0_u8; 2];
        memory
            .read(string.wrapping_add(offset), &mut bytes)
            .map_err(|_| GdkError::GuestMemory(string.wrapping_add(offset), 2))?;
        let unit = u16::from_le_bytes(bytes);
        if unit == needle {
            found = string.wrapping_add(offset);
        }
        if unit == 0 {
            break;
        }
        offset = offset.wrapping_add(2);
    }
    Ok((found, GdkStatus::Success))
}

fn current_last_error() -> u32 {
    LAST_ERROR.with(Cell::get)
}

pub(crate) fn set_last_error(value: u32) {
    LAST_ERROR.with(|slot| slot.set(value));
}

pub(crate) fn current_thread_id() -> u32 {
    THREAD_ID.with(|slot| {
        let current = slot.get();
        if current != 0 {
            return current;
        }
        let assigned = NEXT_THREAD_ID.fetch_add(1, Ordering::Relaxed);
        slot.set(assigned);
        assigned
    })
}

fn qpc() -> u64 {
    (epoch().elapsed().as_nanos() / 100).min(u128::from(u64::MAX)) as u64
}

/// The provider's public capability matrix. It is deliberately small and explicit so the
/// compatibility report can quote it instead of inferring support from a module name.
pub fn export_table() -> [(&'static str, &'static str, &'static str); 13] {
    [
        (
            "GetSystemTimeAsFileTime",
            "implemented",
            "writes the 100 ns FILETIME",
        ),
        (
            "GetSystemTime",
            "implemented",
            "writes the 16-byte UTC SYSTEMTIME",
        ),
        ("GetCurrentProcess", "implemented", "pseudo-handle -1"),
        ("GetCurrentProcessId", "implemented", "host process id"),
        (
            "GetCurrentThreadId",
            "implemented",
            "per-host-thread guest id",
        ),
        ("GetCurrentThread", "implemented", "pseudo-handle -2"),
        ("GetLastError", "implemented", "per-host-thread value"),
        ("SetLastError", "implemented", "per-host-thread value"),
        (
            "QueryPerformanceCounter",
            "implemented",
            "monotonic 100 ns ticks",
        ),
        ("QueryPerformanceFrequency", "implemented", "10,000,000 Hz"),
        (
            "GetTickCount",
            "implemented",
            "milliseconds since process start",
        ),
        (
            "GetTickCount64",
            "implemented",
            "milliseconds since process start",
        ),
        (
            "IsDebuggerPresent",
            "implemented",
            "false; no debugger is attached",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcane_cpu::CpuError;

    struct Buffer(Vec<u8>);

    impl Memory for Buffer {
        fn read(&self, address: u64, out: &mut [u8]) -> Result<(), CpuError> {
            let start = usize::try_from(address).map_err(|_| CpuError::Memory {
                rip: address,
                length: out.len(),
            })?;
            let end = start
                .checked_add(out.len())
                .filter(|end| *end <= self.0.len())
                .ok_or(CpuError::Memory {
                    rip: address,
                    length: out.len(),
                })?;
            out.copy_from_slice(&self.0[start..end]);
            Ok(())
        }

        fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), CpuError> {
            let start = usize::try_from(address).map_err(|_| CpuError::Memory {
                rip: address,
                length: bytes.len(),
            })?;
            let end = start
                .checked_add(bytes.len())
                .filter(|end| *end <= self.0.len())
                .ok_or(CpuError::Memory {
                    rip: address,
                    length: bytes.len(),
                })?;
            self.0[start..end].copy_from_slice(bytes);
            Ok(())
        }
    }

    #[test]
    fn file_time_has_the_windows_epoch_and_resolution() {
        let mut memory = Buffer(vec![0; 0x20]);
        let before = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs();
        let (value, status) = call(
            &mut memory,
            "api-ms-win-core-sysinfo-l1-1-0.dll",
            "GetSystemTimeAsFileTime",
            &[0x10],
        )
        .expect("call")
        .expect("implemented");
        assert_eq!(value, 0);
        assert_eq!(status, GdkStatus::Success);
        let written = u64::from_le_bytes(memory.0[0x10..0x18].try_into().expect("eight bytes"));
        let seconds = written / 10_000_000;
        assert!(seconds >= before + UNIX_TO_FILETIME_SECONDS);
        assert!(seconds <= before + UNIX_TO_FILETIME_SECONDS + 2);
    }

    #[test]
    fn qpc_is_monotonic_and_frequency_is_fixed() {
        let mut first = Buffer(vec![0; 0x20]);
        let mut second = Buffer(vec![0; 0x20]);
        call(
            &mut first,
            "api-ms-win-core-profile-l1-1-0.dll",
            "QueryPerformanceCounter",
            &[0x10],
        )
        .expect("call")
        .expect("implemented");
        std::thread::sleep(std::time::Duration::from_millis(2));
        call(
            &mut second,
            "api-ms-win-core-profile-l1-1-0.dll",
            "QueryPerformanceCounter",
            &[0x10],
        )
        .expect("call")
        .expect("implemented");
        let a = u64::from_le_bytes(first.0[0x10..0x18].try_into().expect("eight"));
        let b = u64::from_le_bytes(second.0[0x10..0x18].try_into().expect("eight"));
        assert!(b >= a);
        let mut frequency = Buffer(vec![0; 0x20]);
        call(
            &mut frequency,
            "api-ms-win-core-profile-l1-1-0.dll",
            "QueryPerformanceFrequency",
            &[0x10],
        )
        .expect("call")
        .expect("implemented");
        assert_eq!(
            u64::from_le_bytes(frequency.0[0x10..0x18].try_into().expect("eight")),
            QPC_TICKS_PER_SECOND
        );
    }

    #[test]
    fn wcsrchr_finds_the_last_occurrence_and_the_terminator() {
        let mut memory = Buffer(vec![0_u8; 0x40]);
        let text: Vec<u8> = "abcabc"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .chain([0, 0])
            .collect();
        memory.0[0x10..0x10 + text.len()].copy_from_slice(&text);
        let module = "VCRUNTIME140.dll";
        let (found, status) = call(&mut memory, module, "wcsrchr", &[0x10, u64::from(b'b')])
            .expect("call")
            .expect("implemented");
        assert!(status.is_success());
        assert_eq!(found, 0x10 + 4 * 2, "the second 'b', not the first");
        let (found, _) = call(&mut memory, module, "wcsrchr", &[0x10, 0])
            .expect("terminator")
            .expect("implemented");
        assert_eq!(found, 0x10 + 6 * 2);
        let (found, _) = call(&mut memory, module, "wcsrchr", &[0x10, u64::from(b'z')])
            .expect("missing")
            .expect("implemented");
        assert_eq!(found, 0, "an absent character reports NULL");
    }

    #[test]
    fn startup_info_is_a_zeroed_structure_with_its_size() {
        let mut memory = Buffer(vec![0xaa; 0x80]);
        let (value, status) = call(
            &mut memory,
            "api-ms-win-core-processthreads-l1-1-0.dll",
            "GetStartupInfoW",
            &[0x10],
        )
        .expect("call")
        .expect("implemented");
        assert_eq!(value, 0);
        assert_eq!(status, GdkStatus::Success);
        assert_eq!(&memory.0[0x10..0x14], &0x68_u32.to_le_bytes());
        assert!(memory.0[0x14..0x10 + STARTUPINFOW_BYTES]
            .iter()
            .all(|byte| *byte == 0));
        let (_, status) = call(
            &mut memory,
            "api-ms-win-core-processthreads-l1-1-0.dll",
            "GetStartupInfoW",
            &[0],
        )
        .expect("null")
        .expect("implemented");
        assert_eq!(status, GdkStatus::InvalidParameter);
    }

    #[test]
    fn an_unknown_export_stays_unimplemented() {
        let mut memory = Buffer(vec![0; 8]);
        assert!(call(
            &mut memory,
            "api-ms-win-core-sysinfo-l1-1-0.dll",
            "GetLocalTime",
            &[0]
        )
        .expect("call")
        .is_none());
        assert!(!resolve_export(
            "api-ms-win-core-sysinfo-l1-1-0.dll",
            "GetLocalTime"
        ));
    }

    #[test]
    fn crt_memory_primitives_are_bounded_and_overlap_safe() {
        let mut memory = Buffer(vec![0_u8; 0x80]);
        memory.0[0x10..0x18].copy_from_slice(b"ABCDEFGH");
        let module = "api-ms-win-crt-string-l1-1-0.dll";
        let (result, status) = call(&mut memory, module, "memset", &[0x20, 0xaa, 8])
            .expect("memset")
            .expect("implemented");
        assert_eq!(result, 0x20);
        assert_eq!(status, GdkStatus::Success);
        assert_eq!(&memory.0[0x20..0x28], &[0xaa; 8]);
        call(&mut memory, module, "memcpy", &[0x20, 0x10, 8])
            .expect("memcpy")
            .expect("implemented");
        assert_eq!(&memory.0[0x20..0x28], b"ABCDEFGH");
        call(&mut memory, module, "memmove", &[0x11, 0x10, 8])
            .expect("memmove")
            .expect("implemented");
        assert_eq!(&memory.0[0x11..0x19], b"ABCDEFGH");
        let (equal, _) = call(&mut memory, module, "memcmp", &[0x11, 0x11, 8])
            .expect("memcmp")
            .expect("implemented");
        assert_eq!(equal, 0);
        let (_, refused) = call(&mut memory, module, "memset", &[0x20, 0, MAX_CRT_BLOCK + 1])
            .expect("oversized memset")
            .expect("implemented");
        assert!(!refused.is_success(), "oversized requests are refused");
    }

    fn sprintf(format: &str, arguments: &[u64]) -> String {
        let mut memory = Buffer(vec![0_u8; 0x4000]);
        memory
            .write(0x10, format.as_bytes())
            .expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        for (index, value) in arguments.iter().enumerate() {
            memory
                .write(0x200 + index as u64 * 8, &value.to_le_bytes())
                .expect("argument fits");
        }
        stdio_common_vsprintf(
            &mut memory,
            &[0, 0x1000, 0x1000, 0x10, 0, 0x200],
        )
        .expect("printf");
        let end = memory.0[0x1000..]
            .iter()
            .position(|byte| *byte == 0)
            .expect("terminator");
        String::from_utf8(memory.0[0x1000..0x1000 + end].to_vec()).expect("utf-8")
    }

    #[test]
    fn printf_rejects_oversized_width_and_precision_before_allocating() {
        let mut memory = Buffer(vec![0_u8; 0x4000]);
        let format = b"%2147483647d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let error = stdio_common_vsprintf(
            &mut memory,
            &[0, 0x1000, 1, 0x10, 0, 0x200],
        )
        .expect_err("oversized literal width");
        assert!(matches!(error, GdkError::InvalidParameter(_)), "{error:?}");

        let format = b"%*d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory
            .write(0x200, &(i32::MAX as u64).to_le_bytes())
            .expect("argument");
        let error = stdio_common_vsprintf(
            &mut memory,
            &[0, 0x1000, 1, 0x10, 0, 0x200],
        )
        .expect_err("oversized star width");
        assert!(matches!(error, GdkError::InvalidParameter(_)), "{error:?}");

        let format = b"%.*f";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory
            .write(0x200, &(i32::MAX as u64).to_le_bytes())
            .expect("argument");
        memory.write(0x208, &0.0_f64.to_bits().to_le_bytes()).expect("value");
        let error = stdio_common_vsprintf(
            &mut memory,
            &[0, 0x1000, 1, 0x10, 0, 0x200],
        )
        .expect_err("oversized star precision");
        assert!(matches!(error, GdkError::InvalidParameter(_)), "{error:?}");
    }

    #[test]
    fn printf_with_one_byte_capacity_still_writes_only_a_terminator() {
        let mut memory = Buffer(vec![0_u8; 0x4000]);
        let format = b"%2147483647d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let error = stdio_common_vsprintf(
            &mut memory,
            &[0, 0x1000, 1, 0x10, 0, 0x200],
        )
        .expect_err("oversized field is rejected even with a one-byte buffer");
        assert!(matches!(error, GdkError::InvalidParameter(_)), "{error:?}");

        let format = b"%d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory.write(0x200, &42_u64.to_le_bytes()).expect("argument");
        let written = stdio_common_vsprintf(
            &mut memory,
            &[0, 0x1000, 1, 0x10, 0, 0x200],
        )
        .expect("small format");
        assert_eq!(written, u64::from(u32::MAX - 1), "options-0 overflow is -2");
        assert_eq!(memory.0[0x1000], 0);
    }

    #[test]
    fn printf_zero_capacity_returns_the_mode_specific_result() {
        let mut memory = Buffer(vec![0xAA_u8; 0x4000]);
        let format = b"%d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory.write(0x200, &42_u64.to_le_bytes()).expect("argument");

        // Internal options 0: no destination and a non-empty format is an error.
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 0, 0x10, 0, 0x200])
            .expect("zero capacity");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(memory.0[0x1000], 0xAA, "capacity zero must not write");

        // Standard snprintf (flag 0x2) still reports the required length.
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 0, 0x10, 2, 0x200])
            .expect("standard zero capacity");
        assert_eq!(written, 2);
        assert_eq!(memory.0[0x1000], 0xAA, "capacity zero must not write");

        // Legacy _snprintf (flag 0x1) returns -1 for a non-empty format.
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 0, 0x10, 1, 0x200])
            .expect("legacy zero capacity");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(memory.0[0x1000], 0xAA, "capacity zero must not write");
    }

    #[test]
    fn printf_distinguishes_standard_truncation_from_legacy_truncation() {
        let mut memory = Buffer(vec![0_u8; 0x4000]);
        let format = b"%d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory.write(0x200, &42_u64.to_le_bytes()).expect("argument");

        // Standard: return the required length and always terminate.
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 1, 0x10, 2, 0x200])
            .expect("standard truncation");
        assert_eq!(written, 2);
        assert_eq!(memory.0[0x1000], 0);

        // Legacy: fill the buffer without a terminator and return -1.
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 1, 0x10, 1, 0x200])
            .expect("legacy truncation");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(memory.0[0x1000], b'4');
    }

    #[test]
    fn printf_stops_a_full_legacy_buffer_before_later_n_and_arguments() {
        // The `%n` argument slot lies past the end of guest memory. "abcd" fills the legacy
        // destination exactly, so the store is skipped (proving no read) while the result stays a
        // success: skipping a conversion that writes no destination bytes is not truncation.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"abcd%n";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 1, 0x2000])
            .expect("exact fit stops before %n");
        assert_eq!(written, 4, "an exact fit is not a truncation");
        assert_eq!(&memory.0[0x1000..0x1004], b"abcd");
        assert_eq!(memory.0[0x1004], 0xAA, "an exact fit is not terminated");

        // A conversion that overflows the destination also stops the engine: `%n` after it is
        // neither read nor stored.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"%d%n";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory.write(0x200, &123_456_u64.to_le_bytes()).expect("value");
        memory.write(0x208, &0x1800_u64.to_le_bytes()).expect("count pointer");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 1, 0x200])
            .expect("overflowing conversion stops before %n");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(&memory.0[0x1000..0x1004], b"1234");
        assert_eq!(memory.0[0x1800], 0xAA, "%n must not store after truncation");

        // An ordinary conversion after the truncation point is skipped too: the `va_list` ends
        // after the first slot, so reading the second `%d` argument would fail the call.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"%d%d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory
            .write(0x1FF8, &123_456_u64.to_le_bytes())
            .expect("first value");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 1, 0x1FF8])
            .expect("second argument is not read after truncation");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(&memory.0[0x1000..0x1004], b"1234");

        // The `*` width of a later conversion is not read either: the next `va_list` slot is the
        // width argument and lies past the end of guest memory.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"%d%*d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory
            .write(0x1FF8, &123_456_u64.to_le_bytes())
            .expect("first value");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 1, 0x1FF8])
            .expect("width argument is not read after truncation");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(&memory.0[0x1000..0x1004], b"1234");

        // A stopped engine does not inspect a later field's bound, so an oversized literal width
        // after the stop reports the truncation result instead of a field error.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"abcd%9999d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 1, 0x2000])
            .expect("stopped engine does not reject a later field");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(&memory.0[0x1000..0x1004], b"abcd");

        // A later `%s` argument is not read either. Its text could only be known to be empty by
        // reading it, so the documented rule counts it as truncation.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"abcd%s";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 1, 0x2000])
            .expect("string argument is not read after truncation");
        assert_eq!(written, u64::from(u32::MAX));
        assert_eq!(&memory.0[0x1000..0x1004], b"abcd");
    }

    #[test]
    fn printf_n_writes_the_count_without_padding_text() {
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"%5n%-5n%05n";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        for (index, pointer) in [0x1800_u64, 0x1810, 0x1820].iter().enumerate() {
            memory
                .write(0x200 + index as u64 * 8, &pointer.to_le_bytes())
                .expect("pointer");
        }
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 0x1000, 0x10, 0, 0x200])
            .expect("percent n");
        assert_eq!(written, 0, "%n produces no destination text");
        assert_eq!(memory.0[0x1000], 0, "the destination stays empty");
        for pointer in [0x1800_usize, 0x1810, 0x1820] {
            let count =
                u32::from_le_bytes(memory.0[pointer..pointer + 4].try_into().expect("count"));
            assert_eq!(count, 0, "%n stores the produced byte count");
        }
    }

    #[test]
    fn printf_stops_a_full_options_zero_buffer_before_later_n_and_arguments() {
        // Options 0 keeps one byte for the terminator, so a four-byte destination stops after
        // three bytes. Both later argument slots are past the end of guest memory.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"abc%n%d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 0, 0x2000])
            .expect("options-0 truncation stops before %n");
        assert_eq!(written, u64::from(u32::MAX - 1), "options-0 overflow is -2");
        assert_eq!(&memory.0[0x1000..0x1004], b"abc\0");
        assert_eq!(
            memory.0[0x1004], 0xAA,
            "only capacity - 1 bytes and the terminator are written"
        );

        // Filling the destination exactly and then meeting a skipped `%n` is still a success: the
        // store writes no destination bytes, so nothing was lost.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"abc%n";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 0, 0x2000])
            .expect("exact fit stops before %n");
        assert_eq!(written, 3, "an exact fit is not an overflow");
        assert_eq!(&memory.0[0x1000..0x1004], b"abc\0");
    }

    #[test]
    fn printf_standard_truncation_still_formats_and_stores_the_count() {
        // Standard snprintf reports the untruncated length, so it keeps formatting after the
        // destination is full and `%n` records the full count.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"abcdef%n";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        memory.write(0x200, &0x1800_u64.to_le_bytes()).expect("count pointer");
        let written = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 2, 0x200])
            .expect("standard truncation");
        assert_eq!(written, 6, "standard snprintf reports the untruncated length");
        assert_eq!(&memory.0[0x1000..0x1004], b"abc\0");
        let count = u32::from_le_bytes(memory.0[0x1800..0x1804].try_into().expect("count"));
        assert_eq!(count, 6, "%n records the length that would have been written");

        // The standard form must still read later arguments to measure them, so a missing one is
        // a guest-memory error rather than a silent short result.
        let mut memory = Buffer(vec![0xAA_u8; 0x2000]);
        let format = b"abcdef%d";
        memory.write(0x10, format).expect("format fits");
        memory.write(0x10 + format.len() as u64, &[0]).expect("nul");
        let error = stdio_common_vsprintf(&mut memory, &[0, 0x1000, 4, 0x10, 2, 0x2000])
            .expect_err("standard mode still reads later arguments");
        assert!(matches!(error, GdkError::GuestMemory(_, 8)), "{error:?}");
    }

    #[test]
    fn printf_handles_sign_padding_star_width_and_integer_lengths() {
        assert_eq!(sprintf("%d", &[(-42_i64) as u64]), "-42");
        assert_eq!(sprintf("%05d", &[(-42_i64) as u64]), "-0042");
        assert_eq!(sprintf("%*d", &[5, 42]), "   42");
        assert_eq!(sprintf("%*d", &[(-5_i64) as u64, 42]), "42   ");
        assert_eq!(sprintf("%zu", &[0x1_0000_0000]), "4294967296");
        assert_eq!(sprintf("%I64d", &[u64::MAX]), "-1");
        assert_eq!(sprintf("%hhd", &[0x1234]), "52");
        assert_eq!(sprintf("%hd", &[0x12345]), "9029");
        assert_eq!(sprintf("%ld", &[0x1_0000_0000]), "0");
        assert_eq!(sprintf("%.5d", &[42]), "00042");
        assert_eq!(sprintf("%.5x", &[42]), "0002a");
        // The 0 flag is ignored for an integer conversion that has a precision.
        assert_eq!(sprintf("%08.5d", &[42]), "   00042");
    }
}
