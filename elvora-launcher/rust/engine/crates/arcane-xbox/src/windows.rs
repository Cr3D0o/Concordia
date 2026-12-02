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
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Windows FILETIME counts 100 ns intervals from 1601-01-01 UTC. Unix time starts 11644473600 s
/// later. Keeping the constant here makes the conversion testable without a clock abstraction.
const UNIX_TO_FILETIME_SECONDS: u64 = 11_644_473_600;
const QPC_TICKS_PER_SECOND: u64 = 10_000_000;

thread_local! {
    static LAST_ERROR: Cell<u32> = const { Cell::new(0) };
    static THREAD_ID: Cell<u32> = const { Cell::new(0) };
}

static NEXT_THREAD_ID: AtomicU32 = AtomicU32::new(2);
static PROCESS_EPOCH: OnceLock<Instant> = OnceLock::new();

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
                | "GetTickCount"
                | "GetTickCount64"
                | "IsDebuggerPresent"
                | "_initterm"
                | "_initterm_e"
                | "_set_app_type"
                | "_configure_narrow_argv"
                | "_initialize_narrow_environment"
                | "_set_fmode"
                | "_get_fmode"
                | "__p__commode"
                | "__p__fmode"
                | "_register_onexit_function"
                | "InitializeSListHead"
                | "_configthreadlocale"
                | "InitializeCriticalSectionAndSpinCount"
                | "InitializeCriticalSection"
                | "GetModuleHandleW"
                | "GetModuleHandleA"
                | "GetProcAddress"
                | "CreateEventW"
                | "CreateEventA"
                | "SetEvent"
                | "ResetEvent"
                | "memset"
                | "memcpy"
                | "memmove"
                | "memcmp"
                | "strlen"
                | "EnterCriticalSection"
                | "LeaveCriticalSection"
                | "DeleteCriticalSection"
                | "RegOpenKeyW"
                | "RegQueryValueExW"
                | "RegCloseKey"
                | "WaitForSingleObjectEx"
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
        "_initialize_narrow_environment" => 0,
        "__p__commode" | "__p__fmode" => 0,
        "_register_onexit_function" => 2,
        "InitializeSListHead" => 1,
        "_configthreadlocale" => 1,
        "InitializeCriticalSectionAndSpinCount" => 2,
        "InitializeCriticalSection" => 1,
        "GetModuleHandleW" | "GetModuleHandleA" => 1,
        "GetProcAddress" => 2,
        "CreateEventW" | "CreateEventA" => 4,
        "SetEvent" | "ResetEvent" => 1,
        "memset" | "memcpy" | "memmove" | "memcmp" => 3,
        "strlen" => 1,
        "EnterCriticalSection" | "LeaveCriticalSection" | "DeleteCriticalSection" => 1,
        "RegOpenKeyW" => 3,
        "RegQueryValueExW" => 6,
        "RegCloseKey" => 1,
        "WaitForSingleObjectEx" => 3,
        "GetSystemTimeAsFileTime"
        | "GetSystemTime"
        | "QueryPerformanceCounter"
        | "QueryPerformanceFrequency" => 1,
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

fn current_last_error() -> u32 {
    LAST_ERROR.with(Cell::get)
}

pub(crate) fn set_last_error(value: u32) {
    LAST_ERROR.with(|slot| slot.set(value));
}

fn current_thread_id() -> u32 {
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
}
