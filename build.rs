//! Builds WAMR when the feature `wamr` is on.

#[cfg(feature = "wamr")]
#[path = "wamr/build.rs"]
mod wamr;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(feature = "wamr")]
    wamr::build();
}
