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
//! The heap is a separate guest region at [`HEAP_GUEST_BASE`]. A caller must read and write it
//! through [`Gdk::heap_read`] / [`Gdk::heap_write`]; a unified guest address space that would let
//! x86-64 code dereference an `XMemVirtualAlloc` pointer directly is not implemented yet.

use arcane_cpu::Memory;
use arcane_mem::GuestArena;
use std::fmt;

/// Where the GDK heap's guest addresses begin. Chosen to stay clear of the title image.
pub const HEAP_GUEST_BASE: u64 = 0x7f00_0000_0000;
/// GDK allocations are naturally 64 KiB aligned.
pub const ALLOCATION_GRANULARITY: u64 = 0x1_0000;

/// The modules this layer answers for, in import-table spelling.
pub const GDK_MODULES: [&str; 3] = ["xgameruntime.dll", "xmem.dll", "d3d12_xs.dll"];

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
    heap: GuestArena,
    heap_size: u64,
    bump: u64,
    allocations: Vec<Allocation>,
    calls: Vec<CallRecord>,
    title_id: u32,
    initialized: bool,
    active: bool,
}

impl Gdk {
    /// Reserves a heap of at least `heap_bytes`, rounded up to 64 KiB.
    pub fn new(title_id: u32, heap_bytes: usize) -> std::io::Result<Self> {
        let heap_bytes = usize::try_from(
            u64::try_from(heap_bytes)
                .unwrap_or(0)
                .div_ceil(ALLOCATION_GRANULARITY)
                .max(1)
                * ALLOCATION_GRANULARITY,
        )
        .unwrap_or(usize::MAX);
        let mut heap = GuestArena::reserve(heap_bytes)?;
        // The reservation is PROT_NONE; the GDK heap is always CPU-writable.
        heap.commit(0, heap.len(), true)?;
        Ok(Self {
            heap_size: u64::try_from(heap.len())
                .map_err(|_| std::io::Error::other("heap is too large"))?,
            heap,
            bump: 0,
            allocations: Vec::new(),
            calls: Vec::new(),
            title_id,
            initialized: false,
            active: false,
        })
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

    pub fn heap_read(&self, guest: u64, length: usize) -> Option<&[u8]> {
        let offset = usize::try_from(guest.checked_sub(HEAP_GUEST_BASE)?).ok()?;
        self.heap.read(offset, length).ok()
    }

    pub fn heap_write(&mut self, guest: u64, bytes: &[u8]) -> bool {
        let Some(offset) = guest
            .checked_sub(HEAP_GUEST_BASE)
            .and_then(|offset| usize::try_from(offset).ok())
        else {
            return false;
        };
        match self.heap.write(offset, bytes.len()) {
            Ok(slot) => {
                slot.copy_from_slice(bytes);
                true
            }
            Err(_) => false,
        }
    }

    /// Dispatches one guest import call.
    ///
    /// `memory` is the mapped title image, used for out-parameters the title passes by pointer
    /// (for example the title-id destination). The heap is separate and is not part of `memory`.
    pub fn call(
        &mut self,
        memory: &mut dyn Memory,
        module: &str,
        function: &str,
        arguments: &[u64],
    ) -> Result<GdkCall, GdkError> {
        let module = normalize_module(module);
        if !GDK_MODULES.iter().any(|known| normalize_module(known) == module) {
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
            match hint.checked_sub(HEAP_GUEST_BASE) {
                Some(offset) if offset % ALLOCATION_GRANULARITY == 0 && offset + aligned <= self.heap_size => offset,
                _ => return (0, GdkStatus::NotSupported("a fixed address outside the GDK heap")),
            }
        } else {
            self.bump
        };
        if offset + aligned > self.heap_size {
            return (0, GdkStatus::OutOfMemory);
        }
        if self
            .allocations
            .iter()
            .any(|allocation| !allocation.freed && allocation.offset < offset + aligned && allocation.offset + allocation.size > offset)
        {
            return (0, GdkStatus::InvalidParameter);
        }
        self.allocations.push(Allocation {
            guest: HEAP_GUEST_BASE + offset,
            offset,
            size: aligned,
            freed: false,
        });
        if hint == 0 {
            self.bump = offset + aligned;
        }
        (HEAP_GUEST_BASE + offset, GdkStatus::Success)
    }

    fn virtual_free(&mut self, arguments: &[u64]) -> (u64, GdkStatus) {
        let address = arguments.first().copied().unwrap_or(0);
        let Some(offset) = address.checked_sub(HEAP_GUEST_BASE) else {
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
        for (slot, value) in bytes.chunks_mut(8).zip([
            stats.total,
            stats.used,
            stats.free,
            stats.largest_free,
        ]) {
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
        "xmem" => matches!(function, "XMemVirtualAlloc" | "XMemVirtualFree" | "XMemGetStats"),
        "d3d12_xs" => function.starts_with("D3D12X"),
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

    /// A fake title image: guest addresses are indices into a byte vector.
    struct Image(Vec<u8>);

    impl Memory for Image {
        fn read(&self, address: u64, out: &mut [u8]) -> Result<(), CpuError> {
            let start = usize::try_from(address).map_err(|_| CpuError::Memory {
                rip: address,
                length: out.len(),
            })?;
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
            let start = usize::try_from(address).map_err(|_| CpuError::Memory {
                rip: address,
                length: bytes.len(),
            })?;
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
        Gdk::new(0x1234_5678, 0x4_0000).expect("heap")
    }

    #[test]
    fn initializes_and_reports_the_title_id() {
        let mut gdk = gdk();
        let mut image = Image(vec![0_u8; 0x100]);
        assert!(!gdk.initialized());
        let call = gdk
            .call(&mut image, "xgameruntime.dll", "XGameRuntimeInitialize", &[])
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
        let mut image = Image(vec![0_u8; 0x100]);
        let first = gdk
            .call(&mut image, "xmem.dll", "XMemVirtualAlloc", &[0, 0x100, 0, 0])
            .expect("alloc");
        let second = gdk
            .call(&mut image, "xmem.dll", "XMemVirtualAlloc", &[0, 0x2100, 0, 0])
            .expect("alloc");
        assert_eq!(first.value, HEAP_GUEST_BASE);
        assert_eq!(second.value, HEAP_GUEST_BASE + ALLOCATION_GRANULARITY);
        assert_eq!(second.value % ALLOCATION_GRANULARITY, 0);
        assert_eq!(gdk.allocations().len(), 2);
        // Each allocation is rounded up to the 64 KiB granularity.
        assert_eq!(gdk.allocations()[1].size, ALLOCATION_GRANULARITY);
        assert!(gdk.heap_write(HEAP_GUEST_BASE, b"hello"));
        assert_eq!(gdk.heap_read(HEAP_GUEST_BASE, 5), Some(&b"hello"[..]));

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
        let mut gdk = Gdk::new(1, 0x1_0000).expect("heap");
        let mut image = Image(vec![0_u8; 0x10]);
        let call = gdk
            .call(&mut image, "xmem", "XMemVirtualAlloc", &[0, 0x2_0000, 0, 0])
            .expect("alloc");
        assert_eq!(call.value, 0);
        assert_eq!(call.status, GdkStatus::OutOfMemory);
    }

    #[test]
    fn d3d12_refuses_a_device_and_records_why() {
        let mut gdk = gdk();
        let mut image = Image(vec![0_u8; 0x10]);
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
        let mut image = Image(vec![0_u8; 0x10]);
        let error = gdk
            .call(&mut image, "kernel32.dll", "Sleep", &[0])
            .unwrap_err();
        assert!(matches!(error, GdkError::UnknownModule(_)));
        assert!(gdk.calls().is_empty());
    }

    #[test]
    fn an_unknown_export_is_recorded_as_not_implemented() {
        let mut gdk = gdk();
        let mut image = Image(vec![0_u8; 0x10]);
        let call = gdk
            .call(&mut image, "xmem", "XMemUnknownThing", &[])
            .expect("call");
        assert_eq!(call.value, 0);
        assert!(matches!(call.status, GdkStatus::NotImplemented(_)));
    }
}
