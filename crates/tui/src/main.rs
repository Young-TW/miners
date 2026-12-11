use std::process::ExitCode;

fn main() -> ExitCode {
    match miners_tui::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("miners-tui: {error}");
            ExitCode::FAILURE
        }
    }
}
