// SPDX-License-Identifier: MIT OR Apache-2.0

//! **What am I building, and what am I looking at?** — the build-target model.
//!
//! # Why a target is not an entry point
//!
//! An [`EntryPoint`] is a *file that can be compiled*. A target is a *thing a user asks for*: this
//! entry point, under this profile, with this toolchain binding, producing this kind of output. A
//! project with one full score and four parts, each buildable in `draft` and `print`, has five
//! entry points and ten targets, and a user switching between "the violin part, draft" and "the
//! full score, print" is switching targets, not files.
//!
//! Without a name for that object, only the default entry point could be built, entry-point names
//! never reached the screen, and the preview showed whichever build finished most recently
//! regardless of which target it belonged to.
//!
//! # Why this is not a second identity
//!
//! [`BuildTargetId`] composes identities that already exist — the project root, the entry point's
//! project-relative path, the profile name — rather than minting a new opaque id. Three
//! consequences, all of them the point:
//!
//! - it is **stable across restarts**, because every component is, so a session can persist "the
//!   target the user was looking at" and mean the same thing tomorrow;
//! - it is **stable across a rescan or a file-tree reordering**, because it names a path rather
//!   than a [`ProjectFileId`], which is an interning-order artefact;
//! - it **round-trips through text**, so it can be a session key, a persisted preview slot, a
//!   command argument and a CLI argument without a lookup table.
//!
//! It deliberately does **not** include the resolved toolchain: two builds of the same target with
//! two different LilyPond installations are the same target, built twice. The toolchain *binding* is part of
//! [`BuildTarget`] — what was asked for — while the resolved identity belongs to the build outcome.
//!
//! `lilybuild::scheduler::BuildTarget` is a different, narrower thing with a similar name: the
//! coarsest identity two *scheduler requests* can share, keyed by `ProjectFileId` because it never
//! outlives one process. This type is the user-facing, persistable one; they agree on
//! (project, entry, profile) by construction.

use camino::Utf8PathBuf;
use lilycore::vfs::VfsPath;

use crate::manifest::TargetRole;
use crate::model::{EntryPoint, EntryPointOrigin, Project, ProjectFileId};

/// The name a profile takes when nothing declares one.
pub const DEFAULT_PROFILE: &str = "default";

/// The built-in profile names every project has, whatever its manifest says.
///
/// Named here rather than in the frontend because a frontend owning this list is exactly what went
/// wrong once: a four-element array literal in `BuildManagerPanel.tsx` made a manifest's own
/// `[build.profiles.draft]` unreachable from the IDE. The list a user sees is
/// [`available_profiles`], computed from the resolved project.
pub const BUILTIN_PROFILES: [&str; 4] = ["default", "print", "preview", "check"];

/// A target's stable identity: which project, which entry point, which profile.
///
/// The entry point is held as a **project-relative path**, not a [`ProjectFileId`]: an id is
/// interned per scan and means nothing to the next process, and a target needs an identity that
/// survives a restart and an ordinary file-tree reordering.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuildTargetId {
    root: VfsPath,
    entry: Utf8PathBuf,
    profile: String,
}

impl BuildTargetId {
    /// A target id naming `entry` (project-relative) under `profile` inside `root`.
    #[must_use]
    pub fn new(root: VfsPath, entry: impl Into<Utf8PathBuf>, profile: impl Into<String>) -> Self {
        Self {
            root,
            entry: entry.into(),
            profile: profile.into(),
        }
    }

    /// The project root.
    #[must_use]
    pub const fn root(&self) -> &VfsPath {
        &self.root
    }

    /// The entry point's path, relative to the project root.
    #[must_use]
    pub fn entry(&self) -> &Utf8PathBuf {
        &self.entry
    }

    /// The profile name.
    #[must_use]
    pub fn profile(&self) -> &str {
        &self.profile
    }

    /// The entry point's absolute path, or `None` if the relative path cannot be joined onto the
    /// root — which a path escaping the project would be, and which is not a target.
    #[must_use]
    pub fn absolute_entry(&self) -> Option<VfsPath> {
        self.root.join(&self.entry).ok()
    }

