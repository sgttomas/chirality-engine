//! Says when this crate is built as a release: by Cargo's release profile or
//! one that inherits from it, whatever that build's debug assertions are set
//! to. The `testkit` feature is refused in such a build (`src/lib.rs`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(adapters_release)");
    // Cargo gives `debug` for the dev profile and those that inherit from it, and `release` for the rest.
    if !std::env::var("PROFILE").is_ok_and(|profile| profile == "debug") {
        println!("cargo:rustc-cfg=adapters_release");
    }
}
