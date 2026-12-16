// SPDX-License-Identifier: MIT OR Apache-2.0

//! The settings a *workbench* has, and when each of them takes effect.
//!
//! # Why this type exists
//!
//! Not [`CoreConfig`] alone, which is `log`, `watcher` and `position_encoding` — three
//! infrastructure areas and nothing a person using an editor would go looking for. Theme and locale
//! are settings here too, not status-bar switchers with their own persistence.
//!
//! [`CoreConfig`]'s own documentation says why the fix is not to grow it: *"a settings type that
//! everything shares is a settings type nothing owns"*. `lilyls` resolves `CoreConfig` and has no
//! business carrying an editor font size. So this crate declares the workbench's own settings type,
//! re-using `lilycore`'s field types rather than redeclaring them, and [`WorkbenchConfig::core`]
//! projects back to exactly the [`CoreConfig`] every other consumer already resolves.
//!
//! # Every setting says when it takes effect
//!
//! Every setting states whether changing it does anything now, at the next build, or after a
//! restart, so a user who changes one and sees nothing happen can tell a slow setting from a broken
//! one. [`AppliesWhen`] is that statement, and [`applies_when`] is the table. The test at the
//! bottom of this file asserts that **every leaf key in the generated schema has an entry**, so a
//! setting added later cannot quietly ship without one.

use lilycore::config::{ConfigLayer, CoreConfig, LogConfig, Resolution, Validate, ValidationIssue};
use lilycore::text::PositionEncoding;
use lilycore::vfs::WatcherConfig;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When a changed setting actually does something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AppliesWhen {
    /// Immediately, on the next repaint or the next request.
    Immediate,
    /// At the next build; a build already running is unaffected.
    NextBuild,
    /// After the project and its language server are reopened.
    RestartProject,
    /// After LilyForge itself is restarted.
    RestartApplication,
}

impl AppliesWhen {
    /// The stable name this class has on the wire.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Immediate => "immediate",
            Self::NextBuild => "next-build",
            Self::RestartProject => "restart-project",
            Self::RestartApplication => "restart-application",
        }
    }
}

/// One of the colour schemes LilyForge ships.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BuiltinTheme {
    /// Follow the operating system.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// The high-contrast scheme.
    HighContrast,
}

/// Which colour scheme the workbench renders in: a built-in one, or an installed one by its
/// `family/variant` id (see [`crate::theme`]).
///
/// One string either way, so a configuration file reads `theme = "dark"` or `theme = "nord/dark"`.
/// Untagged, and the installed arm takes any string, so a misspelt built-in name (`"drak"`) parses —
/// and is then reported by [`WorkbenchConfig`]'s validation against this key, because it contains
/// no `/` and so cannot name an installed theme either.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ThemePreference {
    /// A built-in scheme.
    Builtin(BuiltinTheme),
    /// An installed theme, as `family/variant`. Whether it is installed is not a configuration
    /// question: a reference to one that has been removed falls back to its last known base.
    Installed(String),
}

impl Default for ThemePreference {
    fn default() -> Self {
        Self::Builtin(BuiltinTheme::System)
    }
}

/// Whether long lines wrap in the editor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum WordWrap {
    /// Never wrap; scroll horizontally.
    #[default]
    Off,
    /// Wrap at the viewport width.
    On,
}

/// When the editor draws its inlay hints: a note's onset, the absolute pitch a note inside
/// `\relative` resolves to, and the duration a note leaves unwritten.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum InlayHints {
    /// Always drawn.
    #[default]
    On,
    /// Never drawn.
    Off,
    /// Drawn only while Ctrl+Alt (Ctrl+Option on a Mac) is held down.
    WhilePressed,
}

/// Appearance and language.
///
/// The two controls the status bar also shows. They are settings, with an origin and a scope like
/// every other; the status-bar switchers write **through** this rather than beside it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct AppearanceConfig {
    /// The colour scheme.
    pub theme: ThemePreference,
    /// The interface language, as a BCP-47 tag. `None` follows the operating system.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
}

