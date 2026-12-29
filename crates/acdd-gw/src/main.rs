//! CLI entry point for `acdd-gw`.

fn main() -> std::process::ExitCode {
    acdd_gw::cli::run_from_env()
}
