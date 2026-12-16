// SPDX-License-Identifier: MIT OR Apache-2.0

//! Installations the **user** told LilyForge about, and the names they gave them.
//!
//! # Why this is not the capability cache
//!
//! [`CapabilityCache`](crate::cache::CapabilityCache) remembers what probing a binary *found*; it
//! is derived data, keyed by fingerprint, and deleting it costs a re-probe and nothing else. This
//! module holds the opposite kind of fact: a decision a person made — "this installation, under
//! this name, is one of mine" — which nothing can re-derive. Losing it loses user intent, so it
//! lives in the configuration directory, is versioned, and is written atomically.
//!
//! # Registering is not installing, and forgetting is not uninstalling
//!
//! A registration is a *reference*. [`Registrations::register`] never copies, downloads or modifies
//! software, and [`Registrations::forget`] never deletes any. That is a contract of the whole
//! toolchain surface, and this is the module where it would be easiest to break by accident, so it
//! is stated here.
//!
//! # Canonicalisation
//!
//! [`ToolchainDiscovery::candidates`](crate::discovery::ToolchainDiscovery::candidates)
//! deduplicates by canonical path, but
//! [`ToolchainRegistry::insert_all`](crate::registry::ToolchainRegistry::insert_all) used to
//! deduplicate only by the literal binary string — so registering `/usr/local/bin/lilypond`, a
//! symlink to an installation already discovered at `/opt/homebrew/Cellar/…/lilypond`, would have
//! presented one installation as two unrelated ones. Every path entering this module is
//! canonicalised by [`canonical_binary`] first, and
//! [`Registrations::register`] answers [`RegistrationOutcome::AlreadyKnown`] when it lands on an
//! identity that is already there rather than adding a second row for it.

use lilycore::vfs::VfsPath;

use crate::error::{CacheProblem, Result, ToolError};

/// The file name registrations live under, inside the platform configuration directory.
pub const REGISTRATIONS_FILE_NAME: &str = "toolchains.json";

/// The document format this module writes.
///
/// Bumped when the *meaning* of a field changes, never when one is added: an unknown field is
/// ignored on read and a missing one takes its default, so an additive change is readable by an
/// older LilyForge and needs no migration. A version this build does not understand is refused
/// rather than reinterpreted — see [`RegistrationStore::load`].
pub const REGISTRATIONS_FORMAT_VERSION: u32 = 1;

/// The canonical form of a binary path: symlinks resolved where the real filesystem can resolve
/// them, the path itself where it cannot.
///
/// The one function every entry point into this module and into
/// [`ToolchainRegistry`](crate::registry::ToolchainRegistry) routes through, so that "the same
/// installation" means one thing everywhere. Against an in-memory filesystem it is the identity,
/// which is correct: there are no links to resolve.
#[must_use]
pub fn canonical_binary(path: &VfsPath) -> VfsPath {
    lilycore::vfs::resolve_symlinks(path).unwrap_or_else(|_| path.clone())
}

/// One installation the user registered by hand, and the name they gave it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainRegistration {
    /// The canonical executable path. See [`canonical_binary`].
    pub binary: String,
    /// Exactly what the user typed or picked, kept so that a report can say "you registered
    /// `/usr/local/bin/lilypond`, which is `/opt/homebrew/…`" rather than silently substituting.
    pub as_registered: String,
    /// The user's own name for it. `None` until they give one; never invented.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// When it was registered, in milliseconds since the Unix epoch.
    pub added_at_unix_ms: u64,
}

/// What [`Registrations::register`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationOutcome {
    /// A new registration was added.
    Added,
    /// This canonical identity was already registered; the existing row is returned unchanged
    /// except for a label the caller supplied.
    AlreadyKnown {
        /// What the user originally typed for this identity.
        as_registered: String,
    },
}

