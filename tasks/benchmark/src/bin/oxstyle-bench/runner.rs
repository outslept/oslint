//! Child-process execution and statistics for system benchmarks.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{config::WorkspaceSizeConfig, memory, workspace::Workspace};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    Api,
    Cli,
}

impl Mode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Cli => "cli",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawResult {
    pub duration: f64,
    pub files_linted: usize,
    pub errors_found: usize,
    pub memory_used: u64,
    pub peak_memory: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingStats {
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub median: f64,
    pub trimmed_mean: f64,
    pub std_dev: f64,
    pub cv: f64,
    pub p95: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStats {
    pub avg_used: u64,
    pub peak_heap: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PerFileStats {
    pub mean: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchmarkResult {
    pub workspace: String,
    pub workspace_config: WorkspaceSizeConfig,
    pub iterations: usize,
    pub files_linted: usize,
    pub errors_found: usize,
    pub timing: TimingStats,
    pub memory: MemoryStats,
    pub per_file: PerFileStats,
    pub raw: Vec<RawResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerOutput {
    pub duration: f64,
    pub files_linted: usize,
    pub errors_found: usize,
}

pub struct BenchmarkOptions {
    pub iterations: usize,
    pub warmup: usize,
    pub mode: Mode,
}

struct ChildRun {
    stdout: String,
    stderr: String,
    elapsed_ms: f64,
    peak_memory: u64,
    success: bool,
}

fn read_pipe(mut pipe: impl std::io::Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

fn run_child(mut command: Command, name: &str) -> Result<ChildRun, String> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let start = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|error| format!("failed to start {name}: {error}"))?;
    let pid = child.id();
    let stdout = child
        .stdout
        .take()
        .map(read_pipe)
        .ok_or_else(|| format!("{name} stdout was not captured"))?;
    let stderr = child
        .stderr
        .take()
        .map(read_pipe)
        .ok_or_else(|| format!("{name} stderr was not captured"))?;

    let mut peak_memory = 0u64;
    let status = loop {
        match child
            .try_wait()
            .map_err(|error| format!("failed to wait for {name}: {error}"))?
        {
            Some(status) => {
                peak_memory = peak_memory.max(memory::child_peak(&child));
                break status;
            }
            None => {
                peak_memory = peak_memory.max(memory::sample_peak(pid));
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    };
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    let stdout = stdout
        .join()
        .map_err(|_| format!("{name} stdout reader panicked"))?;
    let stderr = stderr
        .join()
        .map_err(|_| format!("{name} stderr reader panicked"))?;
    Ok(ChildRun {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        elapsed_ms,
        peak_memory,
        success: status.success(),
    })
}

fn oxstyle_binary() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("OXSTYLE_BIN") {
        let path = PathBuf::from(path);
        if path.exists() {
            return Ok(path);
        }
        return Err(format!(
            "OXSTYLE_BIN points to a missing file: {}",
            path.display()
        ));
    }
    let exe =
        std::env::current_exe().map_err(|error| format!("cannot locate current exe: {error}"))?;
    if let Some(parent) = exe.parent() {
        let candidate = parent.join(format!("oxstyle{}", std::env::consts::EXE_SUFFIX));
        if candidate.exists() {
            return Ok(candidate);
        }
    }
    Err("oxstyle binary not found; build it with `cargo build --release --bin oxstyle` or set OXSTYLE_BIN".to_owned())
}

fn workspace_pattern(workspace: &Path) -> String {
    let base = workspace.to_string_lossy().replace('\\', "/");
    format!("{base}/src/**/*.{{css,scss,less,sass}}")
}

fn run_api_child(workspace: &Workspace) -> Result<(WorkerOutput, u64), String> {
    let exe =
        std::env::current_exe().map_err(|error| format!("cannot locate current exe: {error}"))?;
    let mut command = Command::new(exe);
    command.args([
        "api-worker",
        &workspace.path.to_string_lossy(),
        &workspace.config_path.to_string_lossy(),
    ]);
    let run = run_child(command, "API runner")?;
    if !run.success && run.stdout.trim().is_empty() {
        return Err(format!(
            "API runner exited with an error: {}",
            run.stderr.trim()
        ));
    }
    let output: WorkerOutput = serde_json::from_str(run.stdout.trim()).map_err(|error| {
        format!(
            "API runner returned invalid JSON ({error}): stdout={:?} stderr={:?}",
            run.stdout.trim(),
            run.stderr.trim()
        )
    })?;
    Ok((output, run.peak_memory))
}

fn run_cli_child(workspace: &Workspace) -> Result<RawResult, String> {
    let binary = oxstyle_binary()?;
    let mut command = Command::new(&binary);
    command.args([
        &workspace_pattern(&workspace.path),
        "--config",
        &workspace.config_path.to_string_lossy(),
        "--no-cache",
        "--formatter",
        "json",
    ]);
    let run = run_child(command, "CLI")?;
    let text = if run.stderr.trim().is_empty() {
        run.stdout.trim()
    } else {
        run.stderr.trim()
    };
    let value: Value = serde_json::from_str(text).map_err(|error| {
        format!(
            "CLI returned invalid JSON ({error}): status_ok={} stdout={:?} stderr={:?}",
            run.success,
            run.stdout.trim(),
            run.stderr.trim()
        )
    })?;
    let results = value
        .as_array()
        .ok_or_else(|| "CLI JSON report is not an array".to_owned())?;
    let errors_found: usize = results
        .iter()
        .map(|result| {
            result
                .get("warnings")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        })
        .sum();
    Ok(RawResult {
        duration: run.elapsed_ms,
        files_linted: results.len(),
        errors_found,
        memory_used: run.peak_memory,
        peak_memory: run.peak_memory,
    })
}

fn run_once(workspace: &Workspace, mode: Mode) -> Result<RawResult, String> {
    match mode {
        Mode::Api => {
            let (output, peak_memory) = run_api_child(workspace)?;
            Ok(RawResult {
                duration: output.duration,
                files_linted: output.files_linted,
                errors_found: output.errors_found,
                memory_used: peak_memory,
                peak_memory,
            })
        }
        Mode::Cli => run_cli_child(workspace),
    }
}

fn average(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

fn calculate_stats(
    results: Vec<RawResult>,
    workspace: &Workspace,
    iterations: usize,
) -> BenchmarkResult {
    let mut durations: Vec<f64> = results.iter().map(|result| result.duration).collect();
    let mean = average(&durations);
    let variance = average(
        &durations
            .iter()
            .map(|duration| (duration - mean).powi(2))
            .collect::<Vec<_>>(),
    );
    let std_dev = variance.sqrt();
    durations.sort_by(f64::total_cmp);
    let median = durations[durations.len() / 2];
    let trim_count = ((durations.len() as f64 * 0.1).floor() as usize).max(1);
    let trimmed = if durations.len() > trim_count * 2 {
        &durations[trim_count..durations.len() - trim_count]
    } else {
        &durations[..]
    };
    let trimmed_mean = if trimmed.is_empty() {
        mean
    } else {
        average(trimmed)
    };
    let p95 = if durations.len() >= 20 {
        durations[(durations.len() as f64 * 0.95).floor() as usize]
    } else {
        durations[durations.len() - 1]
    };
    let timing = TimingStats {
        min: durations[0],
        max: durations[durations.len() - 1],
        mean,
        median,
        trimmed_mean,
        std_dev,
        cv: if mean == 0.0 {
            0.0
        } else {
            (std_dev / mean) * 100.0
        },
        p95,
    };
    let avg_used = average(
        &results
            .iter()
            .map(|result| result.memory_used as f64)
            .collect::<Vec<_>>(),
    ) as u64;
    let peak_heap = results
        .iter()
        .map(|result| result.peak_memory)
        .max()
        .unwrap_or(0);
    let files_linted = results.first().map_or(0, |result| result.files_linted);
    BenchmarkResult {
        workspace: workspace.size.clone(),
        workspace_config: workspace.config.clone(),
        iterations,
        files_linted,
        errors_found: results.first().map_or(0, |result| result.errors_found),
        timing,
        memory: MemoryStats {
            avg_used,
            peak_heap,
        },
        per_file: PerFileStats {
            mean: if files_linted == 0 {
                0.0
            } else {
                mean / files_linted as f64
            },
        },
        raw: results,
    }
}

pub fn run_benchmark(
    workspace: &Workspace,
    options: &BenchmarkOptions,
    logger: &dyn Fn(&str),
) -> Result<BenchmarkResult, String> {
    if options.iterations == 0 {
        return Err("iterations must be greater than zero".to_owned());
    }
    if options.warmup > 0 {
        logger(&format!("  Warmup: {} iterations...", options.warmup));
        for _ in 0..options.warmup {
            let _ = run_once(workspace, options.mode)?;
        }
    }
    logger(&format!(
        "  Running {} iterations ({} mode)...",
        options.iterations,
        options.mode.as_str().to_uppercase()
    ));
    let mut results = Vec::with_capacity(options.iterations);
    for index in 0..options.iterations {
        let result = run_once(workspace, options.mode)?;
        logger(&format!(
            "    Iteration {}: {:.2}ms",
            index + 1,
            result.duration
        ));
        results.push(result);
    }
    Ok(calculate_stats(results, workspace, options.iterations))
}

pub fn run_api_worker(workspace: &Path, config_path: &Path) -> Result<WorkerOutput, String> {
    use oxstyle::{ConfigPool, Ignores, LintPatch, LintSettings, lint_files};

    let start = Instant::now();
    let mut pool =
        ConfigPool::with_config_basedir(Some(config_path), workspace, LintPatch::default(), None);
    let ignores = Ignores::new(workspace, &[], &[], true)
        .map_err(|error| format!("failed to build ignores: {error}"))?;
    let pattern = PathBuf::from(workspace_pattern(workspace));
    let files = ignores
        .list_files(&[pattern], workspace, true)
        .map_err(|error| format!("failed to list files: {error}"))?;
    let mut inputs = Vec::with_capacity(files.len());
    for path in files {
        let index = pool
            .config_index(path.parent().unwrap_or(workspace), &path)
            .map_err(|error| format!("failed to resolve config for {}: {error}", path.display()))?;
        inputs.push((path, index));
    }
    let linted = lint_files(&inputs, pool.configs(), LintSettings::default())
        .map_err(|error| format!("lint failed: {error}"))?;
    let files_linted = inputs.len();
    let errors_found = linted
        .iter()
        .flatten()
        .map(|result| result.warnings.len())
        .sum();
    Ok(WorkerOutput {
        duration: start.elapsed().as_secs_f64() * 1000.0,
        files_linted,
        errors_found,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::size_config;

    #[test]
    fn trimmed_mean_and_cv_match_the_expected_formulas() {
        let workspace = Workspace {
            path: PathBuf::from("."),
            config_path: PathBuf::from("."),
            size: "small".to_owned(),
            config: size_config("small").expect("size"),
        };
        let results = (1..=10)
            .map(|value| RawResult {
                duration: value as f64,
                files_linted: 2,
                errors_found: 3,
                memory_used: 100,
                peak_memory: 120,
            })
            .collect();
        let stats = calculate_stats(results, &workspace, 10);
        assert!((stats.timing.mean - 5.5).abs() < 1e-9);
        assert_eq!(stats.timing.min, 1.0);
        assert_eq!(stats.timing.max, 10.0);
        assert_eq!(stats.timing.median, 6.0);
        assert!((stats.timing.trimmed_mean - 5.5).abs() < 1e-9);
        assert_eq!(stats.memory.peak_heap, 120);
        assert!((stats.per_file.mean - 2.75).abs() < 1e-9);
    }
}
