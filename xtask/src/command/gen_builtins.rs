// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask gen-builtins` — extract `lilyparse`'s builtin database from a real LilyPond
//! installation.
//!
//! # Why this lives in `xtask`, and why it may depend on `lilytool` and `lilyparse`
//!
//! The builtin database is inherently *about* a specific LilyPond installation, but `lilyparse`
//! itself must never invoke LilyPond or depend on `lilytool` (`docs/ARCHITECTURE.md` §3.6). The
//! generator is therefore `xtask`, which `layers.toml` excludes from the layered dependency graph
//! entirely — and this is the first command that gives that exclusion a real use: it depends on
//! `lilytool::ToolchainRegistry` to find and identify the installation (exactly the job that crate
//! already exists to do) and on `lilyparse::builtins::schema` for the types it serialises, so the
//! wire format the generator writes and the format `BuiltinDb` deserialises are the same Rust type
//! rather than two hand-kept-in-sync definitions. Both dependencies are named explicitly, and only
//! by name, in `layers.toml`'s `[[permitted]]` list.
//!
//! # How extraction actually happens
//!
//! Every fact this command records comes from **evaluated** Scheme state inside a real LilyPond
//! process, read back through a small, fixed set of accessors — never by this crate's own parser
//! reading a `.ly`/`.scm` file's syntax, which would defeat the entire point of asking a real
//! installation (the instruction). [`PROBE_SCRIPT`] is embedded, verbatim, in a throwaway
//! `.ly` file compiled once per target installation; its toplevel `#(...)` block runs after the
//! standard initialisation files (`ly/engraver-init.ly`, `ly/music-functions-init.ly`,
//! `ly/drumpitch-init.ly`, and friends) have already loaded, which is what makes their bindings —
//! `all-grob-descriptions`, `$defaultlayout`, `drumPitchNames`, and the rest — reachable by name at
//! all. The probe writes one S-expression to the path named by the `LILYFORGE_GEN_BUILTINS_OUT`
//! environment variable, in the narrow, self-describing shape [`crate::sexpr`] reads back; a
//! probe expression is a proven fact, not a hand-transcription, because it is the exact code that
//! ran inside the installation being described.
//!
//! Each of the twenty-two extraction sections is wrapped in its own `catch`, so that one missing
//! variable in a future LilyPond release is reported by name — the failing section, the Guile
//! error key and its arguments — rather than silently losing the rest of the database or aborting
//! with an opaque Guile backtrace. This is what makes the generator fail "loudly and specifically"
//! per this module's non-functional requirements.
//!
//! # Callbacks are recorded by name, never as executable data
//!
//! A grob property whose default is a Scheme procedure is written as `(cb "the-procedure-name")`
//! (or `"anonymous"` if the procedure carries no name) by the probe's own `lilyforge-tag` helper,
//! and read back into [`lilyparse::builtins::schema::SchemeValue::Callback`] — a variant that
//! cannot hold executable code by construction. See that type's own documentation.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use camino::Utf8PathBuf;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyparse::builtins::schema::{
    BuiltinData, BuiltinDbVersion, ContextConsists, ContextDefinition, ContextPropertyInfo,
    CuratedVocabulary, DrumNameTable, GrobDescription, GrobPropertyInfo, InterfaceInfo,
    MarkupCommandInfo, MusicFunctionInfo, OutputDefVariables, PaperVariableDoc, PitchNameTable,
    PredefinedMusicEventInfo, SchemeProcedureInfo, SchemeValue, TranslatorInfo, TranslatorKind,
};
use lilyparse::music::Pitch;
use lilytool::{DiscoveryOptions, ToolchainRegistry};
use num_rational::Ratio;

use crate::context::Context;
use crate::report;
use crate::sexpr::{self, Sexpr};

/// Arguments for `gen-builtins`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Args {
    /// The LilyPond binary to extract from. Discovered on `PATH` and platform-conventional
    /// locations if not given.
    #[arg(long, value_name = "PATH")]
    pub(crate) lilypond: Option<Utf8PathBuf>,
    /// Where to write the generated `<version>.postcard` file. Defaults to
    /// `crates/lilyparse/data/`.
    #[arg(long, value_name = "DIR")]
    pub(crate) out: Option<Utf8PathBuf>,
    /// How long the throwaway compile may run before it is killed.
    #[arg(long, value_name = "SECONDS", default_value_t = 120)]
    pub(crate) timeout_seconds: u64,
}

