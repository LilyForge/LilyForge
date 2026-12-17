// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge toolchain` — what LilyPond is on this machine, and why.

use anyhow::Result;
use clap::{Args, Subcommand};
use lilybridge::dto::build::ToolchainDto;
use lilycore::vfs::VfsPath;
use lilytool::registration::{RegistrationOutcome, RegistrationStore};
use lilytool::resolve::{BindingScope, ScopedBinding};
use lilytool::{DiscoveryOptions, Platform, Toolchain, VersionRequirement};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    RejectedSummary, ToolchainCheckResponse, ToolchainInfoResponse, ToolchainListResponse,
    ToolchainRefreshResponse, ToolchainResolveResponse, ToolchainSummary, UnresolvedBindingSummary,
};
use crate::output::Style;

/// The `toolchain` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List every LilyPond installation that was found.
    List,
    /// Show everything known about one installation, including its full capability set.
    Info(InfoArgs),
    /// Verify that a usable LilyPond exists, and say how to install one if not.
    Check,
    /// Discard the capability cache and probe again.
    Refresh,
    /// Remember an installation LilyForge did not find on its own.
    ///
    /// Registers a *reference*: nothing is downloaded, copied or installed, and `forget` never
    /// deletes software.
    Add(AddArgs),
    /// Drop a manual registration. The installation stays on disk.
    Forget(BinaryArgs),
    /// Give an installation a name, or clear the name it has.
    Label(LabelArgs),
    /// Explain which LilyPond a build would use, and why.
    Resolve(ResolveArgs),
    /// Bind a scope to one installation.
    Use(UseArgs),
    /// Clear a scope's binding, so the next layer down decides.
    Unset(ScopeArgs),
}

/// Arguments for `toolchain add`.
#[derive(Debug, Args)]
pub(crate) struct AddArgs {
    /// An application bundle, an installation prefix, a `bin` directory, or the executable itself.
    #[arg(value_name = "PATH")]
    pub(crate) path: camino::Utf8PathBuf,
    /// A name for it.
    #[arg(long, value_name = "LABEL")]
    pub(crate) label: Option<String>,
}

/// Arguments for `toolchain forget`.
#[derive(Debug, Args)]
pub(crate) struct BinaryArgs {
    /// The installation's executable path.
    #[arg(value_name = "PATH")]
    pub(crate) path: camino::Utf8PathBuf,
}

/// Arguments for `toolchain label`.
#[derive(Debug, Args)]
pub(crate) struct LabelArgs {
    /// The installation's executable path.
    #[arg(value_name = "PATH")]
    pub(crate) path: camino::Utf8PathBuf,
    /// The new name. Omit to clear it.
    #[arg(value_name = "LABEL")]
    pub(crate) label: Option<String>,
}

/// Arguments for `toolchain resolve`.
#[derive(Debug, Args)]
pub(crate) struct ResolveArgs {
    /// The project root whose requirement and bindings to resolve against. Defaults to the
    /// current directory.
    #[arg(value_name = "PATH")]
    pub(crate) path: Option<camino::Utf8PathBuf>,
    /// Explain the resolution for this build target, so a target-scoped binding is considered.
    #[arg(long, value_name = "TARGET")]
    pub(crate) target: Option<String>,
}

/// Arguments for `toolchain use`.
#[derive(Debug, Args)]
pub(crate) struct UseArgs {
    /// The installation's executable path.
    #[arg(value_name = "PATH")]
    pub(crate) path: camino::Utf8PathBuf,
    /// Which scope to write: `user` or `workspace`.
    #[arg(long, value_name = "SCOPE", default_value = "user")]
    pub(crate) scope: String,
    /// With `--scope workspace`, bind only this build target rather than the whole project.
    #[arg(long, value_name = "TARGET")]
    pub(crate) target: Option<String>,
    /// The project root, for `--scope workspace`. Defaults to the current directory.
    #[arg(long, value_name = "PATH")]
    pub(crate) project: Option<camino::Utf8PathBuf>,
}

