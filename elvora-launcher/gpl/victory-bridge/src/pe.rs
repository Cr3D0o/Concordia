//! PE32+ and COFF import-library reports, built on `victory-pe`.
//!
//! The report is a faithful projection of what the parser established; it
//! never guesses an export address or invents a missing import.

use serde::Serialize;
use std::collections::BTreeMap;
use victory_pe::implib::{ImportLibrary, LibImportKind};
use victory_pe::{ImageInfo, ImportModule, ImportSymbol};

use crate::{Failure, InputInfo, PROTOCOL, TOOL, TOOL_VERSION};

/// Every imported name/ordinal pair, with the IAT slot the loader must fill.
#[derive(Debug, Serialize)]
struct SymbolRef {
    /// Set for a named import; `null` for an ordinal import.
    name: Option<String>,
    /// The name's hint, when the format carries one (PE images do; COFF
    /// import libraries do not).
    hint: Option<u16>,
    /// Set for an ordinal import; `null` otherwise.
    ordinal: Option<u16>,
}

impl SymbolRef {
    fn from_pe(symbol: &ImportSymbol) -> Self {
        match symbol {
            ImportSymbol::Name { hint, name } => Self {
                name: Some(name.clone()),
                hint: Some(*hint),
                ordinal: None,
            },
            ImportSymbol::Ordinal(ordinal) => Self {
                name: None,
                hint: None,
                ordinal: Some(*ordinal),
            },
        }
    }
}

#[derive(Debug, Serialize)]
struct ImportEntryReport {
    symbol: SymbolRef,
    iat_slot_rva: u32,
}

#[derive(Debug, Serialize)]
struct ImportModuleReport {
    dll: String,
    symbols: Vec<ImportEntryReport>,
}

fn modules(modules: &[ImportModule]) -> Vec<ImportModuleReport> {
    modules
        .iter()
        .map(|module| ImportModuleReport {
            dll: module.dll.clone(),
            symbols: module
                .entries
                .iter()
                .map(|entry| ImportEntryReport {
                    symbol: SymbolRef::from_pe(&entry.symbol),
                    iat_slot_rva: entry.iat_slot_rva,
                })
                .collect(),
        })
        .collect()
}

#[derive(Debug, Serialize)]
struct SectionReport {
    name: String,
    rva: u32,
    virtual_size: u32,
    file_offset: u32,
    file_size: u32,
    characteristics: u32,
}

#[derive(Debug, Serialize)]
struct ExportReport {
    name: Option<String>,
    ordinal: u16,
    rva: Option<u32>,
    forward: Option<String>,
}

#[derive(Debug, Serialize)]
struct TlsReport {
    directory_rva: u32,
    callbacks_va: u64,
    callback_rvas: Vec<u32>,
}

#[derive(Debug, Serialize)]
struct CodeViewReport {
    pdb_path: String,
    /// Lower-case hex, in the byte order the record stores.
    guid: String,
    age: u32,
    /// GUID in symbol-server order, followed by the age (upper-case hex).
    symbol_key: String,
}

#[derive(Debug, Serialize)]
struct ImageReport {
    machine: u16,
    machine_name: &'static str,
    is_dll: bool,
    characteristics: u16,
    timestamp: u32,
    subsystem: u16,
    subsystem_name: &'static str,
    dll_characteristics: u16,
    image_base: u64,
    size_of_image: u32,
    entry_rva: u32,
    stack_reserve: u64,
    stack_commit: u64,
    sections: Vec<SectionReport>,
    imports: Vec<ImportModuleReport>,
    delay_imports: Vec<ImportModuleReport>,
    exports: Vec<ExportReport>,
    tls: Option<TlsReport>,
    codeview: Option<CodeViewReport>,
    has_relocations: bool,
    has_exception_table: bool,
    has_load_config: bool,
    import_count: usize,
    import_module_count: usize,
}

#[derive(Debug, Serialize)]
pub struct PeReport {
    protocol: u32,
    tool: &'static str,
    tool_version: &'static str,
    command: &'static str,
    input: InputInfo,
    /// The label of a build `victory-game` recognises by the image's BLAKE3,
    /// or `null`. Recognition is a name lookup only: it changes nothing.
    known_build: Option<&'static str>,
    image: ImageReport,
}