/// Extract the builtin database from one LilyPond installation and write it to `data/`.
///
/// # Errors
///
/// Fails if no installation can be found or identified, if the throwaway compile does not finish
/// within the timeout, or if the probe's output cannot be parsed — each naming what went wrong,
/// per this command's own non-functional requirement never to fail silently.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    let toolchain = find_toolchain(args)?;
    let version = toolchain.version();
    report::step(
        "gen-builtins",
        &format!(
            "extracting the builtin database from LilyPond {version} at {}",
            toolchain.binary()
        ),
    );

    let scratch = tempfile::tempdir().context("cannot create a scratch directory")?;
    let scratch_path = camino::Utf8Path::from_path(scratch.path())
        .context("the scratch directory is not valid UTF-8")?;
    let ly_file = scratch_path.join("probe.ly");
    let out_file = scratch_path.join("builtins.sexpr");

    std::fs::write(
        &ly_file,
        format!("\\version \"{version}\"\n#(begin\n{PROBE_SCRIPT}\n)\n{{ c4 }}\n",),
    )
    .with_context(|| format!("writing the probe file to {ly_file}"))?;

    run_lilypond(
        toolchain.binary().as_str(),
        &ly_file,
        scratch_path,
        &out_file,
        &version.to_string(),
        Duration::from_secs(args.timeout_seconds),
    )?;

    let raw = std::fs::read_to_string(&out_file).with_context(|| {
        format!(
            "the probe never wrote {out_file} — LilyPond {version} likely failed before reaching \
             the end of the probe script; re-run with a higher --timeout-seconds or inspect the \
             probe's stderr above for which extraction section failed"
        )
    })?;

    let db_version = BuiltinDbVersion::new(version.major, version.minor, version.patch);
    let data = parse_builtin_data(&raw, db_version)
        .with_context(|| format!("parsing the probe output for LilyPond {version}"))?;

    let output_dir = args
        .out
        .clone()
        .unwrap_or_else(|| context.path("crates/lilyparse/data"));
    std::fs::create_dir_all(&output_dir).with_context(|| format!("creating {output_dir}"))?;

    let bytes = postcard::to_allocvec(&data)
        .context("serialising the builtin database to postcard bytes")?;
    let out_path = output_dir.join(format!("{version}.postcard"));
    std::fs::write(&out_path, &bytes).with_context(|| format!("writing {out_path}"))?;

    let sizes = table_sizes(&data);
    let counted: Vec<String> = sizes
        .iter()
        .map(|(key, _, count)| format!("{key} = {count}"))
        .collect();
    let provenance_path = output_dir.join(format!("{version}.provenance.toml"));
    let provenance = format!(
        "# Generated by `cargo xtask gen-builtins`. Do not hand-edit.\n\
         lilypond_version = \"{version}\"\n\
         generator_binary = \"{binary}\"\n\
         {counted}\n\
         byte_size = {byte_size}\n",
        binary = toolchain.binary(),
        counted = counted.join("\n"),
        byte_size = bytes.len(),
    );
    std::fs::write(&provenance_path, provenance)
        .with_context(|| format!("writing {provenance_path}"))?;

    let summary: Vec<String> = sizes
        .iter()
        .map(|(_, label, count)| format!("{count} {label}"))
        .collect();
    report::info(&format!(
        "wrote {out_path} ({} bytes): {}",
        bytes.len(),
        summary.join(", ")
    ));
    Ok(())
}

/// Every table's provenance key, its name in prose, and how many entries it holds — the one place
/// the two records of what was extracted come from.
///
/// The `.provenance.toml` file and the line this command prints used to be written out separately,
/// which is how a table can end up counted in one and missing from the other. The order is the
/// order both show, and it is the order `BuiltinData` declares its fields in, so that a table
/// added there and forgotten here is visible as a gap rather than as a silence.
fn table_sizes(data: &BuiltinData) -> Vec<(&'static str, &'static str, usize)> {
    vec![
        ("grobs", "grobs", data.grobs.len()),
        (
            "grob_properties",
            "grob properties",
            data.grob_properties.len(),
        ),
        ("interfaces", "interfaces", data.interfaces.len()),
        ("contexts", "contexts", data.contexts.len()),
        (
            "markup_commands",
            "markup commands",
            data.markup_commands.len(),
        ),
        (
            "music_functions",
            "music functions",
            data.music_functions.len(),
        ),
        (
            "predefined_music_events",
            "predefined music events",
            data.predefined_music_events.len(),
        ),
        ("languages", "languages", data.pitch_names.len()),
        ("drum_names", "drum names", data.drum_names.0.len()),
        (
            "context_properties",
            "context properties",
            data.context_properties.len(),
        ),
        ("translators", "translators", data.translators.len()),
        (
            "context_consists",
            "context consists lists",
            data.context_consists.len(),
        ),
        (
            "paper_variables",
            "\\paper variables",
            output_def_variable_count(data, "paper"),
        ),
        (
            "layout_variables",
            "\\layout variables",
            output_def_variable_count(data, "layout"),
        ),
        (
            "midi_variables",
            "\\midi variables",
            output_def_variable_count(data, "midi"),
        ),
        ("header_fields", "header fields", data.header_fields.len()),
        ("clefs", "clefs", data.clefs.len()),
        (
            "midi_instruments",
            "MIDI instruments",
            data.midi_instruments.len(),
        ),
        ("music_glyphs", "music glyphs", data.music_glyphs.len()),
        (
            "accidental_styles",
            "accidental styles",
            data.accidental_styles.len(),
        ),
        ("key_modes", "key modes", data.key_modes.len()),
        (
            "repeat_types",
            "repeat types",
            data.repeat_types.words.len(),
        ),
        (
            "scheme_procedures",
            "`ly:` Scheme procedures",
            data.scheme_procedures.len(),
        ),
        (
            "paper_variable_docs",
            "\\paper variable descriptions",
            data.paper_variable_docs.len(),
        ),
    ]
}

