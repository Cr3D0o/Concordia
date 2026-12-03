//! IAT binding for an Xbox PE32+ image.
//!
//! Each imported symbol gets one 16-byte stub token in a read-only guest page and one 8-byte IAT
//! slot. A bound slot holds the token address: the interpreter sees guest `rip` reach that
//! address, pops the return address and dispatches the host call. An unbound slot holds zero and
//! is reported with the reason — never replaced by a different function.
//!
//! The layer resolves against two providers, in this order: the Xbox GDK surface that really
//! exists in [`crate::gdk`], and the shipped support images recorded in an [`ExportIndex`]. A
//! support-image import binds to the **guest address of the real export**, so the guest runs that
//! DLL's own code. A module with neither a provider nor a loaded image is `MissingModule`; an
//! export no provider implements and no image publishes is `Unresolved`, never silently
//! zero-filled.

use crate::exports::{ExportIndex, Lookup, SymbolRef};
use crate::gdk;
use crate::pe_view::PeView;
use arcane_mem::GuestSpace;
use std::fmt;

/// Import descriptors beyond this are treated as a broken table.
const MAX_DESCRIPTORS: usize = 4096;
/// Symbols per module.
const MAX_THUNKS: usize = 16384;
/// Module and function names are short; a longer one is unreadable.
const MAX_NAME: usize = 256;
/// Total imports across all descriptors. This is independent of the per-table limits so many
/// descriptors cannot reuse one table to amplify a small PE into millions of host allocations.
const MAX_IMPORTS: usize = 65_536;
/// The spacing between two import stubs.
pub const STUB_STRIDE: u64 = 16;

/// How an unresolved import is represented in the guest image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportOptions {
    /// Give every unresolved import a diagnostic token that stops with its module and function
    /// when the guest calls it. This is for an explicit stage probe; it is never a binding and
    /// `all_resolved()` stays false.
    pub probe_unresolved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportStatus {
    /// The GDK layer implements this export completely and the IAT slot holds its stub token.
    Bound,
    /// The GDK layer has a real handler for a documented subset of this export. The token is
    /// installed so that subset can run, but the import is not `Bound`: `all_resolved()` and
    /// `startable()` stay false, and the limitation is reported by name.
    Partial(String),
    /// The module is known but this export has no host implementation.
    Unresolved(String),
    /// The module is not part of the Xbox GDK surface Elvora implements.
    MissingModule,
    /// The thunk entry (or its name) could not be read.
    Invalid(String),
}

impl ImportStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Bound => "bound",
            Self::Partial(_) => "partial",
            Self::Unresolved(_) => "unresolved",
            Self::MissingModule => "missing-module",
            Self::Invalid(_) => "invalid",
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Bound => None,
            Self::Partial(limitation)
            | Self::Unresolved(limitation)
            | Self::Invalid(limitation) => Some(limitation),
            Self::MissingModule => Some("module is not part of the Xbox GDK surface"),
        }
    }
}

/// What the loader wrote into one IAT slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BindingKind {
    /// Nothing was written: the slot is zero and the import is unresolved.
    #[default]
    Unbound,
    /// A stub token in the loader's stub page. The interpreter dispatches the call to a host
    /// handler, or to a diagnostic probe that stops with the import's identity.
    HostStub,
    /// The guest address of a real export in a loaded support image. No host handler is involved:
    /// the guest executes that image's code.
    GuestExport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSymbol {
    pub module: String,
    pub name: Option<String>,
    pub ordinal: Option<u16>,
    /// The guest address of the 8-byte IAT slot.
    pub slot: u64,
    /// The value written into the IAT slot, when it is not zero: a host stub token for
    /// [`BindingKind::HostStub`], or the export's guest address for [`BindingKind::GuestExport`].
    pub token: Option<u64>,
    /// True when `token` is a diagnostic probe, not a host implementation.
    pub probe: bool,
    pub binding: BindingKind,
    pub status: ImportStatus,
}