    /// A stable, textual form: `<entry>::<profile>`.
    ///
    /// Used as a persistence key — the per-target preview session slot — so it deliberately omits
    /// the project root, which is already the scope of the session file it lives in and would
    /// otherwise make every key change when a project moved.
    ///
    /// `::` separates because it cannot occur in a profile name (which is a TOML bare key) and is
    /// vanishingly unlikely in a path; [`BuildTargetId::parse_key`] splits on the **last**
    /// occurrence, so even a path containing one round-trips.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}::{}", self.entry, self.profile)
    }

    /// The inverse of [`BuildTargetId::key`], against a known project root.
    ///
    /// `None` when `key` has no separator at all — an older session's value, or a hand-edited one.
    /// A caller reading persisted state treats that as "no target recorded" and falls back to the
    /// project's default, which is how an older session migrates.
    #[must_use]
    pub fn parse_key(root: VfsPath, key: &str) -> Option<Self> {
        let (entry, profile) = key.rsplit_once("::")?;
        if entry.is_empty() || profile.is_empty() {
            return None;
        }
        Some(Self::new(root, entry, profile))
    }
}

impl std::fmt::Display for BuildTargetId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.entry, self.profile)
    }
}

/// Why a target cannot be built right now.
///
/// Each variant names the thing to fix, because the software *explains* an unavailable target
/// rather than merely omit it — an omitted target looks like a bug in the project, and a user
/// cannot act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetUnavailable {
    /// The entry point the target names is not a file this project has.
    MissingEntry {
        /// The path that was expected.
        entry: Utf8PathBuf,
    },
    /// The profile is neither built in nor declared by the manifest.
    UnknownProfile {
        /// The profile that was asked for.
        profile: String,
        /// The names that would have worked.
        available: Vec<String>,
    },
    /// The entry point exists but at least one of its `\include`s does not resolve.
    UnresolvedIncludes {
        /// How many.
        count: usize,
    },
}

impl std::fmt::Display for TargetUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingEntry { entry } => {
                write!(f, "`{entry}` is not a file in this project")
            }
            Self::UnknownProfile { profile, available } => write!(
                f,
                "there is no profile named `{profile}`; this project offers {}",
                available.join(", ")
            ),
            Self::UnresolvedIncludes { count } => write!(
                f,
                "{count} `\\include` statement(s) in this target's files do not resolve"
            ),
        }
    }
}

/// One thing a user can build, with everything needed to show it in a list and act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTarget {
    /// Its stable identity.
    pub id: BuildTargetId,
    /// The entry point's display name — the manifest's `name`, or the file's own name when the
    /// entry point was inferred. It is what reaches the screen.
    pub name: String,
    /// Whether the manifest declared this entry point or inference found it.
    pub origin: EntryPointOrigin,
    /// What kind of output it produces, when the manifest says.
    pub role: Option<TargetRole>,
    /// Whether this is the project's default target.
    pub is_default: bool,
    /// Why it cannot be built, when it cannot. Empty means it can.
    pub unavailable: Vec<TargetUnavailable>,
    /// The entry point's id **in the project that produced this target**, for a caller that is
    /// about to build it. Never persisted — see [`BuildTargetId`]'s own documentation.
    pub entry_file: ProjectFileId,
}

impl BuildTarget {
    /// Whether this target can be built as it stands.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.unavailable.is_empty()
    }
}

/// Every profile this project offers: the built-in ones, plus every `[build.profiles.<name>]` the
/// manifest declares, deduplicated, built-ins first and manifest profiles in name order.
///
/// This is the list the Build Manager shows, and it is computed from the resolved project rather
/// than fixed in the frontend.
#[must_use]
pub fn available_profiles(project: &Project) -> Vec<String> {
    let mut profiles: Vec<String> = BUILTIN_PROFILES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    for name in project.manifest().profiles().keys() {
        if !profiles.iter().any(|existing| existing == name) {
            profiles.push(name.clone());
        }
    }
    profiles
}

