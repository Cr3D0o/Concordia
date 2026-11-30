//! Xbox/GTA VI bridge for Elvora.
//!
//! This is deliberately read-only. It exposes the Xbox reader's compatibility report and the
//! title's guest memory plan to the engine process without mapping or executing the PE.

use std::io;
use std::path::Path;
pub use xbox_detect::compat::{clean, CompatibilityReport};

#[derive(Clone, Debug)]
pub struct Inspection {
    pub report: CompatibilityReport,
}

impl Inspection {
    pub fn render(&self) -> String {
        self.report.render()
    }
}

/// Inspects an Xbox/GTA VI dump without mapping, modifying or executing anything.
pub fn inspect(root: &Path) -> io::Result<Inspection> {
    let report = xbox_detect::compat::analyze(root)?;
    Ok(Inspection { report })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_folder_is_an_honest_empty_inspection() {
        let folder = std::env::temp_dir().join(format!("elvora-xbox-empty-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("fixture");
        let inspection = inspect(&folder).expect("inspect");
        assert!(inspection.report.title.is_none());
        assert!(inspection.render().contains("No Xbox Series executable"));
        std::fs::remove_dir_all(folder).expect("cleanup");
    }
}
