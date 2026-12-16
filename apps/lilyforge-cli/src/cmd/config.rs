// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge config` — what the settings resolved to, and who said so.

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::Subcommand;
use lilycore::config::{ConfigLayer, CoreConfig};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    ConfigFileSummary, ConfigPathResponse, ConfigProblemSummary, ConfigSetting, ConfigShowResponse,
};
use crate::output::Style;

/// The `config` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Show the resolved configuration, annotating each value with the layer that supplied it.
    Show,
    /// Show where the configuration, cache and data directories are on this platform.
    Path,
    /// Emit the JSON Schema for the configuration.
    Schema,
    /// Set one setting at one scope.
    Set(SetArgs),
    /// Clear one setting at one scope, so the next layer down decides.
    Unset(UnsetArgs),
    /// List the font families installed on this computer, for `editor.font-family`.
    Fonts(FontsArgs),
}

/// Arguments for `config fonts`.
#[derive(Debug, clap::Args)]
pub(crate) struct FontsArgs {
    /// List every family, not only the monospaced ones an editor can align code in.
    #[arg(long)]
    pub(crate) all: bool,
}

/// Arguments for `config set`.
#[derive(Debug, clap::Args)]
pub(crate) struct SetArgs {
    /// The dotted key, e.g. `editor.tab-size`.
    #[arg(value_name = "KEY")]
    pub(crate) key: String,
    /// The value, parsed as TOML: `2`, `true`, `"dark"`, `2.5`. A bare word that is not a TOML
    /// scalar is taken as a string, which is what a user typing `dark` means.
    #[arg(value_name = "VALUE")]
    pub(crate) value: String,
    /// Which layer to write: `user` or `workspace`.
    #[arg(long, value_name = "SCOPE", default_value = "user")]
    pub(crate) scope: String,
    /// The project root, for `--scope workspace`. Defaults to the current directory.
    #[arg(long, value_name = "PATH")]
    pub(crate) project: Option<Utf8PathBuf>,
}

/// Arguments for `config unset`.
#[derive(Debug, clap::Args)]
pub(crate) struct UnsetArgs {
    /// The dotted key to clear.
    #[arg(value_name = "KEY")]
    pub(crate) key: String,
    /// Which layer to clear: `user` or `workspace`.
    #[arg(long, value_name = "SCOPE", default_value = "user")]
    pub(crate) scope: String,
    /// The project root, for `--scope workspace`. Defaults to the current directory.
    #[arg(long, value_name = "PATH")]
    pub(crate) project: Option<Utf8PathBuf>,
}

/// Run a `config` subcommand.
///
/// # Errors
///
/// If a setting cannot be projected into JSON, which for [`CoreConfig`] cannot happen and is
/// propagated rather than swallowed so that another crate's settings type is never silently
/// truncated.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::Show => show(context),
        Command::Path => path(context),
        Command::Schema => schema(context),
        Command::Set(args) => set(context, args),
        Command::Unset(args) => unset(context, args),
        Command::Fonts(args) => fonts(context, args),
    }
}

/// `config fonts`: the installed font families, as the IDE's editor font setting lists them.
fn fonts(context: &mut Context, args: &FontsArgs) -> Result<Exit> {
    let families: Vec<lilybridge::dto::settings::FontFamilyDto> =
        lilycore::fonts::installed_families()
            .into_iter()
            .filter(|family| args.all || family.monospaced)
            .map(Into::into)
            .collect();
    let output = &context.output;
    output.json(&lilybridge::dto::settings::SettingsFontsDto {
        families: families.clone(),
    })?;
    if families.is_empty() {
        output.line("No readable fonts were found in this computer's font folders.");
        return Ok(Exit::Success);
    }
    for family in &families {
        let mut notes = Vec::new();
        if args.all && family.monospaced {
            notes.push("monospaced");
        }
        if family.ligatures {
            notes.push("ligatures");
        }
        if notes.is_empty() {
            output.line(format!("  {}", family.name));
        } else {
            let notes = output.styled(Style::Dim, &format!("({})", notes.join(", ")));
            output.line(format!("  {}  {notes}", family.name));
        }
    }
    Ok(Exit::Success)
}

/// `config set`: write one key at one scope.
///
/// The same two files the IDE writes, validated the same way: the merged document is resolved
/// before it reaches disk, and a value the schema refuses is reported with the schema's own
/// message rather than written and complained about later.
fn set(context: &mut Context, args: &SetArgs) -> Result<Exit> {
    let file = scope_file(context, &args.scope, args.project.as_deref())?;
    if args.scope == lilybridge::config::SettingsScope::Workspace.name() {
        lilybridge::config::check_scope(lilybridge::config::SettingsScope::Workspace, &args.key)
            .map_err(anyhow::Error::msg)?;
    }
    let value = parse_value(&args.value);
    lilybridge::handlers::apply_setting(&file, &args.key, Some(value.clone()))
        .map_err(|error| anyhow::anyhow!("{}", error.message))?;

    let output = &context.output;
    output.json(&serde_json::json!({
        "key": args.key,
        "value": value,
        "scope": args.scope,
        "file": file.as_str(),
    }))?;
    output.line(format!("{file}: {} = {value}", args.key));
    Ok(Exit::Success)
}

