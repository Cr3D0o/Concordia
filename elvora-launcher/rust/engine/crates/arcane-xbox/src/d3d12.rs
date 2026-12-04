//! The D3D12.X device object GTA VI asks for through `d3d12_xs!D3D12XboxCreateDevice`.
//!
//! The guest sees a real COM interface: a guest-allocated vtable whose entries are host-call
//! tokens interpreted by the existing ARCADE interpreter. The object owns the genuine Metal
//! device created by Part 1; it is not a dummy pointer and it creates no second GPU manager.
//! Part 4 adds genuine `ID3D12CommandQueue` objects over Metal command queues. Part 5 adds
//! genuine `ID3D12Fence` objects over `MTLSharedEvent`, including CPU signals, queue signals and
//! waits, and completion notifications. Swap chains, command lists and shader execution remain
//! explicit refusals rather than fabricated success.

use arcane_platform::gpu::{MetalBackend, MetalFence, MetalInfo};
pub(crate) use arcane_platform::gpu::{
    MetalBuffer, MetalCommandQueue, MetalResourceStorage, MetalSubmission, MetalTexture,
    MetalTextureSpec, MetalTextureType,
};
use std::collections::HashMap;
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

/// `ID3D12Resource`, the interface returned by committed-resource creation.
pub(crate) const ID3D12_RESOURCE: [u8; 16] = [
    0xbe, 0x42, 0x64, 0x69, 0x2e, 0xa7, 0x59, 0x40, 0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad,
];

/// `ID3D12CommandQueue`, the interface returned by committed command-queue creation.
pub(crate) const ID3D12_COMMAND_QUEUE: [u8; 16] = [
    0xa6, 0x70, 0xc8, 0x0e, 0x7e, 0x5d, 0x22, 0x4c, 0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed,
];

/// `ID3D12Fence`, the base fence interface GTA VI requests after device creation.
pub(crate) const ID3D12_FENCE: [u8; 16] = [
    0xcf, 0x3d, 0x75, 0x0a, 0xd8, 0xc4, 0x91, 0x4b, 0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76,
];
/// The base `ID3D12Fence` table has eleven entries: IUnknown, four object methods, then
/// `GetCompletedValue`, `SetEventOnCompletion` and `Signal`.
pub(crate) const FENCE_SLOT_COUNT: usize = 11;
pub(crate) const FENCE_METHODS: [&str; FENCE_SLOT_COUNT] = [
    "D3D12FenceQueryInterface",
    "D3D12FenceAddRef",
    "D3D12FenceRelease",
    "D3D12FenceSetPrivateData",
    "D3D12FenceSetPrivateDataInterface",
    "D3D12FenceGetPrivateData",
    "D3D12FenceSetName",
    "D3D12FenceGetDevice",
    "D3D12FenceGetCompletedValue",
    "D3D12FenceSetEventOnCompletion",
    "D3D12FenceSignal",
];

pub(crate) fn fence_argument_count(function: &str) -> Option<usize> {
    Some(match function {
        "D3D12FenceQueryInterface" => 3,
        "D3D12FenceAddRef" | "D3D12FenceRelease" | "D3D12FenceGetCompletedValue" => 1,
        "D3D12FenceSetPrivateData" | "D3D12FenceGetPrivateData" => 4,
        "D3D12FenceSetPrivateDataInterface" => 3,
        "D3D12FenceSetName" | "D3D12FenceSignal" => 2,
        "D3D12FenceGetDevice" => 3,
        "D3D12FenceSetEventOnCompletion" => 3,
        _ => return None,
    })
}

pub(crate) fn is_fence_method(function: &str) -> bool {
    FENCE_METHODS.contains(&function)
}

/// `D3D12_FENCE_FLAG_SHARED`: the only fence flag GTA VI has requested. A non-shared fence is
/// still backed by a local `MTLSharedEvent`; no cross-process handle is fabricated.
pub(crate) const FENCE_FLAG_SHARED: u32 = 0x1;

