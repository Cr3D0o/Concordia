//! The D3D12.X device object GTA VI asks for through `d3d12_xs!D3D12XboxCreateDevice`.
//!
//! The guest sees a real COM interface: a guest-allocated vtable whose entries are host-call
//! tokens interpreted by the existing ARCADE interpreter. The object owns the genuine Metal
//! device created by Part 1; it is not a dummy pointer and it creates no second GPU manager.
//! Command queues, swap chains, resources and shader execution are deliberately outside this
//! milestone. Their vtable slots report `E_NOTIMPL` without writing a fabricated object.

use arcane_platform::gpu::{MetalBackend, MetalInfo};
use std::sync::{Arc, Weak};

/// `ID3D12Device11`, the interface GTA VI requests at the observed creation call.
pub(crate) const ID3D12_DEVICE11: [u8; 16] = [
    0x44, 0xc3, 0x05, 0x54, 0x57, 0xd4, 0x4e, 0x44, 0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a, 0xee, 0x39,
];
/// The base `ID3D12Device` interface, whose methods are the prefix of the device-11 table.
pub(crate) const ID3D12_DEVICE: [u8; 16] = [
    0xf1, 0x19, 0x98, 0x18, 0xb6, 0x1d, 0x57, 0x4b, 0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7,
];
/// `IID_IUnknown`.
pub(crate) const IID_IUNKNOWN: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

/// The observed `D3D12XBOX_CREATE_DEVICE_PARAMETERS.Version`.
pub(crate) const SDK_VERSION: u32 = 0x0002_0004;
/// The full published creation-parameter block. The title initializes the first 0x40 bytes and
/// keeps the caller's XMM state at +0x50; the call itself must be given a readable 0x50 bytes.
pub(crate) const CREATE_PARAMETERS_BYTES: u64 = 0x50;
/// `ID3D12Device11` has 160 entries through the console additions observed at 0x428.
pub(crate) const DEVICE_SLOT_COUNT: usize = 160;

/// The guest object's method table. Only the methods this milestone actually implements have
/// names; every other slot routes to `D3D12DeviceUnsupported`, which returns E_NOTIMPL and never
/// writes a fake queue, resource or swap chain.
pub(crate) const DEVICE_METHODS: [&str; DEVICE_SLOT_COUNT] = {
    let mut methods = ["D3D12DeviceUnsupported"; DEVICE_SLOT_COUNT];
    methods[0] = "D3D12QueryInterface";
    methods[1] = "D3D12AddRef";
    methods[2] = "D3D12Release";
    methods[7] = "D3D12GetNodeCount";
    methods[8] = "D3D12CreateCommandQueue";
    methods[13] = "D3D12CheckFeatureSupport";
    methods[26] = "D3D12GetCustomHeapProperties";
    methods[37] = "D3D12GetDeviceRemovedReason";
    methods[49] = "D3D12DeviceSlot49";
    methods
};

/// Argument counts for the device methods, including `this`. The hidden-return
/// `GetCustomHeapProperties` uses four registers exactly like the observed console call.
pub(crate) fn argument_count(function: &str) -> Option<usize> {
    Some(match function {
        "D3D12XboxCreateDevice" => 4,
        "D3D12QueryInterface" => 3,
        "D3D12AddRef" | "D3D12Release" => 1,
        "D3D12GetNodeCount" | "D3D12GetDeviceRemovedReason" => 1,
        "D3D12CheckFeatureSupport" => 4,
        "D3D12GetCustomHeapProperties" => 4,
        "D3D12CreateCommandQueue" => 4,
        "D3D12DeviceSlot49" => 8,
        "D3D12DeviceUnsupported" => 8,
        _ => return None,
    })
}

/// Whether a host name is one of the named slots in the guest device's vtable. A similarly
/// prefixed export such as `D3D12XCreateDevice` must not be mistaken for an indirect method.
pub(crate) fn is_device_method(function: &str) -> bool {
    DEVICE_METHODS.contains(&function)
}

/// Facts a creation call must carry. Only fields verified at the real call site are interpreted;
/// the rest are recorded without being given unverified semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CreateParameters {
    pub version: u32,
}

impl CreateParameters {
    pub(crate) fn parse(bytes: &[u8; CREATE_PARAMETERS_BYTES as usize]) -> Self {
        Self {
            version: u32::from_le_bytes(bytes[0..4].try_into().expect("version")),
        }
    }
}