/// Every manual registration, as one document.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Registrations {
    /// See [`REGISTRATIONS_FORMAT_VERSION`].
    #[serde(default = "default_version")]
    pub version: u32,
    /// The registrations, in the order they were added.
    #[serde(default)]
    pub entries: Vec<ToolchainRegistration>,
}

const fn default_version() -> u32 {
    REGISTRATIONS_FORMAT_VERSION
}

impl Registrations {
    /// An empty set at the current format version.
    #[must_use]
    pub fn new() -> Self {
        Self {
            version: REGISTRATIONS_FORMAT_VERSION,
            entries: Vec::new(),
        }
    }

    /// Register `path`, optionally under `label`.
    ///
    /// Canonicalises first, so an alias or symlink of an already-registered installation is
    /// recognised as the same one rather than added twice. A `label` supplied alongside an
    /// already-known identity is applied — relabelling is the one thing registering an existing
    /// installation is allowed to change.
    ///
    /// Registers a *reference*. Nothing is installed, copied or executed here.
    pub fn register(&mut self, path: &VfsPath, label: Option<String>) -> RegistrationOutcome {
        let canonical = canonical_binary(path);
        let canonical_text = canonical.as_str().to_owned();

        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|entry| entry.binary == canonical_text)
        {
            if label.is_some() {
                existing.label = label;
            }
            return RegistrationOutcome::AlreadyKnown {
                as_registered: existing.as_registered.clone(),
            };
        }

        self.entries.push(ToolchainRegistration {
            binary: canonical_text,
            as_registered: path.as_str().to_owned(),
            label,
            added_at_unix_ms: now_unix_ms(),
        });
        RegistrationOutcome::Added
    }

    /// Drop the registration for `path`, if there is one. Returns whether there was.
    ///
    /// **Never touches the software on disk.** Forgetting is forgetting.
    pub fn forget(&mut self, path: &VfsPath) -> bool {
        let canonical = canonical_binary(path);
        let before = self.entries.len();
        self.entries
            .retain(|entry| !refers_to(entry, path, &canonical));
        self.entries.len() != before
    }

    /// Set (or, with `None`, clear) the label for `path`. Returns whether a registration matched.
    pub fn set_label(&mut self, path: &VfsPath, label: Option<String>) -> bool {
        let canonical = canonical_binary(path);
        match self
            .entries
            .iter_mut()
            .find(|entry| refers_to(entry, path, &canonical))
        {
            Some(entry) => {
                entry.label = label;
                true
            }
            None => false,
        }
    }

    /// The user's name for `path`, if they gave one.
    #[must_use]
    pub fn label_of(&self, path: &VfsPath) -> Option<&str> {
        let canonical = canonical_binary(path);
        self.entries
            .iter()
            .find(|entry| refers_to(entry, path, &canonical))
            .and_then(|entry| entry.label.as_deref())
    }

    /// Whether `path` is one of these.
    #[must_use]
    pub fn contains(&self, path: &VfsPath) -> bool {
        let canonical = canonical_binary(path);
        self.entries
            .iter()
            .any(|entry| refers_to(entry, path, &canonical))
    }

    /// Every registered path, for
    /// [`DiscoveryOptions::explicit`](crate::discovery::DiscoveryOptions::explicit).
    ///
    /// A registration that no longer parses as a path is skipped rather than failing the whole
    /// set: the document may have been hand-edited, and one bad row must not cost the user their
    /// other installations.
    #[must_use]
    pub fn paths(&self) -> Vec<VfsPath> {
        self.entries
            .iter()
            .filter_map(|entry| VfsPath::new(&entry.binary).ok())
            .collect()
    }
}

