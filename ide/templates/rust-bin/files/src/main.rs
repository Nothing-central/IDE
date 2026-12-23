use std::env;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: {} [name]", env!("CARGO_PKG_NAME"));
        println!("{}", env!("CARGO_PKG_DESCRIPTION"));
        return;
    }
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
        return;
    }
    let name = args.first().map(String::as_str).unwrap_or("world");
    println!("Hello, {name}!");
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_metadata_is_present() {
        assert!(!env!("CARGO_PKG_NAME").is_empty());
    }
}
