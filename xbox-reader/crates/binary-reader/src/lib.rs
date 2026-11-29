//! Bounded, read-only access to untrusted files.
//!
//! Every read names an absolute offset and is checked against the file's length first, so a value
//! taken from the file itself can never make a read run past the end or overflow. Only the bytes
//! asked for are read; nothing loads a whole file. The reader has no way to write.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug)]
pub enum ReadError {
    /// The range does not lie inside the file.
    OutOfBounds {
        offset: u64,
        length: u64,
        file_length: u64,
    },
    /// A directory, pipe, socket or device: not something to inspect as a file.
    NotRegularFile,
    Io(io::Error),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::OutOfBounds {
                offset,
                length,
                file_length,
            } => write!(
                f,
                "{length} bytes at offset 0x{offset:X} are outside the file ({file_length} bytes)"
            ),
            ReadError::NotRegularFile => f.write_str("not a regular file"),
            ReadError::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ReadError::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        ReadError::Io(error)
    }
}

pub struct BinaryReader<S> {
    source: S,
    length: u64,
}

impl BinaryReader<File> {
    /// Opens `path` for reading only. The type is checked before opening, because opening a pipe
    /// would wait for a writer.
    pub fn open(path: &Path) -> Result<Self, ReadError> {
        if !fs::metadata(path)?.is_file() {
            return Err(ReadError::NotRegularFile);
        }
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(ReadError::NotRegularFile);
        }
        Ok(BinaryReader {
            source: file,
            length: metadata.len(),
        })
    }
}

impl<S: Read + Seek> BinaryReader<S> {
    /// A reader over any seekable source, for in-memory tests.
    pub fn new(mut source: S) -> Result<Self, ReadError> {
        let length = source.seek(SeekFrom::End(0))?;
        Ok(BinaryReader { source, length })
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Whether `length` bytes at `offset` lie inside the file.
    pub fn contains(&self, offset: u64, length: u64) -> bool {
        offset
            .checked_add(length)
            .is_some_and(|end| end <= self.length)
    }

    pub fn read_exact_at(&mut self, offset: u64, buffer: &mut [u8]) -> Result<(), ReadError> {
        let length = buffer.len() as u64;
        if !self.contains(offset, length) {
            return Err(ReadError::OutOfBounds {
                offset,
                length,
                file_length: self.length,
            });
        }
        self.source.seek(SeekFrom::Start(offset))?;
        // A file that shrank since it was opened ends here as an UnexpectedEof error.
        self.source.read_exact(buffer)?;
        Ok(())
    }

    pub fn array_at<const N: usize>(&mut self, offset: u64) -> Result<[u8; N], ReadError> {
        let mut bytes = [0u8; N];
        self.read_exact_at(offset, &mut bytes)?;
        Ok(bytes)
    }

    /// Whether the file holds `expected` at `offset`; false when the range is past the end.
    pub fn matches_at(&mut self, offset: u64, expected: &[u8]) -> Result<bool, ReadError> {
        if !self.contains(offset, expected.len() as u64) {
            return Ok(false);
        }
        let mut found = vec![0u8; expected.len()];
        self.read_exact_at(offset, &mut found)?;
        Ok(found == expected)
    }

    pub fn u32_le_at(&mut self, offset: u64) -> Result<u32, ReadError> {
        Ok(u32::from_le_bytes(self.array_at(offset)?))
    }

    pub fn u32_be_at(&mut self, offset: u64) -> Result<u32, ReadError> {
        Ok(u32::from_be_bytes(self.array_at(offset)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn reader(bytes: &[u8]) -> BinaryReader<Cursor<Vec<u8>>> {
        BinaryReader::new(Cursor::new(bytes.to_vec())).unwrap()
    }

    #[test]
    fn reads_both_byte_orders_inside_the_file() {
        let mut r = reader(&[1, 2, 3, 4, 5]);
        assert_eq!(r.u32_le_at(0).unwrap(), 0x0403_0201);
        assert_eq!(r.u32_be_at(1).unwrap(), 0x0203_0405);
    }

    #[test]
    fn a_read_past_the_end_is_an_error_not_a_panic() {
        let mut r = reader(&[0; 8]);
        assert!(matches!(r.u32_le_at(5), Err(ReadError::OutOfBounds { .. })));
        assert!(matches!(r.u32_le_at(8), Err(ReadError::OutOfBounds { .. })));
        assert!(!r.matches_at(7, b"ab").unwrap());
    }

    #[test]
    fn an_offset_that_would_overflow_is_out_of_bounds() {
        let mut r = reader(&[0; 8]);
        assert!(!r.contains(u64::MAX, 2));
        assert!(matches!(
            r.u32_le_at(u64::MAX - 1),
            Err(ReadError::OutOfBounds { .. })
        ));
    }

    #[test]
    fn a_directory_is_refused() {
        assert!(matches!(
            BinaryReader::open(&std::env::temp_dir()),
            Err(ReadError::NotRegularFile)
        ));
    }

    #[test]
    fn a_file_that_shrinks_after_opening_is_an_io_error() {
        let path =
            std::env::temp_dir().join(format!("binary-reader-shrink-{}", std::process::id()));
        std::fs::write(&path, [7u8; 64]).unwrap();
        let mut r = BinaryReader::open(&path).unwrap();
        std::fs::write(&path, [7u8; 2]).unwrap();
        assert!(matches!(r.u32_le_at(32), Err(ReadError::Io(_))));
        std::fs::remove_file(path).unwrap();
    }
}
