#![allow(clippy::print_stdout, clippy::print_stderr)]

//! System and single-rule benchmarks for oxstyle.
//!
//! The system mode generates deterministic synthetic workspaces, runs the CLI and
//! library API in child processes, aggregates timing and peak-memory statistics,
//! and can save, show and compare JSON baselines.

mod config;
mod memory;
mod report;
mod rule;
mod runner;
mod workspace;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

use clap::{Args, Parser, Subcommand, ValueEnum};

use self::{
    config::{BENCHMARK_ITERATIONS, BENCHMARK_WARMUP, DEFAULT_MODES, SIZE_NAMES, size_config},
    report::{JsonReport, ResultsByMode, generate_comparison_report, generate_report},
    runner::{BenchmarkOptions, Mode, run_api_worker, run_benchmark},
    workspace::{existing_workspace, generate_workspace},
};

#[derive(Parser)]
#[command(name = "oxstyle-bench", version, about = "Benchmarks for oxstyle")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Benchmark generated workspaces through the API and CLI modes.
    System(SystemArgs),
    /// Benchmark one rule over local files or cached remote stylesheets.
    Rule(RuleArgs),
    #[command(name = "api-worker", hide = true)]
    ApiWorker { workspace: PathBuf, config: PathBuf },
}

#[derive(Args)]
struct SystemArgs {
    /// Comma-separated sizes: small, medium, large, xlarge.
    #[arg(long)]
    sizes: Option<String>,
    /// Comma-separated modes: api, cli.
    #[arg(long)]
    modes: Option<String>,
    /// Number of measured iterations.
    #[arg(long)]
    iterations: Option<usize>,
    /// Number of warmup iterations to discard.
    #[arg(long)]
    warmup: Option<usize>,
    /// Only generate workspaces.
    #[arg(long)]
    generate_only: bool,
    /// Reuse already generated workspaces.
    #[arg(long)]
    benchmark_only: bool,
    /// Output format.
    #[arg(long, value_enum, default_value = "text")]
    output: OutputFormat,
    /// Compare the new run with a saved baseline JSON file.
    #[arg(long)]
    compare: Option<PathBuf>,
    /// Compare --compare against this file without running benchmarks.
    #[arg(long = "compare-to")]
    compare_to: Option<PathBuf>,
    /// Save the results to a JSON file.
    #[arg(long)]
    save: Option<PathBuf>,
    /// Show a saved JSON report.
    #[arg(long)]
    show: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(Args)]
struct RuleArgs {
    /// Rule name, e.g. value-keyword-case.
    rule: String,
    /// Rule options as a bare string or JSON (e.g. lower or '["lower", {...}]').
    options: String,
    /// Local path or HTTP(S) URL; repeatable.
    #[arg(long = "source")]
    sources: Vec<String>,
    /// Extra lint options as JSON (e.g. '{"fix": true}').
    #[arg(long)]
    config: Option<String>,
}

fn split_list(value: &Option<String>, default: &[&str]) -> Vec<String> {
    match value {
        Some(value) => value
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
            .collect(),
        None => default.iter().map(|item| (*item).to_owned()).collect(),
    }
}

fn load_report(path: &Path) -> Result<JsonReport, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|error| format!("failed to parse {}: {error}", path.display()))
}

