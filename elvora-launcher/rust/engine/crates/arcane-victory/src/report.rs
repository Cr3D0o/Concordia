//! The report types of `victory-bridge` protocol 1.
//!
//! Every type rejects unknown fields: a field the bridge grows without a
//! protocol bump is a version mismatch, not something to ignore silently.

use serde::{Deserialize, Serialize};

/// The facts the bridge reports about the bytes it read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputInfo {
    pub path: String,
    pub bytes: u64,
    /// Lower-case hex BLAKE3 of the whole file.
    pub blake3: String,
}

// ---------------------------------------------------------------------------
// PE reports
// ---------------------------------------------------------------------------

/// A named or ordinal import. Exactly one of `name` and `ordinal` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolRef {
    pub name: Option<String>,
    /// Present for a named import when the format carries a hint.
    pub hint: Option<u16>,
    pub ordinal: Option<u16>,
}

impl SymbolRef {
    /// The name for a named import, `#n` for an ordinal import.
    pub fn display(&self) -> String {
        match (&self.name, self.ordinal) {
            (Some(name), _) => name.clone(),
            (None, Some(ordinal)) => format!("#{ordinal}"),
            (None, None) => "<unnamed>".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportEntry {
    pub symbol: SymbolRef,
    /// RVA of the 8-byte IAT slot the loader fills.
    pub iat_slot_rva: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportModule {
    /// The DLL name exactly as the image writes it.
    pub dll: String,
    pub symbols: Vec<ImportEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    pub rva: u32,
    pub virtual_size: u32,
    pub file_offset: u32,
    pub file_size: u32,
    pub characteristics: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub name: Option<String>,
    pub ordinal: u16,
    /// `None` for a forwarded export.
    pub rva: Option<u32>,
    /// `"dll.name"` or `"dll.#ordinal"` for a forwarded export.
    pub forward: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    pub directory_rva: u32,
    pub callbacks_va: u64,
    pub callback_rvas: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeView {
    pub pdb_path: String,
    /// Lower-case hex, in the record's stored byte order.
    pub guid: String,
    pub age: u32,
    /// GUID in symbol-server order plus the age.
    pub symbol_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub machine: u16,
    pub machine_name: String,
    pub is_dll: bool,
    pub characteristics: u16,
    pub timestamp: u32,
    pub subsystem: u16,
    pub subsystem_name: String,
    pub dll_characteristics: u16,
    pub image_base: u64,
    pub size_of_image: u32,
    pub entry_rva: u32,
    pub stack_reserve: u64,
    pub stack_commit: u64,
    pub sections: Vec<Section>,
    pub imports: Vec<ImportModule>,
    pub delay_imports: Vec<ImportModule>,
    pub exports: Vec<Export>,
    pub tls: Option<Tls>,
    pub codeview: Option<CodeView>,
    pub has_relocations: bool,
    pub has_exception_table: bool,
    pub has_load_config: bool,
    pub import_count: usize,
    pub import_module_count: usize,
}

impl Image {
    /// Total virtual size of every section, which is what the loader maps
    /// rounded to page granularity. Reported as a sum; no page rounding is
    /// invented here.
    pub fn section_bytes(&self) -> u64 {
        self.sections
            .iter()
            .map(|section| u64::from(section.virtual_size))
            .sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeReport {
    pub input: InputInfo,
    /// A build `victory-game` recognises by the file's BLAKE3, if any.
    pub known_build: Option<String>,
    pub image: Image,
}

// ---------------------------------------------------------------------------
// Import-library reports
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySymbol {
    pub dll: String,
    pub symbol: SymbolRef,
    /// `"code"`, `"data"` or `"const"`.
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DllSummary {
    pub dll: String,
    pub symbols: usize,
    pub code: usize,
    pub data: usize,
    pub konst: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    pub imports: Vec<LibrarySymbol>,
    pub dlls: Vec<DllSummary>,
    /// Archive members that are not short-format import objects.
    pub other_members: usize,
    pub total_imports: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImplibReport {
    pub input: InputInfo,
    pub library: Library,
}

// ---------------------------------------------------------------------------
// Shader-container reports
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageCount {
    pub stage: String,
    pub shaders: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShaderEntry {
    pub stage: String,
    pub name: Option<String>,
    pub kind: u8,
    pub record_offset: usize,
    pub unpacked_size: usize,
    pub hash: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Technique {
    pub name: String,
    pub passes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub name: String,
    pub techniques: Vec<Technique>,
    pub rasterizers: usize,
    pub depth_stencils: usize,
    pub blends: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Database {
    pub start: usize,
    pub end: usize,
    pub stages: Vec<StageCount>,
    pub shaders: Vec<ShaderEntry>,
    pub shaders_omitted: usize,
    pub effects: Vec<Effect>,
    pub effects_omitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sgd5 {
    pub databases: Vec<Database>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graphics {
    pub key: u64,
    pub shader_hash: u64,
    pub pipeline_hash: u64,
    pub depth_stencil_hash: u64,
    pub rasterizer_hash: u64,
    pub blend_hash: u64,
    pub packet_bytes: usize,
    pub metadata_bytes: usize,
    pub stages: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compute {
    pub shader_hash: u64,
    pub packet_bytes: usize,
    pub metadata_bytes: usize,
    pub program_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub driver: String,
    pub compiler: String,
    pub fingerprint: u64,
    pub graphics: Vec<Graphics>,
    pub graphics_omitted: usize,
    pub compute: Vec<Compute>,
    pub compute_omitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShaderReport {
    pub input: InputInfo,
    pub sgd5: Option<Sgd5>,
    pub shader_pack: Option<Pack>,
    /// Why a candidate pack was rejected, when a database still parsed.
    pub pack_error: Option<String>,
}

// ---------------------------------------------------------------------------
// Runtime reports
// ---------------------------------------------------------------------------

/// One build-specific code patch. The engine applies it to mapped guest memory
/// only after checking that the bytes there equal `original`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodePatch {
    pub rva: u32,
    /// Lower-case hex of the expected original bytes.
    pub original: String,
    /// Lower-case hex of the replacement bytes.
    pub replacement: String,
    /// Whether the input file itself contains `original` at `rva`.
    pub present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnownBuild {
    pub label: String,
    pub blake3: String,
    pub startup_archive: String,
    pub patches: Vec<CodePatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeReport {
    pub input: InputInfo,
    /// `None` when the executable is not a build the bridge recognises.
    pub build: Option<KnownBuild>,
}
