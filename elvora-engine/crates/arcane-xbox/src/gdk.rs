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
use std::fmt;

/// Conventional base for a detached GDK heap (the driver's `xbox-map` path). Loaded games use
/// the heap the loader reserved inside their own guest space.
pub const HEAP_GUEST_BASE: u64 = 0x7f00_0000_0000;
/// GDK allocations are naturally 64 KiB aligned.
pub const ALLOCATION_GRANULARITY: u64 = 0x1_0000;

/// The modules this layer answers for, in import-table spelling.
pub const GDK_MODULES: [&str; 4] = [
    "xgameruntime.dll",
    "xmem.dll",
    "d3d12_xs.dll",
    "kernel32.dll",
];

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
    bump: u64,
    allocations: Vec<Allocation>,
    calls: Vec<CallRecord>,
    title_id: u32,
    initialized: bool,
    active: bool,
}

impl Gdk {
    /// Binds the GDK allocator to a heap range that is already mapped in the guest space.
    ///
    /// `heap_bytes` is truncated to the allocation granularity; the loader reserves at least one
    /// granularity. No memory is allocated here, so `XMemVirtualAlloc` results are addresses the
    /// guest can dereference through the same [`Memory`] the interpreter uses.
    pub fn new(title_id: u32, heap_base: u64, heap_bytes: usize) -> Self {
        let heap_size = (u64::try_from(heap_bytes).unwrap_or(0) / ALLOCATION_GRANULARITY).max(1)
            * ALLOCATION_GRANULARITY;
        Self {
            heap_base,
            heap_size,
            bump: 0,
            allocations: Vec::new(),
            calls: Vec::new(),
            title_id,
            initialized: false,
            active: false,
        }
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
        HeapStats {
            total: self.heap_size,
            used,
            free: self.heap_size.saturating_sub(used),
            largest_free: self.heap_size.saturating_sub(self.bump),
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
        let module = normalize_module(module);
        if !GDK_MODULES
            .iter()
            .any(|known| normalize_module(known) == module)
        {
            return Err(GdkError::UnknownModule(module));
        }
        let (value, status) = match (module.as_str(), function) {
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
            ("xmem", "XMemVirtualAlloc") => self.virtual_alloc(arguments),
            ("xmem", "XMemVirtualFree") => self.virtual_free(arguments),
            ("xmem", "XMemGetStats") => self.get_stats(memory, arguments)?,
            ("d3d12_xs", function) if function.starts_with("D3D12X") => (
                0,
                GdkStatus::NotSupported(
                    "no D3D12.X device, queue or swap chain exists; the Metal translation \
                     backend is not implemented",
                ),
            ),
            _ => (
                0,
                GdkStatus::NotImplemented("export is not in the Elvora GDK table"),
            ),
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

    /// Appends a call made outside this layer (kernel32 thread APIs), so diagnostics keep the
    /// guest's call order.
    pub fn record(&mut self, module: &str, function: &str, status: GdkStatus) {
        self.calls.push(CallRecord {
            module: normalize_module(module),
            function: function.to_owned(),
            status,
        });
    }

    fn virtual_alloc(&mut self, arguments: &[u64]) -> (u64, GdkStatus) {
        let hint = arguments.first().copied().unwrap_or(0);
        let size = arguments.get(1).copied().unwrap_or(0);
        if size == 0 {
            return (0, GdkStatus::InvalidParameter);
        }
        let Some(aligned) = size
            .checked_add(ALLOCATION_GRANULARITY - 1)
            .map(|size| size & !(ALLOCATION_GRANULARITY - 1))
        else {
            return (0, GdkStatus::InvalidParameter);
        };
        // A fixed-address request is only honoured when it names an address inside this heap.
        let offset = if hint != 0 {
            match hint.checked_sub(self.heap_base) {
                Some(offset)
                    if offset % ALLOCATION_GRANULARITY == 0
                        && offset + aligned <= self.heap_size =>
                {
                    offset
                }
                _ => {
                    return (
                        0,
                        GdkStatus::NotSupported("a fixed address outside the GDK heap"),
                    )
                }
            }
        } else {
            self.bump
        };
        if offset + aligned > self.heap_size {
            return (0, GdkStatus::OutOfMemory);
        }
        if self.allocations.iter().any(|allocation| {
            !allocation.freed
                && allocation.offset < offset + aligned
                && allocation.offset + allocation.size > offset
        }) {
            return (0, GdkStatus::InvalidParameter);
        }
        self.allocations.push(Allocation {
            guest: self.heap_base + offset,
            offset,
            size: aligned,
            freed: false,
        });
        if hint == 0 {
            self.bump = offset + aligned;
        }
        (self.heap_base + offset, GdkStatus::Success)
    }

    fn virtual_free(&mut self, arguments: &[u64]) -> (u64, GdkStatus) {
        let address = arguments.first().copied().unwrap_or(0);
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
        allocation.freed = true;
        (0, GdkStatus::Success)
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

/// Whether `module` is one of the GDK modules this layer answers for.
pub fn is_gdk_module(module: &str) -> bool {
    let module = normalize_module(module);
    GDK_MODULES
        .iter()
        .any(|known| normalize_module(known) == module)
}

/// Whether an export is implemented, so the loader can bind it or report why it cannot.
///
/// `d3d12_xs` exports bind because the layer answers every `D3D12X*` call with a structured
/// `NotSupported` result — the call is recorded, not silently replaced.
pub fn resolve_export(module: &str, function: &str) -> Result<(), String> {
    let module = normalize_module(module);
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
        "d3d12_xs" => function.starts_with("D3D12X"),
        "kernel32" => crate::dispatch::is_thread_export("kernel32", function),
        _ => false,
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
            .call(&mut image, "user32.dll", "MessageBoxW", &[0])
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
}
