// SPDX-License-Identifier: MIT OR Apache-2.0

//! `toolchain/*` — the LilyPond Toolchain Manager's domain operations.
//!
//! `lilytool` and the CLI know the answers; this domain is how the IDE asks them. So every handler
//! below is thin, and the interesting work is in `lilytool::discovery`, `lilytool::registration`
//! and `lilytool::resolve`.
//!
//! # Where a binding is read from
//!
//! `bindings_for` is the one place that turns configuration files into
//! [`ScopedBinding`]s, so the IDE, `toolchain/resolve` and a build all see the same precedence:
//!
//! | Scope | Where it is written |
//! |---|---|
//! | `session` | nowhere — passed to one build, never persisted |
//! | `target` | `<project>/.lilyforge/config.toml`, `toolchain.targets.<target key>` |
//! | `workspace` | `<project>/.lilyforge/config.toml`, `toolchain.binary` |
//! | `user` | `<config dir>/config.toml`, `toolchain.binary` |
//!
//! No binding is ever written to `lilyforge.toml`. A binding is an absolute path on one machine,
//! and the manifest is shared with collaborators and checked into version control.

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilytool::registration::{RegistrationOutcome, RegistrationStore, Registrations};
use lilytool::resolve::{BindingScope, ScopedBinding};
use lilytool::{DiscoveryOptions, Platform, Toolchain, VersionRequirement};
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::build::ToolchainDto;
use crate::dto::toolchain::{
    BindToolchainParamsDto, BindingScopeDto, RegisterToolchainParamsDto, RejectedCandidateDto,
    ResolveToolchainParamsDto, ToolchainBinaryParamsDto, ToolchainEntryDto, ToolchainInventoryDto,
    ToolchainMutationResultDto, ToolchainRegistrationDto, ToolchainResolutionDto,
    UnresolvedBindingDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{
    apply_setting, ensure_toolchain_registry, rediscover_toolchains, settings_file_for, to_value,
    ShellState,
};

/// The dotted key a scope-wide binding is written under.
const BINDING_KEY: &str = "toolchain.binary";

/// Register every `toolchain/*` method. Called alongside
/// [`crate::handlers::register_shell_handlers`], never instead of it.
pub fn register_toolchain_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("toolchain/inventory", handle_inventory);
    route!("toolchain/rescan", handle_rescan);
    route!("toolchain/register", handle_register);
    route!("toolchain/forget", handle_forget);
    route!("toolchain/label", handle_label);
    route!("toolchain/validate", handle_validate);
    route!("toolchain/resolve", handle_resolve);
    route!("toolchain/bind", handle_bind);
    route!("toolchain/unbind", handle_unbind);
}

/// `toolchain/inventory`: everything the manager lists — installations, refusals, unresolved
/// bindings, and the platform's own installation advice.
async fn handle_inventory(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    ensure_toolchain_registry(&state, token).await?;
    to_value(&inventory(&state).await?)
}

/// `toolchain/rescan`: discard the capability cache and probe again — the same thing
/// `lilyforge toolchain refresh` does, plus a re-read of the user's registrations so an
/// installation registered a moment ago appears without a restart.
async fn handle_rescan(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    {
        // Clearing the probe cache is what makes this a *rescan* rather than a re-list: without
        // it, an installation that was upgraded in place still reports its old capabilities.
        let cache_dir = state.runtime_cache_dir.clone();
        let removed = tokio::task::spawn_blocking(move || {
            lilytool::CapabilityCache::under(&cache_dir).and_then(|cache| cache.clear())
        })
        .await
        .map_err(|error| BridgeError::internal(format!("cache clear panicked: {error}")))?;
        match removed {
            Ok(count) => tracing::info!(count, "cleared the capability cache"),
            Err(error) => tracing::warn!(%error, "cannot clear the capability cache"),
        }
    }
    rediscover_toolchains(&state, token).await?;
    mutation_result(&state, "Rescanned.".to_owned()).await
}