/// The desktop `ID3D12CommandQueue` table has nineteen entries through `GetDesc`.
pub(crate) const QUEUE_SLOT_COUNT: usize = 19;
pub(crate) const QUEUE_METHODS: [&str; QUEUE_SLOT_COUNT] = [
    "D3D12CommandQueueQueryInterface",
    "D3D12CommandQueueAddRef",
    "D3D12CommandQueueRelease",
    "D3D12CommandQueueSetPrivateData",
    "D3D12CommandQueueSetPrivateDataInterface",
    "D3D12CommandQueueGetPrivateData",
    "D3D12CommandQueueSetName",
    "D3D12CommandQueueGetDevice",
    "D3D12CommandQueueUpdateTileMappings",
    "D3D12CommandQueueCopyTileMappings",
    "D3D12CommandQueueExecuteCommandLists",
    "D3D12CommandQueueSetMarker",
    "D3D12CommandQueueBeginEvent",
    "D3D12CommandQueueEndEvent",
    "D3D12CommandQueueSignal",
    "D3D12CommandQueueWait",
    "D3D12CommandQueueGetTimestampFrequency",
    "D3D12CommandQueueGetClockCalibration",
    "D3D12CommandQueueGetDesc",
];

pub(crate) fn queue_argument_count(function: &str) -> Option<usize> {
    Some(match function {
        "D3D12CommandQueueQueryInterface" => 3,
        "D3D12CommandQueueAddRef" | "D3D12CommandQueueRelease" => 1,
        "D3D12CommandQueueSetPrivateData" | "D3D12CommandQueueGetPrivateData" => 4,
        "D3D12CommandQueueSetPrivateDataInterface" => 3,
        "D3D12CommandQueueSetName"
        | "D3D12CommandQueueGetDesc"
        | "D3D12CommandQueueGetTimestampFrequency" => 2,
        "D3D12CommandQueueGetDevice" => 3,
        "D3D12CommandQueueExecuteCommandLists" => 3,
        "D3D12CommandQueueUpdateTileMappings" => 9,
        "D3D12CommandQueueCopyTileMappings" => 7,
        "D3D12CommandQueueSetMarker"
        | "D3D12CommandQueueBeginEvent"
        | "D3D12CommandQueueSignal"
        | "D3D12CommandQueueWait"
        | "D3D12CommandQueueGetClockCalibration" => 3,
        "D3D12CommandQueueEndEvent" => 1,
        _ => return None,
    })
}

pub(crate) fn is_queue_method(function: &str) -> bool {
    QUEUE_METHODS.contains(&function)
}

pub(crate) const QUEUE_DESC_BYTES: usize = 16;

/// The only queue flag with guest-visible meaning here. Metal does not expose a GPU-timeout
/// policy, so the flag is retained as validated metadata rather than translated to native state.
pub(crate) const COMMAND_QUEUE_FLAG_DISABLE_GPU_TIMEOUT: u32 = 0x1;

/// The published `D3D12_COMMAND_QUEUE_DESC`. Queue priority and flags are metadata: Metal has a
/// single command-queue object and does not expose the D3D12 priority classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct QueueDesc {
    pub list_type: u32,
    pub priority: i32,
    pub flags: u32,
    pub node_mask: u32,
}

impl QueueDesc {
    pub(crate) fn parse(bytes: &[u8; QUEUE_DESC_BYTES]) -> Self {
        Self {
            list_type: u32::from_le_bytes(bytes[0..4].try_into().expect("queue type")),
            priority: i32::from_le_bytes(bytes[4..8].try_into().expect("queue priority")),
            flags: u32::from_le_bytes(bytes[8..12].try_into().expect("queue flags")),
            node_mask: u32::from_le_bytes(bytes[12..16].try_into().expect("queue node mask")),
        }
    }

    pub(crate) fn to_bytes(self) -> [u8; QUEUE_DESC_BYTES] {
        let mut bytes = [0_u8; QUEUE_DESC_BYTES];
        bytes[0..4].copy_from_slice(&self.list_type.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.priority.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.flags.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.node_mask.to_le_bytes());
        bytes
    }

