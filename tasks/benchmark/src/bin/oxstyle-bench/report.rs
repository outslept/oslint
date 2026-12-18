//! Text and JSON reports for system benchmarks.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::{config::SIZE_NAMES, runner::BenchmarkResult};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryEntry {
    pub files: usize,
    pub trimmed_mean: f64,
    pub mean: f64,
    pub cv: f64,
    pub per_file_time: f64,
    pub peak_memory: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JsonReport {
    pub timestamp: String,
    pub modes: Vec<String>,
    pub summary: BTreeMap<String, BTreeMap<String, SummaryEntry>>,
    pub detailed: BTreeMap<String, BTreeMap<String, BenchmarkResult>>,
}

pub type ResultsByMode = BTreeMap<String, BTreeMap<String, BenchmarkResult>>;

impl JsonReport {
    pub fn from_results(results: &ResultsByMode, timestamp: String) -> Self {
        let modes = results.keys().cloned().collect();
        let mut summary = BTreeMap::new();
        for (mode, sizes) in results {
            let mut entries = BTreeMap::new();
            for (size, result) in sizes {
                entries.insert(
                    size.clone(),
                    SummaryEntry {
                        files: result.files_linted,
                        trimmed_mean: result.timing.trimmed_mean,
                        mean: result.timing.mean,
                        cv: result.timing.cv,
                        per_file_time: result.per_file.mean,
                        peak_memory: result.memory.peak_heap,
                    },
                );
            }
            summary.insert(mode.clone(), entries);
        }
        Self {
            timestamp,
            modes,
            summary,
            detailed: results.clone(),
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.2} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_time(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{ms:.2}ms")
    } else if ms < 60_000.0 {
        format!("{:.2}s", ms / 1000.0)
    } else {
        format!("{:.2}m", ms / 60_000.0)
    }
}

fn header(title: &str, width: usize) -> String {
    let line = "=".repeat(width);
    format!("{line}\n  {}\n{line}", title.to_uppercase())
}

fn section(title: &str, width: usize) -> String {
    format!("  {}\n  {}", title.to_uppercase(), "-".repeat(width))
}

fn ordered_sizes(results: &BTreeMap<String, BenchmarkResult>) -> Vec<(&str, &BenchmarkResult)> {
    let mut ordered = Vec::new();
    for size in SIZE_NAMES {
        if let Some(result) = results.get(size) {
            ordered.push((size, result));
        }
    }
    for (size, result) in results {
        if !SIZE_NAMES.contains(&size.as_str()) {
            ordered.push((size.as_str(), result));
        }
    }
    ordered
}

#[must_use]
pub fn generate_report(results: &ResultsByMode) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "\n{}",
        header("oxstyle performance benchmark results", 78)
    );
    let modes: Vec<&String> = results.keys().collect();
    let Some(first_mode) = modes.first() else {
        return out;
    };
    let Some(first_results) = results.get(*first_mode) else {
        return out;
    };

    let _ = writeln!(out, "\n{}", section("Summary", 78));
    if modes.len() == 1 {
        let _ = writeln!(
            out,
            "  {:<10}{:<8}{:<8}{:<12}{:<12}{:<8}{:<10}{:<12}",
            "Size", "Files", "Rules", "Overrides", "Time", "CV", "Per file", "Memory"
        );
        let _ = writeln!(out, "  {}", "-".repeat(78));
        for (_, result) in ordered_sizes(first_results) {
            let config = &result.workspace_config;
            let _ = writeln!(
                out,
                "  {:<10}{:<8}{:<8}{:<12}{:<12}{:<8}{:<10}{:<12}",
                config.name,
                result.files_linted,
                config.rules,
                config.overrides,
                format_time(result.timing.trimmed_mean),
                format!("{:.1}%", result.timing.cv),
                format_time(result.per_file.mean),
                format_bytes(result.memory.peak_heap),
            );
        }
    } else {
        let _ = writeln!(
            out,
            "  {:<10}{:<8}{:<12}{:<7}{:<10}{:<12}{:<7}{:<10}",
            "Size", "Files", "API time", "CV", "/file", "CLI time", "CV", "/file"
        );
        let _ = writeln!(out, "  {}", "-".repeat(78));
        for (size, api_or_cli) in ordered_sizes(first_results) {
            let api = results.get("api").and_then(|map| map.get(size));
            let cli = results.get("cli").and_then(|map| map.get(size));
            let config = &api_or_cli.workspace_config;
            let files = api_or_cli.files_linted;
            let api_time = api.map_or(0.0, |result| result.timing.trimmed_mean);
            let cli_time = cli.map_or(0.0, |result| result.timing.trimmed_mean);
            let api_cv = api.map_or(0.0, |result| result.timing.cv);
            let cli_cv = cli.map_or(0.0, |result| result.timing.cv);
            let _ = writeln!(
                out,
                "  {:<10}{:<8}{:<12}{:<7}{:<10}{:<12}{:<7}{:<10}",
                config.name,
                files,
                api.map_or("N/A".to_owned(), |_| format_time(api_time)),
                if api.is_some() {
                    format!("{api_cv:.1}%")
                } else {
                    String::new()
                },
                if api.is_some() {
                    format_time(api_time / files as f64)
                } else {
                    String::new()
                },
                cli.map_or("N/A".to_owned(), |_| format_time(cli_time)),
                if cli.is_some() {
                    format!("{cli_cv:.1}%")
                } else {
                    String::new()
                },
                if cli.is_some() {
                    format_time(cli_time / files as f64)
                } else {
                    String::new()
                },
            );
        }
    }
    let _ = writeln!(out, "  {}", "-".repeat(78));

    for (mode, sizes) in results {
        let _ = writeln!(out, "\n{}", section(&format!("{mode} mode details"), 78));
        for (_, result) in ordered_sizes(sizes) {
            let config = &result.workspace_config;
            let timing = &result.timing;
            let _ = writeln!(out, "\n  {} ({}):", config.name, config.description);
            let _ = writeln!(out, "    Timing ({} iterations):", result.iterations);
            let _ = writeln!(
                out,
                "      Trimmed mean: {}  ({:.1}% CV)",
                format_time(timing.trimmed_mean),
                timing.cv
            );
            let _ = writeln!(
                out,
                "      Range: {} - {}  Median: {}  P95: {}",
                format_time(timing.min),
                format_time(timing.max),
                format_time(timing.median),
                format_time(timing.p95)
            );
            let _ = writeln!(
                out,
                "    Memory: Peak {}, Avg {}",
                format_bytes(result.memory.peak_heap),
                format_bytes(result.memory.avg_used)
            );
        }
    }
    let _ = writeln!(out, "\n{}\n", "=".repeat(78));
    out
}

