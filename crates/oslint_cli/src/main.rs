use std::process::ExitCode;

fn main() -> ExitCode {
    oslint_cli::run(std::env::args_os())
}