/// Arguments for `toolchain unset`.
#[derive(Debug, Args)]
pub(crate) struct ScopeArgs {
    /// Which scope to clear: `user` or `workspace`.
    #[arg(long, value_name = "SCOPE", default_value = "user")]
    pub(crate) scope: String,
    /// With `--scope workspace`, clear only this build target's binding.
    #[arg(long, value_name = "TARGET")]
    pub(crate) target: Option<String>,
    /// The project root, for `--scope workspace`. Defaults to the current directory.
    #[arg(long, value_name = "PATH")]
    pub(crate) project: Option<camino::Utf8PathBuf>,
}

/// Arguments for `toolchain info`.
#[derive(Debug, Args)]
pub(crate) struct InfoArgs {
    /// Which installation to describe. Defaults to the one that would be used.
    #[arg(long, value_name = "PATH")]
    pub(crate) path: Option<camino::Utf8PathBuf>,
}

/// Run a `toolchain` subcommand.
///
/// # Errors
///
/// Whatever discovery or the cache reports. A machine with no LilyPond is **not** an error here: it
/// is [`Exit::NoToolchain`], which `check` and `info` return and `list` does not.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::List => list(context),
        Command::Info(args) => info(context, args.path.as_deref()),
        Command::Check => check(context),
        Command::Refresh => refresh(context),
        Command::Add(args) => add(context, args),
        Command::Forget(args) => forget(context, args),
        Command::Label(args) => label(context, args),
        Command::Resolve(args) => resolve(context, args),
        Command::Use(args) => bind(context, args),
        Command::Unset(args) => unbind(context, args),
    }
}

fn list(context: &mut Context) -> Result<Exit> {
    let registry = context.registry()?;
    let default_binary = registry
        .default()
        .map(|toolchain| toolchain.binary().clone());

    let response = ToolchainListResponse {
        toolchains: registry
            .all()
            .iter()
            .map(|toolchain| {
                let is_default = default_binary.as_ref() == Some(toolchain.binary());
                ToolchainSummary::of(toolchain, is_default)
            })
            .collect(),
        rejected: registry
            .rejected()
            .iter()
            .map(RejectedSummary::of)
            .collect(),
        unresolved: registry
            .unresolved()
            .iter()
            .map(UnresolvedBindingSummary::of)
            .collect(),
    };

    let output = &context.output;
    output.json(&response)?;

    if response.toolchains.is_empty() {
        output.line("No LilyPond installation was found.");
    }
    for summary in &response.toolchains {
        let marker = if summary.is_default { "*" } else { " " };
        output.line(format!(
            "{marker} {} {}",
            output.styled(Style::Bold, &summary.version),
            summary.binary
        ));
        output.field(14, "data tree", &summary.datadir);
        output.field(
            14,
            "guile",
            summary.guile_version.as_deref().unwrap_or("not reported"),
        );
        output.field(14, "found via", summary.discovered_via.describe());
        output.field(14, "identified", summary.identified_via.to_string());
    }

    if !response.rejected.is_empty() {
        output.blank();
        output.heading(format!(
            "{} candidate(s) were considered and refused:",
            response.rejected.len()
        ));
        for rejected in &response.rejected {
            output.line(format!(
                "  {} — {}",
                output.styled(Style::Dim, &rejected.path),
                rejected.reason
            ));
        }
    }

    // Distinct from the list above, and worth its own heading: a path somebody *asked for* and did
    // not get is a different problem from a program that turned out not to be LilyPond
    //. Shown even when installations were found, because that is exactly the
    // case where it used to be invisible — a lower layer supplied one and nothing said the pinned
    // installation had gone.
    if !response.unresolved.is_empty() {
        output.blank();
        output.heading(format!(
            "{} explicitly named path(s) could not be resolved:",
            response.unresolved.len()
        ));
        for unresolved in &response.unresolved {
            output.line(format!(
                "  {} ({}) — {}",
                output.styled(Style::Yellow, &unresolved.value),
                unresolved.source,
                unresolved.reason
            ));
        }
    }

    if response.toolchains.is_empty() {
        // Exit `3`, not `0`. An empty list is a true answer to the question asked, and it was
        // tempting to call that success — but a script running `toolchain list` on a bare machine
        // has to be able to tell "nothing installed" from "here is the list", and comparing an
        // exit code is how a script does that. The JSON document is still on standard output, so
        // `--json` stays parseable either way; the advice goes to standard error.
        //
        // Without the refused candidates: this command has just listed them on standard output,
        // and saying the same thing twice in one screen of terminal is worse than saying it once.
        report_absence(context, Rejections::AlreadyShown);
        return Ok(Exit::NoToolchain);
    }

    Ok(Exit::Success)
}

