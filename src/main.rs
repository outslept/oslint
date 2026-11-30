use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(oslint::cli::run(std::env::args_os()))
}