/// Editor preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct EditorConfig {
    /// Editor font size in points.
    pub font_size: u32,
    /// The font family the editor renders in, by the name the font itself gives. Absent for the
    /// workbench's own monospaced stack; a family that is not installed falls back to that stack.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Whether the editor draws the font's ligatures, such as `->` as one arrow. Only a font that
    /// has ligatures changes.
    pub font_ligatures: bool,
    /// How many spaces one indentation level is.
    pub tab_size: u32,
    /// Whether long lines wrap.
    pub word_wrap: WordWrap,
    /// Whether the minimap is shown beside the scrollbar.
    pub minimap: bool,
    /// Whether whitespace characters are drawn.
    pub render_whitespace: bool,
    /// When the inlay hints beside the notes are drawn.
    pub inlay_hints: InlayHints,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            font_size: 13,
            font_family: None,
            font_ligatures: false,
            tab_size: 2,
            word_wrap: WordWrap::Off,
            minimap: false,
            render_whitespace: false,
            inlay_hints: InlayHints::On,
        }
    }
}

/// Build preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct BuildConfig {
    /// Whether saving a file enqueues a preview build at watch priority.
    pub auto_build_on_save: bool,
    /// The profile a build uses when nothing else says. `None` defers to the project's manifest,
    /// which is the ordinary case — this exists for a user who wants `check` everywhere regardless
    /// of what a project declares.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// Which LilyPond to build with, at this configuration layer.
///
/// # Why the binding is a path
///
/// *Never select only by version string*. A version would silently change which binary a project
/// builds with the moment another installation of the same version appeared. See
/// [`lilytool::resolve`](mod@lilytool::resolve) for the precedence this participates in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct ToolchainConfig {
    /// The LilyPond executable this layer binds to, if this layer binds one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    /// Per-target bindings, keyed by [`lilyproject::target::BuildTargetId::key`].
    ///
    /// Only ever written to a *workspace* file, never to a manifest: these are machine-specific
    /// absolute paths, and `lilyforge.toml` is shared with collaborators.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub targets: std::collections::BTreeMap<String, String>,
}

/// Where the LilyPond manuals are, when they are not beside the installation.
///
/// # Why this setting exists at all
///
/// Most LilyPond packages ship no documentation: the Homebrew build this project develops against
/// ships none, and the official binary tarball is minimal by its build scripts' own description
/// (`docs/DOCUMENTATION-SERVICE.md` §1.1). Pointing LilyForge at an unpacked documentation archive
/// is therefore the *ordinary* way to have manuals, not a fallback, which is why it is a setting
/// rather than a command-line flag.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct DocumentationConfig {
    /// A documentation tree to use as well as the installation's own, and before it.
    ///
    /// May be the HTML tree itself, the Info directory, their parent `share` directory, or a prefix
    /// containing either — including the directory an official
    /// `lilypond-<version>-documentation.tar.xz` unpacks into. All four are probed, so this
    /// description does not have to explain which one to give.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

/// Which playback backend a session opens with when nothing else says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackBackendPreference {
    /// LilyForge's synthesizer on an audio device: available wherever there is one.
    #[default]
    Synthesizer,
    /// A platform MIDI output port: a hardware or software synthesizer outside LilyForge.
    MidiPort,
}

/// MIDI proofreading preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct PlaybackConfig {
    /// The backend playback opens with.
    pub backend: PlaybackBackendPreference,
    /// The audio device or MIDI port, by the id `lilyforge playback devices` prints. Absent for the
    /// platform default; a device that is no longer present falls back to the default, visibly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// A SoundFont 2 file the synthesizer renders with instead of the asset-free proofreading
    /// voice. LilyForge ships none; point this at one you have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub soundfont: Option<String>,
    /// The proofreading speed a session starts at, in percent (25–200).
    pub speed: u32,
    /// The synthesizer's output volume, in decibels (−30 to +12). A MIDI port ignores it.
    pub volume: i32,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            backend: PlaybackBackendPreference::Synthesizer,
            device: None,
            soundfont: None,
            speed: 100,
            volume: 0,
        }
    }
}