fn info(context: &mut Context, path: Option<&camino::Utf8Path>) -> Result<Exit> {
    let wanted = path.map(VfsPath::new).transpose()?;

    // Cloned out of the registry so that the borrow ends here: everything below writes through
    // `context.output`, and a `Toolchain` is a handful of paths and a probed option list.
    let (toolchain, default_binary, rejection) = {
        let registry = context.registry()?;
        let selected = match &wanted {
            Some(path) => registry.by_path(path),
            None => registry.default(),
        };
        let rejection = wanted.as_ref().and_then(|path| {
            registry
                .rejected()
                .iter()
                .find(|candidate| &candidate.path == path)
                .map(|candidate| candidate.reason.clone())
        });
        (
            selected.cloned(),
            registry
                .default()
                .map(|toolchain| toolchain.binary().clone()),
            rejection,
        )
    };

    let Some(toolchain) = toolchain else {
        if let Some(path) = &wanted {
            context
                .output
                .note(format!("No usable LilyPond at {path}."));
            if let Some(reason) = rejection {
                context.output.note(format!("  {reason}"));
            }
            context
                .output
                .advice(Exit::NoToolchain, "no suitable toolchain");
        } else {
            report_absence(context, Rejections::Include);
        }
        return Ok(Exit::NoToolchain);
    };

    let response = describe(&toolchain, default_binary.as_ref());
    context.output.json(&response)?;
    render_info(context, &toolchain, &response);
    Ok(Exit::Success)
}

/// The human rendering of `toolchain info`.
///
/// Split out because the JSON half and the prose half are two jobs, and together they are longer
/// than one function should be.
fn render_info(context: &Context, toolchain: &Toolchain, response: &ToolchainInfoResponse) {
    let output = &context.output;

    output.heading(format!(
        "LilyPond {} at {}",
        response.toolchain.version, response.toolchain.binary
    ));
    output.field(18, "data tree", &response.toolchain.datadir);
    output.field(18, "scheme modules", &response.toolchain.scm_dir);
    output.field(18, "init files", &response.toolchain.ly_dir);
    output.field(
        18,
        "guile",
        response
            .toolchain
            .guile_version
            .as_deref()
            .unwrap_or("not reported"),
    );
    output.field(
        18,
        "found via",
        response.toolchain.discovered_via.describe(),
    );
    output.field(
        18,
        "identified via",
        response.toolchain.identified_via.to_string(),
    );

    output.blank();
    output.heading("Companions");
    for (name, path) in toolchain.companions().present() {
        output.field(18, name, path.as_str());
    }
    for name in toolchain.companions().missing() {
        output.field(18, name, output.styled(Style::Dim, "not installed"));
    }

    output.blank();
    output.heading("Capabilities");
    let capabilities = &response.toolchain.capabilities;
    output.field(
        18,
        "backends",
        capabilities
            .backends
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    );
    output.field(18, "formats", capabilities.formats.join(", "));
    output.field(18, "-d options", capabilities.option_count.to_string());
    output.field(
        18,
        "probed",
        capabilities
            .probe_age_seconds
            .map_or_else(|| "just now".to_owned(), |age| format!("{age}s ago")),
    );

    if capabilities.missing_required.is_empty() {
        output.field(
            18,
            "required options",
            output.styled(Style::Green, "all present"),
        );
    } else {
        output.field(
            18,
            "required options",
            output.styled(
                Style::Red,
                &format!("missing {}", capabilities.missing_required.join(", ")),
            ),
        );
    }

    output.blank();
    output.heading("Every -d option, with its default");
    for option in &capabilities.options {
        output.field(
            30,
            &option.name,
            option.default.as_deref().unwrap_or("<no default>"),
        );
    }
}

