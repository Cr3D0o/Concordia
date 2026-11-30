//! Which runtime an executable's imported modules ask for, and whether macOS can supply it.
//!
//! The console names come from the GDK's two library sets: the Scarlett (Xbox Series) set carries
//! the `_xs` suffix (`d3d12_xs.dll`, `xg_xs.dll`), the Xbox One set `_x` (`d3d12_x.dll`), and both
//! link console services (`xmem.dll`, `xapu.dll`, `AcpHal.dll`, `XCRDAPI.dll`) that are part of
//! GameOS rather than of Windows. Source: Microsoft GDK, "What is the GDK?" and "GDKX library
//! layout". `libHttpClient.GDK.dll` and `XCurl.dll` are GDK runtime modules: present on a console,
//! absent from a plain Windows install.
//!
//! A console module is not automatically missing: a build can ship the DLL beside its executable
//! (`Bink2Scarlett.dll`, `XboxBvhBuilder.dll`, `libHttpClient.GDK.dll` in this package do). Those
//! files still target the console ABI, but the build supplies them, so they must not be reported as
//! providers that do not exist. [`assess_in`] takes the executable's directory into account;
//! [`assess`] ignores it.

use crate::pe::{self, Image};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Xbox Series X|S (Scarlett) runtime.
    XboxSeries,
    /// Xbox One (Durango) runtime.
    XboxOne,
    /// GDK runtime, which only a console or a GDK title installs.
    XboxGdk,
    /// A Windows system module: `api-ms-win-*`, `ext-ms-win-*`, or a redistributable.
    Windows,
    /// Not classified; may ship beside the executable.
    Other,
}

const SERIES: &[&str] = &[
    "xmem.dll",
    "xapu.dll",
    "acphal.dll",
    "chad.dll",
    "xcrdapi.dll",
    "bink2scarlett.dll",
    "xboxbvhbuilder.dll",
    "amd_fidelityfx_loader_xbox.dll",
    "amd_fidelityfx_upscaler_xbox.dll",
];
const GDK: &[&str] = &["libhttpclient.gdk.dll", "xcurl.dll"];
const WINDOWS: &[&str] = &[
    "advapi32.dll",
    "bcrypt.dll",
    "gameinput.dll",
    "kernel32.dll",
    "mfplat.dll",
    "mfreadwrite.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "msvcp140_2.dll",
    "msvcp140_atomic_wait.dll",
    "msvcp140_codecvt_ids.dll",
    "concrt140.dll",
    "user32.dll",
    "vccorlib140.dll",
    "vcomp140.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "winhttp.dll",
    "ws2_32.dll",
];