/// Whether `entry` names the installation `path` refers to, given `path`'s canonical form.
///
/// # Two identities, not one
///
/// [`Registrations::register`] deduplicates on the canonical binary — an installation's identity is
/// its canonical path, and that rule is right. Matching *only* on it is right while the
/// installation is there and wrong the moment it is not: [`canonical_binary`] resolves symlinks
/// through the real filesystem, so a binary that has been deleted, moved or unmounted canonicalises
/// to itself and no longer equals the form recorded when it was registered. Every lookup then
/// missed, which made a registration whose installation had gone away impossible to relabel and
/// impossible to **forget** — precisely the case where forgetting is what the user wants, and
/// precisely the state an unresolved binding is reported to make visible rather than to strand.
///
/// So a registration is also matched by the path the user actually typed, which
/// [`ToolchainRegistration::as_registered`] already records for the report it writes. Found by
/// `an_installation_that_has_moved_stays_registered_until_the_user_forgets_it`.
fn refers_to(entry: &ToolchainRegistration, path: &VfsPath, canonical: &VfsPath) -> bool {
    entry.binary == canonical.as_str() || entry.as_registered == path.as_str()
}

/// Where registrations are stored, and the reading and writing of them.
#[derive(Debug, Clone)]
pub struct RegistrationStore {
    file: VfsPath,
}

impl RegistrationStore {
    /// A store at exactly `file`.
    #[must_use]
    pub const fn at(file: VfsPath) -> Self {
        Self { file }
    }

    /// The store inside a platform configuration directory.
    ///
    /// # Errors
    ///
    /// [`ToolError::Core`] if the path cannot be formed.
    pub fn under(config_dir: &VfsPath) -> Result<Self> {
        Ok(Self::at(config_dir.join(REGISTRATIONS_FILE_NAME)?))
    }

    /// The document's path.
    #[must_use]
    pub const fn path(&self) -> &VfsPath {
        &self.file
    }

    /// Read the registrations.
    ///
    /// **Blocks** on filesystem I/O. A missing file is an empty set, not an error — a machine
    /// where nobody has registered anything is the ordinary machine.
    ///
    /// # Errors
    ///
    /// [`ToolError::Cache`] with [`CacheProblem::Malformed`] if the file exists and is not this
    /// document, or names a format version this build does not understand. Refused rather than
    /// reinterpreted, and never rewritten: the caller can quarantine it, and the user's own text
    /// is still on disk to recover.
    pub fn load(&self) -> Result<Registrations> {
        let Ok(text) = std::fs::read_to_string(self.file.as_std_path()) else {
            return Ok(Registrations::new());
        };
        let document: Registrations =
            serde_json::from_str(&text).map_err(|_error| ToolError::Cache {
                path: self.file.clone(),
                reason: CacheProblem::Malformed,
            })?;
        if document.version > REGISTRATIONS_FORMAT_VERSION {
            return Err(ToolError::Cache {
                path: self.file.clone(),
                reason: CacheProblem::Malformed,
            });
        }
        Ok(document)
    }

    /// Write the registrations, atomically.
    ///
    /// **Blocks** on filesystem I/O.
    ///
    /// # Errors
    ///
    /// [`ToolError::Cache`] with [`CacheProblem::NotWritable`] if the document cannot be rendered
    /// or the file cannot be replaced.
    pub fn save(&self, registrations: &Registrations) -> Result<()> {
        let mut document = registrations.clone();
        document.version = REGISTRATIONS_FORMAT_VERSION;
        let text = serde_json::to_string_pretty(&document).map_err(|_error| ToolError::Cache {
            path: self.file.clone(),
            reason: CacheProblem::NotWritable,
        })?;
        lilycore::config::write_atomic(&self.file, &text).map_err(|_error| ToolError::Cache {
            path: self.file.clone(),
            reason: CacheProblem::NotWritable,
        })
    }
}

