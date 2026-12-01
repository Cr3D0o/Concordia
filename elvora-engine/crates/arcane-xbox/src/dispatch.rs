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
use crate::threads::ThreadMemory;
use arcane_cpu::{CpuError, GuestState, HostCall, Interpreter, Memory};
use arcane_mem::{Protection, RegionKind};
use std::fmt;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    runtime: Option<Arc<ThreadRuntime>>,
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
        if let Some(runtime) = &self.runtime {
            if is_thread_export(&self.module, &self.function) {
                let value = runtime.call(&self.function, &arguments[..count], memory, &self.gdk)?;
                state.registers[GuestState::RAX] = value;
                if let Ok(mut gdk) = self.gdk.lock() {
                    gdk.record(&self.module, &self.function, GdkStatus::Success);
                }
                return Ok(());
            }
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
        let routes: Vec<Route> = imports
            .symbols
            .iter()
            .filter_map(|symbol| {
                symbol.token.map(|token| Route {
                    module: symbol.module.clone(),
                    function: symbol.display_name(),
                    token,
                })
            })
            .collect();
        let routes = Arc::new(routes);
        let runtime = Arc::new(ThreadRuntime::new(Arc::clone(&routes)));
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
                            runtime: Some(Arc::clone(&runtime)),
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

const WAIT_OBJECT_0: u64 = 0;
const WAIT_TIMEOUT: u64 = 0x102;
const INFINITE: u64 = 0xffff_ffff;
const DEFAULT_THREAD_STACK: u64 = 0x10_0000;
const THREAD_INSTRUCTION_LIMIT: u64 = 10_000_000;
const MIN_STACK_PAGES: u64 = 16;
const MAX_STACK_PAGES: u64 = 1024;

thread_local! {
    static CURRENT_THREAD_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

/// One bound token, replayed into every guest thread's interpreter.
#[derive(Clone)]
struct Route {
    module: String,
    function: String,
    token: u64,
}

struct GuestThread {
    handle: u64,
    done: Option<Receiver<Result<u64, String>>>,
    join: Option<std::thread::JoinHandle<()>>,
    finished: bool,
}

/// Host-backed guest threads and the handles the guest waits on.
///
/// A thread is a real host thread running its own interpreter over the same
/// [`arcane_mem::SharedSpace`] the creating thread uses. Its stack and return sentinel are
/// allocated inside that space, its start routine receives the parameter in `RCX`, and its `ret`
/// lands on a one-byte `hlt` page so the thread ends normally.
struct ThreadRuntime {
    routes: Arc<Vec<Route>>,
    threads: Mutex<Vec<GuestThread>>,
    next_handle: AtomicU64,
    next_id: AtomicU32,
}

impl ThreadRuntime {
    fn new(routes: Arc<Vec<Route>>) -> Self {
        Self {
            routes,
            threads: Mutex::new(Vec::new()),
            next_handle: AtomicU64::new(1),
            next_id: AtomicU32::new(2),
        }
    }

    fn call(
        self: &Arc<Self>,
        function: &str,
        arguments: &[u64],
        memory: &mut dyn Memory,
        gdk: &Arc<Mutex<Gdk>>,
    ) -> Result<u64, CpuError> {
        match function {
            "CreateThread" => self.create(arguments, memory, gdk),
            "WaitForSingleObject" => self.wait(arguments),
            "CloseHandle" => self.close(arguments),
            "GetCurrentThreadId" => Ok(u64::from(CURRENT_THREAD_ID.with(std::cell::Cell::get))),
            "Sleep" => {
                // Sleep takes a DWORD; a guest register can carry garbage above bit 31.
                let milliseconds = arguments.first().copied().unwrap_or(0) as u32;
                std::thread::sleep(Duration::from_millis(u64::from(milliseconds)));
                Ok(0)
            }
            other => Err(CpuError::Host(format!(
                "kernel32!{other} is not a thread export this runtime implements"
            ))),
        }
    }

    fn create(
        self: &Arc<Self>,
        arguments: &[u64],
        memory: &mut dyn Memory,
        gdk: &Arc<Mutex<Gdk>>,
    ) -> Result<u64, CpuError> {
        let start = arguments.get(2).copied().unwrap_or(0);
        if start == 0 {
            return Ok(0);
        }
        let flags = arguments.get(4).copied().unwrap_or(0);
        if flags & 0x4 != 0 {
            // CREATE_SUSPENDED would need a resume path this runtime does not have; refuse it
            // rather than silently running a thread the guest believes is suspended.
            return Err(CpuError::Host(
                "kernel32!CreateThread: CREATE_SUSPENDED is not implemented".to_owned(),
            ));
        }
        let parameter = arguments.get(3).copied().unwrap_or(0);
        let thread_id_pointer = arguments.get(5).copied().unwrap_or(0);
        let requested = arguments.get(1).copied().unwrap_or(0);
        let bytes = if requested == 0 {
            DEFAULT_THREAD_STACK
        } else {
            requested
        };
        let pages = bytes
            .div_ceil(arcane_mem::GUEST_PAGE)
            .clamp(MIN_STACK_PAGES, MAX_STACK_PAGES);
        let shared = memory.shared_space().ok_or_else(|| {
            CpuError::Host(
                "kernel32!CreateThread needs a shared guest space; this memory has none".to_owned(),
            )
        })?;

        let stack = shared
            .with(|space| {
                space.allocate(
                    pages * arcane_mem::GUEST_PAGE,
                    arcane_mem::GUEST_PAGE,
                    Protection::ReadWrite,
                    RegionKind::Stack,
                    "guest thread stack",
                )
            })
            .map_err(|error| CpuError::Host(format!("cannot lock the guest space: {error}")))?
            .map_err(|error| CpuError::Host(format!("cannot allocate a thread stack: {error}")))?;

        let sentinel = match shared
            .with(|space| {
                space.allocate(
                    arcane_mem::GUEST_PAGE,
                    arcane_mem::GUEST_PAGE,
                    Protection::ReadWrite,
                    RegionKind::Stub,
                    "guest thread return",
                )
            })
            .map_err(|error| CpuError::Host(format!("cannot lock the guest space: {error}")))?
        {
            Ok(region) => region,
            Err(error) => {
                let _ = shared.with(|space| space.unmap(stack.start));
                return Err(CpuError::Host(format!(
                    "cannot allocate a thread return page: {error}"
                )));
            }
        };
        let prepared = shared.with(|space| -> Result<(), String> {
            space
                .write(sentinel.start, &[0xf4])
                .map_err(|error| error.to_string())?;
            space
                .protect(sentinel.start, sentinel.len, Protection::ReadExecute)
                .map_err(|error| format!("the host refused an executable return page: {error}"))?;
            // Windows x64 function entry has RSP % 16 == 8, because the caller's call pushed
            // the return address. The guest start routine is entered the same way.
            let entry_rsp = stack.start + stack.len - 8;
            space
                .write(entry_rsp, &sentinel.start.to_le_bytes())
                .map_err(|error| error.to_string())?;
            Ok(())
        });
        let entry_rsp = match prepared {
            Ok(Ok(())) => stack.start + stack.len - 8,
            Ok(Err(error)) => {
                let _ = shared.with(|space| {
                    let _ = space.unmap(sentinel.start);
                    space.unmap(stack.start)
                });
                return Err(CpuError::Host(format!(
                    "cannot prepare a thread stack: {error}"
                )));
            }
            Err(error) => {
                let _ = shared.with(|space| {
                    let _ = space.unmap(sentinel.start);
                    space.unmap(stack.start)
                });
                return Err(CpuError::Host(format!(
                    "cannot lock the guest space: {error}"
                )));
            }
        };

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let handle = self.next_handle.fetch_add(1, Ordering::Relaxed);
        if thread_id_pointer != 0 {
            if let Err(error) = memory.write(thread_id_pointer, &id.to_le_bytes()) {
                let _ = shared.with(|space| {
                    let _ = space.unmap(sentinel.start);
                    space.unmap(stack.start)
                });
                return Err(CpuError::Host(format!(
                    "kernel32!CreateThread cannot write the thread id: {error}"
                )));
            }
        }
        let (sender, receiver) = mpsc::channel();
        let runtime_for_thread = Arc::clone(self);
        let routes = Arc::clone(&self.routes);
        let gdk = Arc::clone(gdk);
        let shared_for_thread = Arc::clone(&shared);
        let spawned = std::thread::Builder::new()
            .name(format!("guest-{id}"))
            .spawn(move || {
                CURRENT_THREAD_ID.with(|current| current.set(id));
                let mut interpreter = Interpreter::new()
                    .with_instruction_limit(THREAD_INSTRUCTION_LIMIT)
                    .with_stack_top(entry_rsp);
                for route in routes.iter() {
                    interpreter.register_host(
                        route.token,
                        Box::new(GdkImport {
                            module: route.module.clone(),
                            function: route.function.clone(),
                            gdk: Arc::clone(&gdk),
                            runtime: Some(Arc::clone(&runtime_for_thread)),
                        }),
                    );
                }
                let mut state = GuestState::at(start);
                state.registers[GuestState::RCX] = parameter;
                state.registers[GuestState::RSP] = entry_rsp;
                let outcome = interpreter
                    .execute_state(&mut ThreadMemory(Arc::clone(&shared_for_thread)), state)
                    .map(|run| run.state.rax())
                    .map_err(|error| error.to_string());
                let _ = shared_for_thread.with(|space| {
                    let _ = space.unmap(sentinel.start);
                    space.unmap(stack.start)
                });
                let _ = sender.send(outcome);
            });

        if let Err(error) = spawned {
            let _ = shared.with(|space| {
                let _ = space.unmap(sentinel.start);
                space.unmap(stack.start)
            });
            return Err(CpuError::Host(format!(
                "the host refused to start a guest thread: {error}"
            )));
        }
        let join = spawned.ok();
        self.threads
            .lock()
            .map_err(|_| CpuError::Host("the guest thread table is poisoned".to_owned()))?
            .push(GuestThread {
                handle,
                done: Some(receiver),
                join,
                finished: false,
            });
        Ok(handle)
    }

    fn wait(&self, arguments: &[u64]) -> Result<u64, CpuError> {
        let handle = arguments.first().copied().unwrap_or(0);
        // WaitForSingleObject's timeout is a DWORD; INFINITE is 0xffff_ffff in that width.
        let timeout = arguments.get(1).copied().unwrap_or(INFINITE) as u32;
        let (receiver, join) = {
            let mut threads = self
                .threads
                .lock()
                .map_err(|_| CpuError::Host("the guest thread table is poisoned".to_owned()))?;
            let record = threads
                .iter_mut()
                .find(|record| record.handle == handle)
                .ok_or_else(|| {
                    CpuError::Host(format!("WaitForSingleObject: handle {handle} is not open"))
                })?;
            if record.finished {
                return Ok(WAIT_OBJECT_0);
            }
            let receiver = record.done.take().ok_or_else(|| {
                CpuError::Host(format!(
                    "WaitForSingleObject: handle {handle} is already being waited for"
                ))
            })?;
            (receiver, record.join.take())
        };
        let received = if u64::from(timeout) == INFINITE {
            receiver
                .recv()
                .map_err(|_| "the guest thread disappeared".to_owned())
        } else {
            match receiver.recv_timeout(Duration::from_millis(u64::from(timeout))) {
                Ok(result) => Ok(result),
                Err(RecvTimeoutError::Timeout) => {
                    if let Ok(mut threads) = self.threads.lock() {
                        if let Some(record) =
                            threads.iter_mut().find(|record| record.handle == handle)
                        {
                            record.done = Some(receiver);
                            record.join = join;
                        }
                    }
                    return Ok(WAIT_TIMEOUT);
                }
                Err(RecvTimeoutError::Disconnected) => {
                    Err("the guest thread disappeared".to_owned())
                }
            }
        };
        if let Some(join) = join {
            let _ = join.join();
        }
        if let Ok(mut threads) = self.threads.lock() {
            if let Some(record) = threads.iter_mut().find(|record| record.handle == handle) {
                record.finished = true;
            }
        }
        received
            .map_err(|error| CpuError::Host(format!("WaitForSingleObject: {error}")))?
            .map_err(|error| CpuError::Host(format!("the guest thread failed: {error}")))?;
        Ok(WAIT_OBJECT_0)
    }

    fn close(&self, arguments: &[u64]) -> Result<u64, CpuError> {
        let handle = arguments.first().copied().unwrap_or(0);
        let mut threads = self
            .threads
            .lock()
            .map_err(|_| CpuError::Host("the guest thread table is poisoned".to_owned()))?;
        let Some(index) = threads.iter().position(|record| record.handle == handle) else {
            return Ok(0);
        };
        let record = threads.remove(index);
        if let Some(join) = record.join {
            if record.finished {
                let _ = join.join();
            }
        }
        Ok(1)
    }
}

/// Whether `function` is one of the kernel32 thread exports this runtime implements.
pub fn is_thread_export(module: &str, function: &str) -> bool {
    gdk::normalize_module(module) == "kernel32"
        && matches!(
            function,
            "CreateThread" | "WaitForSingleObject" | "CloseHandle" | "GetCurrentThreadId" | "Sleep"
        )
}

/// How many arguments an export takes, so only real arguments are read from the stack.
pub fn argument_count(module: &str, function: &str) -> usize {
    match (gdk::normalize_module(module).as_str(), function) {
        ("xmem", "XMemVirtualAlloc") => 4,
        ("xmem", "XMemVirtualFree") => 3,
        ("xmem", "XMemGetStats") => 1,
        ("xgameruntime", "XGameGetXboxTitleId") => 1,
        ("kernel32", "CreateThread") => 6,
        ("kernel32", "WaitForSingleObject") => 2,
        ("kernel32", "CloseHandle") => 1,
        ("kernel32", "GetCurrentThreadId") => 0,
        ("kernel32", "Sleep") => 1,
        (_, function) if function.starts_with("D3D12X") => 3,
        _ => 0,
    }
}

/// Reads one Microsoft x64 argument: the first four from registers, the rest from the stack
/// after the shadow space. A guest stack address that cannot supply eight bytes is an error.
fn read_argument(memory: &dyn Memory, state: &GuestState, index: usize) -> Result<u64, CpuError> {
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
            bound: symbols
                .iter()
                .filter(|symbol| symbol.token.is_some())
                .count(),
            unresolved: symbols
                .iter()
                .filter(|symbol| symbol.token.is_none())
                .count(),
            symbols,
            truncated: false,
        }
    }

    fn gdk() -> Gdk {
        Gdk::new(0x1234_5678, crate::gdk::HEAP_GUEST_BASE, 0x4_0000)
    }

    #[test]
    fn install_registers_bound_tokens_and_skips_unresolved_imports() {
        let imports = report(vec![
            symbol(
                "xgameruntime.dll",
                "XGameRuntimeInitialize",
                Some(0x1_5000_0000),
            ),
            symbol("kernel32.dll", "Sleep", None),
        ]);
        let mut dispatch = XboxDispatch::new(gdk());
        let mut interpreter = Interpreter::new();
        let installed = dispatch.install_imports(&imports, &mut interpreter);
        assert_eq!(installed.registered, 1);
        assert_eq!(installed.skipped, 1);
        assert!(!installed.all_registered());
        assert!(installed
            .render()
            .contains("token 0x150000000 -> host handler"));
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
            runtime: None,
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
            runtime: None,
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
            runtime: None,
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

    /// The GDK heap is inside the loaded guest space: an `XMemVirtualAlloc` result can be written
    /// by guest code, sits in a read-write region, and has a real end.
    #[test]
    fn xmem_allocations_are_dereferenceable_inside_the_guest_space() {
        let _guard = crate::loader::tests::SPACE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut bytes = crate::loader::tests::fixture();
        // entry:
        //   xor ecx, ecx
        //   mov edx, 0x100
        //   xor r8d, r8d
        //   xor r9d, r9d
        //   call qword ptr [rip+0xff5]   ; IAT slot of XMemVirtualAlloc at +0x2008
        //   mov dword ptr [rax], 0x2a
        //   hlt
        bytes[0x200..0x219].copy_from_slice(&[
            0x31, 0xc9, 0xba, 0x00, 0x01, 0x00, 0x00, 0x45, 0x31, 0xc0, 0x45, 0x31, 0xc9, 0xff,
            0x15, 0xf5, 0x0f, 0x00, 0x00, 0xc7, 0x00, 0x2a, 0x00, 0x00, 0x00,
        ]);
        bytes[0x219] = 0xf4;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let folder = std::env::temp_dir().join(format!("arcane-heap-{stamp}"));
        std::fs::create_dir_all(&folder).expect("folder");
        let path = folder.join("game_scarlett_master.exe");
        std::fs::write(&path, &bytes).expect("write");
        let mut loaded = load_path(&path, LoadOptions::default()).expect("load");
        let stack = loaded.allocate_stack(16).expect("stack");
        let gdk = Gdk::new(
            0x1234_5678,
            loaded.heap.start,
            usize::try_from(loaded.heap.len).expect("heap length"),
        );
        let mut dispatch = XboxDispatch::new(gdk);
        let mut interpreter = Interpreter::new().with_stack_top(stack);
        dispatch.install(&loaded, &mut interpreter);
        let entry = loaded.entry;
        let run = interpreter
            .execute(&mut loaded, entry)
            .expect("guest allocation and store");
        assert_eq!(run.state.rax(), loaded.heap.start);
        assert_eq!(loaded.heap.protection, Protection::ReadWrite);
        assert_eq!(loaded.heap.kind, RegionKind::Heap);
        assert_eq!(loaded.heap.len, crate::loader::DEFAULT_GDK_HEAP);
        assert_eq!(
            loaded.heap.start % crate::gdk::ALLOCATION_GRANULARITY,
            0,
            "XMemVirtualAlloc pointers meet its 64 KiB granularity contract"
        );
        assert_eq!(loaded.read_guest_u32(run.state.rax()), Some(0x2a));
        let in_space = loaded
            .space
            .with(|space| {
                space
                    .regions()
                    .iter()
                    .find(|region| region.kind == RegionKind::Heap)
                    .cloned()
            })
            .expect("space")
            .expect("heap region");
        assert_eq!(
            in_space, loaded.heap,
            "the allocator's range is a mapped region"
        );
        {
            // Hold the lock only for these assertions: dispatch.calls() locks the same state.
            let gdk = dispatch.gdk();
            let gdk = gdk.lock().expect("gdk");
            assert_eq!(gdk.heap_stats().total, loaded.heap.len);
            assert!(gdk.allocations()[0].guest >= loaded.heap.start);
            assert!(gdk.allocations()[0].guest < loaded.heap.end());
            assert_eq!(gdk.heap_range(), (loaded.heap.start, loaded.heap.len));
        }
        let calls = dispatch.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].function, "XMemVirtualAlloc");
        assert!(calls[0].status.is_success());
        std::fs::remove_dir_all(folder).expect("cleanup");
    }

    /// kernel32!CreateThread starts a real host thread whose interpreter shares the guest space;
    /// the start routine receives its parameter in RCX and WaitForSingleObject joins it.
    #[test]
    fn kernel32_create_thread_runs_guest_code_and_wait_joins_it() {
        use arcane_mem::{GuestSpace, SharedSpace};
        const BASE: u64 = 0x1_6000_0000;

        let mut space = GuestSpace::reserve(BASE, 0x40_0000).expect("reserve");
        // 0x00: mov [rcx], rsp; and qword [rcx], 0xf; mov qword [rcx+8], 0x99; hlt
        // 0x10: mov rax, [rcx]; test rax, rax; jz 0x10; hlt
        let code = [
            0x48, 0x89, 0x21, 0x48, 0x83, 0x21, 0x0f, 0x48, 0xc7, 0x41, 0x08, 0x99, 0x00, 0x00,
            0x00, 0xf4, 0x48, 0x8b, 0x01, 0x48, 0x85, 0xc0, 0x74, 0xf8, 0xf4,
        ];
        space
            .map(
                BASE,
                arcane_mem::GUEST_PAGE,
                Protection::ReadExecute,
                RegionKind::Custom,
                "thread code",
                Some(&code),
            )
            .expect("map code");
        let data = space
            .map(
                BASE + arcane_mem::GUEST_PAGE,
                arcane_mem::GUEST_PAGE,
                Protection::ReadWrite,
                RegionKind::Custom,
                "thread data",
                None,
            )
            .expect("map data");
        let shared = Arc::new(SharedSpace::new(space));
        let mut memory = ThreadMemory(Arc::clone(&shared));

        // CreateThread's fifth and sixth arguments are stack arguments behind the shadow space.
        let scratch = data.start + 0x800;
        memory
            .write(scratch + SHADOW_SPACE, &[0_u8; 16])
            .expect("scratch arguments");
        let first_id_pointer = data.start + 0x100;
        memory
            .write(scratch + SHADOW_SPACE + 8, &first_id_pointer.to_le_bytes())
            .expect("thread id pointer");

        let gdk = Arc::new(Mutex::new(Gdk::new(
            0,
            crate::gdk::HEAP_GUEST_BASE,
            0x1_0000,
        )));
        let runtime = Arc::new(ThreadRuntime::new(Arc::new(Vec::<Route>::new())));
        let mut create = GdkImport {
            module: "kernel32.dll".to_owned(),
            function: "CreateThread".to_owned(),
            gdk: Arc::clone(&gdk),
            runtime: Some(Arc::clone(&runtime)),
        };
        let mut create_state = GuestState::at(0x1000);
        create_state.registers[GuestState::RSP] = scratch;
        create_state.registers[GuestState::RCX] = 0; // attributes
        create_state.registers[GuestState::RDX] = 0; // default stack
        create_state.registers[GuestState::R8] = BASE; // start routine
        create_state.registers[GuestState::R9] = data.start; // parameter
        create
            .call_with_memory(0, &mut create_state, &mut memory)
            .expect("CreateThread");
        let handle = create_state.rax();
        assert_ne!(handle, 0, "CreateThread returns a live handle");
        let mut first_id = [0_u8; 4];
        memory
            .read(first_id_pointer, &mut first_id)
            .expect("thread id");
        assert_eq!(
            u32::from_le_bytes(first_id),
            2,
            "main is 1, first guest thread is 2"
        );
        let mut wait = GdkImport {
            module: "kernel32.dll".to_owned(),
            function: "WaitForSingleObject".to_owned(),
            gdk: Arc::clone(&gdk),
            runtime: Some(Arc::clone(&runtime)),
        };
        let mut wait_state = GuestState::at(0x1000);
        wait_state.registers[GuestState::RCX] = handle;
        wait_state.registers[GuestState::RDX] = INFINITE;
        wait.call_with_memory(0, &mut wait_state, &mut memory)
            .expect("WaitForSingleObject");
        assert_eq!(wait_state.rax(), WAIT_OBJECT_0);
        let mut written = [0_u8; 16];
        memory.read(data.start, &mut written).expect("read result");
        assert_eq!(
            u64::from_le_bytes(written[..8].try_into().expect("alignment word")),
            8,
            "the start routine enters with RSP % 16 == 8, as after a call"
        );
        assert_eq!(
            u64::from_le_bytes(written[8..].try_into().expect("payload word")),
            0x99
        );

        let mut close = GdkImport {
            module: "kernel32.dll".to_owned(),
            function: "CloseHandle".to_owned(),
            gdk: Arc::clone(&gdk),
            runtime: Some(Arc::clone(&runtime)),
        };
        let mut close_state = GuestState::at(0x1000);
        close_state.registers[GuestState::RCX] = handle;
        close
            .call_with_memory(0, &mut close_state, &mut memory)
            .expect("CloseHandle");
        assert_eq!(close_state.rax(), 1);

        // A second thread spins until its parameter changes. A finite wait must time out, and a
        // later infinite wait must join it after the parameter write.
        let second_parameter = data.start + 0x20;
        let second_id_pointer = data.start + 0x104;
        memory
            .write(scratch + SHADOW_SPACE + 8, &second_id_pointer.to_le_bytes())
            .expect("thread id pointer");
        let mut create_state = GuestState::at(0x1000);
        create_state.registers[GuestState::RSP] = scratch;
        create_state.registers[GuestState::RCX] = 0;
        create_state.registers[GuestState::RDX] = 0;
        create_state.registers[GuestState::R8] = BASE + 0x10;
        create_state.registers[GuestState::R9] = second_parameter;
        create
            .call_with_memory(0, &mut create_state, &mut memory)
            .expect("CreateThread spinner");
        let second_handle = create_state.rax();
        assert_ne!(second_handle, 0);
        let mut second_id = [0_u8; 4];
        memory
            .read(second_id_pointer, &mut second_id)
            .expect("thread id");
        assert_eq!(u32::from_le_bytes(second_id), 3);

        let mut wait_state = GuestState::at(0x1000);
        wait_state.registers[GuestState::RCX] = second_handle;
        wait_state.registers[GuestState::RDX] = 5;
        wait.call_with_memory(0, &mut wait_state, &mut memory)
            .expect("finite wait");
        assert_eq!(wait_state.rax(), WAIT_TIMEOUT);
        memory
            .write(second_parameter, &1_u64.to_le_bytes())
            .expect("release spinner");
        let mut wait_state = GuestState::at(0x1000);
        wait_state.registers[GuestState::RCX] = second_handle;
        wait_state.registers[GuestState::RDX] = INFINITE;
        wait.call_with_memory(0, &mut wait_state, &mut memory)
            .expect("join spinner");
        assert_eq!(wait_state.rax(), WAIT_OBJECT_0);

        let mut close_state = GuestState::at(0x1000);
        close_state.registers[GuestState::RCX] = second_handle;
        close
            .call_with_memory(0, &mut close_state, &mut memory)
            .expect("CloseHandle spinner");
        assert_eq!(close_state.rax(), 1);

        let names: Vec<String> = gdk
            .lock()
            .expect("gdk")
            .calls()
            .iter()
            .map(|call| call.function.clone())
            .collect();
        assert_eq!(
            names,
            vec![
                "CreateThread",
                "WaitForSingleObject",
                "CloseHandle",
                "CreateThread",
                "WaitForSingleObject",
                "WaitForSingleObject",
                "CloseHandle"
            ]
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
        assert_eq!(installed.registered, 3, "{}", installed.render());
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
