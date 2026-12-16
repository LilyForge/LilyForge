// SPDX-License-Identifier: MIT OR Apache-2.0

//! The shared context every subcommand receives.

use anyhow::{Context as _, Result};
use camino::{Utf8Path, Utf8PathBuf};

/// Everything a subcommand needs that is not its own arguments.
#[derive(Debug, Clone)]
pub(crate) struct Context {
    workspace_root: Utf8PathBuf,
    verbosity: u8,
}

impl Context {
    /// Build a context, locating the workspace root.
    ///
    /// The root is derived from `CARGO_MANIFEST_DIR`, which `cargo` sets to `xtask/` when it
    /// compiles this binary, and which is therefore baked in at build time. It is deliberately
    /// **not** derived from the current working directory: `cargo xtask` must behave the same way
    /// whether it is run from the repository root or from three levels down inside `crates/`.
    ///
    /// # Errors
    ///
    /// Fails if the manifest directory is not valid UTF-8, if it has no parent, or if that parent
    /// does not contain the workspace manifest — all of which mean the binary has been moved out
    /// of the tree it was built for.
    pub(crate) fn discover(verbosity: u8) -> Result<Self> {
        let manifest_dir = Utf8Path::new(env!("CARGO_MANIFEST_DIR"));
        let workspace_root = workspace_root_of(manifest_dir)?;
        Ok(Self {
            workspace_root,
            verbosity,
        })
    }

    /// The absolute path of the workspace root — the directory holding the virtual manifest.
    pub(crate) fn workspace_root(&self) -> &Utf8Path {
        &self.workspace_root
    }

    /// Resolve a path relative to the workspace root.
    pub(crate) fn path(&self, relative: impl AsRef<Utf8Path>) -> Utf8PathBuf {
        self.workspace_root.join(relative)
    }

    /// Whether executed command lines should be echoed before they run.
    pub(crate) fn is_verbose(&self) -> bool {
        self.verbosity > 0
    }
}

/// Derive the workspace root from `xtask`'s own manifest directory.
///
/// Split out from [`Context::discover`] so that it can be tested against a directory that is not
/// this repository.
///
/// # Errors
///
/// Fails if `manifest_dir` has no parent, or if that parent holds no `Cargo.toml`.
fn workspace_root_of(manifest_dir: &Utf8Path) -> Result<Utf8PathBuf> {
    let root = manifest_dir
        .parent()
        .with_context(|| {
            format!("`{manifest_dir}` has no parent directory to use as the workspace root")
        })?
        .to_path_buf();

    let manifest = root.join("Cargo.toml");
    anyhow::ensure!(
        manifest.is_file(),
        "expected the workspace manifest at `{manifest}`, but no such file exists; \
         the xtask binary appears to have been moved out of the workspace it was built for"
    );

    Ok(root)
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code, and this is the
    // mechanism the workspace uses to allow them: an inner attribute on the `#[cfg(test)]` module,
    // never a crate-wide relaxation.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// The root is a property of where the binary was built, not of where it is run.
    ///
    /// The two probes run in one test rather than two so that the working-directory change cannot
    /// interleave with another test in this binary; no other test here touches the process-wide
    /// current directory.
    #[test]
    fn workspace_root_is_independent_of_the_current_directory() {
        let original = std::env::current_dir().unwrap();

        let from_root = Context::discover(0).unwrap();
        assert!(from_root.path("Cargo.toml").is_file());
        assert!(from_root.path("layers.toml").is_file());

        let elsewhere = tempfile::tempdir().unwrap();
        std::env::set_current_dir(elsewhere.path()).unwrap();
        let from_elsewhere = Context::discover(0);
        std::env::set_current_dir(&original).unwrap();

        assert_eq!(
            from_root.workspace_root(),
            from_elsewhere.unwrap().workspace_root()
        );
    }

    #[test]
    fn a_directory_without_a_manifest_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let nested = Utf8PathBuf::from_path_buf(temp.path().join("xtask")).unwrap();
        std::fs::create_dir(&nested).unwrap();

        let error = workspace_root_of(&nested).unwrap_err().to_string();
        assert!(
            error.contains("expected the workspace manifest at"),
            "unexpected message: {error}"
        );
    }
}
