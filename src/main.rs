use std::io::{self, Write};

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match contextunity_acdd::cli::run_from_env().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "stderr is the last-resort sink"
            )]
            let _ = writeln!(io::stderr(), "{error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
