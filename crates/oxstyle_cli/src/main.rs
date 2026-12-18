use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(oxstyle_cli::run(std::env::args_os()))
}
