//! CLI entry point for `acdd-ui`.

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("acdd-ui {}", env!("CARGO_PKG_VERSION")),
        _ => eprintln!("acdd-ui {}: pass --version", env!("CARGO_PKG_VERSION")),
    }
}
