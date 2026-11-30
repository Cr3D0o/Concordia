//! A read-only, contained view of a game folder.
//!
//! The engine never receives an unbounded path from a title. Every lookup is relative to the
//! game root and resolves symlinks before checking containment. Writes and saves belong to a
//! separate save-root service; this module cannot modify a game dump.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// A read-only game directory held to its canonical root.
#[derive(Clone, Debug)]
pub struct GameRoot {
    root: PathBuf,
}

#[derive(Debug)]
pub enum FsError {
    Io(io::Error),
    OutsideRoot(String),
    InvalidPath(String),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::OutsideRoot(path) => write!(f, "{path} is outside the game root"),
            Self::InvalidPath(path) => write!(f, "{path} is not a safe relative path"),
        }
    }
}

impl std::error::Error for FsError {}

impl From<io::Error> for FsError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl GameRoot {
    /// Opens an existing directory as the root. The canonical path is retained, so a later
    /// symlink swap cannot change what "inside the game" means.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, FsError> {
        let root = fs::canonicalize(root.as_ref())?;
        if !root.is_dir() {
            return Err(FsError::InvalidPath(format!(
                "{} is not a directory",
                root.display()
            )));
        }
        Ok(Self { root })
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Resolves a title-relative path and rejects absolute paths, parent traversal and symlink
    /// escapes. The returned path is canonical and guaranteed to start with the root.
    pub fn resolve(&self, relative: impl AsRef<Path>) -> Result<PathBuf, FsError> {
        let relative = relative.as_ref();
        if relative.as_os_str().is_empty() {
            return Err(FsError::InvalidPath("an empty path".to_owned()));
        }
        for component in relative.components() {
            match component {
                Component::Normal(_) => {}
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(FsError::InvalidPath(relative.display().to_string()))
                }
            }
        }
        let candidate = self.root.join(relative);
        let canonical = fs::canonicalize(&candidate)?;
        if !canonical.starts_with(&self.root) {
            return Err(FsError::OutsideRoot(candidate.display().to_string()));
        }
        Ok(canonical)
    }

    /// Resolves an image path that may already be absolute, but never leaves the root. This is
    /// the launcher-facing entry point: the protocol carries an image path, and canonical
    /// containment decides whether it is allowed.
    pub fn resolve_image(&self, path: impl AsRef<Path>) -> Result<PathBuf, FsError> {
        let path = path.as_ref();
        if path.is_absolute() {
            let canonical = fs::canonicalize(path)?;
            if !canonical.starts_with(&self.root) {
                return Err(FsError::OutsideRoot(path.display().to_string()));
            }
            if !canonical.is_file() {
                return Err(FsError::InvalidPath(format!(
                    "{} is not a file",
                    canonical.display()
                )));
            }
            Ok(canonical)
        } else {
            self.resolve(path)
        }
    }

    pub fn read(&self, relative: impl AsRef<Path>) -> Result<Vec<u8>, FsError> {
        let path = self.resolve(relative)?;
        if !path.is_file() {
            return Err(FsError::InvalidPath(format!(
                "{} is not a file",
                path.display()
            )));
        }
        Ok(fs::read(path)?)
    }

    pub fn exists(&self, relative: impl AsRef<Path>) -> bool {
        self.resolve(relative).is_ok()
    }

    /// Lists regular files under a directory without following links. This is intended for
    /// module directories and asset manifests, not for arbitrary title-controlled traversal.
    pub fn files(&self, relative: impl AsRef<Path>) -> Result<Vec<String>, FsError> {
        let directory = self.resolve(relative)?;
        if !directory.is_dir() {
            return Err(FsError::InvalidPath(format!(
                "{} is not a directory",
                directory.display()
            )));
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_file() {
                if let Some(name) = entry.file_name().to_str() {
                    names.push(name.to_owned());
                }
            }
        }
        names.sort();
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn fixture() -> (GameRoot, PathBuf) {
        let stamp = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("elvora-platform-fs-{}-{stamp}", std::process::id()));
        fs::create_dir_all(root.join("sce_sys")).expect("create fixture");
        fs::write(root.join("sce_sys/param.json"), b"{}").expect("write fixture");
        (GameRoot::new(&root).expect("root"), root)
    }

    #[test]
    fn reads_a_contained_file() {
        let (root, folder) = fixture();
        assert_eq!(root.read("sce_sys/param.json").expect("read"), b"{}");
        assert!(root.exists("sce_sys/param.json"));
        assert!(!root.exists("missing"));
        fs::remove_dir_all(folder).expect("cleanup");
    }

    #[test]
    fn refuses_traversal_and_absolute_paths() {
        let (root, folder) = fixture();
        assert!(matches!(
            root.read("../outside"),
            Err(FsError::InvalidPath(_))
        ));
        assert!(matches!(
            root.read("/etc/passwd"),
            Err(FsError::InvalidPath(_))
        ));
        assert!(matches!(
            root.resolve_image("/etc/passwd"),
            Err(FsError::OutsideRoot(_))
        ));
        fs::remove_dir_all(folder).expect("cleanup");
    }

    #[test]
    fn lists_only_regular_files() {
        let (root, folder) = fixture();
        assert_eq!(
            root.files("sce_sys").expect("list"),
            vec!["param.json".to_owned()]
        );
        fs::remove_dir_all(folder).expect("cleanup");
    }
}
