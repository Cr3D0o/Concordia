//! The native Metal device boundary.
//!
//! This owns the one `MTLDevice` the engine will use. It deliberately creates no command queue,
//! texture, shader library or drawable yet: Part 2 adds the D3D12.X objects on top of this device.

use crate::gpu::GpuError;

/// Facts reported by the actual `MTLDevice`. They are read from Metal, never guessed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetalInfo {
    pub name: String,
    pub unified_memory: bool,
    pub low_power: bool,
    pub removable: bool,
    pub headless: bool,
    pub max_buffer_length: u64,
    pub recommended_max_working_set_size: u64,
}

/// The engine's genuine Metal device. It is created once through [`MetalBackend::initialize`] and
/// retained for the lifetime of the process that uses it.
pub struct MetalBackend {
    device: metal::Device,
}

impl MetalBackend {
    /// Create the backend from the system's default Metal device. On a Mac without a usable GPU
    /// (or where Metal refuses a device) this returns an error instead of a software substitute.
    pub fn initialize() -> Result<Self, GpuError> {
        Self::from_device(metal::Device::system_default())
    }

    fn from_device(device: Option<metal::Device>) -> Result<Self, GpuError> {
        let device = device.ok_or_else(|| {
            GpuError::Unavailable(
                "Metal has no system default device; no native GPU backend can be created"
                    .to_owned(),
            )
        })?;
        Ok(Self { device })
    }

    /// The real Metal device. Part 2's D3D12.X device, queues, textures and pipelines must use
    /// this object rather than creating a second graphics subsystem.
    pub fn device(&self) -> &metal::Device {
        &self.device
    }

    /// Read the device's name and capabilities at the point of use, so a display or GPU change is
    /// not hidden behind a cached copy.
    pub fn info(&self) -> MetalInfo {
        MetalInfo {
            name: self.device.name().to_owned(),
            unified_memory: self.device.has_unified_memory(),
            low_power: self.device.is_low_power(),
            removable: self.device.is_removable(),
            headless: self.device.is_headless(),
            max_buffer_length: self.device.max_buffer_length(),
            recommended_max_working_set_size: self.device.recommended_max_working_set_size(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_device_is_an_error_not_a_substitute() {
        assert!(matches!(
            MetalBackend::from_device(None),
            Err(GpuError::Unavailable(_))
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn initializes_the_real_system_metal_device() {
        let backend = MetalBackend::initialize().expect("the test Mac has a Metal device");
        let info = backend.info();
        assert!(!info.name.is_empty(), "Metal reported an unnamed device");
        assert!(info.max_buffer_length > 0);
        // The accessor exposes the device the backend retains, not a second device.
        assert_eq!(backend.device().name(), info.name);
    }
}