/// How many variables one output definition defines, for the provenance record — `0` rather than
/// an error for an output-definition kind this release's probe did not report, since the
/// provenance file is a record of what was extracted, not a place to fail.
fn output_def_variable_count(data: &BuiltinData, kind: &str) -> usize {
    data.output_def_variables
        .get(kind)
        .map_or(0, |variables| variables.0.len())
}

/// Find and identify the installation to extract from.
fn find_toolchain(args: &Args) -> Result<lilytool::Toolchain> {
    let cache_dir = tempfile::tempdir().context("cannot create a capability-cache directory")?;
    let cache_utf8 = camino::Utf8Path::from_path(cache_dir.path())
        .context("the cache directory is not valid UTF-8")?;
    let cache_path = VfsPath::new(cache_utf8).context("the cache directory path is invalid")?;
    let mut registry = ToolchainRegistry::new(cache_path);

    let options = match &args.lilypond {
        Some(path) => {
            let vfs_path =
                VfsPath::new(path.as_str()).with_context(|| format!("`{path}` is not absolute"))?;
            DiscoveryOptions::only_explicit(vec![vfs_path])
        }
        None => DiscoveryOptions::default(),
    };

    registry
        .discover(&options, &CancellationToken::new())
        .context("discovering LilyPond installations")?;

    if let Some(toolchain) = registry.default() {
        return Ok(toolchain.clone());
    }

    let rejected: Vec<String> = registry
        .rejected()
        .iter()
        .map(|candidate| format!("{candidate:?}"))
        .collect();
    bail!(
        "no usable LilyPond installation found{}{}",
        args.lilypond
            .as_ref()
            .map(|path| format!(" at `{path}`"))
            .unwrap_or_default(),
        if rejected.is_empty() {
            String::new()
        } else {
            format!("; rejected candidates: {}", rejected.join(", "))
        }
    )
}

