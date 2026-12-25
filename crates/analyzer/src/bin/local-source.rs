#[cfg(unix)]
#[path = "local_source/mod.rs"]
mod local_source;

fn main() {
    #[cfg(unix)]
    if let Err(error) = local_source::run() {
        eprintln!("Local source helper: {error}");
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    {
        eprintln!("Local source helper is supported on Unix only.");
        std::process::exit(1);
    }
}