impl ImportSymbol {
    pub fn display_name(&self) -> String {
        match (&self.name, self.ordinal) {
            (Some(name), _) => name.clone(),
            (None, Some(ordinal)) => format!("#{ordinal}"),
            (None, None) => "<unnamed>".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub symbols: Vec<ImportSymbol>,
    pub modules: Vec<String>,
    pub bound: usize,
    /// The subset of `bound` whose IAT slot holds a real support-image export address.
    pub guest_exports: usize,
    /// Imports with a real handler for only a documented subset of their contract.
    pub partial: usize,
    pub unresolved: usize,
    /// Unresolved imports that received a diagnostic probe token.
    pub probes: usize,
    /// Set when a table was longer than the loader reads.
    pub truncated: bool,
}

impl ImportReport {
    /// Every import has a host implementation and the table was read completely. A truncated
    /// table cannot prove that no later import was missed.
    pub fn all_resolved(&self) -> bool {
        self.unresolved == 0 && self.partial == 0 && !self.truncated
    }

    pub fn by_module(&self, module: &str) -> Vec<&ImportSymbol> {
        self.symbols
            .iter()
            .filter(|symbol| symbol.module.eq_ignore_ascii_case(module))
            .collect()
    }

    /// One line per import, bound ones with their token, the rest with the reason.
    pub fn render(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "imports: {} bound ({} to support-image exports), {} partial, {} unresolved, {} module(s)",
            self.bound,
            self.guest_exports,
            self.partial,
            self.unresolved,
            self.modules.len()
        );
        for symbol in &self.symbols {
            match &symbol.status {
                ImportStatus::Bound if symbol.binding == BindingKind::GuestExport => {
                    let _ = writeln!(
                        out,
                        "  {}!{} -> slot 0x{:x} guest export 0x{:x}",
                        symbol.module,
                        symbol.display_name(),
                        symbol.slot,
                        symbol.token.unwrap_or(0)
                    );
                }
                ImportStatus::Bound => {
                    let _ = writeln!(
                        out,
                        "  {}!{} -> slot 0x{:x} token 0x{:x}",
                        symbol.module,
                        symbol.display_name(),
                        symbol.slot,
                        symbol.token.unwrap_or(0)
                    );
                }
                ImportStatus::Partial(limitation) => {
                    let _ = writeln!(
                        out,
                        "  {}!{} -> slot 0x{:x} partial token 0x{:x} ({limitation})",
                        symbol.module,
                        symbol.display_name(),
                        symbol.slot,
                        symbol.token.unwrap_or(0)
                    );
                }
                _ if symbol.probe => {
                    let _ = writeln!(
                        out,
                        "  {}!{} -> probe token 0x{:x} ({})",
                        symbol.module,
                        symbol.display_name(),
                        symbol.token.unwrap_or(0),
                        symbol.status.reason().unwrap_or("unresolved")
                    );
                }
                status => {
                    let _ = writeln!(
                        out,
                        "  {}!{} -> {} ({})",
                        symbol.module,
                        symbol.display_name(),
                        status.label(),
                        status.reason().unwrap_or("")
                    );
                }
            }
        }
        if self.truncated {
            let _ = writeln!(out, "  import table truncated at {MAX_THUNKS} entries");
        }
        out
    }
}

#[derive(Debug)]
pub enum ImportError {
    Space(arcane_mem::SpaceError),
    Malformed(String),
    StubSpaceTooSmall { needed: u64, available: u64 },
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Space(error) => write!(f, "{error}"),
            Self::Malformed(message) => f.write_str(message),
            Self::StubSpaceTooSmall { needed, available } => write!(
                f,
                "the import stub page holds {available} byte(s), the image needs {needed}"
            ),
        }
    }
}

impl std::error::Error for ImportError {}

impl From<arcane_mem::SpaceError> for ImportError {
    fn from(error: arcane_mem::SpaceError) -> Self {
        Self::Space(error)
    }
}

struct Descriptor {
    module: String,
    lookup: u32,
    first_thunk: u32,
}

