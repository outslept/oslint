use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(oslint_cli::run(std::env::args_os()))
}
