/// Turns the relinker's progress display ("Instruction scan | eboot.bin | 42%") into one rising
/// fraction of the relink step. The phases and weights are the launcher's, so the bar moves the
/// same whether the relinker is supervised here or in Swift.
pub struct RelinkProgress {
    reached: f64,
}

impl RelinkProgress {
    pub fn new() -> Self {
        Self { reached: 0.0 }
    }

    pub fn read(&mut self, segment: &str) -> Option<f64> {
        let fields: Vec<&str> = segment.split('|').map(str::trim).collect();
        if fields.len() < 3 {
            return None;
        }
        let (phase, file, value) = (fields[0], fields[1], fields[2]);
        let percent = value.split('%').next()?.trim().parse::<f64>().ok()?;
        let done = (percent / 100.0).clamp(0.0, 1.0);
        let estimate = match phase {
            "Instruction scan" if file == "eboot.bin" => 0.2 * done,
            "Instruction conversion" if file == "eboot.bin" => 0.2 + 0.25 * done,
            "Syscall scan" if file == "eboot.bin" => 0.45 + 0.1 * done,
            "PRX conversion" => {
                // "100% (3/7)": modules converted of all.
                let converted = value
                    .find('(')
                    .zip(value.find('/'))
                    .zip(value.find(')'))
                    .and_then(|((open, slash), close)| {
                        let converted = value[open + 1..slash].parse::<f64>().ok()?;
                        let total = value[slash + 1..close].parse::<f64>().ok()?;
                        (total > 0.0).then_some(converted / total)
                    });
                match converted {
                    Some(fraction) => 0.55 + 0.3 * fraction,
                    None => 0.55,
                }
            }
            "Output image" => 0.85 + 0.1 * done,
            "Write output" => 0.95 + 0.05 * done,
            _ => return None,
        };
        if estimate > self.reached {
            self.reached = estimate;
            Some(estimate)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RelinkProgress;

    #[test]
    fn phases_map_to_the_launchers_weights() {
        let mut progress = RelinkProgress::new();
        assert_eq!(
            progress.read("Instruction scan | eboot.bin | 50%"),
            Some(0.1)
        );
        assert_eq!(
            progress.read("Instruction conversion | eboot.bin | 100%"),
            Some(0.45)
        );
        assert_eq!(progress.read("Syscall scan | eboot.bin | 100%"), Some(0.55));
        assert_eq!(
            progress.read("PRX conversion | libX.prx | 100% (3/7)"),
            Some(0.55 + 0.3 * 3.0 / 7.0)
        );
        assert_eq!(progress.read("Output image | eboot | 100%"), Some(0.95));
        assert_eq!(progress.read("Write output | eboot | 100%"), Some(1.0));
    }

    #[test]
    fn progress_never_goes_backwards_and_ignores_prose() {
        let mut progress = RelinkProgress::new();
        assert_eq!(
            progress.read("Instruction conversion | eboot.bin | 50%"),
            Some(0.325)
        );
        assert_eq!(progress.read("Instruction scan | eboot.bin | 100%"), None);
        assert_eq!(progress.read("the relinker is thinking"), None);
        assert_eq!(progress.read("Instruction scan | libX.prx | 100%"), None);
    }
}
