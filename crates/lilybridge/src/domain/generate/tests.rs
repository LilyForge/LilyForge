// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use lilyproject::instrumentation::preset;

use super::*;
use crate::bus::EventBus;
use crate::domain::target::register_target_handlers;
use crate::dto::target::TargetListDto;
use crate::envelope::{BridgeErrorCode, Request};
use crate::handlers::{register_shell_handlers, ShellDirs};

struct Harness {
    directory: tempfile::TempDir,
    state: Arc<ShellState>,
    dispatcher: Dispatcher,
}

impl Harness {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = VfsPath::new(
            camino::Utf8PathBuf::from_path_buf(directory.path().to_path_buf()).unwrap(),
        )
        .unwrap();
        let state = Arc::new(ShellState::new(
            ShellDirs {
                config_dir: root.join("config").unwrap(),
                data_dir: root.join("data").unwrap(),
                cache_dir: root.join("cache").unwrap(),
            },
            Arc::new(EventBus::new(16)),
        ));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        register_target_handlers(&mut dispatcher, &state);
        register_generate_handlers(&mut dispatcher, &state);
        Self {
            directory,
            state,
            dispatcher,
        }
    }

    fn path(&self, name: &str) -> String {
        self.directory
            .path()
            .join(name)
            .to_str()
            .unwrap()
            .to_owned()
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, BridgeError> {
        self.dispatcher
            .dispatch(Request::new(method, params))
            .await
            .outcome
            .into_std()
    }

    async fn ok<T: serde::de::DeserializeOwned>(&self, method: &str, params: Value) -> T {
        serde_json::from_value(self.request(method, params).await.unwrap()).unwrap()
    }
}

fn params(preset_id: &str, into: Option<&str>) -> Value {
    serde_json::json!({ "spec": preset(preset_id).unwrap(), "into": into, "save-spec": false })
}

#[tokio::test]
async fn the_catalogue_offers_every_instrument_preset_and_language_per_release() {
    let harness = Harness::new();
    let catalogue: InstrumentationCatalogDto = harness
        .ok("project/instrumentation-catalog", Value::Null)
        .await;
    assert!(catalogue.instruments.iter().any(
        |entry| entry.id == "clarinet-bb" && entry.spec.transposition.as_deref() == Some("bes")
    ));
    assert_eq!(catalogue.presets[0].id, "orchestra");
    assert_eq!(
        catalogue
            .languages
            .iter()
            .map(|release| release.release.as_str())
            .collect::<Vec<_>>(),
        ["2.24.4", "2.26.0"]
    );
    assert!(catalogue.languages[0]
        .languages
        .contains(&"italiano".to_owned()));
    assert!(catalogue.clefs.contains(&"treble_8".to_owned()));
    assert_eq!(catalogue.spec_version, 1);
}

/// The budget: wizard regeneration feedback under 200 ms, excluding a real LilyPond build. Measured
/// through `project/generate-preview` — what each edit in the wizard waits for — on the orchestra
/// preset and on the largest specification validation admits: 64 instruments, every one of them
/// eight numbered players, each with a part.
#[tokio::test]
async fn regeneration_feedback_is_inside_the_prompts_budget_for_the_largest_specification() {
    let harness = Harness::new();
    let orchestra = preset("orchestra").unwrap();
    let mut largest = orchestra.clone();
    largest.targets.full_score.midi = false;
    largest.groups.clear();
    largest.order.clear();
    largest.instruments = (0..lilyproject::instrumentation::MAX_INSTRUMENTS)
        .map(|index| {
            let template = &orchestra.instruments[index % orchestra.instruments.len()];
            let mut instrument = template.clone();
            instrument.id = format!("{}-{index}", template.id);
            // Eight players cannot share a staff or divide one: each takes its own.
            instrument.count = lilyproject::instrumentation::MAX_COUNT;
            instrument.combine = lilyproject::instrumentation::Combine::Separate;
            instrument.divisi = 0;
            instrument.part = true;
            instrument
        })
        .collect();

    // `LILYFORGE_TIMING_BUDGET_SCALE` multiplies the budget on a machine known to be slow; CI sets
    // it for its slower runners. Unset, the shipped bound applies.
    let scale = std::env::var("LILYFORGE_TIMING_BUDGET_SCALE")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(1);
    let budget = (if cfg!(debug_assertions) { 2_000 } else { 200 }) * u128::from(scale);
    for (name, spec) in [("orchestra", orchestra), ("largest", largest)] {
        let params = serde_json::json!({ "spec": spec, "into": null, "save-spec": false });
        let started = Instant::now();
        let preview: GeneratePreviewDto = harness.ok("project/generate-preview", params).await;
        let elapsed = started.elapsed();
        assert!(preview.project.is_some(), "{name}: {:?}", preview.problems);
        assert!(
            elapsed.as_millis() < budget,
            "{name} took {elapsed:?}, over {budget} ms"
        );
    }
}

