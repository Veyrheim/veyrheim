//! Re-runs Cargo compilation whenever files or folders are added/removed in `src/` so
//! `veyrheim::discover_modules!()` stays in sync automatically.

fn main() {
    println!("cargo:rerun-if-changed=src");
}
