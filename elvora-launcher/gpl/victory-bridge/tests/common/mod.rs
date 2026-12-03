//! Fixtures for the bridge's CLI tests.
//!
//! Every fixture is synthetic: a hand-built PE32+, a hand-built COFF import
//! library, an SGD5 database with one shader and a minimal shader pack. No
//! game file is read and no real image is copied.

pub fn put_u16(buffer: &mut [u8], at: usize, value: u16) {
    buffer[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

pub fn put_u32(buffer: &mut [u8], at: usize, value: u32) {
    buffer[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn put_u64(buffer: &mut [u8], at: usize, value: u64) {
    buffer[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// A PE32+ x86-64 image with:
/// - one `.rdata` section at RVA 0x1000 (file offset 0x200);
/// - an import of `KERNEL32.dll!ExitProcess` (hint 7) and ordinal 5;
/// - one export, `fixture.dll`, at RVA 0x1000;
/// - a TLS directory with one callback at RVA 0x1000.
pub fn pe() -> Vec<u8> {
    let mut file = vec![0u8; 0x600];
    file[0..2].copy_from_slice(b"MZ");
    put_u32(&mut file, 0x3c, 0x80);
    file[0x80..0x84].copy_from_slice(b"PE\0\0");

    // COFF file header.
    put_u16(&mut file, 0x84, 0x8664);
    put_u16(&mut file, 0x86, 1);
    put_u32(&mut file, 0x88, 0x5f00_0000);
    put_u16(&mut file, 0x94, 0xf0);
    put_u16(&mut file, 0x96, 0x0022);

    // Optional header (PE32+).
    let optional = 0x98;
    put_u16(&mut file, optional, 0x20b);
    file[optional + 2] = 1;
    put_u32(&mut file, optional + 16, 0x1000);
    put_u32(&mut file, optional + 20, 0x1000);
    put_u64(&mut file, optional + 24, 0x1_4000_0000);
    put_u32(&mut file, optional + 32, 0x1000);
    put_u32(&mut file, optional + 36, 0x200);
    put_u16(&mut file, optional + 40, 6);
    put_u16(&mut file, optional + 48, 6);
    put_u32(&mut file, optional + 56, 0x2000);
    put_u32(&mut file, optional + 60, 0x200);
    put_u16(&mut file, optional + 68, 3);
    put_u64(&mut file, optional + 72, 0x10_0000);
    put_u64(&mut file, optional + 80, 0x1000);
    put_u64(&mut file, optional + 88, 0x10_0000);
    put_u64(&mut file, optional + 96, 0x1000);
    put_u32(&mut file, optional + 108, 16);
    // Data directories: export, import, TLS.
    put_u32(&mut file, optional + 112, 0x1200);
    put_u32(&mut file, optional + 116, 0x80);
    put_u32(&mut file, optional + 120, 0x1100);
    put_u32(&mut file, optional + 124, 40);
    put_u32(&mut file, optional + 184, 0x1300);
    put_u32(&mut file, optional + 188, 40);

    // Section header.
    file[0x188..0x190].copy_from_slice(b".rdata\0\0");
    put_u32(&mut file, 0x190, 0x400);
    put_u32(&mut file, 0x194, 0x1000);
    put_u32(&mut file, 0x198, 0x400);
    put_u32(&mut file, 0x19c, 0x200);
    put_u32(&mut file, 0x1a0, 0x4000_0040);

    // Import descriptors at RVA 0x1100 (file 0x300).
    put_u32(&mut file, 0x300, 0x1140);
    put_u32(&mut file, 0x30c, 0x1180);
    put_u32(&mut file, 0x310, 0x1160);
    // Thunks at RVA 0x1140 and 0x1160 (file 0x340 and 0x360).
    for at in [0x340, 0x360] {
        put_u64(&mut file, at, 0x11a0);
        put_u64(&mut file, at + 8, 0x8000_0000_0000_0005);
        put_u64(&mut file, at + 16, 0);
    }
    // DLL name and hint/name.
    let name = b"KERNEL32.dll\0";
    file[0x380..0x380 + name.len()].copy_from_slice(name);
    put_u16(&mut file, 0x3a0, 7);
    let symbol = b"ExitProcess\0";
    file[0x3a2..0x3a2 + symbol.len()].copy_from_slice(symbol);

    // Export directory at RVA 0x1200 (file 0x400).
    put_u32(&mut file, 0x40c, 0x1240); // DLL name RVA
    put_u32(&mut file, 0x410, 1); // ordinal base
    put_u32(&mut file, 0x414, 1); // number of functions
    put_u32(&mut file, 0x418, 1); // number of names
    put_u32(&mut file, 0x41c, 0x1260); // address of functions
    put_u32(&mut file, 0x420, 0x1264); // address of names
    put_u32(&mut file, 0x424, 0x1268); // address of ordinals
    file[0x440..0x44c].copy_from_slice(b"fixture.dll\0");
    put_u32(&mut file, 0x460, 0x1000);
    put_u32(&mut file, 0x464, 0x1240);
    put_u16(&mut file, 0x468, 0);

    // TLS directory at RVA 0x1300 (file 0x500), callbacks at RVA 0x1320.
    put_u64(&mut file, 0x518, 0x1_4000_1320);
    // A TLS callback is an absolute VA, not an RVA.
    put_u64(&mut file, 0x520, 0x1_4000_1000);
    put_u64(&mut file, 0x528, 0);

    file
}

/// A COFF archive holding two short-format import objects:
/// `kernel32.dll!ExitProcess` (code) and `kernel32.dll!GetLastError` (code),
/// plus one member that is not an import object.
pub fn import_library() -> Vec<u8> {
    let mut file = b"!<arch>\n".to_vec();
    file.extend_member("kernel32.dll/", &import_object(0, 1, "ExitProcess"));
    file.extend_member("kernel32.dll/", &import_object(0, 1, "GetLastError"));
    file.extend_member("not-import/", b"plain object bytes");
    file
}

trait ExtendMember {
    fn extend_member(&mut self, name: &str, data: &[u8]);
}

impl ExtendMember for Vec<u8> {
    fn extend_member(&mut self, name: &str, data: &[u8]) {
        assert!(name.len() <= 16);
        let mut header = vec![b' '; 60];
        header[..name.len()].copy_from_slice(name.as_bytes());
        let size = data.len().to_string();
        header[48..48 + size.len()].copy_from_slice(size.as_bytes());
        header[58] = b'`';
        header[59] = b'\n';
        self.extend_from_slice(&header);
        self.extend_from_slice(data);
        if data.len() % 2 == 1 {
            self.push(b'\n');
        }
    }
}

fn import_object(import_type: u16, name_type: u16, symbol: &str) -> Vec<u8> {
    let dll = "kernel32.dll";
    let mut strings = Vec::new();
    for value in [symbol, dll] {
        strings.extend_from_slice(value.as_bytes());
        strings.push(0);
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // Sig1
    out.extend_from_slice(&0xffffu16.to_le_bytes()); // Sig2
    out.extend_from_slice(&0u16.to_le_bytes()); // Version
    out.extend_from_slice(&0x8664u16.to_le_bytes()); // Machine
    out.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    out.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // Hint
    out.extend_from_slice(&(import_type | name_type << 2).to_le_bytes());
    out.extend_from_slice(&strings);
    out
}

/// A minimal SGD5 database: no shared blocks, an empty string table, one
/// vertex shader and no effects.
pub fn sgd5() -> Vec<u8> {
    let mut file = b"SGD5".to_vec();
    file.extend_from_slice(&0u64.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&1u32.to_le_bytes());
    let name = "VS_Fixture";
    file.push(name.len() as u8 + 1);
    file.extend_from_slice(name.as_bytes());
    file.push(0);
    file.push(0x32);
    let payload = [0xaau8; 8];
    let record = 12 + payload.len();
    file.extend_from_slice(&(record as u32).to_le_bytes());
    file.extend_from_slice(&0x000d_dce7u32.to_le_bytes());
    file.extend_from_slice(&(record as u32).to_le_bytes());
    file.extend_from_slice(&64u32.to_le_bytes());
    file.extend_from_slice(&payload);
    file.extend_from_slice(&0x1234_5678_9abc_def0u64.to_le_bytes());
    file.extend_from_slice(&[0u8; 0x90]);
    file.extend_from_slice(&0u32.to_le_bytes());
    for _ in 0..5 {
        file.extend_from_slice(&0u32.to_le_bytes());
    }
    file.extend_from_slice(&0u32.to_le_bytes());
    file
}

/// A shader pack header with no entries.
pub fn shader_pack() -> Vec<u8> {
    let mut file = vec![0u8; 0x80];
    file[0..4].copy_from_slice(b"PS\0\x09");
    file[4..18].copy_from_slice(b"fixture-driver");
    file[0x24..0x34].copy_from_slice(b"fixture-compiler");
    file
}

pub fn write_temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "victory-bridge-{name}-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&path, bytes).expect("write fixture");
    path
}
