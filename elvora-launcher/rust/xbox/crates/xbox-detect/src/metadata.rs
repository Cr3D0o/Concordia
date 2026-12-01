//! The small amount of Xbox title metadata the launcher keeps in its library: the stable image
//! identifier, the title name, and the PE fields that identifier is made from.
//!
//! This is a reader only. It uses the same PE parser as the compatibility report, so the launcher
//! and the preflight cannot disagree about an image.

use crate::pe;
use serde::Serialize;
use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A known retail title executable, and the name the launcher shows for it.
pub const KNOWN_TITLES: &[(&str, &str)] = &[("game_scarlett_master.exe", "GTA VI")];

/// The modules that make a PE an Xbox GDK build rather than a Windows program.
pub const GDK_MODULES: &[&str] = &[
    "xgameruntime.dll",
    "xmem.dll",
    "d3d12_xs.dll",
    "d3d12.dll",
    "d3d12core.dll",
    "xgamepad.dll",
    "xaudio2_9.dll",
    "xgameruntime",
];

/// The JSON object `xbox-compat --json` prints. The field names are the Swift bridge's contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Title {
    pub identifier: String,
    pub title_name: String,
    pub executable: String,
    pub path: String,
    pub image_base: u64,
    pub entry_rva: u32,
    pub image_size: u32,
    pub modules: Vec<String>,
}

/// The existing FNV-1a identifier, unchanged: over the image base, entry RVA and image size, each
/// as an eight-byte little-endian value, keeping the low 20 bits as five uppercase hex digits.
pub fn identifier(image_base: u64, entry_rva: u32, image_size: u32) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for value in [image_base, u64::from(entry_rva), u64::from(image_size)] {
        for shift in (0..64).step_by(8) {
            hash = (hash ^ ((value >> shift) & 0xff)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("XBX{:05X}", (hash as u32) & 0xF_FFFF)
}

/// The known title's name, else the executable's own file stem.
pub fn title_name(path: &Path) -> String {
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    for (known, name) in KNOWN_TITLES {
        if file.eq_ignore_ascii_case(known) {
            return (*name).to_string();
        }
    }
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or(file)
}

/// The metadata for one executable, when it is an x86-64 PE32+ image.
pub fn at(path: &Path) -> io::Result<Option<Title>> {
    let image = match pe::read_path(path) {
        Ok(image) => image,
        Err(error) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", path.display()),
            ))
        }
    };
    let Some(image) = image else {
        return Ok(None);
    };
    if !image.is_64_bit || !image.is_x86_64() {
        return Ok(None);
    }
    let executable = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Some(Title {
        identifier: identifier(image.image_base, image.entry_rva, image.size_of_image),
        title_name: title_name(path),
        executable,
        path: path.to_string_lossy().into_owned(),
        image_base: image.image_base,
        entry_rva: image.entry_rva,
        image_size: image.size_of_image,
        modules: image
            .imports
            .iter()
            .map(|module| module.to_ascii_lowercase())
            .collect(),
    }))
}

/// Whether `title` imports anything from the GDK.
pub fn is_gdk_build(title: &Title) -> bool {
    title
        .modules
        .iter()
        .any(|module| GDK_MODULES.contains(&module.as_str()))
}

fn is_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("exe"))
        .unwrap_or(false)
}

/// Finder-style natural ordering, like the Swift `localizedStandardCompare` this replaced:
/// case is ignored and runs of digits are compared by value, so `Game2.exe` comes before
/// `Game10.exe` rather than after it.
fn natural_cmp(left: &str, right: &str) -> Ordering {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if left[i].is_ascii_digit() && right[j].is_ascii_digit() {
            let left_start = i;
            while i < left.len() && left[i].is_ascii_digit() {
                i += 1;
            }
            let right_start = j;
            while j < right.len() && right[j].is_ascii_digit() {
                j += 1;
            }
            let left_digits = &left[left_start..i];
            let right_digits = &right[right_start..j];
            let left_value = left_digits
                .iter()
                .position(|digit| *digit != '0')
                .map(|start| &left_digits[start..])
                .unwrap_or(&[]);
            let right_value = right_digits
                .iter()
                .position(|digit| *digit != '0')
                .map(|start| &right_digits[start..])
                .unwrap_or(&[]);
            let order = left_value
                .len()
                .cmp(&right_value.len())
                .then_with(|| left_value.cmp(right_value));
            if order != Ordering::Equal {
                return order;
            }
            continue;
        }
        let left_char = left[i].to_ascii_lowercase();
        let right_char = right[j].to_ascii_lowercase();
        let order = left_char.cmp(&right_char);
        if order != Ordering::Equal {
            return order;
        }
        i += 1;
        j += 1;
    }
    left.len().cmp(&right.len())
}

