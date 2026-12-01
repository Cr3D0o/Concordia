//! Host libraries for the Elvora runtime.
//!
//! The engine does not export NID names into a host dynamic linker. It owns a flat registry
//! keyed by the guest's exact `(module code, library code, NID)` identity, patches the guest GOT
//! with a token, and dispatches that token back to the native implementation. This keeps the
//! guest ABI independent of macOS's loader and makes missing imports explicit.

use arcane_cpu::{CpuError, GuestState, HostCall, Interpreter};
use arcane_elf::SceImport;
use arcane_loader::{LoadError, LoadedImage};
use arcane_nid::Nid;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

/// The exact identity of an imported function.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImportName {
    pub nid: Nid,
    pub library_code: String,
    pub module_code: String,
}

impl ImportName {
    pub fn new(nid: Nid, library_code: impl Into<String>, module_code: impl Into<String>) -> Self {
        Self {
            nid,
            library_code: library_code.into(),
            module_code: module_code.into(),
        }
    }

    pub fn from_sce(import: &SceImport) -> Self {
        Self::new(
            import.nid,
            import.library_code.clone(),
            import.module_code.clone(),
        )
    }
}

impl fmt::Display for ImportName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}#{}", self.nid, self.library_code, self.module_code)
    }
}

#[derive(Debug)]
pub struct HleError(String);

impl fmt::Display for HleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HleError {}

impl From<LoadError> for HleError {
    fn from(error: LoadError) -> Self {
        Self(error.to_string())
    }
}

/// Handlers are shared by every execution that attaches the same registry. A guest import is
/// per-image; the native implementation is not.
type Handler = Arc<Mutex<Box<dyn HostCall>>>;

struct Export {
    token: u64,
    host: Handler,
}

struct SharedHost(Handler);

impl HostCall for SharedHost {
    fn call(&mut self, token: u64, state: &mut GuestState) -> Result<(), CpuError> {
        let mut host = self
            .0
            .lock()
            .map_err(|_| CpuError::Host(format!("handler for token {token:#x} is poisoned")))?;
        host.call(token, state)
    }

    fn call_with_memory(
        &mut self,
        token: u64,
        state: &mut GuestState,
        memory: &mut dyn arcane_cpu::Memory,
    ) -> Result<(), CpuError> {
        let mut host = self
            .0
            .lock()
            .map_err(|_| CpuError::Host(format!("handler for token {token:#x} is poisoned")))?;
        host.call_with_memory(token, state, memory)
    }
}

/// A registry of native implementations available to guest imports.
pub struct Hle {
    exports: HashMap<ImportName, Export>,
    next_token: u64,
}

impl Default for Hle {
    fn default() -> Self {
        Self::new()
    }
}

impl Hle {
    /// Host tokens occupy a reserved high range. They are guest data, never host function
    /// pointers, so no guest can accidentally execute a Mach-O address.
    pub const TOKEN_BASE: u64 = 0xe1fa_0000_0000_0000;

    pub fn new() -> Self {
        Self {
            exports: HashMap::new(),
            next_token: 1,
        }
    }

    /// Registers a native implementation. A duplicate identity replaces the old implementation
    /// and keeps its token, so a runtime reload does not invalidate already-bound GOT slots.
    pub fn register(&mut self, name: ImportName, host: Box<dyn HostCall>) -> u64 {
        if let Some(export) = self.exports.get_mut(&name) {
            // Keep the shared slot, so interpreters attached to the old handler see the
            // replacement on their next call instead of holding a stale dispatch table.
            if let Ok(mut slot) = export.host.lock() {
                *slot = host;
                return export.token;
            }
            export.host = Arc::new(Mutex::new(host));
            return export.token;
        }
        let token = Self::TOKEN_BASE + self.next_token;
        self.next_token += 1;
        self.exports.insert(
            name,
            Export {
                token,
                host: Arc::new(Mutex::new(host)),
            },
        );
        token
    }

    /// Registers a named export by computing its NID from the public algorithm. This is the
    /// clean-room way to add an implementation without embedding a copied symbol table.
    pub fn register_named(
        &mut self,
        name: &str,
        library_code: impl Into<String>,
        module_code: impl Into<String>,
        host: Box<dyn HostCall>,
    ) -> u64 {
        self.register(
            ImportName::new(Nid::for_name(name), library_code, module_code),
            host,
        )
    }

    pub fn token(&self, name: &ImportName) -> Option<u64> {
        self.exports.get(name).map(|export| export.token)
    }

    pub fn len(&self) -> usize {
        self.exports.len()
    }

    pub fn is_empty(&self) -> bool {
        self.exports.is_empty()
    }

