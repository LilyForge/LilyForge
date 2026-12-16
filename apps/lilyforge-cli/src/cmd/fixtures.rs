// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge fixtures` — the shared test corpus, listed and verified.
//!
//! # Why this group is behind a feature
//!
//! `lilyfixtures` is test support, and `docs/ARCHITECTURE.md` §2.1(6) says test support never ships
//! in a product. This group therefore lives behind the non-default `fixtures` feature, so that a
//! plain `cargo build` produces a `lilyforge` that does not contain it — which is also correct on
//! its own terms, since the corpus is located relative to the workspace and the command means
//! nothing outside a checkout. The manifest and `layers.toml` both record the arrangement.

use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use lilyfixtures::{Category, Corpus, ExpectationKind, FixtureFilter};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    FixtureDisagreement, FixtureListResponse, FixtureSummary, FixtureVerifyResponse,
};
use crate::output::Style;

/// The `fixtures` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List the corpus.
    List(SelectArgs),
    /// Compile each selected fixture with a real LilyPond and check the declared expectation.
    Verify(SelectArgs),
}

/// Which fixtures to operate on. Shared by both subcommands, because both select the same way.
#[derive(Debug, Args)]
pub(crate) struct SelectArgs {
    /// Only fixtures in this category. Repeatable.
    #[arg(long, value_name = "CATEGORY")]
    pub(crate) category: Vec<String>,
    /// Only fixtures carrying this tag. Repeatable.
    #[arg(long, value_name = "TAG")]
    pub(crate) tag: Vec<String>,
    /// Only fixtures with this expectation.
    #[arg(long, value_name = "KIND")]
    pub(crate) expectation: Option<String>,
    /// Only the fixture with this identifier. Repeatable.
    #[arg(long, value_name = "ID")]
    pub(crate) id: Vec<String>,
}

impl SelectArgs {
    /// Turn the flags into a filter, rejecting a name that no category or expectation has.
    ///
    /// Rejected rather than ignored: `--category sytnax` silently selecting everything is a script
    /// that has been reporting on the wrong subset for a month.
    fn filter(&self) -> Result<FixtureFilter> {
        let mut filter = FixtureFilter::new();

        for name in &self.category {
            let category = Category::parse(name).with_context(|| {
                format!(
                    "`{name}` is not a fixture category; the categories are {}",
                    Category::ALL
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
            filter = filter.with_category(category);
        }

        for tag in &self.tag {
            filter = filter.with_tag(tag.clone());
        }
        for id in &self.id {
            filter = filter.with_id(id.clone());
        }

        if let Some(name) = &self.expectation {
            let kind = ExpectationKind::parse(name).with_context(|| {
                format!(
                    "`{name}` is not an expectation; the expectations are compiles, \
                     compiles-with-warnings, fails-to-compile"
                )
            })?;
            filter = filter.with_expectation(kind);
        }

        Ok(filter)
    }
}

/// Run a `fixtures` subcommand.
///
/// # Errors
///
/// If the corpus cannot be loaded, or a filter names something that does not exist.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::List(args) => list(context, args),
        Command::Verify(args) => verify(context, args),
    }
}

fn list(context: &mut Context, args: &SelectArgs) -> Result<Exit> {
    let corpus = Corpus::load().context("cannot load the fixture corpus")?;
    let selected = corpus.select(&args.filter()?);

    let response = FixtureListResponse {
        root: corpus.root().to_string(),
        manifest_version: corpus.manifest_version(),
        total: corpus.len(),
        fixtures: selected.iter().map(|f| summarise(f)).collect(),
    };

    let output = &context.output;
    output.json(&response)?;

    output.heading(format!(
        "{} of {} fixtures in {}",
        response.fixtures.len(),
        response.total,
        response.root
    ));
    for fixture in &response.fixtures {
        let colour = match fixture.expectation.as_str() {
            "compiles" => Style::Green,
            "compiles-with-warnings" => Style::Yellow,
            _ => Style::Red,
        };
        output.line(format!(
            "  {:36}  {:22}  {}",
            fixture.id,
            output.styled(colour, &fixture.expectation),
            output.styled(Style::Dim, &fixture.tags.join(" ")),
        ));
    }

    Ok(Exit::Success)
}

fn verify(context: &mut Context, args: &SelectArgs) -> Result<Exit> {
    let corpus = Corpus::load().context("cannot load the fixture corpus")?;

    let registry = context.registry()?;
    let Some(toolchain) = registry.default().cloned() else {
        context
            .output
            .note("Verifying the corpus needs a real LilyPond, and none was found.");
        context
            .output
            .note(lilytool::Platform::HOST.installation_advice());
        return Ok(Exit::NoToolchain);
    };

    let filter = args.filter()?.applicable_to(toolchain.version());
    let selected = corpus.select(&filter);

    let report = lilyfixtures::verify(&toolchain, &selected)
        .context("cannot compile the corpus with the discovered LilyPond")?;

    let response = FixtureVerifyResponse {
        lilypond: toolchain.version(),
        checked: report.verifications.len(),
        agreements: report.agreements(),
        disagreements: report
            .disagreements()
            .into_iter()
            .map(|verification| FixtureDisagreement {
                id: verification.id.clone(),
                declared: verification.declared.to_string(),
                observed: verification.observed.to_string(),
                detail: verification.detail.clone(),
            })
            .collect(),
    };

    let output = &context.output;
    output.json(&response)?;

    output.heading(format!(
        "Verified {} fixture(s) against LilyPond {}",
        response.checked, response.lilypond
    ));
    output.line(format!(
        "  {} {} agreed",
        output.styled(Style::Green, "✓"),
        response.agreements
    ));

    if response.disagreements.is_empty() {
        return Ok(Exit::Success);
    }

    output.line(format!(
        "  {} {} disagreed",
        output.styled(Style::Red, "✗"),
        response.disagreements.len()
    ));
    output.blank();
    output.heading("Disagreements");
    for disagreement in &response.disagreements {
        output.line(format!(
            "  {}",
            output.styled(Style::Bold, &disagreement.id)
        ));
        output.field(12, "declared", &disagreement.declared);
        output.field(12, "observed", &disagreement.observed);
        if let Some(detail) = &disagreement.detail {
            output.field(12, "lilypond", detail);
        }
    }

    // Exit `4`, not `1`: the corpus is the user's input and it is what is wrong, which is exactly
    // the distinction `crate::exit` exists to preserve.
    context.output.advice(
        Exit::UserInput,
        "a fixture's declared expectation does not hold; fix the fixture or the manifest",
    );
    Ok(Exit::UserInput)
}

fn summarise(fixture: &lilyfixtures::Fixture) -> FixtureSummary {
    let meta = fixture.metadata();
    FixtureSummary {
        id: meta.id.clone(),
        category: meta.category.to_string(),
        path: meta.path.to_string(),
        description: meta.description.clone(),
        expectation: meta.expectation.to_string(),
        reason: match &meta.expectation {
            lilyfixtures::Expectation::FailsToCompile { reason } => Some(reason.clone()),
            _ => None,
        },
        tags: meta.tags.clone(),
    }
}
