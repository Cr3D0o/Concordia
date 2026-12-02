//! Host implementations of the Xbox GDK modules a title imports.
//!
//! Three modules are covered:
//!
//! | module | what is real | what is not |
//! | --- | --- | --- |
//! | `xgameruntime` | runtime state, title id, activation counters | Xbox Live, suspend/resume |
//! | `xmem` | a bounded guest heap with 64 KiB allocation granularity and statistics | physical-page and GPU-memory APIs |
//! | `d3d12_xs` | call accounting and a structured refusal | device, queues, swap chains |
//!
//! Nothing here fakes success. A call that has no implementation returns
//! [`GdkStatus::NotSupported`] or [`GdkStatus::NotImplemented`] with a stable reason, and the
//! call is recorded so the driver can print exactly where the title stopped.
//!
//! The GDK heap is not a second arena: the loader reserves it inside the unified guest space and
//! hands its range to this layer. Every pointer `XMemVirtualAlloc` returns is therefore a normal
//! guest address that the interpreter, a TLS callback and a guest thread can dereference under the
//! space's protections.

use arcane_cpu::Memory;
use arcane_mem::{Protection, RegionKind, SharedSpace};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::thread::ThreadId;

/// Optional, environment-controlled diagnostics, matching `arcane_xbox::dispatch`.
fn trace_enabled() -> bool {
    std::env::var_os("ARCANE_TRACE").is_some()
}

/// Conventional base for a detached GDK heap (the driver's `xbox-map` path). Loaded games use
/// the heap the loader reserved inside their own guest space.
pub const HEAP_GUEST_BASE: u64 = 0x7f00_0000_0000;
/// GDK allocations are naturally 64 KiB aligned.
pub const ALLOCATION_GRANULARITY: u64 = 0x1_0000;
/// Requests at or above this size are GPU virtual-address reservations, not ordinary heap
/// allocations. The title asks for 16/24 GiB windows before device creation.
const GPU_RESERVATION_THRESHOLD: u64 = 1024 * 1024 * 1024;

/// The modules this layer answers for, in import-table spelling.
pub const GDK_MODULES: [&str; 4] = [
    "xgameruntime.dll",
    "xmem.dll",
    "d3d12_xs.dll",
    "kernel32.dll",
];

/// The synthetic OEM `ConsoleMode` DWORD the CRT probes during startup. The guest helper at
/// `0x1455deb88` classifies it and its caller at `0x141e1cf60` accepts only statuses whose bit is
/// set in `0x1c2` (1, 6, 7 and 8). `0` and `0x10` are rejected there and trap at `0x141e1d574`,
/// so this answers the lowest value whose returned status the caller accepts (`0x60`, status 6).
/// It is a synthetic value, not a reading of a real registry.
pub const OEM_CONSOLE_MODE: u32 = 0x60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GdkStatus {
    Success,
    InvalidParameter,
    OutOfMemory,
    /// A real implementation is possible but is not written yet.
    NotSupported(&'static str),
    /// The export is not in this layer's table.
    NotImplemented(&'static str),
}

impl GdkStatus {
    pub fn is_success(self) -> bool {
        matches!(self, Self::Success)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::InvalidParameter => "invalid-parameter",
            Self::OutOfMemory => "out-of-memory",
            Self::NotSupported(_) => "not-supported",
            Self::NotImplemented(_) => "not-implemented",
        }
    }

    pub fn reason(self) -> Option<&'static str> {
        match self {
            Self::NotSupported(reason) | Self::NotImplemented(reason) => Some(reason),
            _ => None,
        }
    }
}

/// One dispatched call. The order is the guest's call order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallRecord {
    pub module: String,
    pub function: String,
    pub status: GdkStatus,
}

/// One `XMemVirtualAlloc` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allocation {
    pub guest: u64,
    pub offset: u64,
    pub size: u64,
    pub freed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapStats {
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub largest_free: u64,
    /// High-water mark of simultaneously live allocations.
    pub peak_used: u64,
    /// Every `XMemVirtualAlloc` request, including refused ones.
    pub allocation_requests: u64,
    /// Every successful `XMemVirtualFree`.
    pub free_requests: u64,
    /// Refused allocations: invalid parameters, fixed-address conflicts and exhaustion.
    pub allocation_failures: u64,
    /// Contiguous free runs. One means the free memory is not externally fragmented.
    pub free_fragments: u64,
}

/// A contiguous free range inside the GDK heap, measured from its base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FreeRun {
    offset: u64,
    size: u64,
}

#[derive(Default)]
struct CriticalSectionState {
    owner: Option<ThreadId>,
    recursion: u32,
}

/// The result of one guest import call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GdkCall {
    pub value: u64,
    pub status: GdkStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GdkError {
    UnknownModule(String),
    GuestMemory(u64, usize),
}

impl fmt::Display for GdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownModule(module) => {
                write!(f, "no GDK layer handles module {module}")
            }
            Self::GuestMemory(address, length) => write!(
                f,
                "the title passed guest address 0x{address:x}, which cannot supply {length} byte(s)"
            ),
        }
    }
}

impl std::error::Error for GdkError {}

/// The GDK host layer: runtime state, a bounded heap and a call log.
pub struct Gdk {
    heap_base: u64,
    heap_size: u64,
    free: Vec<FreeRun>,
    allocations: Vec<Allocation>,
    calls: Vec<CallRecord>,
    title_id: u32,
    initialized: bool,
    active: bool,
    peak_used: u64,
    allocation_requests: u64,
    free_requests: u64,
    allocation_failures: u64,
    commode: Option<u64>,
    fmode: Option<u64>,
    onexit: Vec<u64>,
    thread_locale: u32,
    image_base: u64,
    modules: Vec<(String, u64)>,
    dynamic_requests: Vec<(String, String)>,
    /// Dynamic exports with a registered host-call token. `GetProcAddress` returns only these
    /// tokens; an unknown name still fails with ERROR_PROC_NOT_FOUND.
    dynamic_exports: HashMap<(String, String), u64>,
    critical_sections: HashMap<u64, CriticalSectionState>,
    registry_requests: Vec<(u64, String)>,
    /// Synthetic registry handles mapped back to the key they were opened for.
    registry_handles: HashMap<u64, (u64, String)>,
    /// Next never-zero handle handed to the guest, independent of any output pointer.
    next_registry_handle: u64,
    command_line: String,
    command_line_a: Option<u64>,
    command_line_w: Option<u64>,
    virtual_memory_config: Option<u32>,
    /// The unified guest space, used for reservations larger than the small GDK heap. The loader
    /// installs it once; a detached `Gdk` has none and refuses large requests instead of
    /// returning an address it cannot map.
    space: Option<Arc<SharedSpace>>,
    /// GPU-scale reservations made directly in the guest space, keyed by their guest base.
    virtual_allocations: Vec<(u64, u64)>,
}

impl Gdk {
    /// Binds the GDK allocator to a heap range that is already mapped in the guest space.
    ///
    /// `heap_bytes` is truncated to the allocation granularity; the loader reserves at least one
    /// granularity. No memory is allocated here, so `XMemVirtualAlloc` results are addresses the
    /// guest can dereference through the same [`Memory`] the interpreter uses.
    pub fn new(title_id: u32, heap_base: u64, heap_bytes: usize) -> Self {
        // Never advertise more memory than the loader actually reserved: a short heap maps to
        // zero usable granularities rather than a range that would fault outside the mapping.
        let heap_size = (u64::try_from(heap_bytes).unwrap_or(0) / ALLOCATION_GRANULARITY)
            * ALLOCATION_GRANULARITY;
        let free = if heap_size == 0 {
            Vec::new()
        } else {
            vec![FreeRun {
                offset: 0,
                size: heap_size,
            }]
        };
        Self {
            heap_base,
            heap_size,
            free,
            allocations: Vec::new(),
            calls: Vec::new(),
            title_id,
            initialized: false,
            active: false,
            peak_used: 0,
            allocation_requests: 0,
            free_requests: 0,
            allocation_failures: 0,
            commode: None,
            fmode: None,
            onexit: Vec::new(),
            thread_locale: 0,
            image_base: 0,
            modules: Vec::new(),
            dynamic_requests: Vec::new(),
            dynamic_exports: HashMap::new(),
            critical_sections: HashMap::new(),
            registry_requests: Vec::new(),
            registry_handles: HashMap::new(),
            next_registry_handle: 1,
            command_line: String::new(),
            command_line_a: None,
            command_line_w: None,
            virtual_memory_config: None,
            space: None,
            virtual_allocations: Vec::new(),
        }
    }