fn check(context: &mut Context) -> Result<Exit> {
    let registry = context.registry()?;
    let usable = registry.default().is_some();

    let response = ToolchainCheckResponse {
        usable,
        toolchain: registry
            .default()
            .map(|toolchain| ToolchainSummary::of(toolchain, true)),
        rejected: registry
            .rejected()
            .iter()
            .map(RejectedSummary::of)
            .collect(),
        unresolved: registry
            .unresolved()
            .iter()
            .map(UnresolvedBindingSummary::of)
            .collect(),
        advice: (!usable).then(|| Platform::HOST.installation_advice().to_owned()),
    };

    let output = &context.output;
    output.json(&response)?;

    if let Some(summary) = &response.toolchain {
        output.line(format!(
            "{} LilyPond {} at {}",
            output.styled(Style::Green, "ok:"),
            summary.version,
            summary.binary
        ));
        return Ok(Exit::Success);
    }

    report_absence(context, Rejections::Include);
    Ok(Exit::NoToolchain)
}

fn refresh(context: &mut Context) -> Result<Exit> {
    // Discovery first, so that the registry knows which options to re-run with; `refresh` then
    // clears the cache and probes again.
    let cache_dir = context.dirs.cache_dir().clone();
    let token = context.token.clone();
    let cache = lilytool::CapabilityCache::under(&cache_dir)?;
    let removed = cache.clear()?;
    context.registry_mut()?.refresh(&token)?;

    let registry = context.registry()?;
    let default_binary = registry
        .default()
        .map(|toolchain| toolchain.binary().clone());
    let response = ToolchainRefreshResponse {
        entries_removed: removed,
        cache_dir: cache.directory().as_str().to_owned(),
        toolchains: registry
            .all()
            .iter()
            .map(|toolchain| {
                ToolchainSummary::of(
                    toolchain,
                    default_binary.as_ref() == Some(toolchain.binary()),
                )
            })
            .collect(),
    };

    let output = &context.output;
    output.json(&response)?;
    output.line(format!(
        "Cleared {} cache entr{} from {}.",
        response.entries_removed,
        if response.entries_removed == 1 {
            "y"
        } else {
            "ies"
        },
        response.cache_dir
    ));
    for summary in &response.toolchains {
        output.line(format!(
            "  re-probed LilyPond {} at {}",
            summary.version, summary.binary
        ));
    }

    Ok(Exit::Success)
}

/// Whether the absence report should list the refused candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rejections {
    /// List them: "I have LilyPond installed, why can't you see it?" is the next thing the user
    /// says, and the reasons are the answer.
    Include,
    /// The calling command has already shown them.
    AlreadyShown,
}