/// A [`WorkbenchConfig`] with every field at its documented default.
///
/// Hand-written rather than derived: [`PositionEncoding`] deliberately has no `Default` — see its
/// own documentation for why a silent default there would be wrong — so the derive cannot see one,
/// and `default_position_encoding` is the statement this type makes about that field.
impl Default for WorkbenchConfig {
    fn default() -> Self {
        Self {
            log: LogConfig::default(),
            watcher: WatcherConfig::default(),
            position_encoding: default_position_encoding(),
            appearance: AppearanceConfig::default(),
            editor: EditorConfig::default(),
            build: BuildConfig::default(),
            toolchain: ToolchainConfig::default(),
            documentation: DocumentationConfig::default(),
            playback: PlaybackConfig::default(),
            updates: UpdatesConfig::default(),
        }
    }
}

/// The whole of what a LilyForge workbench can be configured with.
///
/// The first three fields are [`CoreConfig`]'s own, by value and not by reference: the wire form
/// has to be one flat document (`log.level`, `editor.font-size`) that
/// [`lilycore::config::resolve`] can layer key by key, and `serde`'s `flatten` is incompatible with
/// the `deny_unknown_fields` that makes an unknown key a reported problem rather than a silent
/// one. Three field declarations are duplicated; no *type* is, and [`WorkbenchConfig::core`] keeps
/// the two in step by construction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WorkbenchConfig {
    /// Logging. Shared with [`CoreConfig`].
    pub log: LogConfig,
    /// Filesystem watching. Shared with [`CoreConfig`].
    pub watcher: WatcherConfig,
    /// Position encoding preference. Shared with [`CoreConfig`].
    #[serde(default = "default_position_encoding")]
    #[schemars(default = "default_position_encoding")]
    pub position_encoding: PositionEncoding,
    /// Appearance and language.
    pub appearance: AppearanceConfig,
    /// Editor preferences.
    pub editor: EditorConfig,
    /// Build preferences.
    pub build: BuildConfig,
    /// Which LilyPond to build with.
    pub toolchain: ToolchainConfig,
    /// Where the manuals are.
    pub documentation: DocumentationConfig,
    /// MIDI proofreading.
    #[serde(default)]
    pub playback: PlaybackConfig,
    /// Update checking, off unless turned on.
    #[serde(default)]
    pub updates: UpdatesConfig,
}

/// Which release stream the update check follows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateChannel {
    /// Published releases only.
    #[default]
    Stable,
    /// Betas and release candidates as well.
    Beta,
}

/// Update checking. LilyForge never contacts the network on its own: with the default settings it
/// checks only when asked to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct UpdatesConfig {
    /// Check for a newer version each time LilyForge starts. Nothing is downloaded without asking.
    pub check_on_startup: bool,
    /// The release stream to follow.
    pub channel: UpdateChannel,
}

/// UTF-16, for [`CoreConfig`]'s own reason: the only encoding the Language Server Protocol
/// requires every client to support.
fn default_position_encoding() -> PositionEncoding {
    PositionEncoding::Utf16
}

impl WorkbenchConfig {
    /// The [`CoreConfig`] this workbench configuration implies, for every consumer that resolves
    /// that type instead of this one.
    #[must_use]
    pub fn core(&self) -> CoreConfig {
        CoreConfig {
            log: self.log.clone(),
            watcher: self.watcher,
            position_encoding: self.position_encoding,
        }
    }
}