    /// Binds the guest space used for GPU-scale virtual reservations. The loader calls this for
    /// every loaded image; the range itself is reserved by the loader.
    pub fn bind_guest_space(&mut self, space: Arc<SharedSpace>) {
        self.space = Some(space);
    }

    /// Sets the process command line returned by `GetCommandLineA`/`GetCommandLineW`. The loader
    /// passes the image path the host actually opened; the buffers are materialised lazily in
    /// guest memory on the first call, so a guest can read and modify them like any other buffer.
    pub fn set_command_line(&mut self, line: impl Into<String>) {
        self.command_line = line.into();
        self.command_line_a = None;
        self.command_line_w = None;
    }

    pub fn command_line(&self) -> &str {
        &self.command_line
    }

    pub fn heap_range(&self) -> (u64, u64) {
        (self.heap_base, self.heap_size)
    }

    pub fn title_id(&self) -> u32 {
        self.title_id
    }

    pub fn initialized(&self) -> bool {
        self.initialized
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn calls(&self) -> &[CallRecord] {
        &self.calls
    }

    pub fn allocations(&self) -> &[Allocation] {
        &self.allocations
    }

    /// How many calls reached an export this layer does not implement.
    pub fn unsupported(&self) -> usize {
        self.calls
            .iter()
            .filter(|call| call.status.reason().is_some())
            .count()
    }

    pub fn heap_stats(&self) -> HeapStats {
        let used: u64 = self
            .allocations
            .iter()
            .filter(|allocation| !allocation.freed)
            .map(|allocation| allocation.size)
            .sum();
        let free: u64 = self.free.iter().map(|run| run.size).sum();
        HeapStats {
            total: self.heap_size,
            used,
            free,
            largest_free: self.free.iter().map(|run| run.size).max().unwrap_or(0),
            peak_used: self.peak_used,
            allocation_requests: self.allocation_requests,
            free_requests: self.free_requests,
            allocation_failures: self.allocation_failures,
            free_fragments: self.free.len() as u64,
        }
    }

    /// Dispatches one guest import call.
    ///
    /// `memory` is the unified guest space, used for out-parameters the title passes by pointer
    /// and for every heap address an allocation returns.
    pub fn call(
        &mut self,
        memory: &mut dyn Memory,
        module: &str,
        function: &str,
        arguments: &[u64],
    ) -> Result<GdkCall, GdkError> {
        if function == "RegOpenKeyW" && trace_enabled() {
            eprintln!("[GDKCALL] module={} function={}", module, function);
        }
        let module = normalize_module(module);
        if !is_gdk_module(&module) {
            return Err(GdkError::UnknownModule(module));
        }
        let windows = crate::windows::call(memory, &module, function, arguments)?;
        let (value, status) =
            match windows {
                Some(call) => call,
                None => {
                    if trace_enabled() {
                        eprintln!("[GDKNONE] module={} function={}", module, function);
                    }
                    match (module.as_str(), function) {
                (_, "__p__commode") => self.crt_global(memory, true)?,
                (_, "__p__fmode") => self.crt_global(memory, false)?,
                (_, "_register_onexit_function") => self.register_onexit(arguments),
                (_, "_crt_atexit") => self.register_crt_atexit(arguments),
                (_, "GetCommandLineA") => {
                    (self.command_line_pointer(memory, false)?, GdkStatus::Success)
                }
                (_, "GetCommandLineW") => {
                    (self.command_line_pointer(memory, true)?, GdkStatus::Success)
                }
                (_, "_configthreadlocale") => self.config_thread_locale(arguments),
                (_, "GetModuleHandleW") => self.get_module_handle(memory, arguments, true)?,
                (_, "GetModuleHandleA") => self.get_module_handle(memory, arguments, false)?,
                (_, "GetProcAddress") => self.get_proc_address(memory, arguments)?,
                (_, "EnterCriticalSection") => self.enter_critical_section(memory, arguments)?,
                (_, "LeaveCriticalSection") => self.leave_critical_section(memory, arguments)?,
                (_, "DeleteCriticalSection") => self.delete_critical_section(memory, arguments)?,
                (_, "RegOpenKeyW") => {
                    if trace_enabled() { eprintln!("[ARM] RegOpenKeyW"); }
                    self.reg_open_key(memory, arguments)?
                }
                (_, "RegQueryValueExW") => {
                    if trace_enabled() { eprintln!("[ARM] RegQueryValueExW"); }
                    self.reg_query_value(memory, arguments)?
                }
                (_, "RegCloseKey") => self.reg_close_key(arguments)?,
                ("xgameruntime", "XGameRuntimeInitialize") => {
                    self.initialized = true;
                    (0, GdkStatus::Success)
                }
                ("xgameruntime", "XGameRuntimeUninitialize") => {
                    self.initialized = false;
                    (0, GdkStatus::Success)
                }
                ("xgameruntime", "XGameRuntimeIsInitialized") => {
                    (u64::from(self.initialized), GdkStatus::Success)
                }
                ("xgameruntime", "XGameGetXboxTitleId") => {
                    let pointer = arguments.first().copied().unwrap_or(0);
                    self.write_title_id(memory, pointer)?
                }
                ("xgameruntime", "XGameIsCurrentGameActive") => {
                    (u64::from(self.active), GdkStatus::Success)
                }
                ("xgameruntime", "XGameActivate") => {
                    self.active = true;
                    (0, GdkStatus::Success)
                }
                ("xgameruntime", "XGameDeactivate") => {
                    self.active = false;
                    (0, GdkStatus::Success)
                }
                ("xmem", "XMemVirtualAlloc") => self.virtual_alloc(memory, arguments)?,
                ("xmem", "XMemVirtualFree") => self.virtual_free(arguments),
                ("xmem", "XMemGetStats") => self.get_stats(memory, arguments)?,
                ("d3d12_xs", function) if function.starts_with("D3D12X") => (
                    0,
                    GdkStatus::NotSupported(
                        "no D3D12.X device, queue or swap chain exists; the Metal translation \
                     backend is not implemented",
                    ),
                ),
                ("d3d12_xs", "D3D12ConfigureVirtualMemoryX") => {
                    self.configure_virtual_memory(memory, arguments)?
                }
                _ => (
                    0,
                    GdkStatus::NotImplemented("export is not in the Elvora GDK table"),
                ),
            }
                }
            };
        self.calls.push(CallRecord {
            module,
            function: function.to_owned(),
            status,
        });
        Ok(GdkCall { value, status })
    }

    fn write_title_id(
        &mut self,
        memory: &mut dyn Memory,
        pointer: u64,
    ) -> Result<(u64, GdkStatus), GdkError> {
        if pointer == 0 {
            return Ok((0, GdkStatus::InvalidParameter));
        }
        let bytes = self.title_id.to_le_bytes();
        memory
            .write(pointer, &bytes)
            .map_err(|_| GdkError::GuestMemory(pointer, bytes.len()))?;
        Ok((0, GdkStatus::Success))
    }

    /// A pointer to a CRT-owned 32-bit setting. The value lives in the same guest heap the title
    /// can dereference; the allocation is reused so repeated `__p__` calls return one address.
    fn crt_global(
        &mut self,
        memory: &mut dyn Memory,
        commode: bool,
    ) -> Result<(u64, GdkStatus), GdkError> {
        let existing = if commode { self.commode } else { self.fmode };
        if let Some(pointer) = existing {
            return Ok((pointer, GdkStatus::Success));
        }
        let (pointer, status) = self.virtual_alloc(memory, &[0, 8])?;
        if !status.is_success() {
            return Ok((0, status));
        }
        memory
            .write(pointer, &0_u32.to_le_bytes())
            .map_err(|_| GdkError::GuestMemory(pointer, 4))?;
        if commode {
            self.commode = Some(pointer);
        } else {
            self.fmode = Some(pointer);
        }
        Ok((pointer, GdkStatus::Success))
    }

    /// Records a CRT onexit callback. The runtime has no process-exit hook yet, so this is a
    /// real registration (the address is retained and inspectable) but not a claim that shutdown
    /// callbacks have run.
    fn register_onexit(&mut self, arguments: &[u64]) -> (u64, GdkStatus) {
        let function = arguments.get(1).copied().unwrap_or(0);
        if function == 0 {
            return (0, GdkStatus::InvalidParameter);
        }
        self.onexit.push(function);
        (0, GdkStatus::Success)
    }

    /// Registers a function with the CRT's atexit list. `_crt_atexit` takes the callback as its
    /// first argument, unlike `_register_onexit_function`, whose first argument is the table.
    fn register_crt_atexit(&mut self, arguments: &[u64]) -> (u64, GdkStatus) {
        let function = arguments.first().copied().unwrap_or(0);
        if function == 0 {
            return (0, GdkStatus::InvalidParameter);
        }
        self.onexit.push(function);
        (0, GdkStatus::Success)
    }

    /// Materialises the command line in guest memory once and returns the stable pointer Windows
    /// callers expect. ANSI strings are NUL-terminated bytes; wide strings are UTF-16 code units.
    fn command_line_pointer(
        &mut self,
        memory: &mut dyn Memory,
        wide: bool,
    ) -> Result<u64, GdkError> {
        let cached = if wide {
            self.command_line_w
        } else {
            self.command_line_a
        };
        if let Some(pointer) = cached {
            return Ok(pointer);
        }
        let bytes: Vec<u8> = if wide {
            let mut bytes = Vec::with_capacity((self.command_line.len() + 1) * 2);
            for unit in self.command_line.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes.extend_from_slice(&0_u16.to_le_bytes());
            bytes
        } else {
            let mut bytes = self.command_line.as_bytes().to_vec();
            bytes.push(0);
            bytes
        };
        let (pointer, status) = self.virtual_alloc(
            memory,
            &[0, bytes.len() as u64, 0x3000, 0x04],
        )?;
        if !status.is_success() {
            return Err(GdkError::GuestMemory(0, bytes.len()));
        }
        memory
            .write(pointer, &bytes)
            .map_err(|_| GdkError::GuestMemory(pointer, bytes.len()))?;
        if wide {
            self.command_line_w = Some(pointer);
        } else {
            self.command_line_a = Some(pointer);
        }
        Ok(pointer)
    }

    /// Records the GPU virtual-address policy the title requests before device creation. The
    /// caller supplies a 32-byte zeroed block whose only defined field is the 4 GiB segment count
    /// at +4. This is a real policy registration, not a device: unknown fields, a null pointer,
    /// or a count outside the two supported console modes are rejected instead of returning S_OK.
    fn configure_virtual_memory(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        const E_INVALIDARG: u64 = 0x8007_0057;
        let pointer = arguments.first().copied().unwrap_or(0);
        if pointer == 0 {
            return Ok((E_INVALIDARG, GdkStatus::Success));
        }
        let mut block = [0_u8; 32];
        memory
            .read(pointer, &mut block)
            .map_err(|_| GdkError::GuestMemory(pointer, 32))?;
        let count = u32::from_le_bytes(block[4..8].try_into().expect("count field"));
        if block[..4] != [0; 4]
            || block[8..] != [0; 24]
            || !matches!(count, 3 | 4)
        {
            return Ok((E_INVALIDARG, GdkStatus::Success));
        }
        if let Some(existing) = self.virtual_memory_config {
            if existing != count {
                return Ok((E_INVALIDARG, GdkStatus::Success));
            }
            return Ok((0, GdkStatus::Success));
        }
        self.virtual_memory_config = Some(count);
        Ok((0, GdkStatus::Success))
    }

    pub fn virtual_memory_config(&self) -> Option<u32> {
        self.virtual_memory_config
    }

    pub fn onexit_functions(&self) -> &[u64] {
        &self.onexit
    }

    fn config_thread_locale(&mut self, arguments: &[u64]) -> (u64, GdkStatus) {
        let mode = arguments.first().copied().unwrap_or(0) as u32;
        let previous = self.thread_locale;
        if mode == u32::MAX {
            return (u64::from(previous), GdkStatus::Success);
        }
        if mode > 2 {
            return (u64::from(u32::MAX), GdkStatus::InvalidParameter);
        }
        self.thread_locale = mode;
        (u64::from(previous), GdkStatus::Success)
    }

    /// Records the main image base so `GetModuleHandle(NULL)` returns the real guest image.
    pub fn set_image_base(&mut self, image_base: u64) {
        self.image_base = image_base;
    }

    fn get_module_handle(
        &mut self,
        memory: &dyn Memory,
        arguments: &[u64],
        wide: bool,
    ) -> Result<(u64, GdkStatus), GdkError> {
        let name_pointer = arguments.first().copied().unwrap_or(0);
        if name_pointer == 0 {
            return Ok(if self.image_base == 0 {
                (0, GdkStatus::InvalidParameter)
            } else {
                (self.image_base, GdkStatus::Success)
            });
        }
        let name = if wide {
            read_wide_string(memory, name_pointer)?
        } else {
            read_ansi_string(memory, name_pointer)?
        };
        let lower = name.to_ascii_lowercase();
        let recognised = lower == "kernel32.dll"
            || lower == "kernel32"
            || lower.starts_with("api-ms-win-")
            || lower.starts_with("ext-ms-win-")
            || matches!(
                lower.as_str(),
                "xgameruntime.dll"
                    | "xmem.dll"
                    | "d3d12_xs.dll"
                    | "chad.dll"
                    | "xg_xs.dll"
                    | "xcrdapi.dll"
                    | "xapu.dll"
                    | "acphal.dll"
            );
        if !recognised {
            crate::windows::set_last_error(126); // ERROR_MOD_NOT_FOUND
            return Ok((0, GdkStatus::Success));
        }
        if let Some((_, handle)) = self
            .modules
            .iter()
            .find(|(module, _)| module.eq_ignore_ascii_case(&lower))
        {
            return Ok((*handle, GdkStatus::Success));
        }
        // HMODULEs are opaque. These values are stable for the process, never dereferenced as
        // memory, and deliberately outside the guest address ranges used by the loader.
        let handle = 0x7ff0_0000_0000_u64 + ((self.modules.len() as u64 + 1) * 0x1000);
        self.modules.push((lower, handle));
        Ok((handle, GdkStatus::Success))
    }

    /// Resolves a dynamic export only when the dispatcher installed a host-call token for it. An
    /// unknown name returns NULL with ERROR_PROC_NOT_FOUND; it never returns an unmapped pointer
    /// or a token with no handler.
    fn get_proc_address(
        &mut self,
        memory: &dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        let module = arguments.first().copied().unwrap_or(0);
        let name_pointer = arguments.get(1).copied().unwrap_or(0);
        if module == 0 || name_pointer == 0 {
            return Ok((0, GdkStatus::InvalidParameter));
        }
        let Some((module_name, _)) = self
            .modules
            .iter()
            .find(|(_, handle)| *handle == module)
            .cloned()
        else {
            crate::windows::set_last_error(6); // ERROR_INVALID_HANDLE
            return Ok((0, GdkStatus::Success));
        };
        let name = read_ansi_string(memory, name_pointer)?;
        self.dynamic_requests
            .push((module_name.clone(), name.clone()));
        if let Some(token) = self
            .dynamic_exports
            .get(&(normalize_module(&module_name), name.clone()))
            .copied()
        {
            if trace_enabled() {
                eprintln!(
                    "[DYNAMIC] {}!{} -> token 0x{:x}",
                    module_name, name, token
                );
            }
            crate::windows::set_last_error(0);
            return Ok((token, GdkStatus::Success));
        }
        crate::windows::set_last_error(127); // ERROR_PROC_NOT_FOUND
        Ok((0, GdkStatus::Success))
    }

    pub fn dynamic_export_requests(&self) -> &[(String, String)] {
        &self.dynamic_requests
    }

    /// Registers the guest-callable tokens the dispatcher installed for dynamic exports. Keys
    /// use the normalized module name (no `.dll`, lower case).
    pub(crate) fn set_dynamic_exports(&mut self, exports: HashMap<(String, String), u64>) {
        self.dynamic_exports = exports;
    }

    pub(crate) fn enter_critical_section(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        let pointer = arguments.first().copied().unwrap_or(0);
        if pointer == 0 {
            return Ok((0, GdkStatus::InvalidParameter));
        }
        let current = std::thread::current().id();
        let state = self.critical_sections.entry(pointer).or_default();
        match state.owner {
            None => {
                state.owner = Some(current);
                state.recursion = 1;
            }
            Some(owner) if owner == current => {
                state.recursion = state.recursion.saturating_add(1);
            }
            Some(_) => return Ok((
                0,
                GdkStatus::NotSupported(
                    "contended EnterCriticalSection cannot block in this single-process runtime",
                ),
            )),
        }
        let recursion = state.recursion;
        memory
            .write(pointer + 8, &(-1_i32).to_le_bytes())
            .map_err(|_| GdkError::GuestMemory(pointer + 8, 4))?;
        memory
            .write(pointer + 12, &recursion.to_le_bytes())
            .map_err(|_| GdkError::GuestMemory(pointer + 12, 4))?;
        memory
            .write(pointer + 16, &u64::MAX.to_le_bytes())
            .map_err(|_| GdkError::GuestMemory(pointer + 16, 8))?;
        Ok((0, GdkStatus::Success))
    }

    pub(crate) fn leave_critical_section(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        let pointer = arguments.first().copied().unwrap_or(0);
        let current = std::thread::current().id();
        let Some(state) = self.critical_sections.get_mut(&pointer) else {
            return Ok((0, GdkStatus::InvalidParameter));
        };
        if state.owner != Some(current) || state.recursion == 0 {
            return Ok((0, GdkStatus::InvalidParameter));
        }
        state.recursion -= 1;
        if state.recursion == 0 {
            state.owner = None;
        }
        let recursion = state.recursion;
        memory
            .write(pointer + 12, &recursion.to_le_bytes())
            .map_err(|_| GdkError::GuestMemory(pointer + 12, 4))?;
        if recursion == 0 {
            memory
                .write(pointer + 16, &0_u64.to_le_bytes())
                .map_err(|_| GdkError::GuestMemory(pointer + 16, 8))?;
        }
        Ok((0, GdkStatus::Success))
    }

    fn delete_critical_section(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        let pointer = arguments.first().copied().unwrap_or(0);
        self.critical_sections.remove(&pointer);
        memory
            .write(pointer, &[0_u8; 40])
            .map_err(|_| GdkError::GuestMemory(pointer, 40))?;
        Ok((0, GdkStatus::Success))
    }

    /// `RegQueryValueExW` answers one synthesised value: the OEM `ConsoleMode` DWORD the CRT
    /// probes during startup. Every other value is absent, as it is in the empty registry this
    /// layer models. `lpcbData`, `lpType` and the data are all DWORD-sized, so each write is four
    /// bytes.
    ///
    /// The value is [OEM_CONSOLE_MODE]: a synthetic console type, not a real registry reading.
    fn reg_query_value(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        const ERROR_FILE_NOT_FOUND: u64 = 2;
        const ERROR_INVALID_HANDLE: u64 = 6;
        const ERROR_INVALID_PARAMETER: u64 = 87;
        const ERROR_MORE_DATA: u64 = 234;
        const REG_DWORD: u32 = 4;
        const OEM_KEY: &str = "Software\\Microsoft\\Windows NT\\CurrentVersion\\OEM";

        let key = arguments.first().copied().unwrap_or(0);
        let value_name_pointer = arguments.get(1).copied().unwrap_or(0);
        let type_pointer = arguments.get(3).copied().unwrap_or(0);
        let data_pointer = arguments.get(4).copied().unwrap_or(0);
        let size_pointer = arguments.get(5).copied().unwrap_or(0);
        if size_pointer == 0 {
            return Ok((ERROR_INVALID_PARAMETER, GdkStatus::Success));
        }
        let value_name = if value_name_pointer == 0 {
            String::new()
        } else {
            read_wide_string(memory, value_name_pointer)?
        };
        if trace_enabled() {
            eprintln!(
                "[REGQUERY] key=0x{key:x} value_name={value_name:?} type_ptr=0x{type_pointer:x} data_ptr=0x{data_pointer:x} size_ptr=0x{size_pointer:x}"
            );
        }
        let console_mode = self
            .registry_handles
            .get(&key)
            .is_some_and(|(hive, subkey)| {
                *hive == 0x8000_0002
                    && subkey.eq_ignore_ascii_case(OEM_KEY)
                    && value_name.eq_ignore_ascii_case("ConsoleMode")
            });
        if !console_mode {
            let status = if self.registry_handles.contains_key(&key) {
                ERROR_FILE_NOT_FOUND
            } else {
                ERROR_INVALID_HANDLE
            };
            return Ok((status, GdkStatus::Success));
        }

        // Read the caller's buffer size first: writing a value into a smaller buffer would
        // corrupt guest memory, and passing NULL data is a size query.
        let mut raw_size = [0_u8; 4];
        memory
            .read(size_pointer, &mut raw_size)
            .map_err(|_| GdkError::GuestMemory(size_pointer, 4))?;
        let available = u32::from_le_bytes(raw_size);
        if data_pointer != 0 && available < REG_DWORD {
            memory
                .write(size_pointer, &REG_DWORD.to_le_bytes())
                .map_err(|_| GdkError::GuestMemory(size_pointer, 4))?;
            return Ok((ERROR_MORE_DATA, GdkStatus::Success));
        }
        if type_pointer != 0 {
            memory
                .write(type_pointer, &REG_DWORD.to_le_bytes())
                .map_err(|_| GdkError::GuestMemory(type_pointer, 4))?;
        }
        if data_pointer != 0 {
            memory
                .write(data_pointer, &OEM_CONSOLE_MODE.to_le_bytes())
                .map_err(|_| GdkError::GuestMemory(data_pointer, 4))?;
        }
        memory
            .write(size_pointer, &REG_DWORD.to_le_bytes())
            .map_err(|_| GdkError::GuestMemory(size_pointer, 4))?;
        Ok((0, GdkStatus::Success))
    }

    /// `RegCloseKey` forgets a synthetic handle; a later query through it is invalid, as it
    /// would be on Windows.
    fn reg_close_key(&mut self, arguments: &[u64]) -> Result<(u64, GdkStatus), GdkError> {
        const ERROR_INVALID_HANDLE: u64 = 6;
        let handle = arguments.first().copied().unwrap_or(0);
        if self.registry_handles.remove(&handle).is_some() {
            Ok((0, GdkStatus::Success))
        } else {
            Ok((ERROR_INVALID_HANDLE, GdkStatus::Success))
        }
    }

    /// The runtime exposes a synthetic registry: predefined hive handles are accepted, the
    /// requested key is recorded for diagnostics, and each open key receives a handle that
    /// `RegQueryValueExW` resolves back to it. This is an HLE stub, not a registry.
    fn reg_open_key(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        const ERROR_INVALID_PARAMETER: u64 = 87;
        const PREDEFINED: [u64; 7] = [
            0x8000_0000,
            0x8000_0001,
            0x8000_0002,
            0x8000_0003,
            0x8000_0004,
            0x8000_0005,
            0x8000_0006,
        ];
        let hive = arguments.first().copied().unwrap_or(0);
        let subkey_pointer = arguments.get(1).copied().unwrap_or(0);
        let output_pointer = arguments.get(2).copied().unwrap_or(0);
        if trace_enabled() {
            eprintln!(
                "[REGENTRY] hive=0x{:x} subkey_ptr=0x{:x} out_ptr=0x{:x}",
                hive, subkey_pointer, output_pointer
            );
        }
        if !PREDEFINED.contains(&(hive as u32 as u64)) || subkey_pointer == 0 || output_pointer == 0
        {
            return Ok((ERROR_INVALID_PARAMETER, GdkStatus::Success));
        }
        let subkey = read_wide_string(memory, subkey_pointer)?;
        if trace_enabled() {
            eprintln!("[REG] hive=0x{:x} subkey={}", hive, subkey);
        }
        self.registry_requests.push((hive, subkey.clone()));
        let fake_handle = self.next_registry_handle;
        self.next_registry_handle = self.next_registry_handle.wrapping_add(1).max(1);
        memory
            .write(output_pointer, &fake_handle.to_le_bytes())
            .map_err(|_| GdkError::GuestMemory(output_pointer, 8))?;
        self.registry_handles
            .insert(fake_handle, (hive as u32 as u64, subkey));
        Ok((0, GdkStatus::Success))
    }

    pub fn registry_requests(&self) -> &[(u64, String)] {
        &self.registry_requests
    }

    /// Appends a call made outside this layer (kernel32 thread APIs), so diagnostics keep the
    /// guest's call order.
    pub fn record(&mut self, module: &str, function: &str, status: GdkStatus) {
        self.calls.push(CallRecord {
            module: normalize_module(module),
            function: function.to_owned(),
            status,
        });
    }

    fn virtual_alloc(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        self.allocation_requests += 1;
        let hint = arguments.first().copied().unwrap_or(0);
        let size = arguments.get(1).copied().unwrap_or(0);
        if trace_enabled() {
            eprintln!(
                "[VMEM] hint=0x{hint:x} size=0x{size:x} type=0x{:x} protect=0x{:x} align=0x{:x}",
                arguments.get(2).copied().unwrap_or(0),
                arguments.get(3).copied().unwrap_or(0),
                arguments.get(4).copied().unwrap_or(0)
            );
        }
        if size == 0 {
            return self.failed_allocation(GdkStatus::InvalidParameter);
        }
        if self.heap_size == 0 {
            return self.failed_allocation(GdkStatus::OutOfMemory);
        }
        let Some(aligned) = size
            .checked_add(ALLOCATION_GRANULARITY - 1)
            .map(|size| size & !(ALLOCATION_GRANULARITY - 1))
        else {
            return self.failed_allocation(GdkStatus::InvalidParameter);
        };
        // Type bit 0x2000_0000 marks graphics memory: even small requests belong in the shared
        // guest space, not the 8 MiB GDK heap. The large windows are the same class.
        if aligned >= GPU_RESERVATION_THRESHOLD
            || arguments.get(2).copied().unwrap_or(0) & 0x2000_0000 != 0
        {
            return self.reserve_gpu_window(aligned);
        }
        let offset = if hint != 0 {
            // A fixed-address request is honoured only at a granularity boundary inside this
            // heap, and only when that exact range is currently free.
            let Some(offset) = hint.checked_sub(self.heap_base) else {
                return self.failed_allocation(GdkStatus::NotSupported(
                    "a fixed address outside the GDK heap",
                ));
            };
            if !offset.is_multiple_of(ALLOCATION_GRANULARITY)
                || offset
                    .checked_add(aligned)
                    .is_none_or(|end| end > self.heap_size)
            {
                return self.failed_allocation(GdkStatus::NotSupported(
                    "a fixed address outside the GDK heap",
                ));
            }
            if !self.is_free(offset, aligned) {
                return self.failed_allocation(GdkStatus::InvalidParameter);
            }
            offset
        } else {
            let Some(offset) = self
                .free
                .iter()
                .find(|run| run.size >= aligned)
                .map(|run| run.offset)
            else {
                return self.failed_allocation(GdkStatus::OutOfMemory);
            };
            offset
        };
        let guest = self.heap_base + offset;
        if !self.take_range(offset, aligned) {
            return self.failed_allocation(GdkStatus::OutOfMemory);
        }
        // VirtualAlloc commit semantics return zeroed pages. The loader zeroes the initial heap,
        // but a freed block reused by this free list would otherwise expose stale guest data.
        if let Err(error) = zero_guest(memory, guest, aligned) {
            self.release_range(offset, aligned);
            return Err(error);
        }
        self.allocations.push(Allocation {
            guest,
            offset,
            size: aligned,
            freed: false,
        });
        let used: u64 = self
            .allocations
            .iter()
            .filter(|allocation| !allocation.freed)
            .map(|allocation| allocation.size)
            .sum();
        self.peak_used = self.peak_used.max(used);
        Ok((guest, GdkStatus::Success))
    }

    fn failed_allocation(&mut self, status: GdkStatus) -> Result<(u64, GdkStatus), GdkError> {
        self.allocation_failures += 1;
        Ok((0, status))
    }

    /// Reserves a GPU-scale window in the unified guest space. This is a reservation, not a
    /// promise that 24 GiB of host RAM is resident: anonymous pages stay zero-filled and are only
    /// backed when the guest or the graphics backend touches them. The guest-visible base is a
    /// real mapping the interpreter can read and write.
    fn reserve_gpu_window(&mut self, size: u64) -> Result<(u64, GdkStatus), GdkError> {
        let Some(space) = self.space.clone() else {
            return self.failed_allocation(GdkStatus::NotSupported(
                "GPU virtual memory needs the loaded image's guest space",
            ));
        };
        let region = space
            .with(|space| {
                space.allocate(
                    size,
                    ALLOCATION_GRANULARITY,
                    Protection::ReadWrite,
                    RegionKind::Heap,
                    "gpu virtual reservation",
                )
            })
            .map_err(|error| {
                if trace_enabled() {
                    eprintln!("[VMEM] reserve 0x{size:x} failed: {error}");
                }
                GdkError::GuestMemory(0, usize::try_from(size).unwrap_or(usize::MAX))
            })?;
        match region {
            Ok(region) => {
                if trace_enabled() {
                    eprintln!(
                        "[VMEM] gpu reservation -> 0x{:x} size=0x{:x}",
                        region.start, region.len
                    );
                }
                self.virtual_allocations.push((region.start, region.len));
                self.allocation_requests += 1;
                self.peak_used = self.peak_used.max(region.len);
                Ok((region.start, GdkStatus::Success))
            }
            Err(error) => {
                if trace_enabled() {
                    eprintln!("[VMEM] allocate 0x{size:x} failed: {error:?}");
                }
                self.failed_allocation(GdkStatus::OutOfMemory)
            }
        }
    }

    fn virtual_free(&mut self, arguments: &[u64]) -> (u64, GdkStatus) {
        let address = arguments.first().copied().unwrap_or(0);
        if let Some(index) = self
            .virtual_allocations
            .iter()
            .position(|(base, _)| *base == address)
        {
            let (_, _size) = self.virtual_allocations.remove(index);
            let unmapped = self.space.as_ref().map(|space| {
                space
                    .with(|space| space.unmap(address))
                    .ok()
                    .and_then(Result::ok)
                    .is_some()
            });
            if unmapped == Some(true) {
                self.free_requests += 1;
                return (1, GdkStatus::Success);
            }
            return (0, GdkStatus::Success);
        }
        let Some(offset) = address.checked_sub(self.heap_base) else {
            return (0, GdkStatus::InvalidParameter);
        };
        let Some(allocation) = self
            .allocations
            .iter_mut()
            .find(|allocation| allocation.offset == offset && !allocation.freed)
        else {
            return (0, GdkStatus::InvalidParameter);
        };
        let size = allocation.size;
        allocation.freed = true;
        self.release_range(offset, size);
        self.free_requests += 1;
        (0, GdkStatus::Success)
    }

    fn is_free(&self, offset: u64, size: u64) -> bool {
        self.free.iter().any(|run| {
            offset >= run.offset
                && offset
                    .checked_add(size)
                    .is_some_and(|end| end <= run.offset + run.size)
        })
    }

    /// Removes a free range, splitting the surrounding run. The caller has already verified it.
    fn take_range(&mut self, offset: u64, size: u64) -> bool {
        let Some(index) = self.free.iter().position(|run| {
            offset >= run.offset
                && offset
                    .checked_add(size)
                    .is_some_and(|end| end <= run.offset + run.size)
        }) else {
            return false;
        };
        let run = self.free.remove(index);
        let end = offset + size;
        if offset > run.offset {
            self.free.push(FreeRun {
                offset: run.offset,
                size: offset - run.offset,
            });
        }
        if end < run.offset + run.size {
            self.free.push(FreeRun {
                offset: end,
                size: run.offset + run.size - end,
            });
        }
        self.free.sort_by_key(|run| run.offset);
        true
    }

    fn release_range(&mut self, offset: u64, size: u64) {
        self.free.push(FreeRun { offset, size });
        self.free.sort_by_key(|run| run.offset);
        let mut merged: Vec<FreeRun> = Vec::with_capacity(self.free.len());
        for run in self.free.drain(..) {
            if let Some(previous) = merged.last_mut() {
                if previous.offset + previous.size == run.offset {
                    previous.size += run.size;
                    continue;
                }
            }
            merged.push(run);
        }
        self.free = merged;
    }

    fn get_stats(
        &mut self,
        memory: &mut dyn Memory,
        arguments: &[u64],
    ) -> Result<(u64, GdkStatus), GdkError> {
        let pointer = arguments.first().copied().unwrap_or(0);
        if pointer == 0 {
            return Ok((0, GdkStatus::InvalidParameter));
        }
        let stats = self.heap_stats();
        let mut bytes = [0_u8; 32];
        for (slot, value) in
            bytes
                .chunks_mut(8)
                .zip([stats.total, stats.used, stats.free, stats.largest_free])
        {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        memory
            .write(pointer, &bytes)
            .map_err(|_| GdkError::GuestMemory(pointer, bytes.len()))?;
        Ok((0, GdkStatus::Success))
    }
}

/// Zeroes a guest allocation without creating one host buffer proportional to its size.
fn zero_guest(memory: &mut dyn Memory, address: u64, size: u64) -> Result<(), GdkError> {
    const CHUNK: usize = 4096;
    let zeroes = [0_u8; CHUNK];
    let mut done = 0_u64;
    while done < size {
        let chunk = usize::try_from((size - done).min(CHUNK as u64)).unwrap_or(CHUNK);
        let at = address + done;
        memory
            .write(at, &zeroes[..chunk])
            .map_err(|_| GdkError::GuestMemory(at, chunk))?;
        done += chunk as u64;
    }
    Ok(())
}

/// Whether `module` is one of the GDK modules this layer answers for.
pub fn is_gdk_module(module: &str) -> bool {
    let module = normalize_module(module);
    GDK_MODULES
        .iter()
        .any(|known| normalize_module(known) == module)
        || crate::windows::is_module(&module)
}

/// Whether an export is implemented, so the loader can bind it or report why it cannot.
///
/// `d3d12_xs` exports bind because the layer answers every `D3D12X*` call with a structured
/// `NotSupported` result — the call is recorded, not silently replaced.
pub fn resolve_export(module: &str, function: &str) -> Result<(), String> {
    let module = normalize_module(module);
    if crate::windows::resolve_export(&module, function) {
        return Ok(());
    }
    let known = match module.as_str() {
        "xgameruntime" => matches!(
            function,
            "XGameRuntimeInitialize"
                | "XGameRuntimeUninitialize"
                | "XGameRuntimeIsInitialized"
                | "XGameGetXboxTitleId"
                | "XGameIsCurrentGameActive"
                | "XGameActivate"
                | "XGameDeactivate"
        ),
        "xmem" => matches!(
            function,
            "XMemVirtualAlloc" | "XMemVirtualFree" | "XMemGetStats"
        ),
        "d3d12_xs" => function.starts_with("D3D12"),
        _ => crate::dispatch::is_thread_export(&module, function),
    };
    if known {
        Ok(())
    } else {
        Err("export is not in the Elvora GDK table".to_owned())
    }
}

/// `xmem.dll` and `D3D12_XS.DLL` name the same module; compare without case or extension.
pub fn normalize_module(module: &str) -> String {
    let lower = module.to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_owned()
}

fn read_ansi_string(memory: &dyn Memory, pointer: u64) -> Result<String, GdkError> {
    let mut bytes = Vec::new();
    for offset in 0..32_768_u64 {
        let mut byte = [0_u8; 1];
        memory
            .read(pointer + offset, &mut byte)
            .map_err(|_| GdkError::GuestMemory(pointer + offset, 1))?;
        if byte[0] == 0 {
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        bytes.push(byte[0]);
    }
    Err(GdkError::GuestMemory(pointer, 32_768))
}

fn read_wide_string(memory: &dyn Memory, pointer: u64) -> Result<String, GdkError> {
    let mut units = Vec::new();
    for offset in 0..32_768_u64 {
        let mut pair = [0_u8; 2];
        memory
            .read(pointer + offset * 2, &mut pair)
            .map_err(|_| GdkError::GuestMemory(pointer + offset * 2, 2))?;
        let unit = u16::from_le_bytes(pair);
        if unit == 0 {
            return Ok(String::from_utf16_lossy(&units));
        }
        units.push(unit);
    }
    Err(GdkError::GuestMemory(pointer, 65_536))
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcane_cpu::CpuError;

    /// A fake title image plus a fake heap range at [`HEAP_GUEST_BASE`]. Image addresses are
    /// indices below 4 KiB; heap addresses route into the same buffer past that split.
    struct Image(Vec<u8>);

    impl Image {
        const HEAP_OFFSET: usize = 0x1000;

        fn new(image_len: usize, heap_len: usize) -> Self {
            Self(vec![0_u8; image_len.max(Self::HEAP_OFFSET) + heap_len])
        }

        fn heap(&self, guest: u64, length: usize) -> &[u8] {
            let offset = usize::try_from(guest - HEAP_GUEST_BASE).expect("heap address");
            &self.0[Self::HEAP_OFFSET + offset..Self::HEAP_OFFSET + offset + length]
        }

        fn slot(&self, address: u64, _length: usize) -> usize {
            match address.checked_sub(HEAP_GUEST_BASE) {
                Some(offset) => Self::HEAP_OFFSET + usize::try_from(offset).expect("heap offset"),
                None => usize::try_from(address).expect("image offset"),
            }
        }
    }

    impl Memory for Image {
        fn read(&self, address: u64, out: &mut [u8]) -> Result<(), CpuError> {
            let start = self.slot(address, out.len());
            let end = start + out.len();
            if end > self.0.len() {
                return Err(CpuError::Memory {
                    rip: address,
                    length: out.len(),
                });
            }
            out.copy_from_slice(&self.0[start..end]);
            Ok(())
        }

        fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), CpuError> {
            let start = self.slot(address, bytes.len());
            let end = start + bytes.len();
            if end > self.0.len() {
                return Err(CpuError::Memory {
                    rip: address,
                    length: bytes.len(),
                });
            }
            self.0[start..end].copy_from_slice(bytes);
            Ok(())
        }
    }

    fn gdk() -> Gdk {
        Gdk::new(0x1234_5678, HEAP_GUEST_BASE, 0x4_0000)
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .chain([0, 0])
            .collect()
    }

    #[test]
    fn initializes_and_reports_the_title_id() {
        let mut gdk = gdk();
        let mut image = Image::new(0x100, 0x4_0000);
        assert!(!gdk.initialized());
        let call = gdk
            .call(
                &mut image,
                "xgameruntime.dll",
                "XGameRuntimeInitialize",
                &[],
            )
            .expect("call");
        assert!(call.status.is_success());
        assert!(gdk.initialized());
        assert_eq!(gdk.title_id(), 0x1234_5678);

        let call = gdk
            .call(
                &mut image,
                "XGAMERUNTIME.DLL",
                "XGameGetXboxTitleId",
                &[0x40],
            )
            .expect("title id");
        assert!(call.status.is_success());
        assert_eq!(&image.0[0x40..0x44], &0x1234_5678_u32.to_le_bytes());

        let call = gdk
            .call(&mut image, "xgameruntime", "XGameGetXboxTitleId", &[0])
            .expect("null destination");
        assert_eq!(call.status, GdkStatus::InvalidParameter);
    }

    #[test]
    fn allocates_aligned_guest_heap_and_reports_stats() {
        let mut gdk = gdk();
        let mut image = Image::new(0x100, 0x4_0000);
        let first = gdk
            .call(
                &mut image,
                "xmem.dll",
                "XMemVirtualAlloc",
                &[0, 0x100, 0, 0],
            )
            .expect("alloc");
        let second = gdk
            .call(
                &mut image,
                "xmem.dll",
                "XMemVirtualAlloc",
                &[0, 0x2100, 0, 0],
            )
            .expect("alloc");
        assert_eq!(first.value, HEAP_GUEST_BASE);
        assert_eq!(second.value, HEAP_GUEST_BASE + ALLOCATION_GRANULARITY);
        assert_eq!(second.value % ALLOCATION_GRANULARITY, 0);
        assert_eq!(gdk.allocations().len(), 2);
        // Each allocation is rounded up to the 64 KiB granularity.
        assert_eq!(gdk.allocations()[1].size, ALLOCATION_GRANULARITY);
        image
            .write(HEAP_GUEST_BASE, b"hello")
            .expect("the allocated heap is guest-writable");
        assert_eq!(image.heap(HEAP_GUEST_BASE, 5), b"hello");

        let call = gdk
            .call(&mut image, "xmem", "XMemGetStats", &[0x20])
            .expect("stats");
        assert!(call.status.is_success());
        let total = u64::from_le_bytes(image.0[0x20..0x28].try_into().unwrap());
        let used = u64::from_le_bytes(image.0[0x28..0x30].try_into().unwrap());
        assert_eq!(total, 0x4_0000);
        assert_eq!(used, 2 * ALLOCATION_GRANULARITY);

        let call = gdk
            .call(&mut image, "xmem", "XMemVirtualFree", &[first.value, 0, 0])
            .expect("free");
        assert!(call.status.is_success());
        assert!(gdk.allocations()[0].freed);
        assert_eq!(gdk.heap_stats().used, ALLOCATION_GRANULARITY);
        assert_eq!(gdk.heap_stats().free_requests, 1);
        assert_eq!(
            gdk.heap_stats().free_fragments,
            2,
            "the freed hole is visible"
        );

        // The old bump allocator could not do this: the free hole is reused, and the reused
        // block is zeroed so stale guest data does not leak through VirtualAlloc.
        let reused = gdk
            .call(
                &mut image,
                "xmem.dll",
                "XMemVirtualAlloc",
                &[0, 0x100, 0, 0],
            )
            .expect("reuse");
        assert_eq!(reused.value, first.value);
        assert_eq!(image.heap(reused.value, 5), [0_u8; 5]);
        assert_eq!(gdk.heap_stats().free_fragments, 1);
        assert_eq!(gdk.heap_stats().peak_used, 2 * ALLOCATION_GRANULARITY);
    }

    #[test]
    fn freed_blocks_coalesce_and_fragmentation_is_reported() {
        let mut gdk = Gdk::new(1, HEAP_GUEST_BASE, 0x3_0000);
        let mut image = Image::new(0x100, 0x3_0000);
        let allocate = |gdk: &mut Gdk, image: &mut Image| {
            gdk.call(image, "xmem", "XMemVirtualAlloc", &[0, 0x100, 0, 0])
                .expect("alloc")
                .value
        };
        let first = allocate(&mut gdk, &mut image);
        let second = allocate(&mut gdk, &mut image);
        let third = allocate(&mut gdk, &mut image);
        assert_eq!(second, first + ALLOCATION_GRANULARITY);
        assert_eq!(third, second + ALLOCATION_GRANULARITY);
        image.write(second, b"stale").expect("write stale bytes");
        let free = gdk
            .call(&mut image, "xmem", "XMemVirtualFree", &[second, 0, 0])
            .expect("free middle");
        assert!(free.status.is_success());
        let reused = allocate(&mut gdk, &mut image);
        assert_eq!(reused, second, "first-fit reuses the middle hole");
        assert_eq!(image.heap(reused, 5), [0_u8; 5], "reused pages are zeroed");
        assert_eq!(
            gdk.heap_stats().free_fragments,
            0,
            "all three blocks are live"
        );
        for address in [first, reused, third] {
            gdk.call(&mut image, "xmem", "XMemVirtualFree", &[address, 0, 0])
                .expect("free");
        }
        let stats = gdk.heap_stats();
        assert_eq!(stats.used, 0);
        assert_eq!(stats.free, stats.total);
        assert_eq!(stats.free_fragments, 1, "all free runs coalesce");
        assert_eq!(stats.peak_used, 3 * ALLOCATION_GRANULARITY);
        assert_eq!(stats.allocation_requests, 4);
        assert_eq!(stats.free_requests, 4);
    }

    #[test]
    fn fixed_address_allocations_use_free_runs_and_reject_conflicts() {
        let mut gdk = Gdk::new(1, HEAP_GUEST_BASE, 0x3_0000);
        let mut image = Image::new(0x100, 0x3_0000);
        let first = gdk
            .call(&mut image, "xmem", "XMemVirtualAlloc", &[0, 0x100, 0, 0])
            .expect("alloc")
            .value;
        gdk.call(&mut image, "xmem", "XMemVirtualFree", &[first, 0, 0])
            .expect("free");
        let hinted = gdk
            .call(
                &mut image,
                "xmem",
                "XMemVirtualAlloc",
                &[first, 0x100, 0, 0],
            )
            .expect("fixed alloc");
        assert_eq!(hinted.value, first);
        assert!(hinted.status.is_success());
        let conflict = gdk
            .call(
                &mut image,
                "xmem",
                "XMemVirtualAlloc",
                &[first, 0x100, 0, 0],
            )
            .expect("conflict");
        assert_eq!(conflict.status, GdkStatus::InvalidParameter);
        let outside = gdk
            .call(
                &mut image,
                "xmem",
                "XMemVirtualAlloc",
                &[HEAP_GUEST_BASE + 0x10_0000, 0x100, 0, 0],
            )
            .expect("outside");
        assert!(matches!(outside.status, GdkStatus::NotSupported(_)));
    }

    #[test]
    fn failed_allocations_are_counted_and_invalid_frees_do_not_corrupt_stats() {
        let mut gdk = Gdk::new(1, HEAP_GUEST_BASE, ALLOCATION_GRANULARITY as usize);
        let mut image = Image::new(0x10, ALLOCATION_GRANULARITY as usize);
        let failed = gdk
            .call(
                &mut image,
                "xmem",
                "XMemVirtualAlloc",
                &[0, 2 * ALLOCATION_GRANULARITY, 0, 0],
            )
            .expect("allocation failure is a status, not an error");
        assert_eq!(failed.status, GdkStatus::OutOfMemory);
        assert_eq!(gdk.heap_stats().allocation_failures, 1);
        let invalid = gdk
            .call(&mut image, "xmem", "XMemVirtualFree", &[0, 0, 0])
            .expect("invalid free is a status");
        assert_eq!(invalid.status, GdkStatus::InvalidParameter);
        assert_eq!(gdk.heap_stats().free_requests, 0);
        assert_eq!(gdk.heap_stats().free_fragments, 1);
    }

    #[test]
    fn an_exhausted_heap_is_out_of_memory_not_a_wild_pointer() {
        let mut gdk = Gdk::new(1, HEAP_GUEST_BASE, 0x1_0000);
        let mut image = Image::new(0x10, 0x4_0000);
        let call = gdk
            .call(&mut image, "xmem", "XMemVirtualAlloc", &[0, 0x2_0000, 0, 0])
            .expect("alloc");
        assert_eq!(call.value, 0);
        assert_eq!(call.status, GdkStatus::OutOfMemory);
    }

    #[test]
    fn d3d12_refuses_a_device_and_records_why() {
        let mut gdk = gdk();
        let mut image = Image::new(0x10, 0x4_0000);
        let call = gdk
            .call(&mut image, "d3d12_xs.dll", "D3D12XCreateDevice", &[0, 0, 0])
            .expect("call");
        assert_eq!(call.value, 0);
        assert!(matches!(call.status, GdkStatus::NotSupported(_)));
        assert!(call.status.reason().unwrap().contains("Metal"));
        assert_eq!(gdk.unsupported(), 1);
        assert_eq!(gdk.calls().len(), 1);
        assert_eq!(gdk.calls()[0].module, "d3d12_xs");
    }

    #[test]
    fn an_unknown_module_is_an_error_not_a_silent_success() {
        let mut gdk = gdk();
        let mut image = Image::new(0x10, 0x4_0000);
        let error = gdk
            .call(&mut image, "made-up-module.dll", "MessageBoxW", &[0])
            .unwrap_err();
        assert!(matches!(error, GdkError::UnknownModule(_)));
        assert!(gdk.calls().is_empty());
    }

    #[test]
    fn an_unknown_export_is_recorded_as_not_implemented() {
        let mut gdk = gdk();
        let mut image = Image::new(0x10, 0x4_0000);
        let call = gdk
            .call(&mut image, "xmem", "XMemUnknownThing", &[])
            .expect("call");
        assert_eq!(call.value, 0);
        assert!(matches!(call.status, GdkStatus::NotImplemented(_)));
    }

    #[test]
    fn registry_console_mode_reads_a_dword_and_releases_its_handle() {
        let mut gdk = gdk();
        let mut image = Image::new(0x2000, 0x4_0000);
        let key = wide("Software\\Microsoft\\Windows NT\\CurrentVersion\\OEM");
        image.0[0x40..0x40 + key.len()].copy_from_slice(&key);
        let opened = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegOpenKeyW",
                &[0xffff_ffff_8000_0002, 0x40, 0x80],
            )
            .expect("open");
        assert_eq!(opened.value, 0, "ERROR_SUCCESS");
        let handle = u64::from_le_bytes(image.0[0x80..0x88].try_into().unwrap());
        assert_ne!(handle, 0);

        let name = wide("ConsoleMode");
        image.0[0x100..0x100 + name.len()].copy_from_slice(&name);
        image.0[0x160..0x164].copy_from_slice(&0xaaaa_u32.to_le_bytes());
        image.0[0x180..0x184].copy_from_slice(&4_u32.to_le_bytes());
        image.0[0x184..0x188].copy_from_slice(&0xdead_beef_u32.to_le_bytes());
        let queried = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegQueryValueExW",
                &[handle, 0x100, 0, 0x140, 0x160, 0x180],
            )
            .expect("query");
        assert_eq!(queried.value, 0, "ERROR_SUCCESS");
        assert_eq!(&image.0[0x140..0x144], &4_u32.to_le_bytes(), "REG_DWORD");
        assert_eq!(
            &image.0[0x160..0x164],
            &super::OEM_CONSOLE_MODE.to_le_bytes(),
            "a console type the guest accepts"
        );
        assert_eq!(
            &image.0[0x180..0x184],
            &4_u32.to_le_bytes(),
            "lpcbData is a DWORD"
        );
        assert_eq!(
            &image.0[0x184..0x188],
            &0xdead_beef_u32.to_le_bytes(),
            "lpcbData did not overrun its four bytes"
        );

        let closed = gdk
            .call(&mut image, "advapi32.dll", "RegCloseKey", &[handle])
            .expect("close");
        assert_eq!(closed.value, 0, "ERROR_SUCCESS");
        let after = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegQueryValueExW",
                &[handle, 0x100, 0, 0x140, 0x160, 0x180],
            )
            .expect("query after close");
        assert_eq!(after.value, 6, "a closed handle is invalid");
    }

    #[test]
    fn registry_answers_console_mode_case_insensitively() {
        let mut gdk = gdk();
        let mut image = Image::new(0x2000, 0x4_0000);
        let key = wide("software\\microsoft\\windows nt\\currentversion\\oem");
        image.0[0x40..0x40 + key.len()].copy_from_slice(&key);
        let opened = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegOpenKeyW",
                &[0x8000_0002, 0x40, 0x80],
            )
            .expect("open");
        assert_eq!(opened.value, 0);
        let handle = u64::from_le_bytes(image.0[0x80..0x88].try_into().unwrap());
        let name = wide("consolemode");
        image.0[0x100..0x100 + name.len()].copy_from_slice(&name);
        image.0[0x180..0x184].copy_from_slice(&4_u32.to_le_bytes());
        let queried = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegQueryValueExW",
                &[handle, 0x100, 0, 0x140, 0x160, 0x180],
            )
            .expect("query");
        assert_eq!(queried.value, 0, "registry names are case-insensitive");
    }

    #[test]
    fn registry_other_values_are_absent_and_leave_the_buffer_alone() {
        let mut gdk = gdk();
        let mut image = Image::new(0x2000, 0x4_0000);
        let key = wide("Software\\Microsoft\\Windows NT\\CurrentVersion\\OEM");
        image.0[0x40..0x40 + key.len()].copy_from_slice(&key);
        let opened = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegOpenKeyW",
                &[0x8000_0002, 0x40, 0x80],
            )
            .expect("open");
        assert_eq!(opened.value, 0);
        let handle = u64::from_le_bytes(image.0[0x80..0x88].try_into().unwrap());
        let name = wide("SomeOtherValue");
        image.0[0x100..0x100 + name.len()].copy_from_slice(&name);
        image.0[0x160..0x164].copy_from_slice(&0xaaaa_u32.to_le_bytes());
        image.0[0x180..0x184].copy_from_slice(&0x30_u32.to_le_bytes());
        let queried = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegQueryValueExW",
                &[handle, 0x100, 0, 0x140, 0x160, 0x180],
            )
            .expect("query");
        assert_eq!(queried.value, 2, "ERROR_FILE_NOT_FOUND");
        assert_eq!(
            &image.0[0x180..0x184],
            &0x30_u32.to_le_bytes(),
            "a missing value leaves lpcbData untouched"
        );
        assert_eq!(
            &image.0[0x160..0x164],
            &0xaaaa_u32.to_le_bytes(),
            "a missing value leaves the data untouched"
        );
    }

    #[test]
    fn registry_too_small_a_buffer_is_more_data_not_an_overwrite() {
        let mut gdk = gdk();
        let mut image = Image::new(0x2000, 0x4_0000);
        let key = wide("Software\\Microsoft\\Windows NT\\CurrentVersion\\OEM");
        image.0[0x40..0x40 + key.len()].copy_from_slice(&key);
        let opened = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegOpenKeyW",
                &[0x8000_0002, 0x40, 0x80],
            )
            .expect("open");
        assert_eq!(opened.value, 0);
        let handle = u64::from_le_bytes(image.0[0x80..0x88].try_into().unwrap());
        let name = wide("ConsoleMode");
        image.0[0x100..0x100 + name.len()].copy_from_slice(&name);
        image.0[0x160..0x164].copy_from_slice(&0xaaaa_u32.to_le_bytes());
        image.0[0x180..0x184].copy_from_slice(&2_u32.to_le_bytes());
        let queried = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegQueryValueExW",
                &[handle, 0x100, 0, 0x140, 0x160, 0x180],
            )
            .expect("query");
        assert_eq!(queried.value, 234, "ERROR_MORE_DATA");
        assert_eq!(
            &image.0[0x160..0x164],
            &0xaaaa_u32.to_le_bytes(),
            "a short buffer is not overwritten"
        );
        assert_eq!(
            &image.0[0x180..0x184],
            &4_u32.to_le_bytes(),
            "the required size is reported"
        );
    }

    #[test]
    fn registry_accepts_sign_extended_hives_and_rejects_unknown_ones() {
        let mut gdk = gdk();
        let mut image = Image::new(0x1000, 0x4_0000);
        let key = wide("Software\\Microsoft\\Windows NT\\CurrentVersion\\OEM");
        image.0[0x40..0x40 + key.len()].copy_from_slice(&key);
        let opened = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegOpenKeyW",
                &[0xffff_ffff_8000_0002, 0x40, 0x80],
            )
            .expect("sign-extended HKLM");
        assert_eq!(opened.value, 0);
        let rejected = gdk
            .call(
                &mut image,
                "advapi32.dll",
                "RegOpenKeyW",
                &[0x1234, 0x40, 0x80],
            )
            .expect("unknown hive");
        assert_eq!(rejected.value, 87, "ERROR_INVALID_PARAMETER");
        assert_eq!(
            gdk.registry_requests().len(),
            1,
            "only the accepted open is recorded"
        );
    }
}
