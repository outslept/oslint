//! Writing reports and terminal notices.

use std::{fs, io, io::Write as _, path::Path};

use oxstyle::strip_terminal_sequences;

use super::error::{CliError, CliResult};

/// Line ending used by the max-warnings notice.
pub(super) const LINE_ENDING: &str = if cfg!(windows) { "\r\n" } else { "\n" };

pub(super) fn write_stdout(text: &str) -> CliResult<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes()).map_err(CliError::io)?;
    stdout.flush().map_err(CliError::io)
}

/// Whether the output file should be written. It returns early when there is neither a
/// report nor printed code, and otherwise writes the report, even an empty one.
pub(super) fn has_output(report: &str, code_printed: bool) -> bool {
    !report.is_empty() || code_printed
}

/// Text printed after the report when `--max-warnings` is exceeded.
pub(super) fn max_warnings_exceeded_text(
    found: usize,
    max: usize,
    colored: bool,
    eol: &str,
) -> String {
    use std::fmt::Write as _;

    let mut output = String::with_capacity(eol.len() * 2 + 96 + if colored { 18 } else { 0 });
    output.push_str(eol);
    if colored {
        output.push_str("\u{1b}[31m");
    }
    output.push_str("Max warnings exceeded: ");
    if colored {
        output.push_str("\u{1b}[39m");
    }
    let _ = write!(output, "{found}");
    output.push_str(" found. ");
    if colored {
        output.push_str("\u{1b}[2m");
    }
    let _ = write!(output, "{max}");
    output.push_str(" allowed");
    output.push_str(eol);
    output.push_str(eol);
    if colored {
        output.push_str("\u{1b}[22m");
    }
    output
}

/// Creates the output file's directory and writes the report without terminal control
/// sequences.
pub(super) fn write_output_file(path: &Path, report: &str) -> CliResult<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| CliError::io_path(parent, error))?;
    }
    fs::write(path, strip_terminal_sequences(report).as_bytes())
        .map_err(|error| CliError::io_path(path, error))
}
