//! Banc capture sans `wgc` (GDI). Construire avec `--no-default-features`.

fn main() {
    if cfg!(feature = "wgc") {
        eprintln!("error: capture_gdi must be built with --no-default-features");
        std::process::exit(2);
    }
    novashot_windows::run_capture_bench("gdi");
}