#[tokio::test]
async fn a_preview_shows_the_exact_project_and_an_occupied_destination_and_writes_nothing() {
    let harness = Harness::new();
    std::fs::create_dir(harness.path("taken")).unwrap();
    std::fs::write(harness.path("taken/mine.ly"), "{ c }").unwrap();

    let preview: GeneratePreviewDto = harness
        .ok(
            "project/generate-preview",
            params("string-quartet", Some(&harness.path("taken"))),
        )
        .await;
    assert!(preview.problems.is_empty());
    let project = preview.project.unwrap();
    assert!(project
        .files
        .iter()
        .any(|file| file.path == "parts/viola.ly"
            && file.contents.contains("\\include \"../music/viola.ily\"")));
    let destination = preview.destination.unwrap();
    assert_eq!(destination.code, "project.create.not-empty");
    assert!(
        destination.message.contains("taken"),
        "{}",
        destination.message
    );

    let mut broken = preset("wind-quintet").unwrap();
    broken.instruments[1].id = "flute".to_owned();
    broken.music.time = "3".to_owned();
    let preview: GeneratePreviewDto = harness
        .ok(
            "project/generate-preview",
            serde_json::json!({ "spec": broken, "into": harness.path("free") }),
        )
        .await;
    assert!(preview.project.is_none());
    assert!(preview.destination.is_none());
    let codes: Vec<&str> = preview.problems.iter().map(|p| p.code.as_str()).collect();
    assert!(codes.contains(&"spec.id.duplicate"), "{codes:?}");
    assert!(codes.contains(&"spec.time.invalid"), "{codes:?}");
    assert!(!std::path::Path::new(&harness.path("free")).exists());

    let malformed = harness
        .request(
            "project/generate-preview",
            serde_json::json!({ "spec": { "spec-version": 1, "instrument": [] } }),
        )
        .await
        .unwrap_err();
    assert_eq!(malformed.code, BridgeErrorCode::InvalidRequest);
}

#[tokio::test]
async fn a_created_project_opens_with_its_targets_already_declared() {
    let harness = Harness::new();
    let into = harness.path("quintet");
    let created: GenerateResultDto = harness
        .ok("project/generate", params("wind-quintet", Some(&into)))
        .await;
    assert!(created.created, "{created:?}");
    assert_eq!(created.files.len(), 13);
    assert!(created.refusal.is_none());

    let again: GenerateResultDto = harness
        .ok("project/generate", params("wind-quintet", Some(&into)))
        .await;
    assert!(!again.created);
    assert!(again.files.is_empty());
    assert_eq!(again.refusal.unwrap().code, "project.create.not-empty");

    harness
        .request("project/open", serde_json::json!({ "path": into }))
        .await
        .unwrap();
    let targets: TargetListDto = harness.ok("target/list", Value::Null).await;
    let described: Vec<(&str, Option<&str>, bool)> = targets
        .targets
        .iter()
        .map(|target| {
            (
                target.entry.as_str(),
                target.role.as_deref(),
                target.is_default,
            )
        })
        .collect();
    assert_eq!(described[0], ("score.ly", Some("score"), true));
    assert_eq!(described[1], ("parts/flute.ly", Some("part"), false));
    assert_eq!(described.len(), 6);
    assert!(targets
        .targets
        .iter()
        .all(|target| target.name != target.entry));
}

#[tokio::test]
async fn a_specification_with_errors_is_not_built() {
    let harness = Harness::new();
    let mut broken = preset("string-quartet").unwrap();
    broken.instruments.clear();
    let validation: GenerateValidationDto = harness
        .ok(
            "project/generate-validate",
            serde_json::json!({ "spec": broken }),
        )
        .await;
    assert!(validation.builds.is_empty());
    assert_eq!(validation.problems[0].code, "spec.instruments.empty");
}

fn staging_is_empty(harness: &Harness) -> bool {
    std::fs::read_dir(harness.path("cache/generate-validation"))
        .map(|entries| entries.count() == 0)
        .unwrap_or(true)
}

#[tokio::test]
async fn validation_builds_the_score_and_a_part_with_the_real_scheduler_and_cleans_up() {
    if lilyfixtures::require_lilypond().is_none() {
        return;
    }
    let harness = Harness::new();
    let validation: GenerateValidationDto = harness
        .ok("project/generate-validate", params("wind-quintet", None))
        .await;
    assert!(validation.toolchain.is_some());
    let builds: Vec<(&str, ValidationStatusDto)> = validation
        .builds
        .iter()
        .map(|build| (build.entry.as_str(), build.status))
        .collect();
    assert_eq!(
        builds,
        [
            ("score.ly", ValidationStatusDto::Succeeded),
            ("parts/flute.ly", ValidationStatusDto::Succeeded),
        ],
        "{validation:#?}"
    );
    assert!(validation
        .builds
        .iter()
        .all(|build| build.errors == 0 && build.warnings == 0));
    assert!(staging_is_empty(&harness));
}

#[tokio::test]
async fn a_validation_cancelled_because_the_inputs_changed_stops_and_cleans_up() {
    if lilyfixtures::require_lilypond().is_none() {
        return;
    }
    let harness = Harness::new();
    let token = CancellationToken::new();
    let task = tokio::spawn(handle_validate(
        Arc::clone(&harness.state),
        serde_json::json!({ "spec": preset("orchestra").unwrap(), "into": "/scores/orchestra" }),
        token.clone(),
    ));
    // Cancel once the project is staged — after toolchain discovery, as the first build starts.
    let staged = || {
        std::fs::read_dir(harness.path("cache/generate-validation"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.path().join("orchestra/score.ly").is_file())
    };
    for _ in 0..1000 {
        if staged() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(staged(), "the project was never staged");
    token.cancel();
    let error = task.await.unwrap().unwrap_err();
    assert_eq!(error.code, BridgeErrorCode::Cancelled);
    assert!(staging_is_empty(&harness));
}
