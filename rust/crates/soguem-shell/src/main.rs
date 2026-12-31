use std::process::ExitCode;

fn main() -> ExitCode {
    match soguem_shell::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            jskit::console_error!("{}", error.message());
            ExitCode::FAILURE
        }
    }
}