/// The stub bytes needed for every import the image declares, including unresolved ones. The
/// caller allocates this much so a provider added later cannot run out of the old fixed page.
pub fn stub_bytes(view: &PeView<'_>) -> Result<u64, ImportError> {
    let Some((directory_rva, directory_size)) = view.import_directory() else {
        return Ok(0);
    };
    if directory_size < 20 {
        return Err(ImportError::Malformed(format!(
            "the import directory is {directory_size} bytes, shorter than one 20-byte descriptor"
        )));
    }
    let descriptor_limit = directory_size as usize / 20;
    if descriptor_limit > MAX_DESCRIPTORS {
        return Err(ImportError::Malformed(format!(
            "the import directory declares {descriptor_limit} descriptors, over the {MAX_DESCRIPTORS} limit"
        )));
    }
    let mut symbols = 0_u64;
    let mut terminated = false;
    for index in 0..descriptor_limit {
        let at = directory_rva
            .checked_add((index * 20) as u32)
            .ok_or_else(|| ImportError::Malformed("the import directory overflows".to_owned()))?;
        let name_at = at
            .checked_add(12)
            .ok_or_else(|| ImportError::Malformed("an import descriptor overflows".to_owned()))?;
        let first_thunk_at = at
            .checked_add(16)
            .ok_or_else(|| ImportError::Malformed("an import descriptor overflows".to_owned()))?;
        let name_rva = view.u32(name_at).ok_or_else(|| {
            ImportError::Malformed(format!(
                "import descriptor {index} is truncated at RVA 0x{at:x}"
            ))
        })?;
        let lookup = view.u32(at).ok_or_else(|| {
            ImportError::Malformed(format!(
                "import descriptor {index} has no readable lookup table"
            ))
        })?;
        let first_thunk = view.u32(first_thunk_at).ok_or_else(|| {
            ImportError::Malformed(format!("import descriptor {index} has no readable IAT"))
        })?;
        if name_rva == 0 && lookup == 0 && first_thunk == 0 {
            terminated = true;
            break;
        }
        let thunks = if lookup != 0 { lookup } else { first_thunk };
        if thunks == 0 {
            return Err(ImportError::Malformed(format!(
                "import descriptor {index} has no thunk table"
            )));
        }
        let mut thunk_terminated = false;
        for thunk in 0..MAX_THUNKS {
            let at = thunks.checked_add((thunk * 8) as u32).ok_or_else(|| {
                ImportError::Malformed(format!("the thunk table for descriptor {index} overflows"))
            })?;
            let entry = view.u64(at).ok_or_else(|| {
                ImportError::Malformed(format!(
                    "the thunk table for descriptor {index} is truncated at RVA 0x{at:x}"
                ))
            })?;
            if entry == 0 {
                thunk_terminated = true;
                break;
            }
            symbols = symbols
                .checked_add(1)
                .ok_or_else(|| ImportError::Malformed("the import count overflows".to_owned()))?;
            if symbols > MAX_IMPORTS as u64 {
                return Err(ImportError::Malformed(format!(
                    "the image imports more than {MAX_IMPORTS} symbols"
                )));
            }
        }
        if !thunk_terminated {
            return Err(ImportError::Malformed(format!(
                "the thunk table for descriptor {index} has no terminator within {MAX_THUNKS} entries"
            )));
        }
    }
    if !terminated {
        return Err(ImportError::Malformed(
            "the import descriptor table has no terminator".to_owned(),
        ));
    }
    symbols
        .checked_mul(STUB_STRIDE)
        .ok_or_else(|| ImportError::Malformed("the import stub size overflows".to_owned()))
}

fn stub_token(stub_base: u64, stub_len: u64, index: u64) -> Result<u64, ImportError> {
    let offset = index
        .checked_mul(STUB_STRIDE)
        .ok_or_else(|| ImportError::Malformed("the import stub offset overflows".to_owned()))?;
    let token = stub_base
        .checked_add(offset)
        .ok_or_else(|| ImportError::Malformed("the import stub address overflows".to_owned()))?;
    let end = token
        .checked_add(STUB_STRIDE)
        .ok_or_else(|| ImportError::Malformed("the import stub end overflows".to_owned()))?;
    let stub_end = stub_base
        .checked_add(stub_len)
        .ok_or_else(|| ImportError::Malformed("the import stub page overflows".to_owned()))?;
    if end > stub_end {
        return Err(ImportError::StubSpaceTooSmall {
            needed: index.saturating_add(1).saturating_mul(STUB_STRIDE),
            available: stub_len,
        });
    }
    Ok(token)
}

