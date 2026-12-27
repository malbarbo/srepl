//! Builds WAMR for the target of srepl.
// A failure here ends the build, with its message.
#![expect(clippy::unwrap_used, reason = "a build script has no session to end")]

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Builds the source in `WAMR_DIR` as a static library, and links it. The
/// commits that srepl needs are not published, so there is nothing to fetch.
pub fn build() {
    println!("cargo::rerun-if-env-changed=WAMR_DIR");
    println!("cargo::rerun-if-changed=wamr");
    // cmake reads it.
    println!("cargo::rerun-if-env-changed=CMAKE_GENERATOR");
    let target = env::var("TARGET").unwrap();
    let [arch, os] = ["ARCH", "OS"].map(|part| env::var(format!("CARGO_CFG_TARGET_{part}")));
    let (arch, os) = (arch.unwrap(), os.unwrap());
    let wamr_target = match (arch.as_str(), os.as_str()) {
        ("x86_64", "linux") => "X86_64",
        ("aarch64", "linux") => "AARCH64",
        _ => {
            panic!("the feature wamr only supports Linux on x86_64 and aarch64, and not {target}")
        }
    };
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
    // The flags that the user gives, in `CC` and `CFLAGS`, and no default ones,
    // which are for the profile of srepl. cmake has its own.
    let compiler = cc::Build::new().no_default_flags(true).get_compiler();
    let command = compiler.to_command();
    let flags: Vec<&str> = command
        .get_args()
        // With a wrapper, such as ccache, the compiler is its argument.
        .filter(|arg| *arg != compiler.path())
        .map(|arg| arg.to_str().expect("a flag of the C compiler is text"))
        .collect();
    let flags = flags.join(" ");
    let mut configure = Command::new("cmake");
    configure
        .args(["-S", "wamr", "-B"])
        .arg(&out)
        .arg(format!("-DWAMR_ROOT_DIR={}", source.display()))
        // Also in a debug build of srepl, where a debug interpreter would be
        // too slow for the tests.
        .arg("-DCMAKE_BUILD_TYPE=Release")
        .arg("-DCMAKE_POSITION_INDEPENDENT_CODE=ON")
        .arg("-DWAMR_BUILD_PLATFORM=linux")
        .arg(format!("-DWAMR_BUILD_TARGET={wamr_target}"))
        .arg(format!("-DCMAKE_C_COMPILER={}", compiler.path().display()))
        .arg(format!("-DCMAKE_C_FLAGS={flags}"))
        .arg(format!("-DCMAKE_ASM_FLAGS={flags}"));
    if target != env::var("HOST").unwrap() {
        configure
            .arg("-DCMAKE_SYSTEM_NAME=Linux")
            // WAMR is a library, so the compiler does not have to link a program.
            .arg("-DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY")
            .arg(format!("-DCMAKE_SYSTEM_PROCESSOR={arch}"));
        // One clang builds for every target.
        if compiler.is_like_clang() {
            configure
                .arg(format!("-DCMAKE_C_COMPILER_TARGET={target}"))
                .arg(format!("-DCMAKE_ASM_COMPILER_TARGET={target}"));
        }
    }
    run(&mut configure);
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
