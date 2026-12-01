//! PS5 NID encoding.
//!
//! A NID is the console's stable, one-way identifier for an exported symbol. It is an
//! 11-character encoding of the first eight bytes of `SHA-1(name || salt)`, with the first
//! eight digest bytes read as a little-endian 64-bit value and then byte-swapped.
//!
//! This is a clean-room implementation of the public algorithm. It contains no symbol table
//! copied from an SDK or a compatibility runtime.

use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

/// The public PS5 NID salt.
pub const SALT: [u8; 16] = [
    0x51, 0x8d, 0x64, 0xa6, 0x35, 0xde, 0xd8, 0xc1, 0xe6, 0xb0, 0x39, 0xb1, 0xc3, 0xe5, 0x52, 0x30,
];

/// The console's non-standard base64 alphabet. `-` replaces `/`.
pub const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+-";

/// An 11-character PS5 NID.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Nid([u8; 11]);

impl Nid {
    /// Computes the NID of a UTF-8 symbol name.
    pub fn for_name(name: &str) -> Self {
        Self::for_name_bytes(name.as_bytes())
    }

    /// Computes the NID of arbitrary symbol-name bytes.
    ///
    /// The NID algorithm is defined over bytes, not text; this entry point is useful for
    /// unusual symbols that are not valid UTF-8.
    pub fn for_name_bytes(name: &[u8]) -> Self {
        let mut hash = Sha1::new();
        hash.update(name);
        hash.update(SALT);
        let digest = hash.finalize();

        let mut key = [0_u8; 8];
        key.copy_from_slice(&digest[..8]);
        // The digest's first eight bytes are interpreted as a little-endian u64 and then
        // byte-swapped. On a little-endian machine that is the same as reversing the bytes.
        key.reverse();

        let mut input = [0_u8; 9];
        input[..8].copy_from_slice(&key);

        let mut output = [0_u8; 11];
        let mut written = 0;
        for chunk in input.as_chunks::<3>().0 {
            let value =
                (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
            for shift in [18, 12, 6, 0] {
                if written == output.len() {
                    break;
                }
                output[written] = ALPHABET[((value >> shift) & 0x3f) as usize];
                written += 1;
            }
        }
        debug_assert_eq!(written, output.len());
        Self(output)
    }

    /// The NID as its 11-character text form.
    pub fn as_str(&self) -> &str {
        // Every byte written above comes from ALPHABET, which is ASCII.
        std::str::from_utf8(&self.0).expect("NID alphabet is ASCII")
    }

    /// The raw ASCII bytes of the NID.
    pub const fn as_bytes(&self) -> &[u8; 11] {
        &self.0
    }
}

impl fmt::Display for Nid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Nid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Nid({})", self.as_str())
    }
}

impl FromStr for Nid {
    type Err = InvalidNid;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bytes = text.as_bytes();
        if bytes.len() != 11 || !bytes.iter().all(|byte| ALPHABET.contains(byte)) {
            return Err(InvalidNid);
        }
        let mut output = [0_u8; 11];
        output.copy_from_slice(bytes);
        Ok(Self(output))
    }
}

/// The input was not an 11-character NID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidNid;

impl fmt::Display for InvalidNid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a NID must be exactly 11 characters from A-Z, a-z, 0-9, + or -")
    }
}

impl std::error::Error for InvalidNid {}

/// A small two-way name/NID index.
///
/// The engine uses this for debug names and for tests. Import resolution itself is keyed by
/// [`crate::Nid`], not by a guessed name.
#[derive(Default, Debug)]
pub struct NameTable {
    by_nid: HashMap<Nid, String>,
    by_name: HashMap<String, Nid>,
}

impl NameTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a name and computes its NID. Returns the existing name when the NID is already
    /// present, so callers can detect a collision or a duplicate.
    pub fn insert(&mut self, name: impl Into<String>) -> Option<&str> {
        let name = name.into();
        let nid = Nid::for_name(&name);
        if self.by_nid.contains_key(&nid) {
            return self.by_nid.get(&nid).map(String::as_str);
        }
        self.by_name.insert(name.clone(), nid);
        self.by_nid.insert(nid, name);
        None
    }

    pub fn nid(&self, name: &str) -> Option<Nid> {
        self.by_name.get(name).copied()
    }

    pub fn name(&self, nid: Nid) -> Option<&str> {
        self.by_nid.get(&nid).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.by_nid.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_nid.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_canonical_vector() {
        assert_eq!(
            Nid::for_name("sceNpSessionSignalingCreateContext").as_str(),
            "GtuZGmN-tKw"
        );
    }

    #[test]
    fn nid_is_always_eleven_characters() {
        for name in ["", "a", "sceKernelLoadStartModule", "a name with spaces"] {
            let nid = Nid::for_name(name);
            assert_eq!(nid.as_str().len(), 11);
            assert!(nid.as_str().bytes().all(|byte| ALPHABET.contains(&byte)));
        }
    }

    #[test]
    fn names_are_stable_and_distinct() {
        assert_eq!(
            Nid::for_name("sceKernelAllocateMainDirectMemory"),
            Nid::for_name("sceKernelAllocateMainDirectMemory")
        );
        assert_ne!(
            Nid::for_name("sceKernelAllocateMainDirectMemory"),
            Nid::for_name("sceKernelAllocateMainDirectMemory2")
        );
    }

    #[test]
    fn parses_only_valid_text() {
        let nid: Nid = "GtuZGmN-tKw".parse().expect("canonical NID");
        assert_eq!(nid.as_str(), "GtuZGmN-tKw");
        assert!("short".parse::<Nid>().is_err());
        assert!("GtuZGmN/tKw".parse::<Nid>().is_err());
    }

    #[test]
    fn name_table_round_trips() {
        let mut table = NameTable::new();
        assert_eq!(table.insert("sceNpSessionSignalingCreateContext"), None);
        let nid = table.nid("sceNpSessionSignalingCreateContext").unwrap();
        assert_eq!(nid.as_str(), "GtuZGmN-tKw");
        assert_eq!(table.name(nid), Some("sceNpSessionSignalingCreateContext"));
        assert_eq!(
            table.insert("sceNpSessionSignalingCreateContext"),
            Some("sceNpSessionSignalingCreateContext")
        );
        assert_eq!(table.len(), 1);
    }
}
