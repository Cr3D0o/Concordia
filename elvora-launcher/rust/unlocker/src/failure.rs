use std::path::{Path, PathBuf};

/// What the relinker said when it stopped: its last `FAIL:` line, the `Input:` file it names,
/// and the output around them. The launcher uses the same convention (Installer.ToolFailed).
#[derive(Debug, Clone, Default)]
pub struct ToolFailure {
    pub code: Option<i32>,
    pub lines: Vec<String>,
    pub reason: Option<String>,
    pub input: Option<String>,
    /// The source tree the relinker ran in: the `Input:` path is said relative to it, as the
    /// dump has the file (the work folder it names is gone once the unlock stops).
    pub source: PathBuf,
}

impl ToolFailure {
    pub fn parse(code: Option<i32>, lines: Vec<String>, source: &Path) -> Self {
        let fail = lines.iter().rposition(|line| line.starts_with("FAIL:"));
        let reason = fail.map(|index| lines[index][5..].trim().to_string());
        let input = fail.and_then(|index| {
            lines[index + 1..]
                .iter()
                .find(|line| line.starts_with("Input:"))
                .map(|line| line[6..].trim().to_string())
        });
        Self {
            code,
            lines,
            reason,
            input,
            source: source.to_path_buf(),
        }
    }

    /// The module relative to the source tree the relinker named, when it named one of
    /// `modules`; nil for the executable or a path outside the list.
    pub fn failing_module(&self, modules: &[String]) -> Option<String> {
        let input = self.input.as_ref()?;
        let relative = relative_inside(input, &self.source)?;
        let wanted = normalize(&relative);
        modules
            .iter()
            .find(|module| normalize(module) == wanted)
            .cloned()
    }

    pub fn message(&self) -> String {
        let tail = match self
            .lines
            .iter()
            .rposition(|line| line.starts_with("FAIL:"))
        {
            Some(index) => &self.lines[index..],
            None => self.lines.last().map(std::slice::from_ref).unwrap_or(&[]),
        };
        let code = self
            .code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "signal".to_string());
        if tail.is_empty() {
            format!("relinker failed ({code})")
        } else {
            let shown: Vec<String> = tail.iter().map(|line| self.shown(line)).collect();
            format!("relinker failed ({code}): {}", shown.join("\n"))
        }
    }

    /// One line of the message: an `Input:` path inside the source tree is said relative to it.
    fn shown(&self, line: &str) -> String {
        let Some(path) = line.strip_prefix("Input:") else {
            return line.to_string();
        };
        match relative_inside(path.trim(), &self.source) {
            Some(relative) => format!("Input: {relative}"),
            None => line.to_string(),
        }
    }
}

/// `path` relative to `root` with / separators, when it is inside it. The relinker may print
/// an absolute path or one relative to its working directory (the source tree).
fn relative_inside(path: &str, root: &Path) -> Option<String> {
    let raw = PathBuf::from(path);
    let joined = if raw.is_absolute() {
        raw
    } else {
        root.join(raw)
    };
    let root = canonical(root);
    let joined = canonical(&joined);
    joined
        .strip_prefix(&root)
        .ok()
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
}

/// A path with its existing part's symlinks resolved (/tmp and /private/tmp compare equal). A
/// file the relinker removed before it printed the failure still resolves through its folder.
fn canonical(path: &Path) -> PathBuf {
    if let Ok(resolved) = path.canonicalize() {
        return resolved;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(parent) = parent.canonicalize() {
            return parent.join(name);
        }
    }
    path.to_path_buf()
}

fn normalize(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::{normalize, ToolFailure};
    use std::path::Path;

    #[test]
    fn the_last_fail_names_the_reason_and_input() {
        let failure = ToolFailure::parse(
            Some(1),
            vec![
                "booting".into(),
                "FAIL: first failure".into(),
                "Input: /games/libFirst.prx".into(),
                "FAIL: cannot convert libX".into(),
                "Input: /games/sce_module/libX.prx".into(),
            ],
            Path::new("/games"),
        );
        assert_eq!(failure.reason.as_deref(), Some("cannot convert libX"));
        assert_eq!(failure.input.as_deref(), Some("/games/sce_module/libX.prx"));
        assert_eq!(
            failure.message(),
            "relinker failed (1): FAIL: cannot convert libX\nInput: sce_module/libX.prx"
        );
    }

    /// The work folder the relinker names is gone once the unlock stops: the message says the
    /// file as the dump has it, however the relinker printed it (the kernel gives /private/var).
    #[test]
    fn the_message_says_an_input_inside_the_source_relative_to_it() {
        let root = std::env::temp_dir().join("elvora-failure-message-test");
        let _ = std::fs::create_dir_all(&root);
        let failure = ToolFailure::parse(
            Some(2),
            vec![
                "FAIL: Unsupported relocation type 0x25".into(),
                format!("Input: {}/eboot.bin", root.display()),
            ],
            &root,
        );
        assert_eq!(
            failure.message(),
            "relinker failed (2): FAIL: Unsupported relocation type 0x25\nInput: eboot.bin"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_failing_module_is_matched_relative_to_the_source() {
        let root = std::env::temp_dir().join("elvora-failure-test");
        let _ = std::fs::create_dir_all(root.join("sce_module"));
        let failure = ToolFailure::parse(
            Some(1),
            vec![
                "FAIL: cannot convert libX".into(),
                format!("Input: {}/sce_module/libX.prx", root.display()),
            ],
            &root,
        );
        let modules = vec![
            "sce_module/libX.prx".to_string(),
            "sce_module/libY.prx".to_string(),
        ];
        assert_eq!(
            failure.failing_module(&modules).as_deref(),
            Some("sce_module/libX.prx")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_executable_is_never_left_out() {
        let root = std::env::temp_dir().join("elvora-failure-eboot-test");
        let _ = std::fs::create_dir_all(&root);
        let failure = ToolFailure::parse(
            Some(1),
            vec![
                "FAIL: bad executable".into(),
                format!("Input: {}/eboot.bin", root.display()),
            ],
            &root,
        );
        assert_eq!(failure.failing_module(&[]), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn paths_are_normalized() {
        assert_eq!(normalize("./sce_module/libX.prx"), "sce_module/libX.prx");
        assert_eq!(normalize("sce_module\\libX.prx"), "sce_module/libX.prx");
    }
}
