//! IAT binding for an Xbox PE32+ image.
//!
//! Each imported symbol gets one 16-byte stub token in a read-only guest page and one 8-byte IAT
//! slot. A bound slot holds the token address: the interpreter sees guest `rip` reach that
//! address, pops the return address and dispatches the host call. An unbound slot holds zero and
//! is reported with the reason — never replaced by a different function.
//!
//! The layer resolves only against the Xbox GDK surface that really exists in
//! [`crate::gdk`]. A Windows module imported by mistake is `MissingModule`; a GDK export this
//! runtime does not implement is `Unresolved`, not silently zero-filled.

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
    /// The GDK layer implements this export and the IAT slot holds its stub token.
    Bound,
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
            Self::Unresolved(_) => "unresolved",
            Self::MissingModule => "missing-module",
            Self::Invalid(_) => "invalid",
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Bound => None,
            Self::Unresolved(reason) | Self::Invalid(reason) => Some(reason),
            Self::MissingModule => Some("module is not part of the Xbox GDK surface"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSymbol {
    pub module: String,
    pub name: Option<String>,
    pub ordinal: Option<u16>,
    /// The guest address of the 8-byte IAT slot.
    pub slot: u64,
    /// The guest address of the stub token, when bound.
    pub token: Option<u64>,
    /// True when `token` is a diagnostic probe, not a host implementation.
    pub probe: bool,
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
    pub unresolved: usize,
    /// Unresolved imports that received a diagnostic probe token.
    pub probes: usize,
    /// Set when a table was longer than the loader reads.
    pub truncated: bool,
}

impl ImportReport {
    /// Every import has a host implementation.
    pub fn all_resolved(&self) -> bool {
        self.unresolved == 0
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
            "imports: {} bound, {} unresolved, {} module(s)",
            self.bound,
            self.unresolved,
            self.modules.len()
        );
        for symbol in &self.symbols {
            match &symbol.status {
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
        return Ok(0);
    }
    let descriptor_limit = (directory_size as usize / 20).min(MAX_DESCRIPTORS);
    let mut symbols = 0_u64;
    for index in 0..descriptor_limit {
        let at = directory_rva
            .checked_add((index * 20) as u32)
            .ok_or_else(|| ImportError::Malformed("the import directory overflows".to_owned()))?;
        let Some(name_rva) = view.u32(at + 12) else {
            break;
        };
        let lookup = view.u32(at).unwrap_or(0);
        let first_thunk = view.u32(at + 16).unwrap_or(0);
        if name_rva == 0 && lookup == 0 && first_thunk == 0 {
            break;
        }
        let thunks = if lookup != 0 { lookup } else { first_thunk };
        if thunks == 0 {
            return Err(ImportError::Malformed(format!(
                "import descriptor {index} has no thunk table"
            )));
        }
        for thunk in 0..MAX_THUNKS {
            let Some(at) = thunks.checked_add((thunk * 8) as u32) else {
                break;
            };
            let Some(entry) = view.u64(at) else {
                break;
            };
            if entry == 0 {
                break;
            }
            symbols = symbols.saturating_add(1);
        }
    }
    symbols
        .checked_mul(STUB_STRIDE)
        .ok_or_else(|| ImportError::Malformed("the import stub size overflows".to_owned()))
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
) -> Result<ImportReport, ImportError> {
    let mut report = ImportReport::default();
    let Some((directory_rva, directory_size)) = view.import_directory() else {
        return Ok(report);
    };
    if directory_size < 20 {
        return Ok(report);
    }

    let descriptor_limit = (directory_size as usize / 20).min(MAX_DESCRIPTORS);
    let mut descriptors = Vec::new();
    for index in 0..descriptor_limit {
        let at = directory_rva
            .checked_add((index * 20) as u32)
            .ok_or_else(|| ImportError::Malformed("the import directory overflows".to_owned()))?;
        let Some(name_rva) = view.u32(at + 12) else {
            break;
        };
        let lookup = view.u32(at).unwrap_or(0);
        let first_thunk = view.u32(at + 16).unwrap_or(0);
        if name_rva == 0 && lookup == 0 && first_thunk == 0 {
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

    let mut index = 0_u64;
    for descriptor in descriptors {
        report.modules.push(descriptor.module.clone());
        let thunks_rva = if descriptor.lookup != 0 {
            descriptor.lookup
        } else {
            descriptor.first_thunk
        };
        for thunk in 0..MAX_THUNKS {
            let at = match thunks_rva.checked_add((thunk * 8) as u32) {
                Some(at) => at,
                None => {
                    report.truncated = true;
                    break;
                }
            };
            let Some(entry) = view.u64(at) else {
                break;
            };
            if entry == 0 {
                break;
            }
            let slot_rva = descriptor
                .first_thunk
                .checked_add((thunk * 8) as u32)
                .ok_or_else(|| {
                    ImportError::Malformed("the import address table overflows".to_owned())
                })?;
            let slot = actual_base + u64::from(slot_rva);
            let ordinal = (entry & 0x8000_0000_0000_0000 != 0).then_some(entry as u16);
            let (name, invalid) = if ordinal.is_some() {
                (None, None)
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

            let (status, mut token) = if let Some(reason) = invalid {
                (ImportStatus::Invalid(reason), None)
            } else if let Some(ordinal) = ordinal {
                (
                    ImportStatus::Unresolved(format!(
                        "ordinal import #{ordinal} cannot be bound: GDK exports are matched by name"
                    )),
                    None,
                )
            } else if !gdk::is_gdk_module(&descriptor.module) {
                (ImportStatus::MissingModule, None)
            } else {
                let function = name.as_deref().unwrap_or_default();
                match gdk::resolve_export(&descriptor.module, function) {
                    Ok(()) => {
                        let token = stub_base + index * STUB_STRIDE;
                        if token + STUB_STRIDE > stub_base + stub_len {
                            return Err(ImportError::StubSpaceTooSmall {
                                needed: (index + 1) * STUB_STRIDE,
                                available: stub_len,
                            });
                        }
                        (ImportStatus::Bound, Some(token))
                    }
                    Err(reason) => (ImportStatus::Unresolved(reason), None),
                }
            };
            let mut probe = false;
            if token.is_none() && options.probe_unresolved {
                let probe_token = stub_base + index * STUB_STRIDE;
                if probe_token + STUB_STRIDE > stub_base + stub_len {
                    return Err(ImportError::StubSpaceTooSmall {
                        needed: (index + 1) * STUB_STRIDE,
                        available: stub_len,
                    });
                }
                token = Some(probe_token);
                probe = true;
            }
            if token.is_some() {
                index += 1;
            }
            match &status {
                ImportStatus::Bound => report.bound += 1,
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
                status,
            });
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
            status: ImportStatus::Bound,
        };
        assert_eq!(symbol.display_name(), "XGameRuntimeInitialize");
        let report = ImportReport {
            symbols: vec![symbol],
            modules: vec!["xgameruntime".to_owned()],
            bound: 1,
            unresolved: 0,
            probes: 0,
            truncated: false,
        };
        assert!(report.all_resolved());
        assert!(report.render().contains("token 0x150000000"));
        assert_eq!(report.by_module("xgameruntime").len(), 1);
    }

    #[test]
    fn an_unresolved_symbol_carries_the_reason_and_no_token() {
        let status = ImportStatus::Unresolved("no host implementation".to_owned());
        assert_eq!(status.label(), "unresolved");
        assert_eq!(status.reason(), Some("no host implementation"));
        assert!(ImportStatus::MissingModule.reason().is_some());
    }
}
