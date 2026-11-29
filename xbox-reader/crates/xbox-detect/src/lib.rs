//! Read-only identification of Xbox file formats from their contents.
//!
//! Detection looks at magic bytes and header structure, never at the file name. A detection says
//! how sure it is and which checks it ran; nothing is decrypted, executed or written.
//!
//! A new format is one function of type [`Detector`] added to [`formats::DETECTORS`].

pub mod formats;

use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Xbe,
    Xex2,
    Stfs,
    Xdbf,
    Xdvdfs,
    Xvd,
    Fatx,
    Zip,
    SevenZip,
    Rar,
    WindowsExecutable,
    Elf,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Xbe => "Original Xbox executable (XBE)",
            Format::Xex2 => "Xbox 360 executable (XEX2)",
            Format::Stfs => "Xbox 360 content package (STFS: CON, LIVE or PIRS)",
            Format::Xdbf => "Xbox database file (XDBF)",
            Format::Xdvdfs => "Xbox game disc filesystem (XDVDFS / XISO)",
            Format::Xvd => "Xbox One / Series virtual disk (XVD or XVC)",
            Format::Fatx => "Xbox hard drive partition (FATX)",
            Format::Zip => "ZIP archive",
            Format::SevenZip => "7-Zip archive",
            Format::Rar => "RAR archive",
            Format::WindowsExecutable => "Windows / PE executable",
            Format::Elf => "ELF executable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// A weak signature only.
    Low,
    /// The signature matches, but a structural check failed or could not run.
    Medium,
    /// The signature matches and every structural check passed.
    High,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub offset: u64,
    pub length: u64,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub description: &'static str,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub format: Format,
    pub confidence: Confidence,
    pub fields: Vec<Field>,
    pub checks: Vec<Check>,
    /// Assumptions and limits the reader should know about.
    pub notes: Vec<&'static str>,
}

/// Looks for one format; `Ok(None)` when its signature is not there.
pub type Detector<S> = fn(&mut BinaryReader<S>) -> Result<Option<Detection>, ReadError>;

#[derive(Debug)]
pub struct Report {
    pub path: PathBuf,
    pub file_name: String,
    pub extension: Option<String>,
    pub size: u64,
    /// Most confident first; empty for an unknown file.
    pub detections: Vec<Detection>,
    /// The first bytes, shown for files no detector recognises.
    pub head: Vec<u8>,
    /// Detectors that hit a read error; the others still ran.
    pub errors: Vec<String>,
}

/// Runs every detector over an open reader.
pub fn identify<S: Read + Seek>(reader: &mut BinaryReader<S>) -> (Vec<Detection>, Vec<String>) {
    let mut detections = Vec::new();
    let mut errors = Vec::new();
    for detector in formats::detectors::<S>() {
        match detector(reader) {
            Ok(Some(detection)) => detections.push(detection),
            Ok(None) => {}
            Err(error) => errors.push(error.to_string()),
        }
    }
    detections.sort_by_key(|d| std::cmp::Reverse(d.confidence));
    (detections, errors)
}

/// Opens `path` read-only and describes it. Unknown files are still reported, with no detection.
pub fn inspect(path: &Path) -> Result<Report, ReadError> {
    let mut reader = BinaryReader::open(path)?;
    let (detections, mut errors) = identify(&mut reader);
    let mut head = vec![0u8; reader.len().min(16) as usize];
    if let Err(error) = reader.read_exact_at(0, &mut head) {
        errors.push(error.to_string());
        head.clear();
    }
    Ok(Report {
        path: path.to_path_buf(),
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        extension: path.extension().map(|e| e.to_string_lossy().into_owned()),
        size: reader.len(),
        detections,
        head,
        errors,
    })
}