/// Run `lilypond` against `ly_file`, killing it if it exceeds `timeout` — the same invocation
/// discipline `lilytool`'s own probing uses (`LC_ALL=C`, no shell, a hard deadline), reproduced
/// here rather than imported because that machinery is `pub(crate)` inside `lilytool` and this is
/// a different, much longer-running invocation (a real compile, not a four-line `-e` probe).
fn run_lilypond(
    binary: &str,
    ly_file: &camino::Utf8Path,
    cwd: &camino::Utf8Path,
    out_file: &camino::Utf8Path,
    version: &str,
    timeout: Duration,
) -> Result<()> {
    let mut child = Command::new(binary)
        .arg("-dno-point-and-click")
        .arg("-o")
        .arg("out")
        .arg(ly_file.as_str())
        .current_dir(cwd)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("LANGUAGE", "")
        .env("LILYFORGE_GEN_BUILTINS_OUT", out_file.as_str())
        // The curated `\repeat` words the probe must ask this installation about. Passed rather
        // than written into the probe script so that the list and its citation live in exactly one
        // place — see `CURATED_REPEAT_TYPES`.
        .env(
            "LILYFORGE_GEN_BUILTINS_REPEAT_TYPES",
            CURATED_REPEAT_TYPES.join(" "),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot execute `{binary}`"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (sender, receiver) = std::sync::mpsc::channel::<String>();
    spawn_reader(stdout, sender.clone());
    spawn_reader(stderr, sender);

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().context("waiting for lilypond to exit")? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("`{binary}` did not finish within {timeout:?} extracting LilyPond {version}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    let mut output = String::new();
    let collect_deadline = Instant::now() + Duration::from_secs(5);
    while let Ok(chunk) =
        receiver.recv_timeout(collect_deadline.saturating_duration_since(Instant::now()))
    {
        output.push_str(&chunk);
    }

    if !status.success() {
        // A non-zero exit is expected on a real failure (an unbound variable the installation's
        // release does not define): report it with the process's own output attached, per this
        // command's "fail loudly and specifically" requirement.
        report::info(&format!("lilypond output:\n{output}"));
        bail!(
            "`{binary}` exited with {status} while extracting LilyPond {version}'s builtin data; \
             see the output above for which Scheme variable was missing"
        );
    }
    Ok(())
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    stream: Option<R>,
    sender: std::sync::mpsc::Sender<String>,
) {
    let Some(mut stream) = stream else {
        return;
    };
    std::thread::spawn(move || {
        let mut buffer = String::new();
        let _ = std::io::Read::read_to_string(&mut stream, &mut buffer);
        let _ = sender.send(buffer);
    });
}

// ---------------------------------------------------------------------------------------------
// Converting the probe's S-expression output into `lilyparse::builtins::schema` types.
// ---------------------------------------------------------------------------------------------

fn parse_builtin_data(raw: &str, version: BuiltinDbVersion) -> Result<BuiltinData> {
    let root =
        sexpr::parse_one(raw).context("the probe's output is not one well-formed s-expression")?;
    let items = root
        .as_list()
        .context("the probe's output must be a `(builtins ...)` list")?;
    let (head, sections) = items.split_first().context("the probe's output is empty")?;
    anyhow::ensure!(
        head.as_atom() == Some("builtins"),
        "the probe's output does not start with `builtins`"
    );

    // Every section is `(name <value>)`: `<value>` is either the section's list of records, or a
    // `(lilyforge-error key args)` marker from the probe's own per-section `catch`
    // (`lilyforge-safe` in `gen_builtins_probe.scm`). This resolves and unwraps both at once, so a
    // renamed or removed variable in some future LilyPond release is reported by name rather than
    // silently producing an empty section or an opaque parse failure.
    let section = |name: &str| -> Result<&[Sexpr]> {
        let value = sections
            .iter()
            .find_map(|entry| {
                let entry_items = entry.as_list()?;
                let (entry_head, entry_rest) = entry_items.split_first()?;
                (entry_head.as_atom() == Some(name))
                    .then(|| entry_rest.first())
                    .flatten()
            })
            .with_context(|| format!("the probe's output has no `{name}` section"))?;
        let items = value
            .as_list()
            .with_context(|| format!("the `{name}` section's value is not a list"))?;
        if let [Sexpr::Atom(tag), key, args] = items {
            if tag == "lilyforge-error" {
                let key = key.as_text().unwrap_or("?");
                let args = args.as_text().unwrap_or("?");
                bail!(
                    "the `{name}` extraction failed inside LilyPond's own Guile: key `{key}`, \
                     arguments {args} — this installation's release likely renamed or removed the \
                     variable this section reads; update the probe in \
                     `xtask/src/command/gen_builtins_probe.scm`"
                );
            }
        }
        Ok(items)
    };

    Ok(BuiltinData {
        version,
        grobs: convert_grobs(section("grobs")?)?,
        grob_properties: convert_grob_properties(section("grob-properties")?)?,
        interfaces: convert_interfaces(section("interfaces")?)?,
        contexts: convert_contexts(section("contexts")?)?,
        markup_commands: convert_markup_commands(section("markup-commands")?)?,
        music_functions: convert_music_functions(section("music-functions")?)?,
        predefined_music_events: convert_predefined_music_events(section(
            "predefined-music-events",
        )?)?,
        pitch_names: convert_pitch_names(section("pitch-names")?)?,
        drum_names: convert_drum_names(section("drum-names")?)?,
        context_properties: convert_context_properties(section("context-properties")?)?,
        translators: convert_translators(section("translators")?)?,
        context_consists: convert_context_consists(section("context-consists")?)?,
        output_def_variables: convert_output_def_variables(section("output-def-variables")?)?,
        header_fields: convert_word_list(section("header-fields")?, "header field")?,
        clefs: convert_word_list(section("clefs")?, "clef name")?,
        midi_instruments: convert_word_list(section("midi-instruments")?, "MIDI instrument name")?,
        music_glyphs: convert_word_list(section("music-glyphs")?, "music glyph name")?,
        accidental_styles: convert_word_list(section("accidental-styles")?, "accidental style")?,
        key_modes: convert_word_list(section("key-modes")?, "key mode")?,
        repeat_types: convert_repeat_types(section("repeat-types")?)?,
        scheme_procedures: convert_scheme_procedures(section("scheme-procedures")?)?,
        paper_variable_docs: convert_paper_variable_docs(section("paper-variable-docs")?)?,
    })
}

fn text_field<'a>(items: &'a [Sexpr], index: usize, what: &str) -> Result<&'a str> {
    items
        .get(index)
        .and_then(Sexpr::as_text)
        .with_context(|| format!("expected a text field at position {index} for {what}"))
}