impl Validate for WorkbenchConfig {
    fn validate(&self, issues: &mut Vec<ValidationIssue>) {
        // Delegated, not duplicated: `log.file` must still be absolute and the watcher debounce
        // must still be in range, and those rules belong to the types that own the fields.
        self.core().validate(issues);

        if self.editor.font_size < 6 || self.editor.font_size > 72 {
            issues.push(ValidationIssue::new(
                "editor.font-size",
                "must be between 6 and 72 points",
            ));
        }
        if let Some(family) = &self.editor.font_family {
            if let Err(message) = check_font_family(family) {
                issues.push(ValidationIssue::new("editor.font-family", message));
            }
        }
        if self.editor.tab_size == 0 || self.editor.tab_size > 16 {
            issues.push(ValidationIssue::new(
                "editor.tab-size",
                "must be between 1 and 16",
            ));
        }
        if let ThemePreference::Installed(reference) = &self.appearance.theme {
            if !crate::theme::is_theme_reference(reference) {
                issues.push(ValidationIssue::new(
                    "appearance.theme",
                    format!(
                        "`{reference}` is not a theme: use `system`, `light`, `dark`, \
                         `high-contrast`, or an installed theme as `family/variant`"
                    ),
                ));
            }
        }
        if let Some(locale) = &self.appearance.locale {
            if locale.is_empty() {
                issues.push(ValidationIssue::new(
                    "appearance.locale",
                    "must be a BCP-47 language tag such as `en` or `it`; omit the key to follow \
                     the operating system",
                ));
            }
        }
        if !(lilyplay::control::MIN_SPEED_PERCENT..=lilyplay::control::MAX_SPEED_PERCENT)
            .contains(&self.playback.speed)
        {
            issues.push(ValidationIssue::new(
                "playback.speed",
                "must be between 25 and 200 percent",
            ));
        }
        if !(lilyplay::control::MIN_VOLUME_DB..=lilyplay::control::MAX_VOLUME_DB)
            .contains(&self.playback.volume)
        {
            issues.push(ValidationIssue::new(
                "playback.volume",
                "must be between -30 and +12 decibels",
            ));
        }
        if let Some(binary) = &self.toolchain.binary {
            if lilycore::vfs::VfsPath::new(binary).is_err() {
                issues.push(ValidationIssue::new(
                    "toolchain.binary",
                    format!(
                        "must be an absolute path to a LilyPond executable, and `{binary}` is not"
                    ),
                ));
            }
        }
    }
}

/// The longest font family name the editor accepts, in characters.
const MAX_FONT_FAMILY_CHARS: usize = 128;

/// Whether `family` is one font family name the editor can put in a CSS `font-family` list.
///
/// One name, not a list: the editor appends its own fallback stack, so a comma would smuggle a
/// second family in front of it, and quotes or backslashes would break out of the quoting the
/// editor wraps the name in.
fn check_font_family(family: &str) -> Result<(), &'static str> {
    if family.trim().is_empty() {
        return Err("must name a font family; omit the key to use the workbench's own font");
    }
    if family.chars().count() > MAX_FONT_FAMILY_CHARS {
        return Err("must be at most 128 characters");
    }
    if family.trim() != family {
        return Err("must not begin or end with spaces");
    }
    if family
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '\'' | '\\' | ',' | ';' | '{' | '}'))
    {
        return Err("must be one family name, without quotes, commas, semicolons or braces");
    }
    Ok(())
}

/// Every setting this build knows, with the class that says when changing it takes effect.
///
/// Ordered by key so a generated form and a `--json` document both render deterministically.
/// `toolchain.targets` is covered by the `toolchain.targets` prefix rather than key by key, since
/// its keys are target ids rather than settings.
pub const APPLIES_WHEN: &[(&str, AppliesWhen)] = &[
    ("appearance.locale", AppliesWhen::Immediate),
    ("appearance.theme", AppliesWhen::Immediate),
    ("build.auto-build-on-save", AppliesWhen::Immediate),
    ("build.profile", AppliesWhen::NextBuild),
    // The documentation index is keyed by the root it was built from, so the next `docs/*` request
    // after a change opens the new tree. Nothing has to be restarted, and nothing is rebuilt until
    // something asks.
    ("documentation.root", AppliesWhen::Immediate),
    ("editor.font-family", AppliesWhen::Immediate),
    ("editor.font-ligatures", AppliesWhen::Immediate),
    ("editor.font-size", AppliesWhen::Immediate),
    ("editor.inlay-hints", AppliesWhen::Immediate),
    ("editor.minimap", AppliesWhen::Immediate),
    ("editor.render-whitespace", AppliesWhen::Immediate),
    ("editor.tab-size", AppliesWhen::Immediate),
    ("editor.word-wrap", AppliesWhen::Immediate),
    ("log.file", AppliesWhen::RestartApplication),
    ("log.format", AppliesWhen::RestartApplication),
    ("log.level", AppliesWhen::RestartApplication),
    // A session reads these when it opens; an open session keeps the output it has.
    ("playback.backend", AppliesWhen::Immediate),
    ("playback.device", AppliesWhen::Immediate),
    ("playback.soundfont", AppliesWhen::Immediate),
    ("playback.speed", AppliesWhen::Immediate),
    ("playback.volume", AppliesWhen::Immediate),
    // The language server negotiates this once, at initialisation.
    ("position_encoding", AppliesWhen::RestartProject),
    ("toolchain.binary", AppliesWhen::NextBuild),
    ("toolchain.targets", AppliesWhen::NextBuild),
    ("updates.channel", AppliesWhen::Immediate),
    ("updates.check-on-startup", AppliesWhen::RestartApplication),
    ("watcher.debounce_ms", AppliesWhen::RestartProject),
    ("watcher.queue_capacity", AppliesWhen::RestartProject),
];

