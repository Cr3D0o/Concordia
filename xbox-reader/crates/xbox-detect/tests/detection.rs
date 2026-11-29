//! Synthetic fixtures only: each one is built here from the documented layout, never from game data.

use binary_reader::{BinaryReader, ReadError};
use std::fs::{self, File};
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::path::PathBuf;
use xbox_detect::{identify, inspect, Confidence, Detection, Format};

fn put(buffer: &mut [u8], offset: usize, bytes: &[u8]) {
    buffer[offset..offset + bytes.len()].copy_from_slice(bytes);
}

fn xbe() -> Vec<u8> {
    let mut b = vec![0u8; 0x1000];
    put(&mut b, 0, b"XBEH");
    for (offset, value) in [
        (0x104, 0x0001_0000u32),
        (0x108, 0x800),
        (0x10C, 0x2000),
        (0x110, 0x178),
        (0x118, 0x0001_0178),
    ] {
        put(&mut b, offset, &value.to_le_bytes());
    }
    b
}

fn xex2() -> Vec<u8> {
    let mut b = vec![0u8; 0x3000];
    put(&mut b, 0, b"XEX2");
    for (offset, value) in [(0x04, 1u32), (0x08, 0x2000), (0x10, 0x100), (0x14, 4)] {
        put(&mut b, offset, &value.to_be_bytes());
    }
    b
}

fn stfs(magic: &[u8; 4]) -> Vec<u8> {
    let mut b = vec![0u8; 0xA000];
    put(&mut b, 0, magic);
    for (offset, value) in [(0x340, 0x971Au32), (0x344, 0x000D_0000), (0x348, 2)] {
        put(&mut b, offset, &value.to_be_bytes());
    }
    b
}

fn xdbf(big_endian: bool) -> Vec<u8> {
    let mut b = vec![0u8; 0x40];
    put(&mut b, 0, if big_endian { b"XDBF" } else { b"FBDX" });
    for (offset, value) in [(0x04, 0x1_0000u32), (0x08, 8), (0x0C, 3)] {
        put(
            &mut b,
            offset,
            &if big_endian {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            },
        );
    }
    b
}

/// The volume descriptor alone, for placing at sector 32 of a partition.
fn volume_descriptor(root_sector: u32, root_size: u32) -> Vec<u8> {
    let mut b = vec![0u8; 0x800];
    put(&mut b, 0, b"MICROSOFT*XBOX*MEDIA");
    put(&mut b, 0x14, &root_sector.to_le_bytes());
    put(&mut b, 0x18, &root_size.to_le_bytes());
    put(&mut b, 0x7EC, b"MICROSOFT*XBOX*MEDIA");
    b
}

fn xiso(root_sector: u32) -> Vec<u8> {
    let mut b = vec![0u8; 0x12000];
    put(&mut b, 0x10000, &volume_descriptor(root_sector, 0x800));
    b
}

fn xvd() -> Vec<u8> {
    let mut b = vec![0u8; 0x1000];
    put(&mut b, 0x200, b"msft-xvd");
    put(&mut b, 0x20C, &3u32.to_le_bytes());
    b
}

fn fatx(magic: &[u8; 4], big_endian: bool) -> Vec<u8> {
    let mut b = vec![0u8; 0x1000];
    put(&mut b, 0, magic);
    for (offset, value) in [(0x04, 0x1234u32), (0x08, 32), (0x0C, 1)] {
        put(
            &mut b,
            offset,
            &if big_endian {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            },
        );
    }
    b
}

fn rpf9() -> Vec<u8> {
    let mut b = vec![0u8; 0xA0];
    put(&mut b, 0, b"9FPR");
    for (offset, value) in [
        (0x04, 0x80u32),
        (0x08, 0x60),
        (0x0C, 0x10),
        (0x18, 0x0004_7A00),
        (0x1C, 0x150),
        (0x20, 0x0001_0006),
        (0x24, 3),
        (0x28, 0xD980_04D5),
        (0x2C, 0x0009_0F01),
        (0x30, 0x10),
    ] {
        put(&mut b, offset, &value.to_le_bytes());
    }
    put(
        &mut b,
        0x40,
        &[
            0x5f, 0x08, 0xda, 0xab, 0xec, 0xbd, 0xd4, 0x02, 0x58, 0xc3, 0x51, 0x68, 0x07, 0x02,
            0x4c, 0x24,
        ],
    );
    b
}

fn ttdb() -> Vec<u8> {
    let mut b = vec![0u8; 0x10];
    put(&mut b, 0, b"RDS5");
    b
}