/// `toolchain/register`: remember an installation the user pointed at.
///
/// Accepts every form `lilytool` does — an application bundle, an installation prefix, a `bin`
/// directory or the executable itself — because that is what a user pastes or picks. Canonicalises
/// first, so registering an alias of an installation that is already known says so rather than
/// producing a second row for it.
///
/// **Registers a reference.** Nothing is downloaded, copied or installed.
async fn handle_register(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: RegisterToolchainParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let path = VfsPath::new(&params.path).map_err(|error| {
        BridgeError::invalid_request(format!("`{}` is not a usable path: {error}", params.path))
    })?;

    // Identify before recording, so a path that is not a LilyPond is refused with `lilytool`'s own
    // reason instead of being persisted and then reported as broken on every later start-up.
    let identified = identify(&path, &token).await?;

    let store = store(&state)?;
    let mut registrations = load(&store)?;
    let outcome = registrations.register(identified.binary(), params.label.clone());
    save(&store, &registrations)?;

    rediscover_toolchains(&state, token).await?;
    let summary = match outcome {
        RegistrationOutcome::Added => format!(
            "Registered LilyPond {} at {}.",
            identified.version(),
            identified.binary()
        ),
        RegistrationOutcome::AlreadyKnown { as_registered } => format!(
            "Already registered as {as_registered}; this is the same installation as {}.",
            identified.binary()
        ),
    };
    mutation_result(&state, summary).await
}

/// `toolchain/forget`: drop a manual registration.
///
/// **Never deletes software.** The installation stays on disk and, if automatic discovery can see
/// it, stays in the inventory — it simply stops being one the user declared.
async fn handle_forget(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ToolchainBinaryParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let binary = VfsPath::new(&params.binary).map_err(|error| {
        BridgeError::invalid_request(format!("`{}` is not a usable path: {error}", params.binary))
    })?;

    let store = store(&state)?;
    let mut registrations = load(&store)?;
    let existed = registrations.forget(&binary);
    save(&store, &registrations)?;
    rediscover_toolchains(&state, token).await?;

    let summary = if existed {
        format!("Forgotten. {binary} is still installed; only the registration is gone.")
    } else {
        format!("{binary} was not a manual registration; nothing changed.")
    };
    mutation_result(&state, summary).await
}

/// `toolchain/label`: name an installation, or clear its name. Never changes binary identity.
async fn handle_label(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ToolchainBinaryParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let binary = VfsPath::new(&params.binary).map_err(|error| {
        BridgeError::invalid_request(format!("`{}` is not a usable path: {error}", params.binary))
    })?;

    let store = store(&state)?;
    let mut registrations = load(&store)?;
    if !registrations.set_label(&binary, params.label.clone()) {
        // Labelling a discovered installation implicitly registers it: the user has expressed an
        // opinion about it, which is what a registration *is*.
        registrations.register(&binary, params.label.clone());
    }
    save(&store, &registrations)?;
    rediscover_toolchains(&state, token).await?;

    let summary = match &params.label {
        Some(label) => format!("Labelled `{label}`."),
        None => "Label cleared.".to_owned(),
    };
    mutation_result(&state, summary).await
}

/// `toolchain/validate`: re-probe one installation, ignoring the capability cache.
///
/// A binary that has been replaced on disk has a different fingerprint, so the answer changes and
/// the Toolchain Manager's "last validated" line moves.
async fn handle_validate(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ToolchainBinaryParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let binary = VfsPath::new(&params.binary).map_err(|error| {
        BridgeError::invalid_request(format!("`{}` is not a usable path: {error}", params.binary))
    })?;

    let identified = identify(&binary, &token).await?;
    rediscover_toolchains(&state, token).await?;
    mutation_result(
        &state,
        format!(
            "Validated: LilyPond {} at {}.",
            identified.version(),
            identified.binary()
        ),
    )
    .await
}

