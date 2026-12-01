//! Host dispatch for the Xbox imports the loader bound.
//!
//! [`crate::imports::bind`] gives every resolved import one 16-byte stub token in a read-only
//! guest page and stores that token in the image's IAT slot. This module turns those tokens into
//! real host calls: each bound token is registered with the interpreter, which pops the return
//! address and hands the call to a [`GdkImport`] handler.
//!
//! The handler sees the guest register file and the same [`Memory`] the interpreter is executing
//! against, so out-parameters are written through the guest's own protections. The x64 Microsoft
//! calling convention is used: `RCX`, `RDX`, `R8` and `R9` carry the first four arguments, later
//! ones sit after the 32-byte shadow space, and the result returns in `RAX`.
//!
//! A handler is registered only for a token that [`ImportStatus::Bound`] and that the GDK layer
//! resolved. An unresolved import keeps its zero slot, so a guest call to it faults instead of
//! reaching an unrelated function. A bound export with no implementation fails explicitly
//! ([`CpuError::Host`]) with the module, function and reason; it never returns a silent success.

use crate::gdk::{self, Gdk, GdkStatus};
use crate::imports::{ImportReport, ImportStatus};
use crate::loader::LoadedXbox;
use arcane_cpu::{CpuError, GuestState, HostCall, Interpreter, Memory};
use std::fmt;
use std::sync::{Arc, Mutex};

/// Registers that carry the first four Microsoft x64 arguments: RCX, RDX, R8, R9.
pub const ARGUMENT_REGISTERS: [usize; 4] = [1, 2, 8, 9];
/// The shadow space between the return address and the fifth argument.
pub const SHADOW_SPACE: u64 = 0x20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchEntry {
    pub module: String,
    pub function: String,
    /// The guest stub token, when the import was bound.
    pub token: Option<u64>,
    /// Whether a host handler was installed for the token.
    pub registered: bool,
    /// Why the import has no handler, when it does not.
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DispatchReport {
    pub entries: Vec<DispatchEntry>,
    pub registered: usize,
    pub skipped: usize,
}

impl DispatchReport {
    /// Every bound import reached a host handler.
    pub fn all_registered(&self) -> bool {
        self.skipped == 0
    }

    pub fn render(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "dispatch: {} handler(s) registered, {} import(s) without a handler",
            self.registered, self.skipped
        );
        for entry in &self.entries {
            match entry.token {
                Some(token) if entry.registered => {
                    let _ = writeln!(
                        out,
                        "  {}!{} token 0x{:x} -> host handler",
                        entry.module, entry.function, token
                    );
                }
                Some(token) => {
                    let _ = writeln!(
                        out,
                        "  {}!{} token 0x{:x} -> no handler ({})",
                        entry.module, entry.function, token, entry.detail
                    );
                }
                None => {
                    let _ = writeln!(
                        out,
                        "  {}!{} -> skipped ({})",
                        entry.module, entry.function, entry.detail
                    );
                }
            }
        }
        out
    }
}

/// The host side of one bound import token.
struct GdkImport {
    module: String,
    function: String,
    gdk: Arc<Mutex<Gdk>>,
}

impl fmt::Debug for GdkImport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GdkImport")
            .field("module", &self.module)
            .field("function", &self.function)
            .finish_non_exhaustive()
    }
}

impl HostCall for GdkImport {
    fn call(&mut self, token: u64, _state: &mut GuestState) -> Result<(), CpuError> {
        Err(CpuError::Host(format!(
            "{}!{} (token 0x{token:x}) needs guest memory to run",
            self.module, self.function
        )))
    }

    fn call_with_memory(
        &mut self,
        _token: u64,
        state: &mut GuestState,
        memory: &mut dyn Memory,
    ) -> Result<(), CpuError> {
        let count = argument_count(&self.module, &self.function);
        let mut arguments = [0_u64; 8];
        for (index, slot) in arguments.iter_mut().take(count.min(8)).enumerate() {
            *slot = read_argument(memory, state, index)?;
        }
        let mut gdk = self.gdk.lock().map_err(|_| {
            CpuError::Host(format!(
                "the GDK state for {}!{} is poisoned",
                self.module, self.function
            ))
        })?;
        let call = gdk
            .call(memory, &self.module, &self.function, &arguments[..count])
            .map_err(|error| {
                CpuError::Host(format!("{}!{}: {error}", self.module, self.function))
            })?;
        match call.status {
            GdkStatus::Success | GdkStatus::InvalidParameter | GdkStatus::OutOfMemory => {
                state.registers[GuestState::RAX] = call.value;
                Ok(())
            }
            GdkStatus::NotSupported(reason) | GdkStatus::NotImplemented(reason) => {
                Err(CpuError::Host(format!(
                    "{}!{} is not implemented: {reason}",
                    self.module, self.function
                )))
            }
        }
    }
}