/// The profile a project builds with when nobody says: the manifest's `default-profile`, or
/// `"default"`.
#[must_use]
pub fn default_profile(project: &Project) -> String {
    project
        .manifest()
        .default_profile()
        .unwrap_or(DEFAULT_PROFILE)
        .to_owned()
}

/// Every target this project offers under its default profile, entry-point order.
///
/// One target per entry point rather than the full entry × profile cross product: a project with
/// five entry points and five profiles has twenty-five combinations, of which the user cares about
/// five plus whichever they explicitly ask for. [`target_for`] builds any other combination on
/// demand, and the profile selector offers [`available_profiles`] beside the list.
#[must_use]
pub fn targets(project: &Project) -> Vec<BuildTarget> {
    let profile = default_profile(project);
    let default_entry = project.default_entry_point().map(|entry| entry.file);
    project
        .entry_points()
        .iter()
        .filter_map(|entry| describe(project, entry, &profile, default_entry == Some(entry.file)))
        .collect()
}

/// The project's default target: its default entry point under its default profile. `None` for a
/// project with no entry point at all — a library of `.ily` files, which is a normal state.
#[must_use]
pub fn default_target(project: &Project) -> Option<BuildTarget> {
    let profile = default_profile(project);
    let entry = project.default_entry_point()?;
    describe(project, entry, &profile, true)
}

/// The target for one explicit (entry, profile) pair, whether or not it is in [`targets`].
///
/// `entry` is matched against each entry point's project-relative path. Returns `None` only when
/// the path names no entry point at all; a target that exists but cannot be built comes back with
/// [`BuildTarget::unavailable`] populated, because "this target is broken and here is why" is a
/// different answer from "there is no such target".
#[must_use]
pub fn target_for(project: &Project, entry: &str, profile: &str) -> Option<BuildTarget> {
    let default_entry = project.default_entry_point().map(|point| point.file);
    let point = project
        .entry_points()
        .iter()
        .find(|point| relative_entry(project, point.file).is_some_and(|path| path == entry))?;
    describe(project, point, profile, default_entry == Some(point.file))
}

/// Resolve a target id back to a live [`BuildTarget`] in `project`.
///
/// The read side of persistence: a session restores a [`BuildTargetId`], and this says whether it
/// still names something. A target whose entry point has since been deleted comes back as `None`,
/// and the caller falls back to [`default_target`].
#[must_use]
pub fn resolve(project: &Project, id: &BuildTargetId) -> Option<BuildTarget> {
    if id.root() != project.root() {
        return None;
    }
    target_for(project, id.entry().as_str(), id.profile())
}

/// Build the [`BuildTarget`] for one entry point under one profile, collecting every reason it
/// might not be buildable.
fn describe(
    project: &Project,
    entry: &EntryPoint,
    profile: &str,
    is_default: bool,
) -> Option<BuildTarget> {
    let relative = relative_entry(project, entry.file)?;
    let id = BuildTargetId::new(project.root().clone(), relative, profile);

    let mut unavailable = Vec::new();

    if project.index().by_id(entry.file).is_none() {
        unavailable.push(TargetUnavailable::MissingEntry {
            entry: id.entry().clone(),
        });
    }

    let available = available_profiles(project);
    if !available.iter().any(|name| name == profile) {
        unavailable.push(TargetUnavailable::UnknownProfile {
            profile: profile.to_owned(),
            available,
        });
    }

    if let Some(unit) = project.compilation_unit(entry.file) {
        if !unit.unresolved.is_empty() {
            unavailable.push(TargetUnavailable::UnresolvedIncludes {
                count: unit.unresolved.len(),
            });
        }
    }

    Some(BuildTarget {
        id,
        name: entry.name.clone(),
        origin: entry.origin,
        role: entry.role.clone(),
        is_default,
        unavailable,
        entry_file: entry.file,
    })
}