fn list_field<'a>(items: &'a [Sexpr], index: usize, what: &str) -> Result<&'a [Sexpr]> {
    items
        .get(index)
        .and_then(Sexpr::as_list)
        .with_context(|| format!("expected a list field at position {index} for {what}"))
}

fn string_list(items: &[Sexpr]) -> Vec<String> {
    items
        .iter()
        .filter_map(Sexpr::as_text)
        .map(str::to_owned)
        .collect()
}

fn convert_scheme_value(value: &Sexpr) -> Result<SchemeValue> {
    let items = value
        .as_list()
        .context("a tagged scheme value must be a list")?;
    let (tag, rest) = items
        .split_first()
        .context("a tagged scheme value must not be empty")?;
    let tag = tag
        .as_atom()
        .context("a scheme value's tag must be a bareword")?;
    Ok(match tag {
        "bool" => SchemeValue::Bool(rest.first().and_then(Sexpr::as_atom) == Some("#t")),
        "num" => SchemeValue::Number(text_field(rest, 0, "num")?.to_owned()),
        "sym" => SchemeValue::Symbol(text_field(rest, 0, "sym")?.to_owned()),
        "str" => SchemeValue::Str(text_field(rest, 0, "str")?.to_owned()),
        "cb" => SchemeValue::Callback(text_field(rest, 0, "cb")?.to_owned()),
        "other" => SchemeValue::Other(text_field(rest, 0, "other")?.to_owned()),
        "pair" => {
            let a = convert_scheme_value(rest.first().context("`pair` needs two elements")?)?;
            let b = convert_scheme_value(rest.get(1).context("`pair` needs two elements")?)?;
            SchemeValue::Pair(Box::new(a), Box::new(b))
        }
        "list" => SchemeValue::List(
            rest.iter()
                .map(convert_scheme_value)
                .collect::<Result<Vec<_>>>()?,
        ),
        other => bail!("unknown tagged scheme-value shape `{other}`"),
    })
}

fn convert_grobs(entries: &[Sexpr]) -> Result<std::collections::BTreeMap<String, GrobDescription>> {
    let mut grobs = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry.as_list().context("a grob entry must be a list")?;
        let name = text_field(items, 0, "grob name")?.to_owned();
        let class = text_field(items, 1, "grob class")?.to_owned();
        let interfaces = string_list(list_field(items, 2, "grob interfaces")?);
        let description = text_field(items, 3, "grob description")?.to_owned();
        let mut properties = std::collections::BTreeMap::new();
        for property in list_field(items, 4, "grob properties")? {
            let property_items = property
                .as_list()
                .context("a grob property entry must be a list")?;
            let property_name = text_field(property_items, 0, "grob property name")?.to_owned();
            let value = convert_scheme_value(
                property_items
                    .get(1)
                    .context("a grob property entry needs a value")?,
            )?;
            properties.insert(property_name, value);
        }
        grobs.insert(
            name,
            GrobDescription {
                class,
                interfaces,
                description,
                properties,
            },
        );
    }
    Ok(grobs)
}

fn convert_grob_properties(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, GrobPropertyInfo>> {
    let mut properties = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a grob-property entry must be a list")?;
        let name = text_field(items, 0, "grob property name")?.to_owned();
        let type_predicate = text_field(items, 1, "grob property predicate")?.to_owned();
        let description = text_field(items, 2, "grob property description")?.to_owned();
        properties.insert(
            name,
            GrobPropertyInfo {
                type_predicate,
                description,
            },
        );
    }
    Ok(properties)
}

fn convert_interfaces(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, InterfaceInfo>> {
    let mut interfaces = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("an interface entry must be a list")?;
        let name = text_field(items, 0, "interface name")?.to_owned();
        let description = text_field(items, 1, "interface description")?.to_owned();
        let properties = string_list(list_field(items, 2, "interface properties")?);
        interfaces.insert(
            name,
            InterfaceInfo {
                description,
                properties,
            },
        );
    }
    Ok(interfaces)
}