/// Milliseconds since the Unix epoch, or `0` if the clock is before it — the same convention
/// [`Capabilities`](crate::capability::Capabilities) already uses for `probed_at_unix_ms`, rather
/// than a second timestamp representation in one crate.
fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| u64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).unwrap()
    }

    #[test]
    fn registering_a_new_installation_adds_it() {
        let mut registrations = Registrations::new();
        let outcome = registrations.register(&path("/opt/lily/bin/lilypond"), None);
        assert_eq!(outcome, RegistrationOutcome::Added);
        assert_eq!(registrations.entries.len(), 1);
        assert!(registrations.contains(&path("/opt/lily/bin/lilypond")));
    }

    #[test]
    fn registering_the_same_identity_twice_never_produces_two_rows() {
        let mut registrations = Registrations::new();
        registrations.register(&path("/opt/lily/bin/lilypond"), Some("mine".to_owned()));
        let outcome = registrations.register(&path("/opt/lily/bin/lilypond"), None);
        assert!(matches!(outcome, RegistrationOutcome::AlreadyKnown { .. }));
        assert_eq!(registrations.entries.len(), 1);
        // A second registration with no label does not erase the one that is there.
        assert_eq!(
            registrations.label_of(&path("/opt/lily/bin/lilypond")),
            Some("mine")
        );
    }

    #[test]
    fn re_registering_with_a_label_relabels_rather_than_duplicating() {
        let mut registrations = Registrations::new();
        registrations.register(&path("/opt/lily/bin/lilypond"), None);
        registrations.register(&path("/opt/lily/bin/lilypond"), Some("2.26".to_owned()));
        assert_eq!(registrations.entries.len(), 1);
        assert_eq!(
            registrations.label_of(&path("/opt/lily/bin/lilypond")),
            Some("2.26")
        );
    }

    #[test]
    fn forgetting_removes_the_registration_and_reports_whether_there_was_one() {
        let mut registrations = Registrations::new();
        registrations.register(&path("/opt/lily/bin/lilypond"), None);
        assert!(registrations.forget(&path("/opt/lily/bin/lilypond")));
        assert!(!registrations.forget(&path("/opt/lily/bin/lilypond")));
        assert!(registrations.entries.is_empty());
    }

    /// Identity is the **canonical** binary, so a symlink pointing at an installation the user
    /// already registered is recognised as that installation rather than added a second time —
    /// while `as_registered` still records what they actually typed, so a report can say "you
    /// registered `/usr/local/bin/lilypond`, which is `…`" instead of silently substituting a path
    /// they never wrote.
    ///
    /// A real symlink on a real filesystem, because `canonical_binary` resolves through the
    /// filesystem: a fake would only test the code path, not the behaviour.
    #[cfg(unix)]
    #[test]
    fn a_symlink_to_a_registered_installation_is_the_same_installation() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let root = directory.path();
        std::fs::create_dir_all(root.join("opt/lily/bin")).expect("the real directory");
        let real = root.join("opt/lily/bin/lilypond");
        std::fs::write(&real, "#!/bin/sh\n").expect("the real binary");
        let alias = root.join("alias-lilypond");
        std::os::unix::fs::symlink(&real, &alias).expect("the symlink");

        let real_path = VfsPath::new(real.to_str().expect("utf8")).expect("absolute");
        let alias_path = VfsPath::new(alias.to_str().expect("utf8")).expect("absolute");

        let mut registrations = Registrations::new();
        assert_eq!(
            registrations.register(&real_path, Some("system".to_owned())),
            RegistrationOutcome::Added
        );
        // The alias resolves to the same canonical binary, so this is not a second installation.
        assert!(
            matches!(
                registrations.register(&alias_path, None),
                RegistrationOutcome::AlreadyKnown { .. }
            ),
            "an alias of a known installation is recognised, not duplicated: {:?}",
            registrations.entries
        );
        assert_eq!(registrations.entries.len(), 1);
        // And the label the user gave the first registration is not lost by the second attempt.
        assert_eq!(registrations.label_of(&real_path), Some("system"));
        // Asking about the alias finds it, because identity is the canonical path.
        assert!(registrations.contains(&alias_path));
    }

    /// A registration is a statement the **user** made, not a probe result — so an installation
    /// that has since moved or been uninstalled stays registered and stays listed. Forgetting it is
    /// the user's decision; silently dropping it would lose the label they gave it and leave them
    /// with no way to see why a binding stopped resolving — the distinction between "you have no
    /// LilyPond" and "the one you pinned is not there any more".
    #[test]
    fn an_installation_that_has_moved_stays_registered_until_the_user_forgets_it() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let binary = directory.path().join("lilypond");
        std::fs::write(&binary, "#!/bin/sh\n").expect("the binary");
        let registered = VfsPath::new(binary.to_str().expect("utf8")).expect("absolute");

        let mut registrations = Registrations::new();
        registrations.register(&registered, Some("the one I built".to_owned()));

        std::fs::remove_file(&binary).expect("the installation moves away");

        assert_eq!(registrations.entries.len(), 1, "still listed");
        assert_eq!(
            registrations.label_of(&registered),
            Some("the one I built"),
            "and the user's own name for it survives"
        );
        assert!(
            registrations.contains(&registered),
            "and it is still findable by the path the user gave"
        );
        assert!(
            registrations.forget(&registered),
            "the user can still remove it — which is the whole point of a registration outliving \
             its binary"
        );
        assert!(registrations.entries.is_empty());
    }

    /// A path with spaces and non-ASCII in it round-trips through the store unchanged — the same
    /// property `discovery.rs` checks for enumeration, checked here for persistence, since JSON
    /// escaping is the other place an encoding assumption could hide.
    #[test]
    fn a_unicode_path_round_trips_through_the_store() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let binary = "/Users/José/LilyPond 2.24/bin/lilypond";

        let mut registrations = Registrations::new();
        registrations.register(&path(binary), Some("José's build".to_owned()));
        let store = RegistrationStore::under(
            &VfsPath::new(directory.path().to_str().expect("utf8")).expect("absolute"),
        )
        .expect("the store resolves");
        store.save(&registrations).expect("the store writes");

        let read_back = store.load().expect("the store reads");
        assert_eq!(read_back.entries.len(), 1);
        assert_eq!(read_back.entries[0].as_registered, binary);
        assert_eq!(read_back.label_of(&path(binary)), Some("José's build"));
    }

    #[test]
    fn a_missing_document_reads_as_an_empty_set() {
        let dir = tempfile::tempdir().unwrap();
        let store = RegistrationStore::at(
            path(dir.path().to_str().unwrap())
                .join("nothing-here.json")
                .unwrap(),
        );
        assert!(store.load().unwrap().entries.is_empty());
    }

    #[test]
    fn registrations_round_trip_through_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = RegistrationStore::under(&path(dir.path().to_str().unwrap())).unwrap();

        let mut registrations = Registrations::new();
        registrations.register(&path("/opt/lily/bin/lilypond"), Some("stable".to_owned()));
        store.save(&registrations).unwrap();

        let read_back = store.load().unwrap();
        assert_eq!(read_back.entries.len(), 1);
        assert_eq!(
            read_back.label_of(&path("/opt/lily/bin/lilypond")),
            Some("stable")
        );
        assert_eq!(read_back.version, REGISTRATIONS_FORMAT_VERSION);
    }

    #[test]
    fn a_document_from_a_future_format_is_refused_not_reinterpreted() {
        let dir = tempfile::tempdir().unwrap();
        let store = RegistrationStore::under(&path(dir.path().to_str().unwrap())).unwrap();
        std::fs::write(
            store.path().as_std_path(),
            r#"{"version": 99, "entries": []}"#,
        )
        .unwrap();
        let error = store.load().unwrap_err();
        assert!(matches!(
            error,
            ToolError::Cache {
                reason: CacheProblem::Malformed,
                ..
            }
        ));
        // The user's own file is still there to recover.
        assert!(store.path().as_std_path().exists());
    }

    #[test]
    fn a_malformed_document_is_refused_rather_than_silently_emptied() {
        let dir = tempfile::tempdir().unwrap();
        let store = RegistrationStore::under(&path(dir.path().to_str().unwrap())).unwrap();
        std::fs::write(store.path().as_std_path(), "not json at all").unwrap();
        assert!(store.load().is_err());
    }
}