/// An entry point's path relative to the project root, as a string a [`BuildTargetId`] can hold.
fn relative_entry(project: &Project, file: ProjectFileId) -> Option<Utf8PathBuf> {
    let absolute = &project.index().by_id(file)?.path;
    let root = project.root().as_str();
    let path = absolute.as_str();
    let relative = path
        .strip_prefix(root)
        .map_or(path, |rest| rest.trim_start_matches('/'));
    Some(Utf8PathBuf::from(relative))
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::cancel::CancellationToken;
    use lilycore::vfs::Vfs;

    use super::*;
    use crate::model::OpenOptions;

    /// A project on an in-memory filesystem, from `(path, contents)` pairs relative to `/proj`.
    fn project(files: &[(&str, &str)]) -> (Project, Vfs) {
        let (mut vfs, filesystem) = Vfs::in_memory();
        for (path, contents) in files {
            filesystem.insert_str(VfsPath::new(format!("/proj/{path}")).unwrap(), contents);
        }
        let token = CancellationToken::new();
        let opts = OpenOptions {
            scan_content: true,
            ..OpenOptions::default()
        };
        let (project, _diagnostics) =
            Project::open(&VfsPath::new("/proj").unwrap(), &mut vfs, &opts, &token).unwrap();
        (project, vfs)
    }

    const MANIFEST: &str = r#"
manifest_version = 2
[project]
name = "sonata"
[[entry]]
path = "score.ly"
name = "Full score"
default = true
role = "score"
[[entry]]
path = "parts/violin.ly"
name = "Violin part"
role = "part"
[build]
default-profile = "draft"
[build.profiles.draft]
formats = ["svg"]
"#;

    #[test]
    fn a_target_id_round_trips_through_its_persistence_key() {
        let id = BuildTargetId::new(VfsPath::new("/proj").unwrap(), "parts/violin.ly", "draft");
        let key = id.key();
        assert_eq!(key, "parts/violin.ly::draft");
        assert_eq!(
            BuildTargetId::parse_key(VfsPath::new("/proj").unwrap(), &key),
            Some(id)
        );
    }

    #[test]
    fn a_key_with_no_separator_is_not_a_target() {
        assert!(BuildTargetId::parse_key(VfsPath::new("/proj").unwrap(), "").is_none());
        // The value every pre-255 session persisted its single preview slot under.
        assert!(BuildTargetId::parse_key(VfsPath::new("/proj").unwrap(), "score.ly").is_none());
    }

    /// The declared name and origin are what a selector shows.
    #[test]
    fn every_declared_entry_point_becomes_a_named_target() {
        let (project, _vfs) = project(&[
            ("lilyforge.toml", MANIFEST),
            ("score.ly", "\\version \"2.24.0\"\n"),
            ("parts/violin.ly", "\\version \"2.24.0\"\n"),
        ]);

        let targets = targets(&project);
        let names: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
        assert_eq!(names, ["Full score", "Violin part"]);
        assert!(targets
            .iter()
            .all(|target| target.origin == EntryPointOrigin::Declared));
    }

    /// The role reaches the target model.
    #[test]
    fn declared_roles_reach_the_target() {
        let (project, _vfs) = project(&[
            ("lilyforge.toml", MANIFEST),
            ("score.ly", "\\version \"2.24.0\"\n"),
            ("parts/violin.ly", "\\version \"2.24.0\"\n"),
        ]);

        let targets = targets(&project);
        assert_eq!(targets[0].role, Some(TargetRole::Score));
        assert_eq!(targets[1].role, Some(TargetRole::Part));
    }

    /// The manifest's own profile is offered, and is the preselected default.
    #[test]
    fn manifest_profiles_are_offered_alongside_the_builtin_ones() {
        let (project, _vfs) = project(&[
            ("lilyforge.toml", MANIFEST),
            ("score.ly", "\\version \"2.24.0\"\n"),
            ("parts/violin.ly", "\\version \"2.24.0\"\n"),
        ]);

        let profiles = available_profiles(&project);
        assert_eq!(profiles, ["default", "print", "preview", "check", "draft"]);
        assert_eq!(default_profile(&project), "draft");
        assert!(targets(&project)
            .iter()
            .all(|target| target.id.profile() == "draft"));
    }

    /// The non-default entry point is a target that can be named and built.
    #[test]
    fn a_non_default_entry_point_is_selectable_by_path() {
        let (project, _vfs) = project(&[
            ("lilyforge.toml", MANIFEST),
            ("score.ly", "\\version \"2.24.0\"\n"),
            ("parts/violin.ly", "\\version \"2.24.0\"\n"),
        ]);

        let target =
            target_for(&project, "parts/violin.ly", "print").expect("the part is a target");
        assert_eq!(target.name, "Violin part");
        assert!(!target.is_default);
        assert!(target.is_available(), "{:?}", target.unavailable);
        assert_eq!(target.id.profile(), "print");
    }

    #[test]
    fn the_default_target_is_the_default_entry_under_the_default_profile() {
        let (project, _vfs) = project(&[
            ("lilyforge.toml", MANIFEST),
            ("score.ly", "\\version \"2.24.0\"\n"),
            ("parts/violin.ly", "\\version \"2.24.0\"\n"),
        ]);

        let target = default_target(&project).expect("there is a default");
        assert_eq!(target.id.entry(), &Utf8PathBuf::from("score.ly"));
        assert_eq!(target.id.profile(), "draft");
        assert!(target.is_default);
    }

    #[test]
    fn an_unknown_profile_makes_the_target_unavailable_and_says_what_would_work() {
        let (project, _vfs) = project(&[
            ("lilyforge.toml", MANIFEST),
            ("score.ly", "\\version \"2.24.0\"\n"),
            ("parts/violin.ly", "\\version \"2.24.0\"\n"),
        ]);

        let target = target_for(&project, "score.ly", "nonsense").expect("the entry point exists");
        assert!(!target.is_available());
        let reason = target.unavailable[0].to_string();
        assert!(reason.contains("nonsense"), "{reason}");
        assert!(reason.contains("draft"), "{reason}");
    }

    #[test]
    fn an_unresolved_include_makes_the_target_unavailable_with_a_count() {
        let (project, _vfs) = project(&[(
            "score.ly",
            "\\version \"2.24.0\"\n\\include \"missing.ily\"\n",
        )]);

        let target = default_target(&project).expect("there is an inferred entry point");
        assert!(!target.is_available());
        assert!(matches!(
            target.unavailable[0],
            TargetUnavailable::UnresolvedIncludes { count: 1 }
        ));
    }

    #[test]
    fn a_project_with_no_entry_point_has_no_targets_and_that_is_not_an_error() {
        let (project, _vfs) = project(&[("lib/melody.ily", "\\version \"2.24.0\"\n")]);
        assert!(targets(&project).is_empty());
        assert!(default_target(&project).is_none());
    }

    #[test]
    fn a_manifest_less_project_still_produces_named_inferred_targets() {
        let (project, _vfs) = project(&[("score.ly", "\\version \"2.24.0\"\n")]);
        let targets = targets(&project);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].name, "score.ly");
        assert_eq!(targets[0].origin, EntryPointOrigin::Inferred);
        assert_eq!(targets[0].role, None);
        assert_eq!(targets[0].id.profile(), "default");
    }

    #[test]
    fn a_persisted_id_resolves_back_to_a_live_target() {
        let (project, _vfs) = project(&[
            ("lilyforge.toml", MANIFEST),
            ("score.ly", "\\version \"2.24.0\"\n"),
            ("parts/violin.ly", "\\version \"2.24.0\"\n"),
        ]);
        let id = BuildTargetId::new(project.root().clone(), "parts/violin.ly", "draft");
        assert_eq!(
            resolve(&project, &id).map(|target| target.name),
            Some("Violin part".to_owned())
        );

        // A target from another project never resolves here.
        let elsewhere =
            BuildTargetId::new(VfsPath::new("/other").unwrap(), "parts/violin.ly", "draft");
        assert!(resolve(&project, &elsewhere).is_none());

        // A target whose entry point is gone resolves to nothing, so the caller falls back.
        let deleted = BuildTargetId::new(project.root().clone(), "parts/cello.ly", "draft");
        assert!(resolve(&project, &deleted).is_none());
    }
}
