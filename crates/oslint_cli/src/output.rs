//! Writing reports and terminal notices.

use std::{fs, io, io::Write as _, path::Path};

use oslint::utils::text::strip_terminal_sequences;

use super::error::{CliError, CliResult};

/// Line ending used by the max-warnings notice.
pub(super) const LINE_ENDING: &str = if cfg!(windows) { "\r\n" } else { "\n" };

pub(super) fn write_stdout(text: &str) -> CliResult<()> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .map_err(CliError::failure)?;
    stdout.flush().map_err(CliError::failure)
}

/// Whether the output file should be written. It returns early when there is neither a
/// report nor printed code, and otherwise writes the report, even an empty one.
pub(super) fn has_output(report: &str, code_printed: bool) -> bool {
    !report.is_empty() || code_printed
}

/// Wraps `text` in an SGR sequence with the open code `open` and reset code `close`.
fn style_sgr(colored: bool, open: &str, close: &str, text: &str) -> String {
    if colored {
        format!("\u{1b}[{open}m{text}\u{1b}[{close}m")
    } else {
        text.to_owned()
    }
}

/// Text printed after the report when `--max-warnings` is exceeded.
pub(super) fn max_warnings_exceeded_text(
    found: usize,
    max: usize,
    colored: bool,
    eol: &str,
) -> String {
    let label = style_sgr(colored, "31", "39", "Max warnings exceeded: ");
    let allowed = style_sgr(colored, "2", "22", &format!("{max} allowed{eol}{eol}"));
    format!("{eol}{label}{found} found. {allowed}")
}

/// Creates the output file's directory and writes the report without terminal control
/// sequences.
pub(super) fn write_output_file(path: &Path, report: &str) -> CliResult<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| CliError::io(parent, error))?;
    }
    fs::write(path, strip_terminal_sequences(report).as_bytes())
        .map_err(|error| CliError::io(path, error))
}
