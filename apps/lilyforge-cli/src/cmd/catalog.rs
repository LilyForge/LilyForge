// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge catalog` — the version-matched grob, interface, context and property database,
//! headlessly.
//!
//! # Which LilyPond answers
//!
//! `--version` if given, else the installation this machine would build with, else the newest
//! database this build embeds. Every answer states which release it describes and whether that is
//! the one asked for — a catalogue that silently answered for a different version than the one you
//! build with would be worse than no catalogue.
//!
//! **No LilyPond is executed.** The database was extracted from a real installation by
//! `cargo xtask gen-builtins` and is embedded in `lilyparse`; this command reads it.

use anyhow::Result;
use clap::{Args, Subcommand};
use lilyparse::builtins::catalog::{self, CatalogKind, CatalogQuery};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    CatalogEntryResponse, CatalogPropertyDefaultSummary, CatalogSearchResponse, CatalogSummary,
};
use crate::output::Style;

/// The `catalog` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Search grobs, interfaces, contexts and properties by name or description.
    Search(SearchArgs),
    /// Describe one grob: its class, interfaces and default property values.
    Grob(NameArgs),
    /// Describe one grob property: its type predicate, documentation and where it applies.
    Property(NameArgs),
    /// Describe one grob interface: its documentation, properties and the grobs that declare it.
    Interface(NameArgs),
    /// Describe one context type: its aliases, what it accepts and its default child.
    Context(NameArgs),
}

/// Arguments for `catalog search`.
#[derive(Debug, Args)]
pub(crate) struct SearchArgs {
    /// What to look for, case-insensitively. Omit to list everything.
    #[arg(value_name = "TEXT", default_value = "")]
    pub(crate) text: String,
    /// Restrict to one kind: `grob`, `interface`, `context` or `property`.
    #[arg(long, value_name = "KIND")]
    pub(crate) kind: Option<String>,
    /// Restrict to the properties one grob accepts.
    #[arg(long, value_name = "GROB")]
    pub(crate) grob: Option<String>,
    /// Show at most this many results.
    #[arg(long, value_name = "N")]
    pub(crate) limit: Option<usize>,
    /// Answer for this LilyPond release instead of the one this machine would build with.
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
}

/// Arguments for the four detail subcommands.
#[derive(Debug, Args)]
pub(crate) struct NameArgs {
    /// The canonical name, exactly as LilyPond spells it.
    #[arg(value_name = "NAME")]
    pub(crate) name: String,
    /// Answer for this LilyPond release instead of the one this machine would build with.
    #[arg(long, value_name = "VERSION")]
    pub(crate) version: Option<String>,
}

/// Run a `catalog` subcommand.
///
/// # Errors
///
/// If `--kind` or `--version` is not a value this build understands. A name that is simply not in
/// the database is [`Exit::NotFound`], not an error: "there is no such grob" is an answer.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::Search(args) => search(context, args),
        Command::Grob(args) => detail(context, args, CatalogKind::Grob),
        Command::Property(args) => detail(context, args, CatalogKind::Property),
        Command::Interface(args) => detail(context, args, CatalogKind::Interface),
        Command::Context(args) => detail(context, args, CatalogKind::Context),
    }
}

fn search(context: &mut Context, args: &SearchArgs) -> Result<Exit> {
    let kind = args
        .kind
        .as_deref()
        .map(|text| {
            CatalogKind::parse(text).ok_or_else(|| {
                anyhow::anyhow!("`{text}` is not a catalogue kind; expected grob, interface, context or property")
            })
        })
        .transpose()?;

    let (db, exact) = database(context, args.version.as_deref())?;
    let query = CatalogQuery {
        text: args.text.clone(),
        kind,
        grob: args.grob.clone(),
        limit: None,
    };
    let answer = catalog::search(db, &query);
    let total = answer.value.len();

    let response = CatalogSearchResponse {
        version: answer.version.to_string(),
        exact_version: exact,
        total,
        entries: answer
            .value
            .iter()
            .take(args.limit.unwrap_or(usize::MAX))
            .map(|entry| CatalogSummary {
                kind: entry.kind.name().to_owned(),
                name: entry.name.clone(),
                summary: entry.summary.clone(),
            })
            .collect(),
    };

    let output = &context.output;
    output.json(&response)?;

    report_version(context, &response.version, response.exact_version);
    for entry in &response.entries {
        context.output.line(format!(
            "  {:10}  {:32}  {}",
            context.output.styled(Style::Dim, &entry.kind),
            entry.name,
            entry.summary
        ));
    }
    if response.entries.len() < response.total {
        context.output.line(format!(
            "  … {} more (use --limit to widen)",
            response.total - response.entries.len()
        ));
    }
    if response.total == 0 {
        return Ok(Exit::NotFound);
    }
    Ok(Exit::Success)
}

fn detail(context: &mut Context, args: &NameArgs, kind: CatalogKind) -> Result<Exit> {
    let (db, exact) = database(context, args.version.as_deref())?;
    let base = CatalogEntryResponse {
        version: db.version().to_string(),
        exact_version: exact,
        kind: kind.name().to_owned(),
        name: args.name.clone(),
        found: false,
        class: None,
        type_predicate: None,
        description: String::new(),
        interfaces: Vec::new(),
        grobs: Vec::new(),
        properties: Vec::new(),
        accepts: Vec::new(),
        aliases: Vec::new(),
        default_child: None,
        defaults: Vec::new(),
    };
    let response = describe(db, &args.name, kind, &base);

    context.output.json(&response)?;
    report_version(context, &response.version, response.exact_version);

    if !response.found {
        context.output.note(format!(
            "LilyPond {} has no {} named `{}`.",
            response.version, response.kind, response.name
        ));
        return Ok(Exit::NotFound);
    }

    render(context, &response);
    Ok(Exit::Success)
}

