//! CLI entry point for `acdd-cas`.

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("acdd-cas {}", env!("CARGO_PKG_VERSION")),
        _ => eprintln!("acdd-cas {}: pass --version", env!("CARGO_PKG_VERSION")),
    }
}