fn portable_executable() -> Vec<u8> {
    let mut b = vec![0u8; 0x100];
    put(&mut b, 0, b"MZ");
    put(&mut b, 0x3C, &0x80u32.to_le_bytes());
    put(&mut b, 0x80, b"PE\0\0");
    b
}

fn all_fixtures() -> Vec<(Format, Vec<u8>)> {
    vec![
        (Format::Xbe, xbe()),
        (Format::Xex2, xex2()),
        (Format::Stfs, stfs(b"CON ")),
        (Format::Stfs, stfs(b"LIVE")),
        (Format::Stfs, stfs(b"PIRS")),
        (Format::Xdbf, xdbf(true)),
        (Format::Xdbf, xdbf(false)),
        (Format::Xdvdfs, xiso(33)),
        (Format::Xvd, xvd()),
        (Format::Fatx, fatx(b"XTAF", true)),
        (Format::WindowsExecutable, portable_executable()),
        (Format::Rpf9, rpf9()),
        (Format::Ttdb, ttdb()),
    ]
}

fn detect(bytes: &[u8]) -> Vec<Detection> {
    let mut reader = BinaryReader::new(Cursor::new(bytes.to_vec())).unwrap();
    let (detections, errors) = identify(&mut reader);
    assert!(errors.is_empty(), "{errors:?}");
    detections
}

