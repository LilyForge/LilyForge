// SPDX-License-Identifier: GPL-3.0-or-later

//! The context every command is handed: configuration, output, cancellation, and — lazily — the
//! toolchain registry.
//!
//! # Lazy is the point
//!
//! `lilyforge --help` has a 50 ms budget, and discovery costs two process spawns per candidate. So
//! **nothing here does any work until a command asks for it.** [`Context::registry`] is the only
//! thing that discovers, and it is called by exactly the commands that need a toolchain.
//!
//! The same reasoning governs the order in `main`: `clap` parses first, and configuration and
//! logging are set up only once parsing has established that a command is going to run. A `--help`
//! that had already read three configuration files and installed a subscriber would be a `--help`
//! that spends most of its time on work it throws away.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use lilycore::cancel::CancellationToken;
use lilycore::config::{
    self, ConfigDirs, ConfigFile, ConfigLayer, ConfigSources, CoreConfig, Resolution,
};
use lilycore::vfs::{CaseSensitivity, FileSystem as _, OsFileSystem, Vfs, VfsPath};
use lilytool::{DiscoveryOptions, ToolchainRegistry};

use crate::output::Output;

/// One configuration file the run considered.
#[derive(Debug, Clone)]
pub(crate) struct ConsideredFile {
    /// Which layer it supplies.
    pub(crate) layer: ConfigLayer,
    /// Where it is.
    pub(crate) path: VfsPath,
    /// Whether it is there. A file that is not is a normal outcome, not an error.
    pub(crate) exists: bool,
}

/// Everything a command needs, and nothing it has to construct for itself.
#[derive(Debug)]
pub(crate) struct Context {
    /// Cancelled by the signal handler; passed to every long-running operation (contract AC-3).
    pub(crate) token: CancellationToken,
    /// Where the answer goes.
    pub(crate) output: Output,
    /// The resolved configuration, with the layer each setting came from.
    ///
    /// [`CoreConfig`] — the log level, the watcher, the position encoding — because that is what
    /// this binary's own infrastructure reads. What a *user* sees when they run
    /// `lilyforge config show` is [`Context::workbench`], which is the same files resolved into the
    /// whole workbench settings type, so the CLI and the IDE report the same settings.
    pub(crate) config: Resolution<CoreConfig>,
    /// The same configuration files, resolved into the settings type the IDE shows.
    pub(crate) workbench: Resolution<lilybridge::config::WorkbenchConfig>,
    /// The platform directories.
    pub(crate) dirs: ConfigDirs,
    /// Every configuration file the run looked at, in ascending precedence.
    pub(crate) files: Vec<ConsideredFile>,
    /// The `--lilypond` override, if one was given.
    pub(crate) explicit_lilypond: Option<VfsPath>,
    /// `None` until a command asks for it.
    registry: Option<ToolchainRegistry>,
}

impl Context {
    /// Resolve the configuration and build the context.
    ///
    /// Reads at most three files, none of which need exist. **Blocks** on those reads.
    ///
    /// # Errors
    ///
    /// If the platform directories cannot be determined — in practice, if there is no home
    /// directory and no `LILYFORGE_CONFIG_DIR` — because every path below depends on them, and
    /// guessing one would put the user's configuration somewhere they will never find it.
    pub(crate) fn new(
        token: CancellationToken,
        output: Output,
        explicit_config: Option<&VfsPath>,
        explicit_lilypond: Option<VfsPath>,
        runtime_overrides: &[(String, toml::Value)],
    ) -> Result<Self> {
        let dirs = ConfigDirs::discover()
            .context("cannot determine where LilyForge keeps its configuration on this platform")?;

        let filesystem = OsFileSystem;
        let mut vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let mut sources =
            ConfigSources::new().with_workspace_keys(lilybridge::config::PROJECT_KEYS);
        let mut files = Vec::new();

        // Ascending precedence: the user's, then the workspace's if we are inside one, then
        // whatever `--config` named. A file that does not exist contributes nothing and is not an
        // error — `lilycore::config` is explicit that defaults alone are a valid resolution.
        let mut candidates: Vec<(ConfigLayer, VfsPath)> = Vec::new();
        candidates.push((ConfigLayer::User, dirs.user_config_file()?));
        if let Some(workspace) = workspace_root() {
            if let Ok(path) = config::workspace_config_file(&workspace) {
                candidates.push((ConfigLayer::Workspace, path));
            }
        }
        if let Some(explicit) = explicit_config {
            candidates.push((ConfigLayer::Project, explicit.clone()));
        }

        for (layer, path) in candidates {
            let exists = filesystem.exists(&path);
            if exists {
                let id = vfs.file_id(&path);
                let text = vfs
                    .contents(id)
                    .with_context(|| format!("cannot read the configuration file {path}"))?
                    .to_string();
                sources = sources.with_file(ConfigFile {
                    layer,
                    id,
                    path: path.clone(),
                    text,
                });
            } else if layer == ConfigLayer::Project {
                // A file the user named explicitly and that is not there is a usage problem, not a
                // silently absent optional layer.
                anyhow::bail!("the configuration file {path} does not exist");
            }
            files.push(ConsideredFile {
                layer,
                path,
                exists,
            });
        }

        for (key, value) in runtime_overrides {
            sources = sources.with_override(key, value.clone());
        }

        Ok(Self {
            token,
            output,
            config: config::resolve::<CoreConfig>(&sources),
            workbench: config::resolve::<lilybridge::config::WorkbenchConfig>(&sources),
            dirs,
            files,
            explicit_lilypond,
            registry: None,
        })
    }