/// `toolchain/resolve`: the **Why this LilyPond?** answer for one target, or for the project as a
/// whole.
async fn handle_resolve(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ResolveToolchainParamsDto = if params.is_null() {
        ResolveToolchainParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };

    ensure_toolchain_registry(&state, token).await?;
    let bindings = bindings_for(
        &state,
        params.target.as_deref(),
        params.session_override.as_deref(),
    )
    .await;
    let requirement = requirement(&state).await;

    let cache = state.cache.lock().await;
    let registry = cache
        .toolchains
        .as_ref()
        .ok_or_else(|| BridgeError::internal("the toolchain registry is not populated"))?;
    let resolution = lilytool::resolve::resolve(registry, &bindings, &requirement);
    to_value(&ToolchainResolutionDto::project(&resolution, params.target))
}

/// `toolchain/bind`: write a binding at one persistent scope.
async fn handle_bind(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: BindToolchainParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let binary = params.binary.clone().ok_or_else(|| {
        BridgeError::invalid_request("`binary` is required; use `toolchain/unbind` to clear one")
    })?;
    write_binding(&state, &params, Some(binary.clone())).await?;
    rediscover_toolchains(&state, token).await?;
    mutation_result(
        &state,
        format!(
            "{} now uses {binary}.",
            scope_phrase(params.scope, params.target.as_deref())
        ),
    )
    .await
}

/// `toolchain/unbind`: clear a binding at one persistent scope, so the next layer down decides.
async fn handle_unbind(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: BindToolchainParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    write_binding(&state, &params, None).await?;
    rediscover_toolchains(&state, token).await?;
    mutation_result(
        &state,
        format!(
            "{} no longer names a LilyPond.",
            scope_phrase(params.scope, params.target.as_deref())
        ),
    )
    .await
}

/// Write (or clear) the binding `params` names.
async fn write_binding(
    state: &Arc<ShellState>,
    params: &BindToolchainParamsDto,
    binary: Option<String>,
) -> Result<(), BridgeError> {
    let scope = BindingScope::from(params.scope);
    if !scope.is_persistent() {
        return Err(BridgeError::invalid_request(
            "a session override is passed to one build and never written; pass it as \
             `build/run`'s `toolchain` instead",
        ));
    }

    let (settings_scope, key) = match scope {
        BindingScope::Target => {
            let target = params.target.as_deref().ok_or_else(|| {
                BridgeError::invalid_request("a target-scoped binding needs a `target`")
            })?;
            (
                crate::config::SettingsScope::Workspace,
                lilycore::config::join_key("toolchain.targets", target),
            )
        }
        BindingScope::Workspace => (
            crate::config::SettingsScope::Workspace,
            BINDING_KEY.to_owned(),
        ),
        // `Session` is refused above; `User` is the only case left.
        _ => (crate::config::SettingsScope::User, BINDING_KEY.to_owned()),
    };

    let file = settings_file_for(state, settings_scope).await?;
    tokio::task::spawn_blocking(move || apply_setting(&file, &key, binary.map(toml::Value::String)))
        .await
        .map_err(|error| BridgeError::internal(format!("binding write panicked: {error}")))?
}

/// A phrase naming what a binding write changed, for the notification the manager shows.
fn scope_phrase(scope: BindingScopeDto, target: Option<&str>) -> String {
    match (scope, target) {
        (BindingScopeDto::Target, Some(target)) => format!("Target `{target}`"),
        (BindingScopeDto::Target, None) => "This target".to_owned(),
        (BindingScopeDto::Workspace, _) => "This project".to_owned(),
        (BindingScopeDto::User, _) => "Your default".to_owned(),
        (BindingScopeDto::Session, _) => "This build".to_owned(),
    }
}

/// Every binding that applies, highest precedence first.
///
/// The one place configuration becomes precedence, so the status bar, the Build Manager and a real
/// build cannot disagree about which LilyPond is in play.
pub(crate) async fn bindings_for(
    state: &Arc<ShellState>,
    target: Option<&str>,
    session_override: Option<&str>,
) -> Vec<ScopedBinding> {
    let project_root = {
        let cache = state.cache.lock().await;
        cache.live.as_ref().map(|live| live.project.root().clone())
    };
    bindings_from(state, project_root.as_ref(), target, session_override)
}