    /// Binds every relocation import in `image` and installs the matching handlers in the
    /// interpreter. Binding happens before installation so an unresolved import leaves the
    /// image untouched.
    pub fn attach(
        &mut self,
        image: &mut LoadedImage,
        interpreter: &mut Interpreter,
    ) -> Result<usize, HleError> {
        let tokens: HashMap<ImportName, u64> = self
            .exports
            .iter()
            .map(|(name, export)| (name.clone(), export.token))
            .collect();
        if let Some(missing) = image
            .imports
            .iter()
            .map(|entry| ImportName::from_sce(&entry.import))
            .find(|name| !tokens.contains_key(name))
        {
            return Err(HleError(format!("no host implementation for {missing}")));
        }
        let bound =
            image.bind_imports(|import| tokens.get(&ImportName::from_sce(import)).copied())?;
        let routes: Vec<(u64, Handler)> = self
            .exports
            .values()
            .map(|export| (export.token, export.host.clone()))
            .collect();
        for (token, host) in routes {
            interpreter.register_host(token, Box::new(SharedHost(host)));
        }
        Ok(bound)
    }
}

/// A deterministic host implementation for fixtures and diagnostics.
pub struct ReturnValue(pub u64);

impl HostCall for ReturnValue {
    fn call(
        &mut self,
        _token: u64,
        state: &mut arcane_cpu::GuestState,
    ) -> Result<(), arcane_cpu::CpuError> {
        state.registers[0] = self.0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcane_loader::LoadedImport;

    fn image_with_import() -> LoadedImage {
        let bytes = fixture();
        let mut image = arcane_loader::load(&bytes).expect("load");
        image.imports.push(LoadedImport {
            offset: 0x1000,
            import: SceImport {
                symbol_index: 1,
                nid: "GtuZGmN-tKw".parse().expect("NID"),
                library_code: "A".to_owned(),
                module_code: "B".to_owned(),
            },
        });
        image
    }

    fn fixture() -> Vec<u8> {
        let mut bytes = vec![0_u8; 0x200];
        bytes[..4].copy_from_slice(b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[6] = 1;
        bytes[16..18].copy_from_slice(&0xfe10_u16.to_le_bytes());
        bytes[18..20].copy_from_slice(&0x3e_u16.to_le_bytes());
        bytes[20..24].copy_from_slice(&1_u32.to_le_bytes());
        bytes[24..32].copy_from_slice(&0x1000_u64.to_le_bytes());
        bytes[32..40].copy_from_slice(&0x40_u64.to_le_bytes());
        bytes[52..54].copy_from_slice(&64_u16.to_le_bytes());
        bytes[54..56].copy_from_slice(&56_u16.to_le_bytes());
        bytes[56..58].copy_from_slice(&1_u16.to_le_bytes());
        let header = 0x40;
        bytes[header..header + 4].copy_from_slice(&1_u32.to_le_bytes());
        bytes[header + 4..header + 8].copy_from_slice(&7_u32.to_le_bytes());
        bytes[header + 8..header + 16].copy_from_slice(&0x100_u64.to_le_bytes());
        bytes[header + 16..header + 24].copy_from_slice(&0x1000_u64.to_le_bytes());
        bytes[header + 32..header + 40].copy_from_slice(&1_u64.to_le_bytes());
        bytes[header + 40..header + 48].copy_from_slice(&1_u64.to_le_bytes());
        bytes[0x100] = 0xf4;
        bytes
    }

    #[test]
    fn binds_and_installs_a_named_import() {
        let mut image = image_with_import();
        let name = ImportName::new("GtuZGmN-tKw".parse().expect("NID"), "A", "B");
        let mut hle = Hle::new();
        let token = hle.register(name.clone(), Box::new(ReturnValue(7)));
        let mut interpreter = Interpreter::new();
        assert_eq!(hle.attach(&mut image, &mut interpreter).expect("attach"), 1);
        assert_eq!(hle.token(&name), Some(token));
        assert!(!hle.is_empty());
        assert_eq!(token, Hle::TOKEN_BASE + 1);
        assert_eq!(
            image.arena.read(0x1000, 8).expect("bound slot"),
            &token.to_le_bytes()
        );

        // The registry is reusable for a second module/interpreter.
        let mut second = image_with_import();
        let mut second_interpreter = Interpreter::new();
        assert_eq!(
            hle.attach(&mut second, &mut second_interpreter)
                .expect("second attach"),
            1
        );
    }

    #[test]
    fn missing_import_is_an_error() {
        let mut image = image_with_import();
        let mut hle = Hle::new();
        let mut interpreter = Interpreter::new();
        let error = hle.attach(&mut image, &mut interpreter).unwrap_err();
        assert!(error.to_string().contains("no host implementation"));
    }
}