/// Say, on standard error, that there is nothing usable and what to do about it.
///
/// On standard error rather than standard output, so that `--json` stays parseable.
fn report_absence(context: &Context, rejections: Rejections) {
    let output = &context.output;
    output.note(format!(
        "No usable LilyPond {} or later was found on this {}.",
        lilytool::MINIMUM_SUPPORTED_VERSION,
        Platform::HOST
    ));

    if rejections == Rejections::Include {
        if let Some(registry) = context.registry_if_discovered() {
            for rejected in registry.rejected() {
                output.note(format!("  refused {}: {}", rejected.path, rejected.reason));
            }
        }
    }

    // Always, whichever branch the caller chose: an unresolved binding is the reason a machine with
    // a LilyPond on it can still end up here, and it is never shown by the rejected list.
    if let Some(registry) = context.registry_if_discovered() {
        for unresolved in registry.unresolved() {
            output.note(format!(
                "  could not resolve {}: {}",
                unresolved.value, unresolved.reason
            ));
        }
    }

    output.note("");
    output.note(Platform::HOST.installation_advice());
    output.note(format!(
        "Or point LilyForge at an installation with `--lilypond <path>` or the {} environment \
         variable.",
        lilytool::discovery::OVERRIDE_VARIABLE
    ));
    output.advice(Exit::NoToolchain, "no suitable toolchain");
}

/// Build the full description of one installation.
fn describe(toolchain: &Toolchain, default_binary: Option<&VfsPath>) -> ToolchainInfoResponse {
    ToolchainInfoResponse {
        toolchain: ToolchainDto::from(toolchain),
        is_default: default_binary == Some(toolchain.binary()),
    }
}

/// `toolchain add`: remember an installation, after probing it.
///
/// Probes **before** recording, so a path that is not a LilyPond is refused with `lilytool`'s own
/// reason instead of being written to the registrations file and reported as broken on every later
/// start-up. Registers a reference: nothing is installed.
fn add(context: &mut Context, args: &AddArgs) -> Result<Exit> {
    let path = VfsPath::new(&args.path)?;
    let Some(identified) = probe(context, &path)? else {
        return Ok(Exit::NoToolchain);
    };

    let store = registrations_store(context)?;
    let mut registrations = store.load()?;
    let outcome = registrations.register(identified.binary(), args.label.clone());
    store.save(&registrations)?;

    let already = matches!(outcome, RegistrationOutcome::AlreadyKnown { .. });
    let output = &context.output;
    output.json(&serde_json::json!({
        "registered": !already,
        "already-known": already,
        "binary": identified.binary().as_str(),
        "version": identified.version().to_string(),
        "label": args.label,
        "registrations-file": store.path().as_str(),
    }))?;
    if already {
        output.line(format!(
            "{} is already registered; this is the same installation.",
            identified.binary()
        ));
    } else {
        output.line(format!(
            "Registered LilyPond {} at {}.",
            identified.version(),
            identified.binary()
        ));
    }
    Ok(Exit::Success)
}

/// `toolchain forget`: drop a registration. Never touches the software on disk.
fn forget(context: &mut Context, args: &BinaryArgs) -> Result<Exit> {
    let path = VfsPath::new(&args.path)?;
    let store = registrations_store(context)?;
    let mut registrations = store.load()?;
    let existed = registrations.forget(&path);
    store.save(&registrations)?;

    let output = &context.output;
    output.json(&serde_json::json!({
        "forgotten": existed,
        "binary": path.as_str(),
        "registrations-file": store.path().as_str(),
    }))?;
    if existed {
        output.line(format!(
            "Forgotten. {path} is still installed; only the registration is gone."
        ));
        Ok(Exit::Success)
    } else {
        output.note(format!(
            "{path} was not a manual registration; nothing changed."
        ));
        Ok(Exit::NotFound)
    }
}

/// `toolchain label`: name an installation, or clear its name.
///
/// Labelling one discovery found implicitly registers it: the user has expressed an opinion about
/// it, which is what a registration is.
fn label(context: &mut Context, args: &LabelArgs) -> Result<Exit> {
    let path = VfsPath::new(&args.path)?;
    let store = registrations_store(context)?;
    let mut registrations = store.load()?;
    if !registrations.set_label(&path, args.label.clone()) {
        registrations.register(&path, args.label.clone());
    }
    store.save(&registrations)?;

    let output = &context.output;
    output.json(&serde_json::json!({
        "binary": path.as_str(),
        "label": args.label,
        "registrations-file": store.path().as_str(),
    }))?;
    match &args.label {
        Some(label) => output.line(format!("{path} is now labelled `{label}`.")),
        None => output.line(format!("Cleared the label on {path}.")),
    }
    Ok(Exit::Success)
}