    pub(crate) fn type_name(self) -> &'static str {
        match self.list_type {
            0 => "DIRECT",
            1 => "BUNDLE",
            2 => "COMPUTE",
            3 => "COPY",
            _ => "UNKNOWN",
        }
    }

    pub(crate) fn validate(self) -> Result<(), &'static str> {
        if !matches!(self.list_type, 0 | 2 | 3) {
            return Err("D3D12_COMMAND_LIST_TYPE must be DIRECT, COMPUTE or COPY (BUNDLE is not a queue type)");
        }
        if !matches!(self.priority, 0 | 100 | 10_000) {
            return Err("queue priority must be NORMAL, HIGH or GLOBAL_REALTIME");
        }
        if self.flags & !COMMAND_QUEUE_FLAG_DISABLE_GPU_TIMEOUT != 0 {
            return Err("queue flags contain an unsupported bit");
        }
        if self.node_mask > 1 {
            return Err("queue node mask must address node 0 or 1");
        }
        Ok(())
    }

    /// The console's slot-48 descriptor is 32 bytes: the desktop fields followed by four
    /// console words. The documented console mapping keeps the DISABLE_GPU_TIMEOUT bit, maps
    /// type `0x10` to COPY, normalizes an unknown priority and uses the first node. The extra
    /// words are retained by the caller for diagnostics, not given invented meanings.
    pub(crate) fn parse_console(bytes: &[u8; 32]) -> Self {
        let mut base = [0_u8; QUEUE_DESC_BYTES];
        base.copy_from_slice(&bytes[..QUEUE_DESC_BYTES]);
        let mut desc = Self::parse(&base);
        if desc.list_type == 0x10 {
            desc.list_type = 3;
        }
        // Console descriptors use the same bit 0 for the timeout policy as the canonical
        // D3D12 value. Drop every other bit without inventing native state.
        let timeout = desc.flags & COMMAND_QUEUE_FLAG_DISABLE_GPU_TIMEOUT != 0;
        desc.flags = if timeout {
            COMMAND_QUEUE_FLAG_DISABLE_GPU_TIMEOUT
        } else {
            0
        };
        if !matches!(desc.priority, 0 | 100 | 10_000) {
            desc.priority = 0;
        }
        desc.node_mask = 0;
        desc
    }
}

/// The resource object table. The desktop `ID3D12Resource` table has fifteen entries through
/// `GetHeapProperties`; the console object keeps the same prefix.
pub(crate) const RESOURCE_SLOT_COUNT: usize = 15;
pub(crate) const RESOURCE_METHODS: [&str; RESOURCE_SLOT_COUNT] = [
    "D3D12ResourceQueryInterface",
    "D3D12ResourceAddRef",
    "D3D12ResourceRelease",
    "D3D12ResourceUnsupported",
    "D3D12ResourceUnsupported",
    "D3D12ResourceUnsupported",
    "D3D12ResourceSetName",
    "D3D12ResourceGetDevice",
    "D3D12ResourceMap",
    "D3D12ResourceUnmap",
    "D3D12ResourceGetDesc",
    "D3D12ResourceGetGPUVirtualAddress",
    "D3D12ResourceWriteToSubresource",
    "D3D12ResourceReadFromSubresource",
    "D3D12ResourceGetHeapProperties",
];

pub(crate) fn resource_argument_count(function: &str) -> Option<usize> {
    Some(match function {
        "D3D12ResourceQueryInterface" => 3,
        "D3D12ResourceAddRef" | "D3D12ResourceRelease" | "D3D12ResourceGetGPUVirtualAddress" => 1,
        "D3D12ResourceGetDevice" => 3,
        "D3D12ResourceSetName" | "D3D12ResourceGetDesc" => 2,
        "D3D12ResourceMap" => 4,
        "D3D12ResourceUnmap" => 3,
        "D3D12ResourceWriteToSubresource" | "D3D12ResourceReadFromSubresource" => 6,
        "D3D12ResourceGetHeapProperties" => 3,
        "D3D12ResourceUnsupported" => 8,
        _ => return None,
    })
}

pub(crate) fn is_resource_method(function: &str) -> bool {
    RESOURCE_METHODS.contains(&function)
}

pub(crate) const RESOURCE_DESC_BYTES: usize = 56;
pub(crate) const HEAP_PROPERTIES_BYTES: usize = 20;

/// The fields of the published 56-byte `D3D12_RESOURCE_DESC`. Fields are read only after the
/// caller's full descriptor has been validated as readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResourceDesc {
    pub dimension: u32,
    pub alignment: u64,
    pub width: u64,
    pub height: u32,
    pub depth_or_array: u16,
    pub mip_levels: u16,
    pub format: u32,
    pub sample_count: u32,
    pub sample_quality: u32,
    pub layout: u32,
    pub flags: u32,
}