/// [`bindings_for`] with the project root supplied.
///
/// The lock-free form, for the two callers that already hold `ShellState`'s cache lock — the
/// auto-build-on-save path and the trace-collecting rebuild. Taking the lock again from inside
/// those would deadlock, and duplicating the precedence rules to avoid it is exactly the drift
/// this function exists to prevent.
pub(crate) fn bindings_from(
    state: &Arc<ShellState>,
    project_root: Option<&VfsPath>,
    target: Option<&str>,
    session_override: Option<&str>,
) -> Vec<ScopedBinding> {
    let mut bindings = Vec::new();
    if let Some(binary) = session_override {
        bindings.push(ScopedBinding::new(BindingScope::Session, binary));
    }

    let user_file = state.dirs.config_dir.join("config.toml").ok();
    let workspace_file =
        project_root.and_then(|root| lilycore::config::workspace_config_file(root).ok());

    let workspace = workspace_file.as_ref().map(read_toml);
    let user = user_file.as_ref().map(read_toml);

    if let Some(key) = target {
        // A target binding is a *local* working choice, so the workspace file is where it lives;
        // the user file is still consulted, for a user who pins one target across projects.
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

/// `toolchain.binary` in one already-read document.
fn scope_binding(document: &toml::Value) -> Option<String> {
    document
        .get("toolchain")?
        .get("binary")?
        .as_str()
        .map(str::to_owned)
}

/// `toolchain.targets.<key>` in one already-read document.
fn target_binding(document: &toml::Value, key: &str) -> Option<String> {
    document
        .get("toolchain")?
        .get("targets")?
        .get(key)?
        .as_str()
        .map(str::to_owned)
}

/// Read one configuration file as TOML, or an empty table.
///
/// A missing or malformed file is an empty document, never an error: this is the *reading* half of
/// configuration, and `resolve_settings` already quarantines and reports a file that will not
/// parse. Failing a toolchain resolution because a settings file has a typo would make an
/// unrelated mistake look like a missing LilyPond.
fn read_toml(path: &VfsPath) -> toml::Value {
    std::fs::read_to_string(path.as_std_path())
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_else(|| toml::Value::Table(toml::Table::new()))
}

/// What the open project asks for, or [`VersionRequirement::Newest`] when none is open.
pub(crate) async fn requirement(state: &Arc<ShellState>) -> VersionRequirement {
    let cache = state.cache.lock().await;
    cache
        .live
        .as_ref()
        .map_or(VersionRequirement::Newest, |live| {
            live.project.toolchain_requirement()
        })
}

/// The inventory as it now stands.
pub(crate) async fn inventory(
    state: &Arc<ShellState>,
) -> Result<ToolchainInventoryDto, BridgeError> {
    let bindings = bindings_for(state, None, None).await;
    let requirement = requirement(state).await;
    let has_project = {
        let cache = state.cache.lock().await;
        cache.live.is_some()
    };

    let cache = state.cache.lock().await;
    let registry = cache
        .toolchains
        .as_ref()
        .ok_or_else(|| BridgeError::internal("the toolchain registry is not populated"))?;

    let discovery_default = registry
        .default()
        .map(|toolchain| toolchain.binary().clone());
    let toolchains = registry
        .all()
        .iter()
        .map(|toolchain| {
            let registration = registry
                .registrations()
                .entries
                .iter()
                .find(|entry| entry.binary == toolchain.binary().as_str());
            ToolchainEntryDto {
                toolchain: ToolchainDto::from(toolchain),
                label: registry.label_of(toolchain.binary()).map(str::to_owned),
                registered: registry.is_registered(toolchain.binary()),
                registered_as: registration
                    .filter(|entry| entry.as_registered != entry.binary)
                    .map(|entry| entry.as_registered.clone()),
                is_discovery_default: discovery_default.as_ref() == Some(toolchain.binary()),
                compatibility: crate::dto::toolchain::compatibility_of(
                    toolchain,
                    has_project.then_some(&requirement),
                ),
                bound_at: bindings
                    .iter()
                    .filter(|binding| binds(binding, toolchain))
                    .map(|binding| BindingScopeDto::from(binding.scope))
                    .collect(),
            }
        })
        .collect();

    Ok(ToolchainInventoryDto {
        toolchains,
        rejected: registry
            .rejected()
            .iter()
            .map(RejectedCandidateDto::from)
            .collect(),
        unresolved: registry
            .unresolved()
            .iter()
            .map(UnresolvedBindingDto::from)
            .collect(),
        platform: Platform::HOST.to_string(),
        installation_advice: Platform::HOST.installation_advice().to_owned(),
        override_variable: lilytool::discovery::OVERRIDE_VARIABLE.to_owned(),
        requirement: has_project.then(|| requirement.to_string()),
        minimum_supported_version: lilytool::MINIMUM_SUPPORTED_VERSION.to_string(),
    })
}

/// Whether `binding` names `toolchain`, comparing canonical paths so a binding written as a
/// symlink still recognises the installation behind it.
fn binds(binding: &ScopedBinding, toolchain: &Toolchain) -> bool {
    VfsPath::new(&binding.binary).is_ok_and(|path| {
        &path == toolchain.binary()
            || lilytool::canonical_binary(&path) == lilytool::canonical_binary(toolchain.binary())
    })
}

/// The inventory plus the registrations plus a one-line summary — what every mutating call
/// answers, so a client never renders a stale list after changing something.
async fn mutation_result(state: &Arc<ShellState>, summary: String) -> HandlerResult {
    let inventory = inventory(state).await?;
    let registrations = {
        let cache = state.cache.lock().await;
        cache
            .toolchains
            .as_ref()
            .map(|registry| {
                registry
                    .registrations()
                    .entries
                    .iter()
                    .map(ToolchainRegistrationDto::from)
                    .collect()
            })
            .unwrap_or_default()
    };
    to_value(&ToolchainMutationResultDto {
        inventory,
        registrations,
        summary,
    })
}

/// Probe one path, on a blocking task, and report `lilytool`'s own refusal reason if it is not a
/// usable LilyPond.
///
/// Accepts an installation prefix or a bundle as well as an executable, because
/// [`DiscoveryOptions::only_explicit`] does — which is the whole reason registration takes "every
/// form `lilytool` supports" rather than an executable path alone.
async fn identify(path: &VfsPath, token: &CancellationToken) -> Result<Toolchain, BridgeError> {
    let path = path.clone();
    let token = token.clone();
    let report = tokio::task::spawn_blocking(move || {
        lilytool::ToolchainDiscovery::new()
            .discover(&DiscoveryOptions::only_explicit(vec![path]), &token)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("toolchain probe panicked: {error}")))?
    .map_err(|error| BridgeError::internal(format!("cannot probe that path: {error}")))?;

    if let Some(toolchain) = report.toolchains.into_iter().next() {
        return Ok(toolchain);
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
        .unwrap_or_else(|| "no LilyPond executable was found there".to_owned());
    Err(BridgeError::invalid_request(reason))
}

/// The registrations document for this session.
fn store(state: &Arc<ShellState>) -> Result<RegistrationStore, BridgeError> {
    RegistrationStore::under(&state.dirs.config_dir).map_err(|error| {
        BridgeError::internal(format!("cannot resolve the registrations file: {error}"))
    })
}

/// Read it, reporting a refusal by name rather than silently starting from empty — a document this
/// build will not read is the user's own file, and quietly replacing it would lose their
/// registrations.
fn load(store: &RegistrationStore) -> Result<Registrations, BridgeError> {
    store.load().map_err(|error| {
        BridgeError::internal(format!(
            "cannot read {}: {error}; move it aside to start again",
            store.path()
        ))
    })
}

/// Write it, atomically.
fn save(store: &RegistrationStore, registrations: &Registrations) -> Result<(), BridgeError> {
    store
        .save(registrations)
        .map_err(|error| BridgeError::internal(format!("cannot write {}: {error}", store.path())))
}
