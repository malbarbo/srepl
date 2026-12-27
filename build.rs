//! Builds WAMR when the feature `wamr` is on.
// A failure here ends the build, with its message.
#![expect(clippy::unwrap_used, reason = "a build script has no session to end")]

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_WAMR").is_some() {
        wamr();
    }
}

/// Builds the source in `WAMR_DIR` as a static library, and links it. The
/// commits that srepl needs are not published, so there is nothing to fetch.
fn wamr() {
    println!("cargo::rerun-if-env-changed=WAMR_DIR");
    println!("cargo::rerun-if-changed=wamr");
    let target = ["ARCH", "OS", "ENV"]
        .map(|part| env::var(format!("CARGO_CFG_TARGET_{part}")).unwrap_or_default());
    assert_eq!(
        target,
        ["x86_64", "linux", "gnu"],
        "the feature wamr only supports x86_64 Linux with glibc"
    );
    let source = env::var("WAMR_DIR")
        .expect("the feature wamr needs WAMR_DIR, the root of the source of WAMR");
    let source = Path::new(&source);
    // cargo runs this script in the root of the package, which may not be
    // where the user wrote the path.
    assert!(
        source.is_absolute(),
        "WAMR_DIR is not absolute: {}",
        source.display()
    );
    for part in [
        "build-scripts",
        "core/config.h",
        "core/iwasm",
        "core/shared",
    ] {
        let part = source.join(part);
        assert!(part.exists(), "there is no {}", part.display());
        println!("cargo::rerun-if-changed={}", part.display());
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("wamr");
    run(Command::new("cmake")
        .args(["-S", "wamr", "-B"])
        .arg(&out)
        .arg(format!("-DWAMR_ROOT_DIR={}", source.display()))
        // Also in a debug build of srepl, where a debug interpreter would be
        // too slow for the tests.
        .arg("-DCMAKE_BUILD_TYPE=Release")
        .arg("-DCMAKE_POSITION_INDEPENDENT_CODE=ON"));
    run(Command::new("cmake")
        .arg("--build")
        .arg(&out)
        .args(["--parallel", &env::var("NUM_JOBS").unwrap()]));
    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static=wamr");
}

fn run(command: &mut Command) {
    match command.status() {
        Ok(status) => assert!(status.success(), "{command:?}: {status}"),
        Err(error) => panic!("{command:?}: {error}"),
    }
}
