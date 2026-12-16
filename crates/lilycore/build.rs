// SPDX-License-Identifier: MIT OR Apache-2.0

//! Hands the two facts only a build script can see to [`lilycore::build_info`].

#![allow(
    clippy::print_stdout,
    reason = "standard output is how a build script talks to cargo"
)]

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for (source, name) in [
        ("TARGET", "LILYCORE_BUILD_TARGET"),
        ("PROFILE", "LILYCORE_BUILD_PROFILE"),
    ] {
        let value = std::env::var(source).unwrap_or_else(|_| "unknown".to_owned());
        println!("cargo:rustc-env={name}={value}");
    }
}