pub fn target(module: &str) -> Target {
    let name = module.to_ascii_lowercase();
    if name.ends_with("_xs.dll") || SERIES.contains(&name.as_str()) {
        Target::XboxSeries
    } else if name.ends_with("_x.dll") {
        Target::XboxOne
    } else if GDK.contains(&name.as_str()) {
        Target::XboxGdk
    } else if name.starts_with("api-ms-win-")
        || name.starts_with("ext-ms-win-")
        || WINDOWS.contains(&name.as_str())
    {
        Target::Windows
    } else {
        Target::Other
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Assessment {
    pub series: Vec<String>,
    pub one: Vec<String>,
    pub gdk: Vec<String>,
    pub windows: Vec<String>,
    pub other: Vec<String>,
    /// Console modules whose file is present beside the executable, in import-table spelling.
    pub shipped: Vec<String>,
}

impl Assessment {
    /// Every imported module that only a console provides, shipped or not.
    pub fn console_modules(&self) -> usize {
        self.series.len() + self.one.len() + self.gdk.len()
    }

    /// Console modules the build does not ship: these are the ones with no provider left.
    pub fn needs_provider(&self) -> usize {
        self.console_modules() - self.shipped.len()
    }

    /// The console modules with no file in the build.
    pub fn missing(&self) -> impl Iterator<Item = &String> {
        self.series
            .iter()
            .chain(&self.one)
            .chain(&self.gdk)
            .filter(|module| !self.is_shipped(module))
    }

    /// The console modules the build ships beside the executable.
    pub fn local(&self) -> impl Iterator<Item = &String> {
        self.series
            .iter()
            .chain(&self.one)
            .chain(&self.gdk)
            .filter(|module| self.is_shipped(module))
    }

    pub fn is_shipped(&self, module: &str) -> bool {
        self.shipped
            .iter()
            .any(|name| name.eq_ignore_ascii_case(module))
    }

    pub fn is_console_build(&self) -> bool {
        self.console_modules() > 0
    }

    pub fn imported(&self) -> usize {
        self.console_modules() + self.windows.len() + self.other.len()
    }

    /// One sentence a reader can act on.
    pub fn verdict(&self) -> String {
        let imported = self.imported();
        let console = self.console_modules();
        let local = self.shipped.len();
        let missing = self.needs_provider();
        if !self.series.is_empty() {
            return format!(
                "Xbox Series X|S (Scarlett) build: {console} of {imported} imported modules are \
                 console modules; {local} ship in the build, {missing} need a console provider \
                 that macOS does not have."
            );
        }
        if !self.one.is_empty() {
            return format!(
                "Xbox One build: {console} of {imported} imported modules are console modules; \
                 {local} ship in the build, {missing} need a console provider that macOS does not \
                 have."
            );
        }
        if !self.gdk.is_empty() {
            return format!(
                "GDK build: {console} of {imported} imported modules belong to the GDK runtime; \
                 {local} ship in the build, {missing} need a console provider."
            );
        }
        if self.windows.is_empty() {
            return "No Windows or Xbox system module is imported: nothing to resolve.".into();
        }
        format!(
            "Windows build: all {imported} imported modules are Windows system modules; Wine or \
             CrossOver can provide them on macOS, but not an Xbox console build."
        )
    }
}

/// Classifies the imports without knowing which files the build ships.
pub fn assess(image: &Image) -> Assessment {
    assess_with(image, |_| false)
}

/// Classifies the imports, marking console modules found near the executable as shipped.
/// Names are matched without regard to case, as Windows does.
pub fn assess_in(image: &Image, directory_files: &[String]) -> Assessment {
    assess_with(image, |module| {
        directory_files
            .iter()
            .any(|name| name.eq_ignore_ascii_case(module))
    })
}

/// Regular file names in the executable's directory and its immediate subdirectories, so shipped
/// console modules can be told from missing ones. A package can put the executable above the folder
/// that holds its DLLs.
pub fn nearby_files(path: &Path) -> Vec<String> {
    fn collect(directory: &Path, depth: usize, names: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_file() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            } else if kind.is_dir() && depth > 0 {
                collect(&entry.path(), depth - 1, names);
            }
        }
    }
    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    let mut names = Vec::new();
    collect(parent, 1, &mut names);
    names
}

/// Number of functions a module is asked for, or `None` when the module has no readable table.
pub fn functions_for(modules: &[pe::ModuleFunctions], module: &str) -> Option<usize> {
    modules
        .iter()
        .find(|entry| entry.module.eq_ignore_ascii_case(module))
        .map(|entry| entry.names.len() + entry.ordinals)
}