/// The Xbox title at `path`: a known title by name, else a PE32+ that imports the GDK. `None`
/// when `path` is a file that is not such an image, or a folder without one.
///
/// The name check comes first because a retail dump's title is unambiguous.
pub fn title_in(path: &Path) -> io::Result<Option<Title>> {
    let metadata = fs::metadata(path)?;
    if metadata.is_file() {
        return at(path);
    }
    if !metadata.is_dir() {
        return Ok(None);
    }
    let mut executables: Vec<PathBuf> = fs::read_dir(path)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| is_executable(path) && path.is_file())
        .collect();
    if executables.is_empty() {
        return Ok(None);
    }
    executables.sort_by(|left, right| {
        let left = left
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let right = right
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        natural_cmp(&left, &right)
    });

    // A retail title's name is enough: an import scan is not needed to recognise it.
    for path in &executables {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !KNOWN_TITLES
            .iter()
            .any(|(known, _)| name.eq_ignore_ascii_case(known))
        {
            continue;
        }
        if let Ok(Some(title)) = at(path) {
            return Ok(Some(title));
        }
    }

    for path in executables {
        match at(&path) {
            Ok(Some(title)) if is_gdk_build(&title) => return Ok(Some(title)),
            Ok(_) | Err(_) => continue,
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::tests::synthetic_pe;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "elvora-xbox-metadata-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn identifier_keeps_the_existing_fnv_1a_low_bits() {
        assert_eq!(
            identifier(0x1_4000_0000, 0x1000, 0x3000),
            "XBX73854",
            "the launcher's existing title ID for this image"
        );
        assert_eq!(identifier(0, 0, 0), "XBXC2305");
        assert!(identifier(0x1_4000_0000, 0x1000, 0x3000).starts_with("XBX"));
        assert_eq!(identifier(0x1_4000_0000, 0x1000, 0x3000).len(), 8);
    }

    #[test]
    fn known_and_ordinary_title_names_are_preserved() {
        assert_eq!(title_name(Path::new("game_scarlett_master.exe")), "GTA VI");
        assert_eq!(title_name(Path::new("GAME_SCARLETT_MASTER.EXE")), "GTA VI");
        assert_eq!(title_name(Path::new("MyGame.exe")), "MyGame");
        assert_eq!(title_name(Path::new("dispatch.exe")), "dispatch");
    }

    #[test]
    fn metadata_has_the_swift_json_shape() {
        let title = Title {
            identifier: "XBX73854".into(),
            title_name: "GTA VI".into(),
            executable: "game_scarlett_master.exe".into(),
            path: "/games/GTA6/game_scarlett_master.exe".into(),
            image_base: 0x1_4000_0000,
            entry_rva: 0x1000,
            image_size: 0x3000,
            modules: vec!["xgameruntime.dll".into()],
        };
        let text = serde_json::to_string(&title).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["identifier"], "XBX73854");
        assert_eq!(value["titleName"], "GTA VI");
        assert_eq!(value["executable"], "game_scarlett_master.exe");
        assert_eq!(value["imageBase"], 0x1_4000_0000u64);
        assert_eq!(value["entryRva"], 0x1000);
        assert_eq!(value["imageSize"], 0x3000);
        assert_eq!(value["modules"][0], "xgameruntime.dll");
    }

    #[test]
    fn title_finder_prefers_the_known_name_then_a_gdk_import() {
        let known = folder("known");
        fs::write(
            known.join("game_scarlett_master.exe"),
            synthetic_pe(&["KERNEL32.dll"]),
        )
        .unwrap();
        let title = title_in(&known).unwrap().expect("the known title");
        assert_eq!(title.title_name, "GTA VI");
        assert_eq!(
            title.identifier, "XBXE461C",
            "the synthetic image is 0x1800 bytes"
        );
        assert_eq!(title.image_base, 0x1_4000_0000);
        assert_eq!(title.entry_rva, 0x1000);
        assert_eq!(title.image_size, 0x1800);
        let _ = fs::remove_dir_all(&known);

        let gdk = folder("gdk");
        fs::write(gdk.join("title.exe"), synthetic_pe(&["xgameruntime.dll"])).unwrap();
        let title = title_in(&gdk).unwrap().expect("the GDK title");
        assert_eq!(title.executable, "title.exe");
        assert_eq!(title.title_name, "title");
        assert_eq!(title.modules, ["xgameruntime.dll"]);
        let _ = fs::remove_dir_all(&gdk);

        let windows = folder("windows");
        fs::write(
            windows.join("app.exe"),
            synthetic_pe(&["KERNEL32.dll", "USER32.dll"]),
        )
        .unwrap();
        assert!(title_in(&windows).unwrap().is_none());
        let _ = fs::remove_dir_all(&windows);
    }

    #[test]
    fn fallback_candidates_use_the_finders_natural_order() {
        assert_eq!(natural_cmp("Game2.exe", "Game10.exe"), Ordering::Less);
        assert_eq!(natural_cmp("game2.exe", "Game10.exe"), Ordering::Less);
        assert_eq!(natural_cmp("Game02.exe", "Game2.exe"), Ordering::Greater);

        let folder = folder("natural");
        let image = synthetic_pe(&["xgameruntime.dll"]);
        fs::write(folder.join("Game10.exe"), &image).unwrap();
        fs::write(folder.join("Game2.exe"), &image).unwrap();
        let title = title_in(&folder).unwrap().expect("the first GDK title");
        assert_eq!(title.executable, "Game2.exe");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_file_or_a_folder_without_a_title_is_none() {
        let empty = folder("empty");
        assert!(title_in(&empty).unwrap().is_none());
        fs::write(empty.join("notes.txt"), b"not an image").unwrap();
        assert!(title_in(&empty).unwrap().is_none());
        assert!(title_in(&empty.join("notes.txt")).unwrap().is_none());
        let _ = fs::remove_dir_all(&empty);

        let bad = folder("bad");
        fs::write(bad.join("bad.exe"), b"not a PE").unwrap();
        assert!(title_in(&bad).unwrap().is_none());
        assert!(at(&bad.join("bad.exe")).unwrap().is_none());
        let _ = fs::remove_dir_all(&bad);
    }
}