/// `config unset`: remove one key at one scope.
fn unset(context: &mut Context, args: &UnsetArgs) -> Result<Exit> {
    let file = scope_file(context, &args.scope, args.project.as_deref())?;
    lilybridge::handlers::apply_setting(&file, &args.key, None)
        .map_err(|error| anyhow::anyhow!("{}", error.message))?;

    let output = &context.output;
    output.json(&serde_json::json!({
        "key": args.key,
        "scope": args.scope,
        "file": file.as_str(),
        "removed": true,
    }))?;
    output.line(format!("{file}: cleared {}", args.key));
    Ok(Exit::Success)
}

/// The file one scope writes.
///
/// Two scopes, not five: `default` is compiled in, `runtime` is a flag on this process, and with
/// one project open per window the project root *is* the workspace root — see
/// `lilybridge::config::SettingsScope` for the same statement on the IDE's side.
fn scope_file(
    context: &Context,
    scope: &str,
    project: Option<&camino::Utf8Path>,
) -> Result<lilycore::vfs::VfsPath> {
    match scope {
        "user" => Ok(context.dirs.user_config_file()?),
        "workspace" => {
            let root = crate::cmd::target::resolve_root(project)?;
            Ok(lilycore::config::workspace_config_file(&root)?)
        }
        other => anyhow::bail!("`{other}` is not a scope; expected `user` or `workspace`"),
    }
}

/// Parse a command-line value as TOML, falling back to a string.
///
/// `2` is an integer, `true` is a boolean, `"dark"` is a string — and so is a bare `dark`, because
/// that is what somebody typing a theme name means and quoting it past the shell is a trap.
fn parse_value(text: &str) -> toml::Value {
    text.parse::<toml::Value>()
        .unwrap_or_else(|_| toml::Value::String(text.to_owned()))
}

/// Every setting, with the layer that won it.
///
/// The value is flattened from the whole resolved struct rather than read through named accessors,
/// so that a newly added setting appears here without anyone remembering to add a line. The layer
/// comes from [`Resolution::origin`](lilycore::config::Resolution::origin), which reports
/// [`ConfigLayer::Default`] for a key nobody set — which is the answer, not a missing one.
fn show(context: &mut Context) -> Result<Exit> {
    // The resolved value comes from `SettingsDto`, reusing the canonical
    // boundary-crossing projection rather than reading fields directly. It also widened what
    // that projection covers from `lilycore::config::CoreConfig` — three infrastructure areas — to
    // `lilybridge::config::WorkbenchConfig`, so `lilyforge config show` and the IDE's Settings
    // dialog now list the same settings. Per-setting layer attribution stays
    // on `Resolution::origin`: `SettingsDto::origins` is built from the identical
    // `Resolution::origins()` call, so switching to it would change nothing except which of two
    // equally-correct paths to the same data this function takes.
    let dto = lilybridge::dto::settings::SettingsDto::project(&context.workbench);
    let value = toml::Value::try_from(&dto.value)
        .context("cannot project the resolved configuration into a document")?;

    let mut settings = Vec::new();
    flatten(&value, String::new(), &mut settings);

    let response = ConfigShowResponse {
        settings: settings
            .into_iter()
            .map(|(key, value)| {
                let layer = context.workbench.origin(&key);
                ConfigSetting {
                    value: to_json(&value),
                    layer: layer.name().to_owned(),
                    key,
                }
            })
            .collect(),
        files: context
            .files
            .iter()
            .map(|file| ConfigFileSummary {
                layer: file.layer.name().to_owned(),
                path: file.path.as_str().to_owned(),
                exists: file.exists,
            })
            .collect(),
        problems: context
            .workbench
            .problems()
            .iter()
            .map(|problem| ConfigProblemSummary {
                key: problem.key.clone(),
                layer: problem.layer.name().to_owned(),
                code: problem.code.to_string(),
                severity: format!("{:?}", problem.severity).to_lowercase(),
                message: problem.message.clone(),
            })
            .collect(),
    };

    let output = &context.output;
    output.json(&response)?;

    let width = response
        .settings
        .iter()
        .map(|setting| setting.key.len())
        .max()
        .unwrap_or(0);

    output.heading("Settings");
    for setting in &response.settings {
        let rendered = render(&setting.value);
        let annotation = if setting.layer == ConfigLayer::Default.name() {
            output.styled(Style::Dim, &format!("({})", setting.layer))
        } else {
            output.styled(Style::Bold, &format!("({})", setting.layer))
        };
        output.line(format!(
            "  {:width$}  {rendered}  {annotation}",
            setting.key
        ));
    }

    output.blank();
    output.heading("Files");
    for file in &response.files {
        let state = if file.exists {
            output.styled(Style::Green, "present")
        } else {
            output.styled(Style::Dim, "absent")
        };
        output.line(format!("  {:9}  {}  {state}", file.layer, file.path));
    }

    if !response.problems.is_empty() {
        output.blank();
        output.heading("Rejected values");
        for problem in &response.problems {
            output.line(format!(
                "  {} {} {}: {}",
                output.styled(Style::Yellow, &problem.severity),
                problem.code,
                if problem.key.is_empty() {
                    "<file>"
                } else {
                    &problem.key
                },
                problem.message
            ));
        }
    }

    Ok(Exit::Success)
}

