//! The test double never reaches a release build. Cargo checks this crate as
//! it builds a release: with the double's feature off, with it on, and with
//! it on and the release profile's debug assertions switched on too.

use std::path::Path;
use std::process::{Command, Output};

/// `cargo check --release` of this crate with `features`, the release
/// profile's debug assertions as given, in a build folder of this test's own.
fn release_check(features: Option<&str>, debug_assertions: bool) -> Output {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut check = Command::new(cargo);
    check.args(["check", "--release", "--locked", "--offline", "--manifest-path"]).arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"));
    if let Some(features) = features {
        check.args(["--features", features]);
    }
    // Cargo's own release build: nothing of how this test was compiled is carried into it.
    for setting in ["RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS", "LLVM_PROFILE_FILE"] {
        check.env_remove(setting);
    }
    check.env("CARGO_TARGET_DIR", Path::new(env!("CARGO_TARGET_TMPDIR")).join("release-guard"));
    check.env("CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS", debug_assertions.to_string());
    check.output().expect("cargo runs")
}

fn refused(check: &Output) -> bool {
    !check.status.success() && String::from_utf8_lossy(&check.stderr).contains("never for a release build")
}

#[test]
fn a_release_build_refuses_the_test_double_whatever_its_debug_assertions() {
    let without = release_check(None, false);
    assert!(without.status.success(), "a release build without the double: {}", String::from_utf8_lossy(&without.stderr));
    let with = release_check(Some("test-double"), false);
    assert!(refused(&with), "a release build with the double: {}", String::from_utf8_lossy(&with.stderr));
    let asserting = release_check(Some("test-double"), true);
    assert!(refused(&asserting), "a release build with the double and debug assertions on: {}", String::from_utf8_lossy(&asserting.stderr));
    let asserting_without = release_check(None, true);
    assert!(asserting_without.status.success(), "debug assertions alone refuse nothing: {}", String::from_utf8_lossy(&asserting_without.stderr));
}