#[must_use]
pub fn generate_comparison_report(baseline: &JsonReport, current: &JsonReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "\n{}", header("performance comparison", 78));
    for (mode, current_results) in &current.detailed {
        let Some(baseline_results) = baseline.detailed.get(mode) else {
            continue;
        };
        if current.detailed.len() > 1 {
            let _ = writeln!(out, "\n{}", section(&format!("{mode} mode"), 78));
        }
        let _ = writeln!(
            out,
            "  {:<10}{:<12}{:<12}{:<12}{:<10}{:<10}",
            "Size", "Baseline", "Current", "Diff", "Change", "Status"
        );
        let _ = writeln!(out, "  {}", "-".repeat(78));
        for (size, current_result) in ordered_sizes(current_results) {
            let Some(baseline_result) = baseline_results.get(size) else {
                continue;
            };
            let base_time = baseline_result.timing.trimmed_mean;
            let curr_time = current_result.timing.trimmed_mean;
            let combined_cv = baseline_result
                .timing
                .cv
                .max(current_result.timing.cv)
                .max(5.0);
            let threshold = combined_cv / 100.0;
            let diff = curr_time - base_time;
            let change_percent = if base_time == 0.0 {
                0.0
            } else {
                diff / base_time * 100.0
            };
            let status = if diff < -base_time * threshold {
                "faster"
            } else if diff > base_time * threshold {
                "slower"
            } else {
                "same"
            };
            let show = |ms: f64| {
                if ms < 0.0 {
                    format!("-{}", format_time(-ms))
                } else {
                    format!("+{}", format_time(ms))
                }
            };
            let _ = writeln!(
                out,
                "  {:<10}{:<12}{:<12}{:<12}{:<10}{:<10}",
                current_result.workspace_config.name,
                format_time(base_time),
                format_time(curr_time),
                show(diff),
                format!("{change_percent:+.1}%"),
                status
            );
        }
        let _ = writeln!(out, "  {}", "-".repeat(78));
    }
    let _ = writeln!(out, "\n{}\n", "=".repeat(78));
    out
}