/// The settings a project's `.lilyforge/config.toml` may hold, each with everything below it.
///
/// A project can come from anywhere, so this lists what it may decide: how its own source is shown,
/// edited, built and played. Every other setting is the user's alone, above all one that names a
/// file, a device, a log or an update stream. A setting added later is the user's until it is
/// listed here.
pub const PROJECT_KEYS: &[&str] = &[
    "appearance.locale",
    "appearance.theme",
    "build.auto-build-on-save",
    "build.profile",
    "editor.font-family",
    "editor.font-ligatures",
    "editor.font-size",
    "editor.inlay-hints",
    "editor.minimap",
    "editor.render-whitespace",
    "editor.tab-size",
    "editor.word-wrap",
    "playback.speed",
    "position_encoding",
    // Only ever a choice among the installations this computer already has registered.
    "toolchain.binary",
    "toolchain.targets",
    "watcher.debounce_ms",
    "watcher.queue_capacity",
];

/// Whether a project's own configuration may set `key`.
#[must_use]
pub fn project_may_set(key: &str) -> bool {
    PROJECT_KEYS
        .iter()
        .any(|permitted| lilycore::config::is_or_is_below(key, permitted))
}

/// Refuse to write `key` at `scope` when it would have no effect there.
///
/// # Errors
///
/// A message for the user, when `scope` is the project's and `key` is the user's alone.
pub fn check_scope(scope: SettingsScope, key: &str) -> Result<(), String> {
    if scope == SettingsScope::Workspace && !project_may_set(key) {
        return Err(format!(
            "`{key}` cannot be set for one project; set it at the user scope"
        ));
    }
    Ok(())
}

/// When changing `key` takes effect, or `None` for a key this build does not know.
#[must_use]
pub fn applies_when(key: &str) -> Option<AppliesWhen> {
    APPLIES_WHEN
        .iter()
        .find(|(candidate, _)| *candidate == key)
        .map(|(_, class)| *class)
}

/// The scopes this application can write a setting to.
///
/// # Why two and not five
///
/// [`ConfigLayer`] models five layers because configuration resolution genuinely has five.
/// *Writing* has two: `Default` is compiled in, `Runtime` is a flag on this process, and with one
/// project open per window the project root **is** the workspace root — so a `Project` scope would
/// write the same file as `Workspace` under a second name. `ConfigLayer::Project` stays available
/// in `lilycore` for the day the shell opens several projects at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsScope {
    /// The user's own configuration, in the platform configuration directory.
    User,
    /// The open project's `.lilyforge/config.toml`, shared with collaborators.
    Workspace,
}

impl SettingsScope {
    /// Every scope, in ascending precedence.
    pub const ALL: [Self; 2] = [Self::User, Self::Workspace];

    /// The configuration layer this scope writes.
    #[must_use]
    pub const fn layer(self) -> ConfigLayer {
        match self {
            Self::User => ConfigLayer::User,
            Self::Workspace => ConfigLayer::Workspace,
        }
    }

    /// The stable name this scope has on the wire.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Workspace => "workspace",
        }
    }
}

impl Default for SettingsScope {
    /// [`SettingsScope::User`] — the layer a setting changed with no scope named goes to, which is
    /// what `settings/set` did before it could write anywhere else.
    fn default() -> Self {
        Self::User
    }
}