fn convert_contexts(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, ContextDefinition>> {
    let mut contexts = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry.as_list().context("a context entry must be a list")?;
        let name = text_field(items, 0, "context name")?.to_owned();
        let aliases = string_list(list_field(items, 1, "context aliases")?);
        let description = text_field(items, 2, "context description")?.to_owned();
        let accepts = string_list(list_field(items, 3, "context accepts")?);
        let default_child = items.get(4).and_then(|value| match value {
            Sexpr::Atom(atom) if atom == "#f" => None,
            other => other.as_text().map(str::to_owned),
        });
        contexts.insert(
            name,
            ContextDefinition {
                aliases,
                description,
                accepts,
                default_child,
            },
        );
    }
    Ok(contexts)
}

fn convert_context_properties(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, ContextPropertyInfo>> {
    let mut properties = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a context-property entry must be a list")?;
        let name = text_field(items, 0, "context property name")?.to_owned();
        let type_predicate = text_field(items, 1, "context property predicate")?.to_owned();
        let description = text_field(items, 2, "context property description")?.to_owned();
        properties.insert(
            name,
            ContextPropertyInfo {
                type_predicate,
                description,
            },
        );
    }
    Ok(properties)
}

fn convert_translators(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, TranslatorInfo>> {
    let mut translators = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a translator entry must be a list")?;
        let name = text_field(items, 0, "translator name")?.to_owned();
        // The probe derives this from the default output definitions' own `consists` lists; an
        // unrecognised word here means the probe and this converter have drifted apart, which is a
        // generator bug to report rather than a value to coerce into one of the two known kinds.
        let kind = match text_field(items, 1, "translator kind")? {
            "engraver" => TranslatorKind::Engraver,
            "performer" => TranslatorKind::Performer,
            "unknown" => TranslatorKind::Unknown,
            other => anyhow::bail!("unrecognised translator kind `{other}` for `{name}`"),
        };
        let description = text_field(items, 2, "translator description")?.to_owned();
        let grobs_created = string_list(list_field(items, 3, "translator grobs-created")?);
        let properties_read = string_list(list_field(items, 4, "translator properties-read")?);
        let properties_written =
            string_list(list_field(items, 5, "translator properties-written")?);
        let events_accepted = string_list(list_field(items, 6, "translator events-accepted")?);
        translators.insert(
            name,
            TranslatorInfo {
                kind,
                description,
                grobs_created,
                properties_read,
                properties_written,
                events_accepted,
            },
        );
    }
    Ok(translators)
}

fn convert_context_consists(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, ContextConsists>> {
    let mut consists = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a context-consists entry must be a list")?;
        let name = text_field(items, 0, "context-consists context name")?.to_owned();
        let layout = string_list(list_field(items, 1, "context-consists layout translators")?);
        let midi = string_list(list_field(items, 2, "context-consists midi translators")?);
        consists.insert(name, ContextConsists { layout, midi });
    }
    Ok(consists)
}

fn convert_markup_commands(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, MarkupCommandInfo>> {
    let mut commands = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a markup-command entry must be a list")?;
        let name = text_field(items, 0, "markup command name")?.to_owned();
        let arity: usize = text_field(items, 1, "markup command arity")?
            .parse()
            .context("markup command arity is not a number")?;
        let category = text_field(items, 2, "markup command category")?.to_owned();
        let argument_predicates = string_list(list_field(items, 3, "markup command predicates")?);
        let description = text_field(items, 4, "markup command description")?.to_owned();
        commands.insert(
            name,
            MarkupCommandInfo {
                arity,
                argument_predicates,
                category,
                description,
            },
        );
    }
    Ok(commands)
}

fn convert_music_functions(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, MusicFunctionInfo>> {
    let mut functions = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a music-function entry must be a list")?;
        let name = text_field(items, 0, "music function name")?.to_owned();
        let arity: usize = text_field(items, 1, "music function arity")?
            .parse()
            .context("music function arity is not a number")?;
        let argument_predicates = string_list(list_field(items, 2, "music function predicates")?);
        let description = text_field(items, 3, "music function description")?.to_owned();
        functions.insert(
            name,
            MusicFunctionInfo {
                arity,
                argument_predicates,
                description,
            },
        );
    }
    Ok(functions)
}

fn convert_predefined_music_events(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, PredefinedMusicEventInfo>> {
    let mut events = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a predefined-music-event entry must be a list")?;
        let name = text_field(items, 0, "predefined music event name")?.to_owned();
        let event_name = text_field(items, 1, "predefined music event class name")?.to_owned();
        events.insert(name, PredefinedMusicEventInfo { event_name });
    }
    Ok(events)
}