/// Resolves and patches every import.
///
/// `actual_base` is the address the image was mapped at; `stub_base` is the first token address
/// in the loader's stub page. The image's IAT sections must be writable at this point; the loader
/// applies final protections afterwards.
pub fn bind(
    view: &PeView<'_>,
    actual_base: u64,
    stub_base: u64,
    stub_len: u64,
    space: &mut GuestSpace,
    options: ImportOptions,
    exports: Option<&ExportIndex>,
) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    let Some((directory_rva, directory_size)) = view.import_directory() else {
        return Ok(report);
    };
    if directory_size < 20 {
        return Err(ImportError::Malformed(format!(
            "the import directory is {directory_size} bytes, shorter than one 20-byte descriptor"
        )));
    }

    let descriptor_limit = directory_size as usize / 20;
    if descriptor_limit > MAX_DESCRIPTORS {
        return Err(ImportError::Malformed(format!(
            "the import directory declares {descriptor_limit} descriptors, over the {MAX_DESCRIPTORS} limit"
        )));
    }
    let mut descriptors = Vec::new();
    let mut descriptors_terminated = false;
    for index in 0..descriptor_limit {
        let at = directory_rva
            .checked_add((index * 20) as u32)
            .ok_or_else(|| ImportError::Malformed("the import directory overflows".to_owned()))?;
        let name_at = at
            .checked_add(12)
            .ok_or_else(|| ImportError::Malformed("an import descriptor overflows".to_owned()))?;
        let first_thunk_at = at
            .checked_add(16)
            .ok_or_else(|| ImportError::Malformed("an import descriptor overflows".to_owned()))?;
        let Some(name_rva) = view.u32(name_at) else {
            report.truncated = true;
            break;
        };
        let Some(lookup) = view.u32(at) else {
            report.truncated = true;
            break;
        };
        let Some(first_thunk) = view.u32(first_thunk_at) else {
            report.truncated = true;
            break;
        };
        if name_rva == 0 && lookup == 0 && first_thunk == 0 {
            descriptors_terminated = true;
            break;
        }
        if first_thunk == 0 {
            return Err(ImportError::Malformed(format!(
                "import descriptor {index} has no IAT"
            )));
        }
        let module = view.name_at(name_rva, MAX_NAME).ok_or_else(|| {
            ImportError::Malformed(format!("import descriptor {index} has no name"))
        })?;
        descriptors.push(Descriptor {
            module,
            lookup,
            first_thunk,
        });
    }
    if !descriptors_terminated {
        report.truncated = true;
    }

    let mut index = 0_u64;
    for descriptor in descriptors {
        report.modules.push(descriptor.module.clone());
        let thunks_rva = if descriptor.lookup != 0 {
            descriptor.lookup
        } else {
            descriptor.first_thunk
        };
        let mut thunks_terminated = false;
        for thunk in 0..MAX_THUNKS {
            if report.symbols.len() >= MAX_IMPORTS {
                return Err(ImportError::Malformed(format!(
                    "the image imports more than {MAX_IMPORTS} symbols"
                )));
            }
            let at = match thunks_rva.checked_add((thunk * 8) as u32) {
                Some(at) => at,
                None => {
                    report.truncated = true;
                    break;
                }
            };
            let Some(entry) = view.u64(at) else {
                report.truncated = true;
                break;
            };
            if entry == 0 {
                thunks_terminated = true;
                break;
            }
            let slot_rva = descriptor
                .first_thunk
                .checked_add((thunk * 8) as u32)
                .ok_or_else(|| {
                    ImportError::Malformed("the import address table overflows".to_owned())
                })?;
            // PE import fixups are applied before final protections, so a read-only `.rdata`
            // IAT is valid. The target must still be wholly inside the image and outside code.
            if !view.patchable_image_range(slot_rva, 8) {
                return Err(ImportError::Malformed(format!(
                    "the IAT slot at RVA 0x{slot_rva:x} is outside the image or inside an executable section"
                )));
            }
            let slot = actual_base
                .checked_add(u64::from(slot_rva))
                .ok_or_else(|| {
                    ImportError::Malformed("the IAT guest address overflows".to_owned())
                })?;
            let ordinal = (entry & 0x8000_0000_0000_0000 != 0).then_some(entry as u16);
            // An ordinal-only import is still an import with an identity. Providers that
            // publish an ordinal table (ws2_32 does, and its numbers are stable across Windows
            // versions) map it to the export name before the normal name-based resolution, so
            // the binding is decided by the provider rather than by a guessed dummy.
            let (name, invalid) = if let Some(ordinal) = ordinal {
                (
                    gdk::ordinal_export(&descriptor.module, ordinal).map(str::to_owned),
                    None,
                )
            } else {
                let name_rva = u32::try_from(entry & 0x7fff_ffff).unwrap_or(u32::MAX);
                match name_rva
                    .checked_add(2)
                    .and_then(|rva| view.name_at(rva, MAX_NAME))
                {
                    Some(name) => (Some(name), None),
                    None => (None, Some("the import name could not be read".to_owned())),
                }
            };

            // A module the package really ships is owned by that image: its export table is the
            // ABI the title was built against. Only a module with no loaded image falls back to
            // the host providers, and only a module with neither is missing.
            let loaded_image = exports.filter(|index| index.contains_module(&descriptor.module));
            let (status, mut token, mut binding) = if let Some(reason) = invalid {
                (ImportStatus::Invalid(reason), None, BindingKind::Unbound)
            } else if let Some(index) = loaded_image {
                let lookup = match (&name, ordinal) {
                    (Some(name), _) => index.lookup(&descriptor.module, SymbolRef::Name(name)),
                    (None, Some(ordinal)) => {
                        index.lookup(&descriptor.module, SymbolRef::Ordinal(ordinal))
                    }
                    (None, None) => Lookup::Missing,
                };
                let symbol = name
                    .clone()
                    .unwrap_or_else(|| format!("#{}", ordinal.unwrap_or(0)));
                match lookup {
                    Lookup::Found(found) => (
                        ImportStatus::Bound,
                        Some(found.address),
                        BindingKind::GuestExport,
                    ),
                    Lookup::Missing => (
                        ImportStatus::Unresolved(format!(
                            "{} is loaded but does not export {symbol}",
                            descriptor.module
                        )),
                        None,
                        BindingKind::Unbound,
                    ),
                    Lookup::Forwarder(reason) => {
                        (ImportStatus::Unresolved(reason), None, BindingKind::Unbound)
                    }
                    Lookup::ModuleAbsent => {
                        (ImportStatus::MissingModule, None, BindingKind::Unbound)
                    }
                }
            } else if gdk::is_gdk_module(&descriptor.module) {
                // The GDK providers are the tested host surface for these modules; a file of the
                // same name is never allowed to take the import away from them.
                match name.as_deref() {
                    Some(function) => match gdk::resolve_export(&descriptor.module, function) {
                        Ok(()) => {
                            let token = stub_token(stub_base, stub_len, index)?;
                            (ImportStatus::Bound, Some(token), BindingKind::HostStub)
                        }
                        Err(reason) => match gdk::partial_export(&descriptor.module, function) {
                            Some(limitation) => {
                                let token = stub_token(stub_base, stub_len, index)?;
                                (
                                    ImportStatus::Partial(limitation.to_owned()),
                                    Some(token),
                                    BindingKind::HostStub,
                                )
                            }
                            None => (ImportStatus::Unresolved(reason), None, BindingKind::Unbound),
                        },
                    },
                    None => (
                        ImportStatus::Unresolved(format!(
                            "ordinal import #{} has no provider mapping",
                            ordinal.unwrap_or(0)
                        )),
                        None,
                        BindingKind::Unbound,
                    ),
                }
            } else {
                // Neither a loaded image nor a host provider answers this module.
                (ImportStatus::MissingModule, None, BindingKind::Unbound)
            };
            let mut probe = false;
            if token.is_none() && options.probe_unresolved {
                token = Some(stub_token(stub_base, stub_len, index)?);
                probe = true;
                binding = BindingKind::HostStub;
            }
            // Only a host stub consumes a slot in the stub page; a guest export does not.
            if binding == BindingKind::HostStub {
                index += 1;
            }
            if binding == BindingKind::GuestExport {
                report.guest_exports += 1;
            }
            match &status {
                ImportStatus::Bound => report.bound += 1,
                ImportStatus::Partial(_) => report.partial += 1,
                _ => {
                    report.unresolved += 1;
                    if probe {
                        report.probes += 1;
                    }
                }
            }
            // An unbound slot is zero: calling it faults in the guest instead of running a
            // different function.
            space.write_u64(slot, token.unwrap_or(0))?;
            report.symbols.push(ImportSymbol {
                module: descriptor.module.clone(),
                name,
                ordinal,
                slot,
                token,
                probe,
                binding,
                status,
            });
        }
        if !thunks_terminated {
            report.truncated = true;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bound_symbol_names_its_token_and_slot() {
        let symbol = ImportSymbol {
            module: "xgameruntime".to_owned(),
            name: Some("XGameRuntimeInitialize".to_owned()),
            ordinal: None,
            slot: 0x1_4000_2000,
            token: Some(0x1_5000_0000),
            probe: false,
            binding: BindingKind::HostStub,
            status: ImportStatus::Bound,
        };
        assert_eq!(symbol.display_name(), "XGameRuntimeInitialize");
        let report = ImportReport {
            symbols: vec![symbol],
            modules: vec!["xgameruntime".to_owned()],
            bound: 1,
            guest_exports: 0,
            partial: 0,
            unresolved: 0,
            probes: 0,
            truncated: false,
        };
        assert!(report.all_resolved());
        assert!(report.render().contains("token 0x150000000"));
        assert_eq!(report.by_module("xgameruntime").len(), 1);
    }

    #[test]
    fn a_partial_export_is_installed_but_never_counted_as_resolved() {
        let report = ImportReport {
            partial: 1,
            unresolved: 0,
            ..ImportReport::default()
        };
        assert!(!report.all_resolved());
        assert!(report.render().contains("1 partial"));
    }

    #[test]
    fn a_truncated_table_is_not_resolved_even_with_no_known_failures() {
        let report = ImportReport {
            truncated: true,
            ..ImportReport::default()
        };
        assert!(!report.all_resolved());
    }

    #[test]
    fn a_guest_export_binding_names_the_real_address() {
        let symbol = ImportSymbol {
            module: "msvcp140.dll".to_owned(),
            name: Some("??0exception@@QEAA@XZ".to_owned()),
            ordinal: None,
            slot: 0x1_4000_2000,
            token: Some(0x1_9000_1234),
            probe: false,
            binding: BindingKind::GuestExport,
            status: ImportStatus::Bound,
        };
        let report = ImportReport {
            symbols: vec![symbol],
            modules: vec!["msvcp140.dll".to_owned()],
            bound: 1,
            guest_exports: 1,
            partial: 0,
            unresolved: 0,
            probes: 0,
            truncated: false,
        };
        assert!(report.all_resolved());
        let rendered = report.render();
        assert!(rendered.contains("guest export 0x190001234"), "{rendered}");
        assert!(
            rendered.contains("1 to support-image exports"),
            "{rendered}"
        );
    }

    #[test]
    fn an_unresolved_symbol_carries_the_reason_and_no_token() {
        let status = ImportStatus::Unresolved("no host implementation".to_owned());
        assert_eq!(status.label(), "unresolved");
        assert_eq!(status.reason(), Some("no host implementation"));
        assert!(ImportStatus::MissingModule.reason().is_some());
    }
}