    /// The toolchain registry, discovering on first use.
    ///
    /// **Blocks** for as long as discovery takes, and honours the cancellation token
    /// (contracts AC-3 and AC-5). Discovery happens once per process; every call after the first
    /// returns the same registry.
    ///
    /// When `--lilypond` was given, **only** that path is searched. A user who has said which
    /// LilyPond to use does not want a list of the others, and probing them would be work they did
    /// not ask for.
    ///
    /// # Errors
    ///
    /// If discovery itself fails — a broken filesystem, or cancellation. A candidate that turns out
    /// not to be LilyPond is not a failure; it is recorded on the registry as a rejection.
    pub(crate) fn registry(&mut self) -> Result<&ToolchainRegistry> {
        if self.registry.is_none() {
            let options = match &self.explicit_lilypond {
                Some(path) => DiscoveryOptions::only_explicit(vec![path.clone()]),
                None => DiscoveryOptions::default(),
            };

            let mut registry = ToolchainRegistry::new(self.dirs.cache_dir().clone());
            registry
                .discover(&options, &self.token)
                .context("cannot discover LilyPond installations")?;
            self.registry = Some(registry);
        }

        self.registry
            .as_ref()
            .context("the registry was discovered but is not present")
    }

    /// The registry, mutably, for the commands that rebuild it.
    ///
    /// # Errors
    ///
    /// As [`Context::registry`].
    pub(crate) fn registry_mut(&mut self) -> Result<&mut ToolchainRegistry> {
        self.registry()?;
        self.registry
            .as_mut()
            .context("the registry was discovered but is not present")
    }

    /// The registry if discovery has already happened, and `None` if it has not.
    ///
    /// For reporting after the fact — listing the candidates that were refused, say — without
    /// triggering a discovery that the reporting itself did not need.
    #[must_use]
    pub(crate) const fn registry_if_discovered(&self) -> Option<&ToolchainRegistry> {
        self.registry.as_ref()
    }
}

/// The workspace this command was run inside, if any.
///
/// Looks for a `.lilyforge` directory upward from the working directory. This is deliberately the
/// smallest thing that lets a workspace configuration file be found, not a second workspace model:
/// entry points, manifests and `.gitignore` awareness are `lilyproject`'s.
fn workspace_root() -> Option<VfsPath> {
    let current = std::env::current_dir().ok()?;
    let mut directory = VfsPath::new(camino::Utf8PathBuf::from_path_buf(current).ok()?).ok()?;

    loop {
        if directory
            .join(ConfigDirs::WORKSPACE_CONFIG_DIR)
            .is_ok_and(|marker| marker.as_std_path().is_dir())
        {
            return Some(directory);
        }
        directory = directory.parent()?;
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use crate::output::{Output, OutputMode};

    use super::*;

    /// A context rooted in a temporary directory, so that no test depends on the developer's home.
    fn context(root: &tempfile::TempDir) -> Context {
        let path = root.path().to_str().expect("a UTF-8 temporary path");
        // `ConfigDirs::discover` reads these, and `lilycore` provides them precisely so that a test
        // never touches a real configuration directory.
        std::env::set_var(ConfigDirs::CONFIG_DIR_VAR, format!("{path}/config"));
        std::env::set_var(ConfigDirs::CACHE_DIR_VAR, format!("{path}/cache"));
        std::env::set_var(ConfigDirs::DATA_DIR_VAR, format!("{path}/data"));

        Context::new(
            CancellationToken::new(),
            Output::new(OutputMode::Human, true),
            None,
            None,
            &[],
        )
        .expect("the context resolves")
    }

    #[test]
    fn a_context_with_no_configuration_file_anywhere_resolves_to_the_defaults() {
        let root = tempfile::tempdir().unwrap();
        let context = context(&root);

        assert!(context.config.log_level().is_default());
        assert!(context.config.problems().is_empty());
        // The user file was considered and found absent, which is a normal outcome and is reported.
        assert!(context
            .files
            .iter()
            .any(|file| file.layer == ConfigLayer::User && !file.exists));
    }

    #[test]
    fn nothing_is_discovered_until_a_command_asks() {
        let root = tempfile::tempdir().unwrap();
        let context = context(&root);
        // The field is private, so this asserts through the only observable: no cache directory has
        // been created, because discovery is what creates it.
        assert!(!context.dirs.cache_dir().as_std_path().exists());
    }
}
