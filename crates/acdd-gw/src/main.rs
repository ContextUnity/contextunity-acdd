//! CLI entry point for `acdd-gw`.

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("acdd-gw {}", env!("CARGO_PKG_VERSION")),
        _ => eprintln!("acdd-gw {}: pass --version", env!("CARGO_PKG_VERSION")),
    }
}
