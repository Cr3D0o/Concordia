//! One module per format family. Sources for every offset are listed in `docs/research.md`.

mod disc;
mod generic;
mod original_xbox;
mod rockstar;
mod storage;
mod xbox360;
mod xbox_one;

use crate::{Check, Confidence, Detection, Detector, Field, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

pub fn detectors<S: Read + Seek>() -> [Detector<S>; 10] {
    [
        original_xbox::xbe,
        xbox360::xex2,
        xbox360::stfs,
        xbox360::xdbf,
        disc::xdvdfs,
        xbox_one::xvd,
        storage::fatx,
        rockstar::rpf9,
        rockstar::ttdb,
        generic::common,
    ]
}

/// Collects a detection's fields and checks; the confidence follows from the checks.
struct Builder {
    format: Format,
    fields: Vec<Field>,
    checks: Vec<Check>,
    notes: Vec<&'static str>,
}

impl Builder {
    fn new(format: Format) -> Self {
        Builder {
            format,
            fields: Vec::new(),
            checks: Vec::new(),
            notes: Vec::new(),
        }
    }

    fn field(&mut self, name: &'static str, offset: u64, length: u64, value: String) {
        self.fields.push(Field {
            name,
            offset,
            length,
            value,
        });
    }

    fn check(&mut self, description: &'static str, passed: bool) {
        self.checks.push(Check {
            description,
            passed,
        });
    }

    #[allow(dead_code)]
    fn note(&mut self, note: &'static str) {
        self.notes.push(note);
    }

    /// Reads a 32-bit field if it is inside the file; records a failed check when it is not.
    fn u32<S: Read + Seek>(
        &mut self,
        reader: &mut BinaryReader<S>,
        name: &'static str,
        offset: u64,
        big_endian: bool,
    ) -> Result<Option<u32>, ReadError> {
        if !reader.contains(offset, 4) {
            self.check(
                "header is long enough for its fields (not truncated)",
                false,
            );
            return Ok(None);
        }
        let value = if big_endian {
            reader.u32_be_at(offset)?
        } else {
            reader.u32_le_at(offset)?
        };
        self.field(name, offset, 4, format!("0x{value:08X} ({value})"));
        Ok(Some(value))
    }

    fn finish(mut self) -> Detection {
        self.checks.dedup();
        let confidence = if !self.checks.is_empty() && self.checks.iter().all(|c| c.passed) {
            Confidence::High
        } else {
            Confidence::Medium
        };
        Detection {
            format: self.format,
            confidence,
            fields: self.fields,
            checks: self.checks,
            notes: self.notes,
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