/// Read `dotted_key` out of one already-resolved workbench configuration.
///
/// Used by the settings UI to show a value **per layer** rather than only the winning one, which
/// [`Resolution::origin`] alone cannot answer.
#[must_use]
pub fn value_at(resolution: &Resolution<WorkbenchConfig>, dotted_key: &str) -> Option<ConfigLayer> {
    applies_when(dotted_key)?;
    Some(resolution.origin(dotted_key))
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::config::{resolve, ConfigSources};
    use serde_json::Value;

    use super::*;

    /// Every leaf key of the generated schema, in dotted form.
    fn schema_keys() -> Vec<String> {
        let schema = lilycore::config::json_schema_for::<WorkbenchConfig>();
        let mut keys = Vec::new();
        collect(&schema, &schema, "", &mut keys);
        keys.sort();
        keys.dedup();
        keys
    }

    /// Walk a schema object's `properties`, following `$ref` into `$defs`, collecting dotted leaf
    /// keys. Only as general as this crate's own schema needs.
    fn collect(root: &Value, node: &Value, prefix: &str, keys: &mut Vec<String>) {
        let resolved = resolve_ref(root, node);
        let Some(properties) = resolved.get("properties").and_then(Value::as_object) else {
            if !prefix.is_empty() {
                keys.push(prefix.to_owned());
            }
            return;
        };
        for (name, child) in properties {
            let key = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            collect(root, child, &key, keys);
        }
    }

    /// Follow one `$ref` (and one `anyOf`/`allOf` wrapper) into `$defs`, or return the node.
    fn resolve_ref<'a>(root: &'a Value, node: &'a Value) -> &'a Value {
        let mut current = node;
        for _ in 0..4 {
            if let Some(reference) = current.get("$ref").and_then(Value::as_str) {
                let name = reference.trim_start_matches("#/$defs/");
                if let Some(target) = root.get("$defs").and_then(|defs| defs.get(name)) {
                    current = target;
                    continue;
                }
            }
            if let Some(first) = current
                .get("allOf")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
            {
                current = first;
                continue;
            }
            break;
        }
        current
    }

    /// Enforced rather than documented: a setting added later cannot ship without saying when it
    /// takes effect, because this test fails the moment it does.
    #[test]
    fn every_schema_key_declares_when_it_takes_effect() {
        for key in schema_keys() {
            assert!(
                applies_when(&key).is_some(),
                "`{key}` has no AppliesWhen entry; add one to APPLIES_WHEN"
            );
        }
    }

    /// And the inverse, so the table cannot rot around a setting that was removed.
    #[test]
    fn every_declared_class_names_a_real_schema_key() {
        let keys = schema_keys();
        for (key, _) in APPLIES_WHEN {
            assert!(
                keys.iter().any(|candidate| candidate == key),
                "`{key}` is classified but is not in the schema"
            );
        }
    }

    #[test]
    fn a_project_decides_nothing_that_names_a_file_a_device_or_an_update() {
        for key in PROJECT_KEYS {
            assert!(applies_when(key).is_some(), "`{key}` is not a setting");
        }
        let user_only: Vec<&str> = APPLIES_WHEN
            .iter()
            .map(|(key, _)| *key)
            .filter(|key| !project_may_set(key))
            .collect();
        assert_eq!(
            user_only,
            [
                "documentation.root",
                "log.file",
                "log.format",
                "log.level",
                "playback.backend",
                "playback.device",
                "playback.soundfont",
                "playback.volume",
                "updates.channel",
                "updates.check-on-startup",
            ]
        );
        assert!(project_may_set("toolchain.targets.main::score"));
        assert!(!project_may_set("toolchain"));
        assert!(check_scope(SettingsScope::User, "updates.channel").is_ok());
        assert!(check_scope(SettingsScope::Workspace, "updates.channel").is_err());
    }

    #[test]
    fn the_defaults_are_a_valid_resolution_and_project_back_to_core() {
        let resolution = resolve::<WorkbenchConfig>(&ConfigSources::new());
        assert!(resolution.problems().is_empty());
        let workbench = resolution.all().value;
        assert_eq!(workbench.core(), CoreConfig::default());
        assert_eq!(workbench.editor.tab_size, 2);
        assert_eq!(
            workbench.appearance.theme,
            ThemePreference::Builtin(BuiltinTheme::System)
        );
    }

    #[test]
    fn a_theme_is_a_builtin_name_or_an_installed_reference() {
        for (value, expected) in [
            ("dark", ThemePreference::Builtin(BuiltinTheme::Dark)),
            (
                "high-contrast",
                ThemePreference::Builtin(BuiltinTheme::HighContrast),
            ),
            (
                "nord/dark",
                ThemePreference::Installed("nord/dark".to_owned()),
            ),
        ] {
            let sources = ConfigSources::new().with_override("appearance.theme", value);
            let resolution = resolve::<WorkbenchConfig>(&sources);
            assert!(
                resolution.problems().is_empty(),
                "{value}: {:?}",
                resolution.problems()
            );
            assert_eq!(resolution.all().value.appearance.theme, expected);
            assert_eq!(serde_json::to_value(&expected).unwrap(), Value::from(value));
        }
        for bad in ["drak", "nord", "Nord/Dark", "nord/"] {
            let sources = ConfigSources::new().with_override("appearance.theme", bad);
            let resolution = resolve::<WorkbenchConfig>(&sources);
            assert!(
                resolution
                    .problems()
                    .iter()
                    .any(|problem| problem.key == "appearance.theme"),
                "`{bad}` should be refused"
            );
        }
    }

    #[test]
    fn a_font_family_is_one_name_or_a_reported_problem() {
        let sources = ConfigSources::new().with_override("editor.font-family", "JetBrains Mono");
        let resolution = resolve::<WorkbenchConfig>(&sources);
        assert!(resolution.problems().is_empty());
        assert_eq!(
            resolution.all().value.editor.font_family.as_deref(),
            Some("JetBrains Mono")
        );
        for bad in [
            "",
            "  ",
            " Menlo",
            "Menlo, monospace",
            "a\"b",
            "x;y",
            "{}",
            "a\u{7}",
        ] {
            let sources = ConfigSources::new().with_override("editor.font-family", bad);
            let resolution = resolve::<WorkbenchConfig>(&sources);
            assert!(
                resolution
                    .problems()
                    .iter()
                    .any(|problem| problem.key == "editor.font-family"),
                "`{bad}` should be refused"
            );
        }
        assert!(check_font_family(&"m".repeat(128)).is_ok());
        assert!(check_font_family(&"m".repeat(129)).is_err());
    }

    #[test]
    fn a_setting_reports_the_layer_that_supplied_it() {
        let sources = ConfigSources::new().with_override("editor.font-size", 18);
        let resolution = resolve::<WorkbenchConfig>(&sources);
        assert_eq!(resolution.all().value.editor.font_size, 18);
        assert_eq!(
            value_at(&resolution, "editor.font-size"),
            Some(ConfigLayer::Runtime)
        );
        assert_eq!(
            value_at(&resolution, "editor.tab-size"),
            Some(ConfigLayer::Default)
        );
        assert_eq!(value_at(&resolution, "not.a.setting"), None);
    }

    #[test]
    fn an_out_of_range_editor_setting_is_reported_against_its_own_key() {
        let sources = ConfigSources::new().with_override("editor.font-size", 400);
        let resolution = resolve::<WorkbenchConfig>(&sources);
        assert!(resolution
            .problems()
            .iter()
            .any(|problem| problem.key == "editor.font-size"));
    }

    #[test]
    fn a_relative_toolchain_binding_is_refused_with_its_own_message() {
        let sources = ConfigSources::new().with_override("toolchain.binary", "lilypond");
        let resolution = resolve::<WorkbenchConfig>(&sources);
        let problem = resolution
            .problems()
            .iter()
            .find(|problem| problem.key == "toolchain.binary")
            .expect("a relative binding is a problem");
        assert!(problem.message.contains("absolute"), "{problem:?}");
    }

    #[test]
    fn corecconfig_validation_still_applies_through_the_workbench_type() {
        let sources = ConfigSources::new().with_override("watcher.debounce_ms", 0);
        let resolution = resolve::<WorkbenchConfig>(&sources);
        assert!(resolution
            .problems()
            .iter()
            .any(|problem| problem.key == "watcher.debounce_ms"));
    }

    #[test]
    fn an_unknown_key_is_a_reported_problem_not_a_silent_one() {
        let sources = ConfigSources::new().with_override("editor.no-such-setting", true);
        let resolution = resolve::<WorkbenchConfig>(&sources);
        assert!(!resolution.problems().is_empty());
    }

    #[test]
    fn scopes_map_to_the_layers_they_write() {
        assert_eq!(SettingsScope::User.layer(), ConfigLayer::User);
        assert_eq!(SettingsScope::Workspace.layer(), ConfigLayer::Workspace);
        assert_eq!(SettingsScope::default(), SettingsScope::User);
    }
}