/// The one device state owned by a `Gdk`. The guest object and vtable are process-owned guest
/// heap storage; the Metal backend is dropped when the last guest reference is released.
pub(crate) struct State {
    pub(crate) object: Option<u64>,
    pub(crate) refs: u32,
    pub(crate) metal: Option<Arc<MetalBackend>>,
    /// The Part 1 backend remains reachable while `xbox-start` holds its Arc. Releasing the last
    /// guest reference drops the strong reference; a later create can upgrade this weak one
    /// without creating a second Metal device.
    pub(crate) backend: Option<Weak<MetalBackend>>,
    pub(crate) info: Option<MetalInfo>,
    pub(crate) create_calls: u64,
    pub(crate) created_any: bool,
    pub(crate) last_create_hresult: Option<u32>,
    pub(crate) last_method: Option<String>,
    pub(crate) last_method_hresult: Option<u32>,
    pub(crate) unsupported_slots: Vec<usize>,
}

impl State {
    pub(crate) fn new() -> Self {
        Self {
            object: None,
            refs: 0,
            metal: None,
            backend: None,
            info: None,
            create_calls: 0,
            created_any: false,
            last_create_hresult: None,
            last_method: None,
            last_method_hresult: None,
            unsupported_slots: Vec::new(),
        }
    }

    pub(crate) fn set_metal(&mut self, metal: Arc<MetalBackend>) {
        self.backend = Some(Arc::downgrade(&metal));
        self.metal = Some(metal);
    }

    /// Recreate the strong reference from the Part 1 process-owned backend after a final guest
    /// release. Returns false when `xbox-start` no longer holds the backend.
    pub(crate) fn restore_metal(&mut self) -> bool {
        let Some(metal) = self.backend.as_ref().and_then(Weak::upgrade) else {
            return false;
        };
        self.metal = Some(metal);
        self.info = self.metal.as_ref().map(|metal| metal.info());
        true
    }

    pub(crate) fn adopt(&mut self, object: u64) {
        self.object = Some(object);
        self.refs = 1;
        self.created_any = true;
        self.info = self.metal.as_ref().map(|metal| metal.info());
    }

    pub(crate) fn valid(&self, this: u64) -> bool {
        self.object == Some(this) && self.refs > 0 && self.metal.is_some()
    }

    pub(crate) fn add_ref(&mut self) -> u32 {
        self.refs = self.refs.saturating_add(1);
        self.refs
    }

    /// Returns the remaining count. Releasing the final reference drops the Metal backend; the
    /// guest vtable block remains process-owned and is reused by a later create call.
    pub(crate) fn release(&mut self) -> u32 {
        if self.refs == 0 {
            return 0;
        }
        self.refs -= 1;
        if self.refs == 0 {
            self.metal = None;
            self.info = None;
        }
        self.refs
    }

    pub(crate) fn note(&mut self, method: &str, hresult: u32) {
        self.last_method = Some(method.to_owned());
        self.last_method_hresult = Some(hresult);
    }

    pub(crate) fn note_unsupported(&mut self, slot: usize, hresult: u32) {
        self.note(&format!("slot {slot} (unsupported)"), hresult);
        if !self.unsupported_slots.contains(&slot) && self.unsupported_slots.len() < 32 {
            self.unsupported_slots.push(slot);
        }
    }

    pub(crate) fn status(&self) -> Status {
        Status {
            create_calls: self.create_calls,
            created: self.refs > 0 && self.metal.is_some(),
            created_any: self.created_any,
            last_create_hresult: self.last_create_hresult,
            object: self.object,
            device: self.info.as_ref().map(|info| info.name.clone()),
            last_method: self.last_method.clone(),
            last_method_hresult: self.last_method_hresult,
            unsupported_slots: self.unsupported_slots.clone(),
        }
    }
}

/// Observable result for `xbox-start`'s H GFX line. It reports only what happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub create_calls: u64,
    pub created: bool,
    pub created_any: bool,
    pub last_create_hresult: Option<u32>,
    pub object: Option<u64>,
    pub device: Option<String>,
    pub last_method: Option<String>,
    pub last_method_hresult: Option<u32>,
    pub unsupported_slots: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_backend_is_send_and_sync_for_the_gdk_mutex() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<MetalBackend>();
    }

    #[test]
    fn the_device_iids_are_the_observed_little_endian_values() {
        assert_eq!(
            ID3D12_DEVICE11,
            [
                0x44, 0xc3, 0x05, 0x54, 0x57, 0xd4, 0x4e, 0x44, 0xb4, 0xdd, 0x23, 0x66, 0xe4,
                0x5a, 0xee, 0x39,
            ]
        );
        assert_eq!(ID3D12_DEVICE[0..4], [0xf1, 0x19, 0x98, 0x18]);
        assert_eq!(IID_IUNKNOWN[8..], [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    }

    #[test]
    fn observed_version_is_read_from_its_real_offset() {
        let mut bytes = [0_u8; CREATE_PARAMETERS_BYTES as usize];
        bytes[0..4].copy_from_slice(&SDK_VERSION.to_le_bytes());
        assert_eq!(
            CreateParameters::parse(&bytes),
            CreateParameters { version: SDK_VERSION }
        );
    }
}
