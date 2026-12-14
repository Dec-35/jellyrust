fn main() {
    // Error reports (src/report.rs). The DSN stays out of the repository: it
    // comes from the environment or from `.sentry-dsn` at its root (ignored by
    // git; CI writes it for releases).
    const FILE: &str = "../.sentry-dsn";
    println!("cargo:rerun-if-env-changed=JELLYRUST_SENTRY_DSN");
    println!("cargo:rerun-if-changed={FILE}");
    let dsn = std::env::var("JELLYRUST_SENTRY_DSN").ok().or_else(|| std::fs::read_to_string(FILE).ok()).unwrap_or_default();
    println!("cargo:rustc-env=JELLYRUST_BUILT_IN_DSN={}", dsn.trim());
    tauri_build::build()
}