impl ResourceDesc {
    pub(crate) fn parse(bytes: &[u8; RESOURCE_DESC_BYTES]) -> Self {
        Self {
            dimension: u32::from_le_bytes(bytes[0..4].try_into().expect("dimension")),
            alignment: u64::from_le_bytes(bytes[8..16].try_into().expect("alignment")),
            width: u64::from_le_bytes(bytes[16..24].try_into().expect("width")),
            height: u32::from_le_bytes(bytes[24..28].try_into().expect("height")),
            depth_or_array: u16::from_le_bytes(bytes[28..30].try_into().expect("depth")),
            mip_levels: u16::from_le_bytes(bytes[30..32].try_into().expect("mips")),
            format: u32::from_le_bytes(bytes[32..36].try_into().expect("format")),
            sample_count: u32::from_le_bytes(bytes[36..40].try_into().expect("samples")),
            sample_quality: u32::from_le_bytes(bytes[40..44].try_into().expect("quality")),
            layout: u32::from_le_bytes(bytes[44..48].try_into().expect("layout")),
            flags: u32::from_le_bytes(bytes[48..52].try_into().expect("flags")),
        }
    }

    pub(crate) fn is_buffer(self) -> bool {
        self.dimension == 1
    }

    pub(crate) fn to_bytes(self) -> [u8; RESOURCE_DESC_BYTES] {
        let mut bytes = [0_u8; RESOURCE_DESC_BYTES];
        bytes[0..4].copy_from_slice(&self.dimension.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.alignment.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.width.to_le_bytes());
        bytes[24..28].copy_from_slice(&self.height.to_le_bytes());
        bytes[28..30].copy_from_slice(&self.depth_or_array.to_le_bytes());
        bytes[30..32].copy_from_slice(&self.mip_levels.to_le_bytes());
        bytes[32..36].copy_from_slice(&self.format.to_le_bytes());
        bytes[36..40].copy_from_slice(&self.sample_count.to_le_bytes());
        bytes[40..44].copy_from_slice(&self.sample_quality.to_le_bytes());
        bytes[44..48].copy_from_slice(&self.layout.to_le_bytes());
        bytes[48..52].copy_from_slice(&self.flags.to_le_bytes());
        bytes
    }