/// `toolchain resolve`: **Why this LilyPond?**, headlessly.
///
/// The same five-layer walk the IDE shows, computed by the same `lilytool::resolve::resolve`, so
/// the two cannot drift into telling different stories about the same machine.
fn resolve(context: &mut Context, args: &ResolveArgs) -> Result<Exit> {
    let root = super::target::resolve_root(args.path.as_deref())?;
    let requirement = super::target::open(&root, &context.token)
        .map_or(VersionRequirement::Newest, |project| {
            project.toolchain_requirement()
        });
    let bindings = read_bindings(context, &root, args.target.as_deref());

    let registry = context.registry()?;
    let resolution = lilytool::resolve::resolve(registry, &bindings, &requirement);
    let response = ToolchainResolveResponse::of(&resolution, args.target.clone());

    let output = &context.output;
    output.json(&response)?;

    output.heading(format!("Resolving `{}`", response.requirement));
    for step in &response.steps {
        let rendered = match (&step.binary, step.outcome.as_str()) {
            (Some(binary), outcome) => format!("{outcome}: {binary}"),
            (None, outcome) => outcome.to_owned(),
        };
        let styled = match step.outcome.as_str() {
            "selected" => output.styled(Style::Green, &rendered),
            "unresolved" | "incompatible" => output.styled(Style::Yellow, &rendered),
            _ => output.styled(Style::Dim, &rendered),
        };
        output.field(34, &step.describes, styled);
        if let Some(reason) = &step.reason {
            output.line(format!("      {reason}"));
        }
    }

    output.blank();
    let Some(selected) = &response.selected else {
        report_absence(context, Rejections::Include);
        return Ok(Exit::NoToolchain);
    };
    output.line(format!(
        "{} LilyPond {} at {}",
        output.styled(Style::Green, "uses:"),
        selected.version,
        selected.binary
    ));
    if response.is_fallback {
        output.note(
            "Nothing binds this project to an installation; this is automatic discovery's choice.",
        );
    }
    if response.has_unresolved_binding {
        output.note(
            "A binding names a path that is not there, so this is a fallback rather than the \
             installation that was asked for.",
        );
    }
    Ok(Exit::Success)
}

/// `toolchain use`: bind a scope to one installation.
fn bind(context: &mut Context, args: &UseArgs) -> Result<Exit> {
    let path = VfsPath::new(&args.path)?;
    write_binding(
        context,
        &args.scope,
        args.target.as_deref(),
        args.project.as_deref(),
        Some(path.as_str()),
    )
}

/// `toolchain unset`: clear a scope's binding.
fn unbind(context: &mut Context, args: &ScopeArgs) -> Result<Exit> {
    write_binding(
        context,
        &args.scope,
        args.target.as_deref(),
        args.project.as_deref(),
        None,
    )
}

/// Write (or clear) `toolchain.binary`, or `toolchain.targets.<key>`, in the named scope's file.
///
/// The same two files the IDE writes — the user's `config.toml` and the project's
/// `.lilyforge/config.toml` — so a binding set here is the binding the IDE reads, and vice versa.
/// No binding is ever written to `lilyforge.toml`: a binding is an absolute path on this machine,
/// and the manifest is shared with collaborators.
fn write_binding(
    context: &mut Context,
    scope: &str,
    target: Option<&str>,
    project: Option<&camino::Utf8Path>,
    binary: Option<&str>,
) -> Result<Exit> {
    let file = match scope {
        "user" => {
            anyhow::ensure!(
                target.is_none(),
                "a target-scoped binding is written to the project, not to your user \
                 configuration; pass `--scope workspace`"
            );
            context.dirs.user_config_file()?
        }
        "workspace" => {
            let root = super::target::resolve_root(project)?;
            lilycore::config::workspace_config_file(&root)?
        }
        other => anyhow::bail!("`{other}` is not a scope; expected `user` or `workspace`"),
    };

    let key = match target {
        Some(target) => lilycore::config::join_key("toolchain.targets", target),
        None => "toolchain.binary".to_owned(),
    };
    lilybridge::handlers::apply_setting(
        &file,
        &key,
        binary.map(|binary| toml::Value::String(binary.to_owned())),
    )
    .map_err(|error| anyhow::anyhow!("{}", error.message))?;

    let output = &context.output;
    output.json(&serde_json::json!({
        "scope": scope,
        "target": target,
        "key": key,
        "binary": binary,
        "file": file.as_str(),
    }))?;
    match binary {
        Some(binary) => output.line(format!("{file}: {key} = {binary}")),
        None => output.line(format!("{file}: cleared {key}")),
    }
    Ok(Exit::Success)
}