fn run_system(args: SystemArgs) -> Result<(), String> {
    if let Some(show) = &args.show {
        let saved = load_report(show)?;
        println!("\n{}", "=".repeat(60));
        println!("  OXSTYLE BENCHMARK RESULTS");
        println!("{}", "=".repeat(60));
        println!("\n  File: {}", show.display());
        println!("  Recorded: {}", saved.timestamp);
        print!("{}", generate_report(&saved.detailed));
        println!("Done!");
        return Ok(());
    }
    if let (Some(baseline_path), Some(current_path)) = (&args.compare, &args.compare_to) {
        let baseline = load_report(baseline_path)?;
        let current = load_report(current_path)?;
        println!("\n{}", "=".repeat(60));
        println!("  OXSTYLE PERFORMANCE COMPARISON");
        println!("{}", "=".repeat(60));
        println!("  Baseline: {}", baseline_path.display());
        println!("  Current:  {}", current_path.display());
        print!("{}", generate_comparison_report(&baseline, &current));
        println!("Done!");
        return Ok(());
    }

    let sizes = split_list(&args.sizes, &SIZE_NAMES);
    for size in &sizes {
        if size_config(size).is_none() {
            return Err(format!(
                "unknown workspace size: {size}; available: {}",
                SIZE_NAMES.join(", ")
            ));
        }
    }
    let modes_raw = split_list(&args.modes, &DEFAULT_MODES);
    let mut modes = Vec::new();
    for mode in modes_raw {
        let parsed = match mode.as_str() {
            "api" => Mode::Api,
            "cli" => Mode::Cli,
            other => return Err(format!("unknown mode: {other}; available: api, cli")),
        };
        if !modes.contains(&parsed) {
            modes.push(parsed);
        }
    }
    if modes.is_empty() {
        return Err("no benchmark modes selected".to_owned());
    }
    let iterations = args.iterations.unwrap_or(BENCHMARK_ITERATIONS);
    if iterations == 0 {
        return Err("--iterations must be greater than zero".to_owned());
    }
    let warmup = args.warmup.unwrap_or(BENCHMARK_WARMUP);
    let workspaces_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".workspaces");
    fs::create_dir_all(&workspaces_dir)
        .map_err(|error| format!("failed to create {}: {error}", workspaces_dir.display()))?;

    let mut workspaces = Vec::with_capacity(sizes.len());
    if args.benchmark_only {
        for size in &sizes {
            workspaces.push(existing_workspace(&workspaces_dir.join(size), size)?);
        }
    } else {
        for size in &sizes {
            workspaces.push(generate_workspace(
                &workspaces_dir.join(size),
                size,
                &|message| println!("{message}"),
            )?);
        }
    }
    if args.generate_only {
        println!("Done!");
        return Ok(());
    }

    println!(
        "\nRunning benchmarks: modes={}, warmup={warmup}, iterations={iterations}",
        modes
            .iter()
            .map(|mode| mode.as_str())
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut all_results: ResultsByMode = BTreeMap::new();
    for mode in modes {
        println!("\n{} mode...", mode.as_str().to_uppercase());
        let mut mode_results = BTreeMap::new();
        for workspace in &workspaces {
            println!("  {} workspace", workspace.config.name);
            let result = run_benchmark(
                workspace,
                &BenchmarkOptions {
                    iterations,
                    warmup,
                    mode,
                },
                &|message| println!("    {message}"),
            )?;
            mode_results.insert(workspace.size.clone(), result);
        }
        all_results.insert(mode.as_str().to_owned(), mode_results);
    }

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let report = JsonReport::from_results(&all_results, format!("unix:{timestamp}"));
    match args.output {
        OutputFormat::Text => print!("{}", generate_report(&all_results)),
        OutputFormat::Json => {
            let text = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("failed to serialize report: {error}"))?;
            println!("{text}");
        }
    }
    if let Some(path) = &args.save {
        let text = serde_json::to_string_pretty(&report)
            .map_err(|error| format!("failed to serialize report: {error}"))?;
        fs::write(path, format!("{text}\n"))
            .map_err(|error| format!("failed to save {}: {error}", path.display()))?;
        println!("Results saved to: {}", path.display());
    }
    if let Some(path) = &args.compare {
        let baseline = load_report(path)?;
        print!("{}", generate_comparison_report(&baseline, &report));
    }
    println!("Done!");
    Ok(())
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    match cli.command {
        None => run_system(SystemArgs {
            sizes: None,
            modes: None,
            iterations: None,
            warmup: None,
            generate_only: false,
            benchmark_only: false,
            output: OutputFormat::Text,
            compare: None,
            compare_to: None,
            save: None,
            show: None,
        }),
        Some(Command::System(args)) => run_system(args),
        Some(Command::Rule(args)) => {
            let sources = if args.sources.is_empty() {
                config::DEFAULT_RULE_SOURCES
                    .iter()
                    .map(|source| (*source).to_owned())
                    .collect()
            } else {
                args.sources
            };
            rule::run_rule(&rule::RuleArgs {
                rule: args.rule,
                options: args.options,
                sources,
                config: args.config,
            })
        }
        Some(Command::ApiWorker { workspace, config }) => {
            let output = run_api_worker(&workspace, &config)?;
            let text = serde_json::to_string(&output)
                .map_err(|error| format!("failed to serialize worker result: {error}"))?;
            println!("{text}");
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