fn convert_pitch_names(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, PitchNameTable>> {
    let mut languages = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a pitch-language entry must be a list")?;
        let language = text_field(items, 0, "pitch language name")?.to_owned();
        let mut table = std::collections::BTreeMap::new();
        for word_entry in list_field(items, 1, "pitch language table")? {
            let word_items = word_entry
                .as_list()
                .context("a pitch-word entry must be a list")?;
            let word = text_field(word_items, 0, "pitch word")?.to_owned();
            let octave: i32 = text_field(word_items, 1, "pitch octave")?
                .parse()
                .context("pitch octave is not a number")?;
            let notename: i32 = text_field(word_items, 2, "pitch notename")?
                .parse()
                .context("pitch notename is not a number")?;
            let alteration = parse_rational(text_field(word_items, 3, "pitch alteration")?)?;
            table.insert(
                word,
                Pitch {
                    octave,
                    notename,
                    alteration,
                },
            );
        }
        languages.insert(language, PitchNameTable(table));
    }
    Ok(languages)
}

fn convert_drum_names(entries: &[Sexpr]) -> Result<DrumNameTable> {
    let mut table = std::collections::BTreeMap::new();
    for pair in entries {
        let items = pair.as_list().context("a drum-name entry must be a list")?;
        let word = text_field(items, 0, "drum word")?.to_owned();
        let canonical = text_field(items, 1, "drum canonical name")?.to_owned();
        table.insert(word, canonical);
    }
    Ok(DrumNameTable(table))
}

fn convert_output_def_variables(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, OutputDefVariables>> {
    let mut definitions = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("an output-definition entry must be a list")?;
        let kind = text_field(items, 0, "output definition kind")?.to_owned();
        let mut variables = std::collections::BTreeMap::new();
        for variable in list_field(items, 1, "output definition variables")? {
            let variable_items = variable
                .as_list()
                .context("an output-definition variable entry must be a list")?;
            let name = text_field(variable_items, 0, "output definition variable name")?.to_owned();
            let value = convert_scheme_value(
                variable_items
                    .get(1)
                    .context("an output-definition variable entry needs a value")?,
            )?;
            variables.insert(name, value);
        }
        definitions.insert(kind, OutputDefVariables(variables));
    }
    Ok(definitions)
}

/// A section that is a flat list of words, sorted and deduplicated.
///
/// Sorting here rather than trusting the probe's own order is what makes these tables satisfy the
/// same idempotence rule a `BTreeMap` gives the keyed ones for free: `ly:module->alist`'s order is
/// a hash order, and `supported-clefs`' is a human's reading order, neither of which is a
/// guaranteed property of the installation.
fn convert_word_list(entries: &[Sexpr], what: &str) -> Result<Vec<String>> {
    let mut words: Vec<String> = Vec::with_capacity(entries.len());
    for entry in entries {
        words.push(
            entry
                .as_text()
                .with_context(|| format!("a {what} must be a word"))?
                .to_owned(),
        );
    }
    words.sort();
    words.dedup();
    Ok(words)
}