pub fn assess_with<F: Fn(&str) -> bool>(image: &Image, present: F) -> Assessment {
    let mut assessment = Assessment::default();
    let mut seen: Vec<String> = Vec::new();
    for module in &image.imports {
        // A module listed twice under different spellings is still one module.
        if seen.iter().any(|name| name.eq_ignore_ascii_case(module)) {
            continue;
        }
        seen.push(module.clone());
        let target = target(module);
        if matches!(
            target,
            Target::XboxSeries | Target::XboxOne | Target::XboxGdk
        ) && present(module)
        {
            assessment.shipped.push(module.clone());
        }
        match target {
            Target::XboxSeries => assessment.series.push(module.clone()),
            Target::XboxOne => assessment.one.push(module.clone()),
            Target::XboxGdk => assessment.gdk.push(module.clone()),
            Target::Windows => assessment.windows.push(module.clone()),
            Target::Other => assessment.other.push(module.clone()),
        }
    }
    assessment
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(imports: &[&str]) -> Image {
        Image {
            machine: 0x8664,
            is_64_bit: true,
            image_base: 0x1_4000_0000,
            entry_rva: 0x1000,
            size_of_image: 0x2000,
            size_of_headers: 0x200,
            subsystem: 3,
            dll_characteristics: 0,
            tls_directory: None,
            relocation_directory: None,
            sections: Vec::new(),
            imports: imports.iter().map(|name| name.to_string()).collect(),
            unreadable_imports: 0,
            truncated_imports: false,
        }
    }

    #[test]
    fn console_library_sets_are_told_apart() {
        assert_eq!(target("d3d12_xs.dll"), Target::XboxSeries);
        assert_eq!(target("D3D12_XS.DLL"), Target::XboxSeries);
        assert_eq!(target("d3d12_x.dll"), Target::XboxOne);
        assert_eq!(target("libHttpClient.GDK.dll"), Target::XboxGdk);
        assert_eq!(target("api-ms-win-core-file-l1-1-0.dll"), Target::Windows);
        assert_eq!(target("KERNEL32.dll"), Target::Windows);
        assert_eq!(target("Bink2Scarlett.dll"), Target::XboxSeries);
        assert_eq!(target("SceAgcDriver.prx"), Target::Other);
    }

    #[test]
    fn a_series_build_is_reported_as_one() {
        let assessment = assess(&image(&[
            "d3d12_xs.dll",
            "xg_xs.dll",
            "xmem.dll",
            "KERNEL32.dll",
        ]));
        assert_eq!(assessment.series.len(), 3);
        assert_eq!(assessment.windows.len(), 1);
        assert!(assessment.is_console_build());
        let verdict = assessment.verdict();
        assert!(verdict.starts_with("Xbox Series X|S (Scarlett) build: 3 of 4"));
    }

    #[test]
    fn a_game_local_console_module_is_not_counted_as_missing() {
        let directory = [
            "KERNEL32.dll".to_string(),
            "Bink2Scarlett.dll".to_string(),
            "libHttpClient.GDK.dll".to_string(),
        ];
        let assessment = assess_in(
            &image(&[
                "Bink2Scarlett.dll",
                "bink2scarlett.dll",
                "libHttpClient.GDK.dll",
                "xmem.dll",
                "d3d12_xs.dll",
                "KERNEL32.dll",
            ]),
            &directory,
        );
        // The duplicate spelling is one module, not two.
        assert_eq!(assessment.shipped.len(), 2);
        assert_eq!(assessment.console_modules(), 4);
        assert_eq!(assessment.needs_provider(), 2);
        assert_eq!(assessment.local().count(), 2);
        assert_eq!(assessment.missing().count(), 2);
        let verdict = assessment.verdict();
        assert!(
            verdict.contains("4 of 5 imported modules are console modules"),
            "{verdict}"
        );
        assert!(verdict.contains("2 ship in the build"), "{verdict}");
        assert!(verdict.contains("2 need a console provider"), "{verdict}");
    }

    #[test]
    fn a_plain_windows_build_is_not_called_console_only() {
        let assessment = assess(&image(&["KERNEL32.dll", "user32.dll"]));
        assert!(!assessment.is_console_build());
        assert!(assessment.verdict().starts_with("Windows build"));
        assert_eq!(
            assess(&image(&[])).verdict(),
            "No Windows or Xbox system module is imported: nothing to resolve."
        );
    }
}