/// Fill `base` in from the database, or leave it as the "not found" answer it already is.
fn describe(
    db: &'static BuiltinDb,
    name: &str,
    kind: CatalogKind,
    base: &CatalogEntryResponse,
) -> CatalogEntryResponse {
    match kind {
        CatalogKind::Grob => catalog::grob(db, name).map_or_else(
            || base.clone(),
            |answer| CatalogEntryResponse {
                found: true,
                class: Some(answer.value.class.clone()),
                description: answer.value.description.clone(),
                interfaces: answer.value.interfaces.clone(),
                accepts: catalog::properties_of(db, name)
                    .map(|answer| answer.value)
                    .unwrap_or_default(),
                defaults: answer
                    .value
                    .properties
                    .iter()
                    .map(|default| CatalogPropertyDefaultSummary {
                        name: default.name.clone(),
                        value: default.value.clone(),
                        is_callback: default.is_callback,
                    })
                    .collect(),
                ..base.clone()
            },
        ),
        CatalogKind::Property => catalog::property(db, name).map_or_else(
            || base.clone(),
            |answer| CatalogEntryResponse {
                found: true,
                type_predicate: Some(answer.value.type_predicate.clone()),
                description: answer.value.description.clone(),
                interfaces: answer.value.interfaces.clone(),
                grobs: answer.value.grobs.clone(),
                ..base.clone()
            },
        ),
        CatalogKind::Interface => catalog::interface(db, name).map_or_else(
            || base.clone(),
            |answer| CatalogEntryResponse {
                found: true,
                description: answer.value.description.clone(),
                properties: answer.value.properties.clone(),
                grobs: answer.value.grobs.clone(),
                ..base.clone()
            },
        ),
        CatalogKind::Context => catalog::context(db, name).map_or_else(
            || base.clone(),
            |answer| CatalogEntryResponse {
                found: true,
                description: answer.value.description.clone(),
                aliases: answer.value.aliases.clone(),
                accepts: answer.value.accepts.clone(),
                default_child: answer.value.default_child.clone(),
                ..base.clone()
            },
        ),
    }
}

/// The human rendering of one catalogue entry.
fn render(context: &Context, response: &CatalogEntryResponse) {
    let output = &context.output;
    output.heading(format!("{} {}", response.kind, response.name));
    if let Some(class) = &response.class {
        output.field(18, "class", class);
    }
    if let Some(predicate) = &response.type_predicate {
        output.field(18, "type", predicate);
    }
    if !response.description.is_empty() {
        output.blank();
        output.line(response.description.clone());
    }
    for (label, values) in [
        ("interfaces", &response.interfaces),
        ("properties", &response.properties),
        ("grobs", &response.grobs),
        ("accepts", &response.accepts),
        ("aliases", &response.aliases),
    ] {
        if !values.is_empty() {
            output.blank();
            output.heading(label);
            output.line(format!("  {}", values.join(", ")));
        }
    }
    if let Some(child) = &response.default_child {
        output.field(18, "default child", child);
    }
    if !response.defaults.is_empty() {
        output.blank();
        output.heading("Default property values");
        for default in &response.defaults {
            // A computed default is dimmed: `#<procedure ...>` is not a value a user can copy back
            // into their source, and it should not look like one.
            let rendered = if default.is_callback {
                output.styled(Style::Dim, &default.value)
            } else {
                default.value.clone()
            };
            output.field(30, &default.name, rendered);
        }
    }
}

/// The database to answer from, and whether it is the release that was asked for.
fn database(context: &mut Context, requested: Option<&str>) -> Result<(&'static BuiltinDb, bool)> {
    let wanted = match requested {
        Some(text) => BuiltinDbVersion::parse(text).ok_or_else(|| {
            anyhow::anyhow!("`{text}` is not a LilyPond version; expected `2.26.0`")
        })?,
        None => active_version(context),
    };
    let db = BuiltinDb::for_version(wanted)
        .ok_or_else(|| anyhow::anyhow!("this build embeds no builtin database to answer from"))?;
    Ok((db, db.version() == wanted))
}

/// The version this machine would build with, or the newest embedded release.
///
/// Discovery is attempted but never required: the catalogue is exactly the surface that must keep
/// answering on a machine with no LilyPond, since it is what tells a user what to install one for.
fn active_version(context: &mut Context) -> BuiltinDbVersion {
    let installed = context.registry().ok().and_then(|registry| {
        registry.default().map(|toolchain| {
            let version = toolchain.version();
            BuiltinDbVersion::new(version.major, version.minor, version.patch)
        })
    });
    installed.unwrap_or_else(|| {
        BuiltinDb::for_version(BuiltinDbVersion::new(u16::MAX, u16::MAX, u16::MAX))
            .map_or_else(|| BuiltinDbVersion::new(2, 26, 0), BuiltinDb::version)
    })
}

/// Say which release answered, and whether it is the one that was asked for.
fn report_version(context: &Context, version: &str, exact: bool) {
    let output = &context.output;
    if exact {
        output.heading(format!("LilyPond {version}"));
    } else {
        output.heading(format!(
            "LilyPond {version} {}",
            output.styled(Style::Yellow, "(nearest embedded release)")
        ));
    }
}