    /// Approximate native footprint for diagnostics and bounded-accounting. The actual Metal
    /// buffer length is read back from Metal; this estimate covers textures, which have no
    /// public `length` accessor.
    pub(crate) fn estimated_bytes(self) -> u64 {
        if self.is_buffer() {
            return self.width;
        }
        let Some((block_bytes, block_width, block_height)) = format_blocks(self.format) else {
            return 0;
        };
        let mut bytes = 0_u64;
        let mut width = self.width.max(1);
        let mut height = u64::from(self.height.max(1));
        let slices = u64::from(self.depth_or_array.max(1));
        for _ in 0..self.mip_levels.max(1) {
            let blocks_x = width.div_ceil(block_width);
            let blocks_y = height.div_ceil(block_height);
            bytes = bytes.saturating_add(
                blocks_x
                    .saturating_mul(blocks_y)
                    .saturating_mul(block_bytes)
                    .saturating_mul(slices),
            );
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeapProperties {
    pub kind: u32,
    pub cpu_pages: u32,
    pub pool: u32,
    pub creation_nodes: u32,
    pub visible_nodes: u32,
}

impl HeapProperties {
    pub(crate) fn parse(bytes: &[u8; HEAP_PROPERTIES_BYTES]) -> Self {
        Self {
            kind: u32::from_le_bytes(bytes[0..4].try_into().expect("heap type")),
            cpu_pages: u32::from_le_bytes(bytes[4..8].try_into().expect("cpu pages")),
            pool: u32::from_le_bytes(bytes[8..12].try_into().expect("pool")),
            creation_nodes: u32::from_le_bytes(bytes[12..16].try_into().expect("creation")),
            visible_nodes: u32::from_le_bytes(bytes[16..20].try_into().expect("visible")),
        }
    }

    pub(crate) fn to_bytes(self) -> [u8; HEAP_PROPERTIES_BYTES] {
        let mut bytes = [0_u8; HEAP_PROPERTIES_BYTES];
        for (offset, value) in [
            self.kind,
            self.cpu_pages,
            self.pool,
            self.creation_nodes,
            self.visible_nodes,
        ]
        .into_iter()
        .enumerate()
        {
            bytes[offset * 4..offset * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResourceKind {
    Buffer,
    Texture,
}

pub(crate) enum NativeResource {
    Buffer(MetalBuffer),
    Texture(MetalTexture),
}

/// One guest-visible resource and its native allocation. The resource object storage and the
/// map entry are removed together on the final `Release`; a later create may reuse the guest
/// block, which is why a stale guest call is rejected by the resource membership check, not by
/// trusting the vtable bytes alone.
pub(crate) struct ResourceRecord {
    pub refs: u32,
    pub kind: ResourceKind,
    pub desc: ResourceDesc,
    pub heap: HeapProperties,
    pub mapped: Option<u64>,
    pub native: NativeResource,
    pub bytes: u64,
}

/// One guest-visible command queue. It owns one real `MTLCommandQueue` and one device
/// reference; a final `Release` destroys both. A submission status is recorded only after Metal
/// has returned from `wait_until_completed`.
pub(crate) struct QueueRecord {
    pub refs: u32,
    pub desc: QueueDesc,
    /// Shared so a pending Metal completion handler can keep the native queue alive without
    /// holding the GDK lock. Queue order remains the single `MTLCommandQueue`'s order.
    pub native: Arc<MetalCommandQueue>,
    pub submissions: u64,
    pub last_submission: Option<MetalSubmission>,
}

/// One guest-visible `ID3D12Fence` and its real shared event. The Arc is also retained by every
/// pending queue signal or event waiter, so releasing the guest reference cannot free a native
/// event that Metal will still signal.
pub(crate) struct FenceRecord {
    pub refs: u32,
    pub flags: u32,
    pub native: Arc<MetalFence>,
}

impl ResourceRecord {
    pub(crate) fn buffer(&self) -> Option<&MetalBuffer> {
        match &self.native {
            NativeResource::Buffer(buffer) => Some(buffer),
            NativeResource::Texture(_) => None,
        }
    }
}

pub(crate) fn format_blocks(format: u32) -> Option<(u64, u64, u64)> {
    Some(match format {
        // One texel per block.
        2..=4 => (16, 1, 1),
        10 | 11 | 16 | 17 => (8, 1, 1),
        24 | 25 | 28 | 29 | 30 | 31 | 41 | 42 | 43 | 87 | 91 => (4, 1, 1),
        49 | 50 | 54 | 55 | 56 => (2, 1, 1),
        61 | 62 => (1, 1, 1),
        // Depth formats.
        40 | 45 => (4, 1, 1),
        // BC formats are four-by-four blocks.
        71 | 72 | 74 | 75 | 77 | 78 | 80 | 81 | 83 | 84 => (8, 4, 4),
        95 | 96 | 98 | 99 => (16, 4, 4),
        _ => return None,
    })
}

pub(crate) fn format_pixel_format(format: u32) -> Option<metal::MTLPixelFormat> {
    use metal::MTLPixelFormat as M;
    Some(match format {
        2 => M::RGBA32Float,
        3 => M::RGBA32Uint,
        4 => M::RGBA32Sint,
        10 => M::RGBA16Float,
        11 => M::RGBA16Unorm,
        16 => M::RG32Float,
        17 => M::RG32Uint,
        24 => M::RGB10A2Unorm,
        26 => M::RG11B10Float,
        28 => M::RGBA8Unorm,
        29 => M::RGBA8Unorm_sRGB,
        30 => M::RGBA8Uint,
        34 => M::RG16Float,
        35 => M::RG16Unorm,
        41 => M::R32Float,
        42 => M::R32Uint,
        43 => M::R32Sint,
        49 => M::RG8Unorm,
        54 => M::R16Float,
        55 => M::Depth16Unorm,
        56 => M::R16Unorm,
        61 => M::R8Unorm,
        40 => M::Depth32Float,
        45 => M::Depth32Float_Stencil8,
        87 => M::BGRA8Unorm,
        91 => M::BGRA8Unorm_sRGB,
        71 => M::BC1_RGBA,
        72 => M::BC1_RGBA_sRGB,
        74 => M::BC2_RGBA,
        75 => M::BC2_RGBA_sRGB,
        77 => M::BC3_RGBA,
        78 => M::BC3_RGBA_sRGB,
        80 => M::BC4_RUnorm,
        81 => M::BC4_RSnorm,
        83 => M::BC5_RGUnorm,
        84 => M::BC5_RGSnorm,
        95 => M::BC6H_RGBFloat,
        96 => M::BC6H_RGBUfloat,
        98 => M::BC7_RGBAUnorm,
        99 => M::BC7_RGBAUnorm_sRGB,
        _ => return None,
    })
}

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
    methods[9] = "D3D12CreateCommandAllocator";
    methods[13] = "D3D12CheckFeatureSupport";
    methods[26] = "D3D12GetCustomHeapProperties";
    methods[27] = "D3D12CreateCommittedResource";
    methods[36] = "D3D12CreateFence";
    methods[37] = "D3D12GetDeviceRemovedReason";
    methods[48] = "D3D12CreateCommandQueueX";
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
        "D3D12CreateCommandQueueX" => 4,
        "D3D12CreateCommandAllocator" => 4,
        "D3D12CreateCommittedResource" => 8,
        "D3D12CreateFence" => 5,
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
    pub(crate) resources: HashMap<u64, ResourceRecord>,
    pub(crate) free_resource_objects: Vec<u64>,
    pub(crate) resource_creates: u64,
    pub(crate) resource_failures: u64,
    pub(crate) resource_releases: u64,
    pub(crate) buffer_creates: u64,
    pub(crate) texture_creates: u64,
    pub(crate) live_native_bytes: u64,
    pub(crate) last_resource_error: Option<String>,
    pub(crate) queues: HashMap<u64, QueueRecord>,
    pub(crate) free_queue_objects: Vec<u64>,
    pub(crate) queue_creates: u64,
    pub(crate) queue_releases: u64,
    pub(crate) queue_submissions: u64,
    pub(crate) last_queue_type: Option<u32>,
    pub(crate) last_queue_submission: Option<String>,
    pub(crate) last_queue_error: Option<String>,
    pub(crate) fences: HashMap<u64, FenceRecord>,
    pub(crate) free_fence_objects: Vec<u64>,
    pub(crate) fence_creates: u64,
    pub(crate) shared_fence_creates: u64,
    pub(crate) fence_releases: u64,
    pub(crate) fence_signals: u64,
    pub(crate) fence_queue_signals: u64,
    pub(crate) fence_queue_waits: u64,
    pub(crate) fence_notifications: u64,
    pub(crate) last_fence_value: Option<u64>,
    pub(crate) last_fence_error: Option<String>,
    /// A native Metal command-buffer failure, separate from a rejected API value. This drives
    /// `GetDeviceRemovedReason`; a lower fence value or a bad handle must not look like a lost
    /// device.
    pub(crate) fence_device_failure: Option<String>,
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
            resources: HashMap::new(),
            free_resource_objects: Vec::new(),
            resource_creates: 0,
            resource_failures: 0,
            resource_releases: 0,
            buffer_creates: 0,
            texture_creates: 0,
            live_native_bytes: 0,
            last_resource_error: None,
            queues: HashMap::new(),
            free_queue_objects: Vec::new(),
            queue_creates: 0,
            queue_releases: 0,
            queue_submissions: 0,
            last_queue_type: None,
            last_queue_submission: None,
            last_queue_error: None,
            fences: HashMap::new(),
            free_fence_objects: Vec::new(),
            fence_creates: 0,
            shared_fence_creates: 0,
            fence_releases: 0,
            fence_signals: 0,
            fence_queue_signals: 0,
            fence_queue_waits: 0,
            fence_notifications: 0,
            last_fence_value: None,
            last_fence_error: None,
            fence_device_failure: None,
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

    pub(crate) fn note_resource_error(&mut self, message: impl Into<String>) {
        self.resource_failures = self.resource_failures.saturating_add(1);
        self.last_resource_error = Some(message.into());
    }

    pub(crate) fn resource(&self, storage: u64) -> Option<&ResourceRecord> {
        self.resources.get(&storage)
    }

    pub(crate) fn resource_mut(&mut self, storage: u64) -> Option<&mut ResourceRecord> {
        self.resources.get_mut(&storage)
    }

    pub(crate) fn add_resource(&mut self, storage: u64, record: ResourceRecord) {
        self.resource_creates = self.resource_creates.saturating_add(1);
        match record.kind {
            ResourceKind::Buffer => self.buffer_creates = self.buffer_creates.saturating_add(1),
            ResourceKind::Texture => self.texture_creates = self.texture_creates.saturating_add(1),
        }
        self.live_native_bytes = self.live_native_bytes.saturating_add(record.bytes);
        self.resources.insert(storage, record);
    }

    pub(crate) fn take_resource(&mut self, storage: u64) -> Option<ResourceRecord> {
        let record = self.resources.remove(&storage)?;
        self.resource_releases = self.resource_releases.saturating_add(1);
        self.live_native_bytes = self.live_native_bytes.saturating_sub(record.bytes);
        self.free_resource_objects.push(storage);
        Some(record)
    }

    pub(crate) fn queue(&self, storage: u64) -> Option<&QueueRecord> {
        self.queues.get(&storage)
    }

    pub(crate) fn queue_mut(&mut self, storage: u64) -> Option<&mut QueueRecord> {
        self.queues.get_mut(&storage)
    }

    pub(crate) fn add_queue(&mut self, storage: u64, record: QueueRecord) {
        self.queue_creates = self.queue_creates.saturating_add(1);
        self.queues.insert(storage, record);
    }

    pub(crate) fn take_queue(&mut self, storage: u64) -> Option<QueueRecord> {
        let record = self.queues.remove(&storage)?;
        self.queue_releases = self.queue_releases.saturating_add(1);
        self.free_queue_objects.push(storage);
        Some(record)
    }

    pub(crate) fn fence(&self, storage: u64) -> Option<&FenceRecord> {
        self.fences.get(&storage)
    }

    pub(crate) fn fence_mut(&mut self, storage: u64) -> Option<&mut FenceRecord> {
        self.fences.get_mut(&storage)
    }

    pub(crate) fn add_fence(&mut self, storage: u64, record: FenceRecord) {
        self.fence_creates = self.fence_creates.saturating_add(1);
        if record.flags & FENCE_FLAG_SHARED != 0 {
            self.shared_fence_creates = self.shared_fence_creates.saturating_add(1);
        }
        self.last_fence_value = Some(record.native.initial_value());
        self.fences.insert(storage, record);
    }

    pub(crate) fn take_fence(&mut self, storage: u64) -> Option<FenceRecord> {
        let record = self.fences.remove(&storage)?;
        self.fence_releases = self.fence_releases.saturating_add(1);
        self.free_fence_objects.push(storage);
        Some(record)
    }

    pub(crate) fn note_fence_error(&mut self, message: impl Into<String>) {
        self.last_fence_error = Some(message.into());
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
            resources_created: self.resource_creates,
            resource_failures: self.resource_failures,
            resource_releases: self.resource_releases,
            buffers_live: self
                .resources
                .values()
                .filter(|record| record.kind == ResourceKind::Buffer)
                .count() as u64,
            textures_live: self
                .resources
                .values()
                .filter(|record| record.kind == ResourceKind::Texture)
                .count() as u64,
            live_native_bytes: self.live_native_bytes,
            last_resource_error: self.last_resource_error.clone(),
            queues_created: self.queue_creates,
            queues_live: self.queues.len() as u64,
            queue_releases: self.queue_releases,
            queue_submissions: self.queue_submissions,
            last_queue_type: self.last_queue_type,
            last_queue_submission: self.last_queue_submission.clone(),
            last_queue_error: self.last_queue_error.clone(),
            fences_created: self.fence_creates,
            shared_fences_created: self.shared_fence_creates,
            fences_live: self.fences.len() as u64,
            shared_fences_live: self
                .fences
                .values()
                .filter(|record| record.flags & FENCE_FLAG_SHARED != 0)
                .count() as u64,
            fence_releases: self.fence_releases,
            fence_signals: self.fence_signals,
            fence_queue_signals: self.fence_queue_signals,
            fence_queue_waits: self.fence_queue_waits,
            fence_notifications: self.fence_notifications,
            last_fence_value: self.last_fence_value,
            last_fence_error: self.last_fence_error.clone(),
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
    pub resources_created: u64,
    pub resource_failures: u64,
    pub resource_releases: u64,
    pub buffers_live: u64,
    pub textures_live: u64,
    pub live_native_bytes: u64,
    pub last_resource_error: Option<String>,
    pub queues_created: u64,
    pub queues_live: u64,
    pub queue_releases: u64,
    pub queue_submissions: u64,
    pub last_queue_type: Option<u32>,
    pub last_queue_submission: Option<String>,
    pub last_queue_error: Option<String>,
    pub fences_created: u64,
    pub shared_fences_created: u64,
    pub fences_live: u64,
    pub shared_fences_live: u64,
    pub fence_releases: u64,
    pub fence_signals: u64,
    pub fence_queue_signals: u64,
    pub fence_queue_waits: u64,
    pub fence_notifications: u64,
    pub last_fence_value: Option<u64>,
    pub last_fence_error: Option<String>,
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
                0x44, 0xc3, 0x05, 0x54, 0x57, 0xd4, 0x4e, 0x44, 0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a,
                0xee, 0x39,
            ]
        );
        assert_eq!(ID3D12_DEVICE[0..4], [0xf1, 0x19, 0x98, 0x18]);
        assert_eq!(
            ID3D12_COMMAND_QUEUE,
            [
                0xa6, 0x70, 0xc8, 0x0e, 0x7e, 0x5d, 0x22, 0x4c, 0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76,
                0x16, 0xed,
            ]
        );
        assert_eq!(
            ID3D12_FENCE,
            [
                0xcf, 0x3d, 0x75, 0x0a, 0xd8, 0xc4, 0x91, 0x4b, 0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9,
                0x5a, 0x76,
            ]
        );
        assert_eq!(IID_IUNKNOWN[8..], [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    }

    #[test]
    fn the_observed_slot_nine_is_named_and_unsupported() {
        assert_eq!(DEVICE_METHODS[9], "D3D12CreateCommandAllocator");
        assert!(is_device_method("D3D12CreateCommandAllocator"));
        assert_eq!(argument_count("D3D12CreateCommandAllocator"), Some(4));
    }

    #[test]
    fn observed_version_is_read_from_its_real_offset() {
        let mut bytes = [0_u8; CREATE_PARAMETERS_BYTES as usize];
        bytes[0..4].copy_from_slice(&SDK_VERSION.to_le_bytes());
        assert_eq!(
            CreateParameters::parse(&bytes),
            CreateParameters {
                version: SDK_VERSION
            }
        );
    }

    #[test]
    fn queue_flags_use_the_canonical_timeout_bit_and_console_types_normalize() {
        let mut desktop = [0_u8; QUEUE_DESC_BYTES];
        desktop[8..12].copy_from_slice(&COMMAND_QUEUE_FLAG_DISABLE_GPU_TIMEOUT.to_le_bytes());
        let desc = QueueDesc::parse(&desktop);
        assert_eq!(desc.flags, COMMAND_QUEUE_FLAG_DISABLE_GPU_TIMEOUT);
        assert!(desc.validate().is_ok());

        desktop[8..12].copy_from_slice(&2_u32.to_le_bytes());
        assert!(QueueDesc::parse(&desktop).validate().is_err());

        desktop[8..12].copy_from_slice(&0_u32.to_le_bytes());
        desktop[4..8].copy_from_slice(&100_i32.to_le_bytes());
        assert!(QueueDesc::parse(&desktop).validate().is_ok());
        desktop[4..8].copy_from_slice(&1_i32.to_le_bytes());
        assert!(QueueDesc::parse(&desktop).validate().is_err());

        let mut console = [0_u8; 32];
        console[0..4].copy_from_slice(&0x10_u32.to_le_bytes());
        console[8..12].copy_from_slice(&1_u32.to_le_bytes());
        console[12..16].copy_from_slice(&7_u32.to_le_bytes());
        let desc = QueueDesc::parse_console(&console);
        assert_eq!(desc.list_type, 3);
        assert_eq!(desc.flags, COMMAND_QUEUE_FLAG_DISABLE_GPU_TIMEOUT);
        assert_eq!(desc.node_mask, 0);

        console[0..4].copy_from_slice(&2_u32.to_le_bytes());
        assert_eq!(QueueDesc::parse_console(&console).list_type, 2);
    }
}