fn only(bytes: &[u8]) -> Detection {
    let mut detections = detect(bytes);
    assert_eq!(detections.len(), 1, "{detections:?}");
    detections.remove(0)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("xbox-detect-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// A sparse file of `length` bytes with `bytes` written at `offset`.
    fn sparse(&self, name: &str, length: u64, offset: u64, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        let mut file = File::create(&path).unwrap();
        file.set_len(length).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(bytes).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_valid_fixture_is_identified_with_high_confidence() {
    for (format, bytes) in all_fixtures() {
        let detection = only(&bytes);
        assert_eq!(detection.format, format);
        // The little-endian XDBF signature is inferred, so it stays at Medium.
        let expected = if bytes.starts_with(b"FBDX") {
            Confidence::Medium
        } else {
            Confidence::High
        };
        assert_eq!(
            detection.confidence, expected,
            "{format:?}: {:?}",
            detection.checks
        );
        assert!(detection
            .fields
            .iter()
            .all(|f| f.offset + f.length <= bytes.len() as u64));
    }
}

#[test]
fn no_truncation_of_any_fixture_panics_or_claims_high_confidence_without_its_fields() {
    for (format, bytes) in all_fixtures() {
        for length in (0..bytes.len().min(0x400)).chain([bytes.len() / 2, bytes.len() - 1]) {
            for detection in detect(&bytes[..length]) {
                assert!(
                    detection
                        .fields
                        .iter()
                        .all(|f| f.offset + f.length <= length as u64),
                    "{format:?} cut at {length}"
                );
            }
        }
    }
}

#[test]
fn a_truncated_header_lowers_confidence() {
    let detection = only(&xbe()[..0x10A]);
    assert_eq!(detection.format, Format::Xbe);
    assert_eq!(detection.confidence, Confidence::Medium);
    assert!(detection
        .checks
        .iter()
        .any(|c| !c.passed && c.description.contains("truncated")));
}

#[test]
fn malformed_values_fail_their_checks() {
    let mut bytes = xbe();
    put(&mut bytes, 0x108, &u32::MAX.to_le_bytes());
    assert_eq!(only(&bytes).confidence, Confidence::Medium);

    let mut bytes = xex2();
    put(&mut bytes, 0x14, &u32::MAX.to_be_bytes());
    assert_eq!(
        only(&bytes).confidence,
        Confidence::Medium,
        "a huge header count must not overflow"
    );

    let mut bytes = stfs(b"LIVE");
    put(&mut bytes, 0x340, &0u32.to_be_bytes());
    assert_eq!(only(&bytes).confidence, Confidence::Medium);

    assert_eq!(
        only(&xiso(u32::MAX)).confidence,
        Confidence::Medium,
        "root directory far outside the file"
    );

    let mut bytes = xiso(33);
    put(&mut bytes, 0x10000 + 0x7EC, b"XXXX");
    assert_eq!(only(&bytes).confidence, Confidence::Medium);
}

#[test]
fn a_text_file_that_happens_to_start_with_a_magic_is_not_certain() {
    let detection = only(b"LIVE from the studio: tonight's programme");
    assert_eq!(detection.confidence, Confidence::Medium);
    let detection = only(b"MZ is also how a sentence may begin");
    assert_eq!(detection.confidence, Confidence::Low);
}

#[test]
fn the_original_xbox_fatx_layout_is_never_reported_as_certain() {
    assert_eq!(only(&fatx(b"FATX", false)).confidence, Confidence::Medium);
}

#[test]
fn windows_and_image_files_beside_a_game_are_recognised() {
    // These carry a signature but no structural check, so they stay at Medium confidence.
    for (bytes, format) in [
        (&b"regf\0\0\0\0\0\0\0\0"[..], Format::RegistryHive),
        (&b"mrm_pri2\0\0\0\0\0\0\0\0"[..], Format::Pri),
        (&b"\x89PNG\r\n\x1A\n\0\0\0\0"[..], Format::Png),
        (&b"<?xml version=\"1.0\"?>"[..], Format::Xml),
    ] {
        assert_eq!(only(bytes).format, format);
    }
}

#[test]
fn common_archives_are_recognised() {
    for (bytes, format) in [
        (&b"PK\x03\x04rest"[..], Format::Zip),
        (&b"7z\xBC\xAF\x27\x1Crest"[..], Format::SevenZip),
        (&b"Rar!\x1A\x07rest"[..], Format::Rar),
        (&b"\x7FELFrest"[..], Format::Elf),
    ] {
        assert_eq!(only(bytes).format, format);
    }
}

#[test]
fn an_xml_document_may_start_with_a_byte_order_mark() {
    let detection = only(b"\xEF\xBB\xBF<?xml version=\"1.0\"?><a/>");
    assert_eq!(detection.format, Format::Xml);
}

#[test]
fn unknown_and_empty_files_are_still_described() {
    let scratch = Scratch::new("unknown");
    let report =
        inspect(&scratch.file("notes.dat", b"just some bytes here, nothing more")).unwrap();
    assert!(report.detections.is_empty());
    assert_eq!((report.size, report.head.len()), (34, 16));
    assert_eq!(report.extension.as_deref(), Some("dat"));
    let report = inspect(&scratch.file("empty", b"")).unwrap();
    assert!(report.detections.is_empty() && report.head.is_empty() && report.errors.is_empty());
}

#[test]
fn the_content_decides_not_the_extension() {
    let scratch = Scratch::new("extension");
    let report = inspect(&scratch.file("holiday.jpg", &xbe())).unwrap();
    assert_eq!(report.detections[0].format, Format::Xbe);
}

#[test]
fn disc_images_are_found_at_every_partition_offset() {
    let scratch = Scratch::new("disc");
    for partition in [0u64, 0x0FD9_0000, 0x0208_0000, 0x1830_0000] {
        let descriptor = volume_descriptor(33, 0x800);
        let path = scratch.sparse(
            "disc.iso",
            partition + 0x12000,
            partition + 0x10000,
            &descriptor,
        );
        let report = inspect(&path).unwrap();
        assert_eq!(
            report.detections[0].format,
            Format::Xdvdfs,
            "partition 0x{partition:X}"
        );
        assert_eq!(report.detections[0].confidence, Confidence::High);
    }
}

#[test]
fn a_very_large_file_is_inspected_from_its_header() {
    let scratch = Scratch::new("large");
    let path = scratch.sparse("big.xex", 8 << 30, 0, &xex2());
    let report = inspect(&path).unwrap();
    assert_eq!(report.size, 8 << 30);
    assert_eq!(report.detections[0].format, Format::Xex2);
}

#[test]
fn inspecting_leaves_the_file_exactly_as_it_was() {
    let scratch = Scratch::new("readonly");
    let path = scratch.file("default.xbe", &xbe());
    let before = (
        fs::read(&path).unwrap(),
        fs::metadata(&path).unwrap().modified().unwrap(),
        fs::metadata(&path).unwrap().permissions(),
    );
    inspect(&path).unwrap();
    let after = (
        fs::read(&path).unwrap(),
        fs::metadata(&path).unwrap().modified().unwrap(),
        fs::metadata(&path).unwrap().permissions(),
    );
    assert_eq!(before, after);
}

#[test]
fn a_read_only_file_can_still_be_inspected() {
    let scratch = Scratch::new("locked");
    let path = scratch.file("locked.xbe", &xbe());
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(inspect(&path).unwrap().detections[0].format, Format::Xbe);
}

#[test]
fn missing_files_and_directories_are_errors() {
    let scratch = Scratch::new("errors");
    assert!(matches!(
        inspect(&scratch.0.join("gone.iso")),
        Err(ReadError::Io(_))
    ));
    assert!(matches!(
        inspect(&scratch.0),
        Err(ReadError::NotRegularFile)
    ));
}

#[cfg(unix)]
#[test]
fn a_file_without_read_permission_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("denied");
    let path = scratch.file("secret.xbe", &xbe());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads anything, so only check when the open is really refused.
    if File::open(&path).is_err() {
        assert!(matches!(inspect(&path), Err(ReadError::Io(_))));
    }
}