/// The dispatcher owns one GDK state shared by every registered handler.
pub struct XboxDispatch {
    gdk: Arc<Mutex<Gdk>>,
    report: DispatchReport,
}

impl fmt::Debug for XboxDispatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XboxDispatch")
            .field("registered", &self.report.registered)
            .field("skipped", &self.report.skipped)
            .finish()
    }
}

impl XboxDispatch {
    pub fn new(gdk: Gdk) -> Self {
        Self {
            gdk: Arc::new(Mutex::new(gdk)),
            report: DispatchReport::default(),
        }
    }

    pub fn gdk(&self) -> Arc<Mutex<Gdk>> {
        Arc::clone(&self.gdk)
    }

    pub fn report(&self) -> &DispatchReport {
        &self.report
    }

    /// Registers one host handler per bound import token of a loaded Xbox image.
    pub fn install(
        &mut self,
        loaded: &LoadedXbox,
        interpreter: &mut Interpreter,
    ) -> DispatchReport {
        self.install_imports(&loaded.imports, interpreter)
    }

    /// The same registration over an import report, so a caller can test it without an image.
    pub fn install_imports(
        &mut self,
        imports: &ImportReport,
        interpreter: &mut Interpreter,
    ) -> DispatchReport {
        let mut report = DispatchReport::default();
        for symbol in &imports.symbols {
            let function = symbol.display_name();
            match (&symbol.status, symbol.token) {
                (ImportStatus::Bound, Some(token)) => {
                    interpreter.register_host(
                        token,
                        Box::new(GdkImport {
                            module: symbol.module.clone(),
                            function: function.clone(),
                            gdk: Arc::clone(&self.gdk),
                        }),
                    );
                    report.registered += 1;
                    report.entries.push(DispatchEntry {
                        module: symbol.module.clone(),
                        function,
                        token: Some(token),
                        registered: true,
                        detail: String::new(),
                    });
                }
                (status, token) => {
                    report.skipped += 1;
                    report.entries.push(DispatchEntry {
                        module: symbol.module.clone(),
                        function,
                        token,
                        registered: false,
                        detail: format!(
                            "{}: {}",
                            status.label(),
                            status.reason().unwrap_or("no token")
                        ),
                    });
                }
            }
        }
        self.report = report.clone();
        report
    }

    /// The GDK call log, for diagnostics after a run.
    pub fn calls(&self) -> Vec<crate::gdk::CallRecord> {
        self.gdk
            .lock()
            .map(|gdk| gdk.calls().to_vec())
            .unwrap_or_default()
    }
}

/// How many arguments an export takes, so only real arguments are read from the stack.
pub fn argument_count(module: &str, function: &str) -> usize {
    match (gdk::normalize_module(module).as_str(), function) {
        ("xmem", "XMemVirtualAlloc") => 4,
        ("xmem", "XMemVirtualFree") => 3,
        ("xmem", "XMemGetStats") => 1,
        ("xgameruntime", "XGameGetXboxTitleId") => 1,
        (_, function) if function.starts_with("D3D12X") => 3,
        _ => 0,
    }
}