/// Every binding that applies, highest precedence first — the CLI's own read of the same two files
/// the IDE writes.
fn read_bindings(context: &Context, root: &VfsPath, target: Option<&str>) -> Vec<ScopedBinding> {
    let user = context
        .dirs
        .user_config_file()
        .ok()
        .map(|path| read_toml(&path));
    let workspace = lilycore::config::workspace_config_file(root)
        .ok()
        .map(|path| read_toml(&path));

    let mut bindings = Vec::new();
    if let Some(key) = target {
        let found = workspace
            .as_ref()
            .and_then(|document| target_binding(document, key))
            .or_else(|| {
                user.as_ref()
                    .and_then(|document| target_binding(document, key))
            });
        if let Some(binary) = found {
            bindings.push(ScopedBinding::new(BindingScope::Target, binary));
        }
    }
    if let Some(binary) = workspace.as_ref().and_then(scope_binding) {
        bindings.push(ScopedBinding::new(BindingScope::Workspace, binary));
    }
    if let Some(binary) = user.as_ref().and_then(scope_binding) {
        bindings.push(ScopedBinding::new(BindingScope::User, binary));
    }
    bindings
}

fn scope_binding(document: &toml::Value) -> Option<String> {
    document
        .get("toolchain")?
        .get("binary")?
        .as_str()
        .map(str::to_owned)
}

fn target_binding(document: &toml::Value, key: &str) -> Option<String> {
    document
        .get("toolchain")?
        .get("targets")?
        .get(key)?
        .as_str()
        .map(str::to_owned)
}

/// One configuration file as TOML, or an empty table. A missing or malformed file contributes
/// nothing rather than failing a resolution — `lilyforge config show` is where a broken settings
/// file is reported.
fn read_toml(path: &VfsPath) -> toml::Value {
    std::fs::read_to_string(path.as_std_path())
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_else(|| toml::Value::Table(toml::Table::new()))
}

/// Probe one path, reporting `lilytool`'s own refusal reason when it is not a usable LilyPond.
fn probe(context: &mut Context, path: &VfsPath) -> Result<Option<Toolchain>> {
    let report = lilytool::ToolchainDiscovery::new().discover(
        &DiscoveryOptions::only_explicit(vec![path.clone()]),
        &context.token,
    )?;
    if let Some(toolchain) = report.toolchains.into_iter().next() {
        return Ok(Some(toolchain));
    }
    let reason = report
        .rejected
        .first()
        .map(|rejected| rejected.reason.clone())
        .or_else(|| {
            report
                .unresolved
                .first()
                .map(|unresolved| unresolved.reason.clone())
        })
        .unwrap_or_else(|| format!("no LilyPond executable was found at or under {path}"));
    context.output.note(reason);
    context
        .output
        .advice(Exit::NoToolchain, "that path is not a usable LilyPond");
    Ok(None)
}

/// Where manual registrations live for this run.
fn registrations_store(context: &Context) -> Result<RegistrationStore> {
    Ok(RegistrationStore::under(context.dirs.config_dir())?)
}