pub fn report(bytes: &[u8], input: InputInfo) -> Result<PeReport, Failure> {
    let image = ImageInfo::parse(bytes)?;
    let known_build = victory_game::identify(&input.blake3).map(|build| build.label);
    Ok(PeReport {
        protocol: PROTOCOL,
        tool: TOOL,
        tool_version: TOOL_VERSION,
        command: "pe",
        input,
        known_build,
        image: ImageReport {
            machine: image.machine,
            machine_name: "amd64",
            is_dll: image.is_dll(),
            characteristics: image.characteristics,
            timestamp: image.timestamp,
            subsystem: image.subsystem,
            subsystem_name: image.subsystem_name(),
            dll_characteristics: image.dll_characteristics,
            image_base: image.image_base,
            size_of_image: image.size_of_image,
            entry_rva: image.entry_rva,
            stack_reserve: image.stack_reserve,
            stack_commit: image.stack_commit,
            sections: image
                .sections
                .iter()
                .map(|section| SectionReport {
                    name: section.name.clone(),
                    rva: section.rva,
                    virtual_size: section.virtual_size,
                    file_offset: section.file_offset,
                    file_size: section.file_size,
                    characteristics: section.characteristics,
                })
                .collect(),
            imports: modules(&image.imports),
            delay_imports: modules(&image.delay_imports),
            exports: image
                .exports
                .iter()
                .map(|export| ExportReport {
                    name: export.name.clone(),
                    ordinal: export.ordinal,
                    rva: export.rva,
                    forward: export.forward.clone(),
                })
                .collect(),
            tls: image.tls.as_ref().map(|tls| TlsReport {
                directory_rva: tls.directory_rva,
                callbacks_va: tls.callbacks_va,
                callback_rvas: tls.callback_rvas.clone(),
            }),
            codeview: image.codeview.as_ref().map(|codeview| CodeViewReport {
                pdb_path: codeview.pdb_path.clone(),
                guid: codeview
                    .guid
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
                age: codeview.age,
                symbol_key: codeview.symbol_key(),
            }),
            has_relocations: image.has_relocations,
            has_exception_table: image.has_exception_table,
            has_load_config: image.has_load_config,
            import_count: image.import_count(),
            import_module_count: image.imports.len(),
        },
    })
}

fn kind_name(kind: LibImportKind) -> &'static str {
    match kind {
        LibImportKind::Code => "code",
        LibImportKind::Data => "data",
        LibImportKind::Const => "const",
    }
}

#[derive(Debug, Serialize)]
struct LibrarySymbolReport {
    dll: String,
    symbol: SymbolRef,
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct DllSummary {
    dll: String,
    symbols: usize,
    code: usize,
    data: usize,
    konst: usize,
}

#[derive(Debug, Serialize)]
struct LibraryReport {
    imports: Vec<LibrarySymbolReport>,
    /// One entry per DLL, sorted by the DLL name as written.
    dlls: Vec<DllSummary>,
    /// Archive members that are not short-format import objects. Reported so
    /// nothing is silently lost.
    other_members: usize,
    total_imports: usize,
}

#[derive(Debug, Serialize)]
pub struct ImplibReport {
    protocol: u32,
    tool: &'static str,
    tool_version: &'static str,
    command: &'static str,
    input: InputInfo,
    library: LibraryReport,
}

pub fn import_library_report(bytes: &[u8], input: InputInfo) -> Result<ImplibReport, Failure> {
    let library = ImportLibrary::parse(bytes)?;
    let mut dlls: BTreeMap<String, DllSummary> = BTreeMap::new();
    let imports: Vec<LibrarySymbolReport> = library
        .imports
        .iter()
        .map(|entry| {
            let summary = dlls.entry(entry.dll.clone()).or_insert_with(|| DllSummary {
                dll: entry.dll.clone(),
                symbols: 0,
                code: 0,
                data: 0,
                konst: 0,
            });
            summary.symbols += 1;
            match entry.kind {
                LibImportKind::Code => summary.code += 1,
                LibImportKind::Data => summary.data += 1,
                LibImportKind::Const => summary.konst += 1,
            }
            LibrarySymbolReport {
                dll: entry.dll.clone(),
                symbol: SymbolRef::from_pe(&entry.export),
                kind: kind_name(entry.kind),
            }
        })
        .collect();
    Ok(ImplibReport {
        protocol: PROTOCOL,
        tool: TOOL,
        tool_version: TOOL_VERSION,
        command: "implib",
        input,
        library: LibraryReport {
            total_imports: imports.len(),
            imports,
            dlls: dlls.into_values().collect(),
            other_members: library.other_members,
        },
    })
}
