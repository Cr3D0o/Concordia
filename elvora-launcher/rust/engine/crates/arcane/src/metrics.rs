//! ASTRIX-compatible run metrics for the `xbox-load` execution path.
//!
//! These are host wall-clock phase measurements, not guest time. The formatter is the stable
//! boundary consumed by scripts and by `docs/victory-elvora-engineering-audit-2026-12-03.md`.

use std::time::Duration;

/// One measured `xbox-load` run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunMetrics {
    pub(crate) load: Duration,
    pub(crate) install: Duration,
    pub(crate) tls: Duration,
    pub(crate) execute: Duration,
    pub(crate) instructions: u64,
    pub(crate) heap_peak: u64,
}

/// Formats the stable ASTRIX line. Throughput is integer instructions per wall-clock second; a
/// zero-duration run reports zero rather than inventing a rate.
pub(crate) fn format_run_metrics(metrics: &RunMetrics) -> String {
    let total = metrics.load + metrics.install + metrics.tls + metrics.execute;
    let instructions_per_second = if total.as_nanos() == 0 {
        0
    } else {
        u64::try_from(
            u128::from(metrics.instructions).saturating_mul(1_000_000_000) / total.as_nanos(),
        )
        .unwrap_or(u64::MAX)
    };
    format!(
        "astrix: load_ms={} install_ms={} tls_ms={} execute_ms={} total_ms={} instructions={} instructions_per_second={} guest_heap_peak={}",
        metrics.load.as_millis(),
        metrics.install.as_millis(),
        metrics.tls.as_millis(),
        metrics.execute.as_millis(),
        total.as_millis(),
        metrics.instructions,
        instructions_per_second,
        metrics.heap_peak
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_phase_timing_throughput_and_heap_peak() {
        let metrics = RunMetrics {
            load: Duration::from_millis(10),
            install: Duration::from_millis(20),
            tls: Duration::from_millis(30),
            execute: Duration::from_secs(2),
            instructions: 100_000_000,
            heap_peak: 4096,
        };
        assert_eq!(
            format_run_metrics(&metrics),
            "astrix: load_ms=10 install_ms=20 tls_ms=30 execute_ms=2000 total_ms=2060 instructions=100000000 instructions_per_second=48543689 guest_heap_peak=4096"
        );
    }

    #[test]
    fn zero_duration_reports_zero_throughput() {
        let metrics = RunMetrics {
            load: Duration::ZERO,
            install: Duration::ZERO,
            tls: Duration::ZERO,
            execute: Duration::ZERO,
            instructions: 123,
            heap_peak: 0,
        };
        assert!(format_run_metrics(&metrics).contains("instructions_per_second=0"));
    }
}