/// Reads one Microsoft x64 argument: the first four from registers, the rest from the stack
/// after the shadow space. A guest stack address that cannot supply eight bytes is an error.
fn read_argument(
    memory: &dyn Memory,
    state: &GuestState,
    index: usize,
) -> Result<u64, CpuError> {
    if let Some(register) = ARGUMENT_REGISTERS.get(index) {
        return Ok(state.registers[*register]);
    }
    let offset = (index - ARGUMENT_REGISTERS.len()) as u64;
    let address = state
        .rsp()
        .checked_add(SHADOW_SPACE)
        .and_then(|base| base.checked_add(offset * 8))
        .ok_or_else(|| CpuError::Host("the guest stack address overflows".to_owned()))?;
    let mut bytes = [0_u8; 8];
    memory
        .read(address, &mut bytes)
        .map_err(|_| CpuError::Host(format!("cannot read guest argument at 0x{address:x}")))?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imports::ImportSymbol;
    use crate::loader::{load_path, LoadOptions};
    use std::path::PathBuf;

    /// Guest memory addressed by offset, for handler tests.
    struct Bytes(Vec<u8>);

    impl Memory for Bytes {
        fn read(&self, address: u64, out: &mut [u8]) -> Result<(), CpuError> {
            let start = usize::try_from(address)
                .map_err(|_| CpuError::Host(format!("bad guest address 0x{address:x}")))?;
            let end = start
                .checked_add(out.len())
                .ok_or_else(|| CpuError::Host(format!("bad guest address 0x{address:x}")))?;
            if end > self.0.len() {
                return Err(CpuError::Host(format!(
                    "guest address 0x{address:x} cannot supply {} byte(s)",
                    out.len()
                )));
            }
            out.copy_from_slice(&self.0[start..end]);
            Ok(())
        }

        fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), CpuError> {
            let start = usize::try_from(address)
                .map_err(|_| CpuError::Host(format!("bad guest address 0x{address:x}")))?;
            let end = start
                .checked_add(bytes.len())
                .ok_or_else(|| CpuError::Host(format!("bad guest address 0x{address:x}")))?;
            if end > self.0.len() {
                return Err(CpuError::Host(format!(
                    "guest address 0x{address:x} cannot take {} byte(s)",
                    bytes.len()
                )));
            }
            self.0[start..end].copy_from_slice(bytes);
            Ok(())
        }
    }

    fn symbol(module: &str, name: &str, token: Option<u64>) -> ImportSymbol {
        ImportSymbol {
            module: module.to_owned(),
            name: Some(name.to_owned()),
            ordinal: None,
            slot: 0x1000,
            token,
            status: if token.is_some() {
                ImportStatus::Bound
            } else {
                ImportStatus::Unresolved("no host implementation".to_owned())
            },
        }
    }

    fn report(symbols: Vec<ImportSymbol>) -> ImportReport {
        ImportReport {
            modules: symbols
                .iter()
                .map(|symbol| symbol.module.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
            bound: symbols.iter().filter(|symbol| symbol.token.is_some()).count(),
            unresolved: symbols.iter().filter(|symbol| symbol.token.is_none()).count(),
            symbols,
            truncated: false,
        }
    }

    fn gdk() -> Gdk {
        Gdk::new(0x1234_5678, 0x4_0000).expect("gdk heap")
    }

    #[test]
    fn install_registers_bound_tokens_and_skips_unresolved_imports() {
        let imports = report(vec![
            symbol("xgameruntime.dll", "XGameRuntimeInitialize", Some(0x1_5000_0000)),
            symbol("kernel32.dll", "Sleep", None),
        ]);
        let mut dispatch = XboxDispatch::new(gdk());
        let mut interpreter = Interpreter::new();
        let installed = dispatch.install_imports(&imports, &mut interpreter);
        assert_eq!(installed.registered, 1);
        assert_eq!(installed.skipped, 1);
        assert!(!installed.all_registered());
        assert!(installed.render().contains("token 0x150000000 -> host handler"));
        assert!(installed
            .render()
            .contains("kernel32.dll!Sleep -> skipped (unresolved"));
    }

    #[test]
    fn a_handler_reads_registers_and_writes_guest_memory() {
        let mut dispatch = XboxDispatch::new(gdk());
        let imports = report(vec![symbol(
            "xgameruntime.dll",
            "XGameGetXboxTitleId",
            Some(0x1_5000_0000),
        )]);
        let mut interpreter = Interpreter::new();
        dispatch.install_imports(&imports, &mut interpreter);

        let mut memory = Bytes(vec![0_u8; 0x100]);
        let mut state = GuestState::at(0x1000);
        state.registers[1] = 0x40; // RCX: the destination pointer.
        // The handler is registered with the interpreter; dispatch through the same trait the
        // interpreter uses, with memory supplied.
        let mut handler = GdkImport {
            module: "xgameruntime.dll".to_owned(),
            function: "XGameGetXboxTitleId".to_owned(),
            gdk: dispatch.gdk(),
        };
        handler
            .call_with_memory(0x1_5000_0000, &mut state, &mut memory)
            .expect("handler");
        assert_eq!(state.rax(), 0, "S_OK returns zero");
        assert_eq!(&memory.0[0x40..0x44], &0x1234_5678_u32.to_le_bytes());
    }

    #[test]
    fn an_invalid_guest_pointer_fails_instead_of_writing_host_memory() {
        let mut memory = Bytes(vec![0_u8; 0x10]);
        let mut state = GuestState::at(0x1000);
        state.registers[1] = 0x1000; // Beyond the guest memory.
        let mut handler = GdkImport {
            module: "xgameruntime.dll".to_owned(),
            function: "XGameGetXboxTitleId".to_owned(),
            gdk: Arc::new(Mutex::new(gdk())),
        };
        let error = handler
            .call_with_memory(0, &mut state, &mut memory)
            .unwrap_err();
        assert!(error.to_string().contains("0x1000"), "{error}");
        assert!(error.to_string().contains("title"), "{error}");
    }

    #[test]
    fn a_structured_refusal_is_an_error_not_a_silent_success() {
        let mut memory = Bytes(vec![0_u8; 0x100]);
        let mut state = GuestState::at(0x1000);
        let mut handler = GdkImport {
            module: "d3d12_xs.dll".to_owned(),
            function: "D3D12XCreateDevice".to_owned(),
            gdk: Arc::new(Mutex::new(gdk())),
        };
        let error = handler
            .call_with_memory(0, &mut state, &mut memory)
            .unwrap_err();
        assert!(error.to_string().contains("not implemented"), "{error}");
        assert!(error.to_string().contains("Metal"), "{error}");
    }

    #[test]
    fn arguments_come_from_the_first_four_registers() {
        let mut memory = Bytes(vec![0_u8; 0x100]);
        let mut state = GuestState::at(0x1000);
        state.registers[1] = 0;
        state.registers[2] = 0x1000;
        state.registers[8] = 0x10;
        state.registers[9] = 0;
        for (index, expected) in [(0, 0), (1, 0x1000), (2, 0x10), (3, 0)] {
            assert_eq!(
                read_argument(&memory, &state, index).expect("argument"),
                expected
            );
        }
        // The fifth argument is behind the shadow space.
        state.registers[GuestState::RSP] = 0x80;
        memory.0[0x80 + SHADOW_SPACE as usize..0x80 + SHADOW_SPACE as usize + 8]
            .copy_from_slice(&0x55_u64.to_le_bytes());
        assert_eq!(
            read_argument(&memory, &state, 4).expect("fifth argument"),
            0x55
        );
    }

    /// A bound IAT token reached through guest code executes the GDK handler and returns.
    #[test]
    fn a_guest_call_through_a_bound_token_reaches_the_host_handler() {
        let _guard = crate::loader::tests::SPACE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut bytes = crate::loader::tests::fixture();
        // entry: call qword ptr [rip+0xffa]; hlt (the IAT slot of XGameRuntimeInitialize)
        bytes[0x200..0x206].copy_from_slice(&[0xff, 0x15, 0xfa, 0x0f, 0x00, 0x00]);
        bytes[0x206] = 0xf4;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let folder = std::env::temp_dir().join(format!("arcane-dispatch-{stamp}"));
        std::fs::create_dir_all(&folder).expect("folder");
        let path: PathBuf = folder.join("game_scarlett_master.exe");
        std::fs::write(&path, &bytes).expect("write");
        let mut loaded = load_path(&path, LoadOptions::default()).expect("load");
        let stack = loaded.allocate_stack(16).expect("stack");
        let mut dispatch = XboxDispatch::new(gdk());
        let mut interpreter = Interpreter::new().with_stack_top(stack);
        let installed = dispatch.install(&loaded, &mut interpreter);
        assert_eq!(installed.registered, 2, "{}", installed.render());
        let entry = loaded.entry;
        let run = interpreter
            .execute(&mut loaded, entry)
            .expect("guest call dispatches");
        assert_eq!(run.state.rax(), 0, "XGameRuntimeInitialize returns S_OK");
        assert!(dispatch.gdk().lock().expect("gdk").initialized());
        let calls = dispatch.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].function, "XGameRuntimeInitialize");
        assert!(calls[0].status.is_success());
        std::fs::remove_dir_all(folder).expect("cleanup");
    }
}