fn path(context: &mut Context) -> Result<Exit> {
    let response = ConfigPathResponse {
        config_dir: context.dirs.config_dir().as_str().to_owned(),
        cache_dir: context.dirs.cache_dir().as_str().to_owned(),
        data_dir: context.dirs.data_dir().as_str().to_owned(),
        files: context
            .files
            .iter()
            .map(|file| ConfigFileSummary {
                layer: file.layer.name().to_owned(),
                path: file.path.as_str().to_owned(),
                exists: file.exists,
            })
            .collect(),
    };

    let output = &context.output;
    output.json(&response)?;

    output.heading("Directories");
    output.field(14, "configuration", &response.config_dir);
    output.field(14, "cache", &response.cache_dir);
    output.field(14, "data", &response.data_dir);

    output.blank();
    output.heading("Configuration files, in ascending precedence");
    for file in &response.files {
        let state = if file.exists { "present" } else { "absent" };
        output.line(format!("  {:9}  {}  ({state})", file.layer, file.path));
    }

    Ok(Exit::Success)
}

/// Emit the JSON Schema generated from the configuration types.
///
/// Generated, never hand-written: `docs/DEPENDENCIES.md` §3.8 is explicit that a hand-written
/// schema is a second definition of every setting, whose failure mode is a settings interface that
/// offers a value the parser rejects. The IDE's Settings dialog is built from this output.
///
/// The schema is the whole answer, so it goes to standard output in both modes.
fn schema(context: &mut Context) -> Result<Exit> {
    let schema = lilycore::config::json_schema_for::<CoreConfig>();
    let output = &context.output;

    if output.is_json() {
        output.json(&schema)?;
    } else {
        output.line(serde_json::to_string_pretty(&schema)?);
    }

    Ok(Exit::Success)
}

/// Flatten a TOML document into dotted keys, so that each leaf can be annotated with its layer.
///
/// The dotted key is the same spelling `lilycore::config` uses internally, which is what makes
/// [`Resolution::origin`](lilycore::config::Resolution::origin) answer for it.
fn flatten(value: &toml::Value, prefix: String, into: &mut Vec<(String, toml::Value)>) {
    match value {
        toml::Value::Table(table) => {
            for (key, child) in table {
                let dotted = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(child, dotted, into);
            }
        }
        leaf => into.push((prefix, leaf.clone())),
    }
}

/// A TOML leaf as JSON, so that the `--json` output has the shape the setting has.
fn to_json(value: &toml::Value) -> serde_json::Value {
    match value {
        toml::Value::String(text) => serde_json::Value::String(text.clone()),
        toml::Value::Integer(number) => serde_json::Value::from(*number),
        toml::Value::Float(number) => serde_json::Number::from_f64(*number)
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        toml::Value::Boolean(flag) => serde_json::Value::Bool(*flag),
        other => serde_json::Value::String(other.to_string()),
    }
}

/// A TOML leaf as a person reads it.
fn render(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => "not set".to_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn flattening_produces_the_dotted_keys_lilycore_annotates() {
        let document: toml::Value = toml::from_str(
            "position_encoding = \"utf-16\"\n[log]\nlevel = \"info\"\n[watcher]\ndebounce_ms = 200\n",
        )
        .unwrap();

        let mut flat = Vec::new();
        flatten(&document, String::new(), &mut flat);
        let keys: Vec<&str> = flat.iter().map(|(key, _)| key.as_str()).collect();

        assert_eq!(
            keys,
            ["log.level", "position_encoding", "watcher.debounce_ms"]
        );
    }

    #[test]
    fn a_leaf_keeps_its_type_in_json_rather_than_becoming_a_string() {
        assert_eq!(to_json(&toml::Value::Integer(200)), serde_json::json!(200));
        assert_eq!(
            to_json(&toml::Value::Boolean(true)),
            serde_json::json!(true)
        );
        assert_eq!(
            to_json(&toml::Value::String("info".to_owned())),
            serde_json::json!("info")
        );
    }

    #[test]
    fn a_string_renders_without_its_quotation_marks_and_a_number_keeps_its_shape() {
        assert_eq!(render(&serde_json::json!("info")), "info");
        assert_eq!(render(&serde_json::json!(200)), "200");
        assert_eq!(render(&serde_json::Value::Null), "not set");
    }
}