fn convert_paper_variable_docs(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, PaperVariableDoc>> {
    entries
        .iter()
        .map(|entry| {
            let items = entry
                .as_list()
                .context("a paper-variable entry must be a list")?;
            Ok((
                text_field(items, 0, "paper variable name")?.to_owned(),
                PaperVariableDoc {
                    type_predicate: text_field(items, 1, "paper variable predicate")?.to_owned(),
                    description: text_field(items, 2, "paper variable description")?.to_owned(),
                },
            ))
        })
        .collect()
}

fn convert_scheme_procedures(
    entries: &[Sexpr],
) -> Result<std::collections::BTreeMap<String, SchemeProcedureInfo>> {
    let mut procedures = std::collections::BTreeMap::new();
    for entry in entries {
        let items = entry
            .as_list()
            .context("a scheme-procedure entry must be a list")?;
        let name = text_field(items, 0, "scheme procedure name")?.to_owned();
        let required: u32 = text_field(items, 1, "scheme procedure required arity")?
            .parse()
            .context("a scheme procedure's required arity is not a number")?;
        let optional: u32 = text_field(items, 2, "scheme procedure optional arity")?
            .parse()
            .context("a scheme procedure's optional arity is not a number")?;
        let rest = text_field(items, 3, "scheme procedure rest flag")? == "#t";
        let description = text_field(items, 4, "scheme procedure description")?.to_owned();
        procedures.insert(
            name,
            SchemeProcedureInfo {
                required,
                optional,
                rest,
                description,
            },
        );
    }
    Ok(procedures)
}

/// `\repeat`'s type words: the one transcription in this database, checked against the
/// installation being extracted before it is written.
///
/// The probe answers, for each word the generator passed it, which music type `make-repeat`
/// builds. An unknown word makes `make-repeat` warn and fall back to `VoltaRepeatedMusic`, so a
/// word other than `volta` that comes back as `VoltaRepeatedMusic` — or one that comes back as
/// anything that is not a repeated-music type at all — was rejected by this release, and this
/// function refuses to write a database claiming otherwise. That is what keeps the curated list
/// honest for a release nobody re-read the manual for.
fn convert_repeat_types(entries: &[Sexpr]) -> Result<CuratedVocabulary> {
    let mut words: Vec<String> = Vec::with_capacity(entries.len());
    for entry in entries {
        let items = entry
            .as_list()
            .context("a repeat-type entry must be a list")?;
        let word = text_field(items, 0, "repeat type word")?;
        let music_type = text_field(items, 1, "repeat type music type")?;
        anyhow::ensure!(
            music_type.ends_with("RepeatedMusic"),
            "this installation builds `{music_type}` for `\\repeat {word}`, which is not a \
             repeated-music type: the curated list in `CURATED_REPEAT_TYPES` claims a word this \
             release does not accept"
        );
        anyhow::ensure!(
            word == "volta" || music_type != "VoltaRepeatedMusic",
            "this installation falls back to `VoltaRepeatedMusic` for `\\repeat {word}`, which is \
             what `make-repeat` does for a type it does not know: the curated list in \
             `CURATED_REPEAT_TYPES` claims a word this release does not accept"
        );
        words.push(word.to_owned());
    }
    for expected in CURATED_REPEAT_TYPES {
        anyhow::ensure!(
            words.iter().any(|word| word == expected),
            "the probe returned no answer for `\\repeat {expected}` — the generator and \
             `gen_builtins_probe.scm`'s repeat-type section have drifted apart"
        );
    }
    words.sort();
    words.dedup();
    Ok(CuratedVocabulary {
        words,
        transcribed_for: CURATED_REPEAT_TYPES_TRANSCRIBED_FOR.to_owned(),
        citation: CURATED_REPEAT_TYPES_CITATION.to_owned(),
    })
}

/// The type words `\repeat` accepts, the one vocabulary in this database that is read from
/// LilyPond's documentation rather than from a running LilyPond.
///
/// `make-repeat` (`scm/lily/music-functions.scm`) looks its `name` argument up in an alist written
/// inline in its own body, bound to no name, reachable by no accessor — the situation
/// completion permits a curated list for. The other two
/// vocabularies the design expected to curate turned out to have registries after all
/// (`accidental-styles`, and `\key`'s own `number-pair-list?` admission test for the scale
/// definitions), and are extracted instead.
///
/// Transcription is not trust: [`convert_repeat_types`] verifies every word here against the
/// installation being extracted, and the release a human actually read is recorded in the database
/// beside the words.
const CURATED_REPEAT_TYPES: &[&str] = &["percent", "segno", "tremolo", "unfold", "volta"];

/// The release [`CURATED_REPEAT_TYPES`] was transcribed for. Not the release being extracted: this
/// says which manual a person read, which is the fact a reader of the database needs in order to
/// check it.
const CURATED_REPEAT_TYPES_TRANSCRIBED_FOR: &str = "2.26.0";

/// Where [`CURATED_REPEAT_TYPES`] was transcribed from.
const CURATED_REPEAT_TYPES_CITATION: &str =
    "LilyPond Notation Reference 1.4.1 (Repeats): \"Long repeats\" (volta, segno, unfold) and \
     \"Short repeats\" (percent, tremolo)";

/// `number->string`'s output for any real number LilyPond's pitch tables use: an integer, or an
/// exact rational `n/d`. Never floating point in this table (the values are alterations in whole
/// tones — `1/2`, `1/4`, …), so a decimal point is never expected, but is handled honestly rather
/// than silently truncated if a future language table ever produces one.
fn parse_rational(text: &str) -> Result<Ratio<i64>> {
    if let Some((numerator, denominator)) = text.split_once('/') {
        let numerator: i64 = numerator
            .parse()
            .with_context(|| format!("`{text}` is not a valid rational numerator"))?;
        let denominator: i64 = denominator
            .parse()
            .with_context(|| format!("`{text}` is not a valid rational denominator"))?;
        anyhow::ensure!(denominator != 0, "`{text}` has a zero denominator");
        return Ok(Ratio::new(numerator, denominator));
    }
    if let Ok(integer) = text.parse::<i64>() {
        return Ok(Ratio::from_integer(integer));
    }
    bail!("`{text}` is not an integer or an exact rational this generator can represent")
}

/// The Scheme probe, embedded verbatim in a throwaway `.ly` file's toplevel `#(...)` block.
///
/// See this module's own documentation for the extraction discipline every section here follows,
/// and `crates/lilyparse/src/builtins/schema.rs` for the Rust types each section's output becomes.
const PROBE_SCRIPT: &str = include_str!("gen_builtins_probe.scm");
