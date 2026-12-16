// SPDX-License-Identifier: MIT OR Apache-2.0

//! TENOR finding regressions through the public generator, real LilyPond and runtime trace.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::Arc,
};

use groblens::{
    inject::ProbeRegistry,
    manifest::{GrobId, GrobRecord, ManifestReader},
    sourcemap::GrobSourceMap,
    svg::SvgIndex,
};
use grobtrace::{
    override_gen::{
        self, DesiredValue, EditIntent, MomentRange, OverrideProposal, OverrideRequest,
        ProposalInput,
    },
    trace::{
        ObservationPhase, PropertyValue, TraceCompleteness, TraceEvent, TraceEventKind,
        TraceFilter, TraceLimits, TraceReader,
    },
};
use lilybuild::{
    artifact::ArtifactKind,
    outcome::BuildStatus,
    request::{BuildProfile, BuildRequest},
    Builder,
};
use lilycore::{
    cancel::CancellationToken,
    text::TextEdits,
    vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath},
};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyproject::{include::CompilationUnit, model::ProjectFileId};
use lilytool::Toolchain;

fn path(p: &std::path::Path) -> VfsPath {
    VfsPath::new(camino::Utf8Path::from_path(p).unwrap()).unwrap()
}

/// `p` with its symbolic links and short names resolved. On Windows `canonicalize` returns a
/// verbatim path (`\\?\C:\…`), which LilyPond cannot open, so the prefix is dropped.
fn canonical(p: &std::path::Path) -> std::path::PathBuf {
    let resolved = p.canonicalize().unwrap();
    match resolved
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
    {
        Some(plain) if cfg!(windows) => std::path::PathBuf::from(plain),
        _ => resolved,
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    source: String,
    entry: VfsPath,
    req: BuildRequest,
    file: lilycore::id::FileId,
    map: GrobSourceMap,
    records: Vec<GrobRecord>,
    events: Vec<TraceEvent>,
}

async fn collect(
    req: BuildRequest,
    typ: &str,
    property: &str,
) -> (
    Vec<GrobRecord>,
    GrobSourceMap,
    lilycore::id::FileId,
    Vec<TraceEvent>,
) {
    let entry = req.paths[&req.unit.entry].clone();
    let filter = TraceFilter::everything()
        .with_grob_types([typ])
        .observing(typ, [property]);
    let (req, plan) = grobtrace::trace::collect::prepare(
        req,
        &ProbeRegistry::committed(),
        &filter,
        TraceLimits::DEFAULT,
    )
    .unwrap();
    let out = Builder::new()
        .with_extra_env(plan.extra_env)
        .run(&req, &CancellationToken::new())
        .await
        .unwrap();
    assert!(
        matches!(
            out.status,
            BuildStatus::Succeeded | BuildStatus::SucceededWithWarnings
        ),
        "{out:?}"
    );
    let manifest = out
        .artifacts
        .iter()
        .find(|a| a.kind == ArtifactKind::Manifest)
        .unwrap();
    let (_, reader) =
        ManifestReader::new(std::fs::File::open(manifest.path.as_std_path()).unwrap()).unwrap();
    let records = reader.records().collect::<Result<Vec<_>, _>>().unwrap();
    let svgs = out
        .artifacts
        .iter()
        .filter(|a| {
            a.format == "svg" && matches!(a.kind, ArtifactKind::Score | ArtifactKind::Page(_))
        })
        .map(|a| a.path.clone())
        .collect::<Vec<_>>();
    assert!(!svgs.is_empty());
    let index = SvgIndex::build(&svgs).unwrap();
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let file = vfs.file_id(&entry);
    let map = GrobSourceMap::build(&index, &mut vfs);
    let mut reader =
        TraceReader::new(std::fs::File::open(plan.trace_path.as_std_path()).unwrap()).unwrap();
    let events = reader.records().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(
        reader.into_header().completeness,
        TraceCompleteness::Complete
    );
    (records, map, file, events)
}

impl Fixture {
    async fn new(tc: &Toolchain, source: &str, typ: &str, property: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // Point-click canonicalizes source paths; use the identical identity for source analysis.
        let root = path(&canonical(dir.path()));
        let entry = root.join("score.ly").unwrap();
        std::fs::write(entry.as_std_path(), source).unwrap();
        let id = ProjectFileId::from_raw(0);
        let req = BuildRequest {
            unit: CompilationUnit {
                entry: id,
                files: vec![id],
                system_includes: vec![],
                unresolved: vec![],
            },
            paths: BTreeMap::from([(id, entry.clone())]),
            profile: BuildProfile::default_svg(),
            toolchain: tc.clone(),
            working_dir: root.clone(),
            output_dir: root.join("before").unwrap(),
            include_paths: vec![],
            timeout: None,
            approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
        };
        let (records, map, file, events) = collect(req.clone(), typ, property).await;
        Self {
            _dir: dir,
            source: source.into(),
            entry,
            req,
            file,
            map,
            records,
            events,
        }
    }

    fn ids(&self, typ: &str) -> Vec<GrobId> {
        let mut ids = self
            .records
            .iter()
            .filter(|r| r.id.grob_type == typ)
            .map(|r| r.id.clone())
            .collect::<Vec<_>>();
        ids.sort();
        ids.dedup();
        ids
    }

    fn propose(
        &self,
        grob: &GrobId,
        property: &str,
        value: DesiredValue,
        intent: EditIntent,
        protected: Vec<GrobId>,
        tweak_legal: bool,
    ) -> OverrideProposal {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.source.hash(&mut hasher);
        let revision = hasher.finish() & ((1_u64 << 53) - 1);
        override_gen::propose(ProposalInput {
            request: OverrideRequest {
                grob: grob.clone(),
                property_path: vec![property.into()],
                desired_value: value,
                intent,
                source_revision: revision,
            },
            builtin_db: BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap(),
            source_map: &self.map,
            context_tree: None,
            tweak_legal,
            file: self.file,
            current_text: self.source.clone(),
            current_revision: revision,
            adjacent_same_type: protected,
        })
        .unwrap()
    }

    async fn edited_events(
        &self,
        proposal: &OverrideProposal,
        typ: &str,
        property: &str,
    ) -> Vec<TraceEvent> {
        let edited = apply(&self.source, &proposal.edits);
        let entry = self.req.working_dir.join("edited.ly").unwrap();
        std::fs::write(entry.as_std_path(), edited).unwrap();
        let mut req = self.req.clone();
        req.paths.insert(req.unit.entry, entry);
        req.output_dir = req.working_dir.join("after").unwrap();
        collect(req, typ, property).await.3
    }
}

fn apply(source: &str, edits: &TextEdits) -> String {
    let mut text = source.to_owned();
    for e in edits.iter().rev() {
        text.replace_range(
            e.range.start().to_usize()..e.range.end().to_usize(),
            &e.new_text,
        );
    }
    text
}

fn value<'a>(events: &'a [TraceEvent], id: &GrobId, property: &str) -> Option<&'a PropertyValue> {
    events.iter().rev().find_map(|e| match &e.kind {
        TraceEventKind::PropertyObserved {
            property: p,
            value,
            phase: ObservationPhase::Resolved,
            ..
        } if p == property && e.concerns(id) => value.as_ref(),
        _ => None,
    })
}

async fn range_case(source: &str, end_index: usize, named: bool, initial: f64) {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(&tc, source, "NoteHead", "font-size").await;
    let all = fixture.ids("NoteHead");
    let voice = all
        .iter()
        .filter(|id| !named || id.context_path.iter().any(|c| c == "Voice=upper"))
        .cloned()
        .collect::<Vec<_>>();
    let start = &voice[1];
    let end = &voice[end_index];
    let included = |id: &GrobId| {
        id.context_path == start.context_path
            && id.moment >= start.moment
            && id.moment <= end.moment
    };
    let protected = all.iter().filter(|id| !included(id)).cloned().collect();
    let proposal = fixture.propose(
        start,
        "font-size",
        DesiredValue::Number(3.0),
        EditIntent::Range(MomentRange {
            start: start.moment,
            end: end.moment,
            context_path: start.context_path.clone(),
            end_grob: Some(end.clone()),
        }),
        protected,
        true,
    );
    let events = fixture
        .edited_events(&proposal, "NoteHead", "font-size")
        .await;
    for id in &all {
        assert_eq!(
            value(&events, id, "font-size"),
            Some(&PropertyValue::Number(if included(id) {
                3.0
            } else {
                initial
            })),
            "range scope: {id:?}"
        );
    }
    let checked = override_gen::verify(
        proposal,
        &fixture.entry,
        &fixture.req,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        checked.verification,
        override_gen::VerificationState::Passed
    );
    assert_eq!(
        std::fs::read_to_string(fixture.entry.as_std_path()).unwrap(),
        fixture.source
    );
}

const MONO: &str = "\\version \"2.26.0\"\n{ \\override NoteHead.font-size = #0 c4 d4 e4 f4 g4 }\n";

#[tokio::test]
async fn f4_a_inclusive_endpoint_and_first_excluded_event() {
    range_case(MONO, 2, false, 0.0).await;
}

#[tokio::test]
async fn f4_b_longer_range_ends_before_context_end() {
    range_case(MONO, 3, false, 0.0).await;
}

#[tokio::test]
async fn f4_c_named_voices_share_a_staff_without_leakage() {
    range_case("\\version \"2.26.0\"\n\\score { \\new Staff << \\new Voice = \"upper\" { \\voiceOne \\override NoteHead.font-size = #0 c4 d4 e4 f4 } \\new Voice = \"lower\" { \\voiceTwo \\override NoteHead.font-size = #0 g4 a4 b4 c'4 } >> }\n", 2, true, 0.0).await;
}

#[tokio::test]
async fn f4_restores_a_preexisting_nondefault_override() {
    range_case(&MONO.replace("#0", "#1"), 2, false, 1.0).await;
}

async fn verify_single(
    property: &str,
    desired: DesiredValue,
    expected: override_gen::VerificationState,
) {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(&tc, MONO, "NoteHead", property).await;
    let ids = fixture.ids("NoteHead");
    let proposal = fixture.propose(
        &ids[0],
        property,
        desired,
        EditIntent::SingleObject,
        ids[1..].to_vec(),
        true,
    );
    let checked = override_gen::verify(
        proposal,
        &fixture.entry,
        &fixture.req,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(checked.verification, expected);
}

#[tokio::test]
async fn f1_a_all_protected_values_are_observed_and_unchanged() {
    verify_single(
        "font-size",
        DesiredValue::Number(3.0),
        override_gen::VerificationState::Passed,
    )
    .await;
}

#[tokio::test]
async fn f1_b_unrepresentable_protected_offsets_are_inconclusive() {
    verify_single(
        "extra-offset",
        DesiredValue::Pair(
            Box::new(DesiredValue::Number(1.0)),
            Box::new(DesiredValue::Number(2.0)),
        ),
        override_gen::VerificationState::Inconclusive,
    )
    .await;
}

#[tokio::test]
async fn f1_c_unobserved_protected_transparency_is_inconclusive() {
    verify_single(
        "transparent",
        DesiredValue::Bool(true),
        override_gen::VerificationState::Inconclusive,
    )
    .await;
}

#[tokio::test]
async fn f1_unresolved_protected_identity_is_inconclusive() {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(&tc, MONO, "NoteHead", "font-size").await;
    let ids = fixture.ids("NoteHead");
    let mut unknown = ids[1].clone();
    unknown.ordinal = 999;
    let proposal = fixture.propose(
        &ids[0],
        "font-size",
        DesiredValue::Number(3.0),
        EditIntent::SingleObject,
        vec![unknown],
        true,
    );
    let checked = override_gen::verify(
        proposal,
        &fixture.entry,
        &fixture.req,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        checked.verification,
        override_gen::VerificationState::Inconclusive
    );
}

#[tokio::test]
async fn f1_d_linear_observed_violation_fails_with_evidence() {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(&tc, MONO, "NoteHead", "font-size").await;
    let ids = fixture.ids("NoteHead");
    // Deliberately conflicting scope/protection, as in the scientific negative control.
    let proposal = fixture.propose(
        &ids[0],
        "font-size",
        DesiredValue::Number(3.0),
        EditIntent::ContextRemainder,
        vec![ids[1].clone()],
        true,
    );
    let checked = override_gen::verify(
        proposal,
        &fixture.entry,
        &fixture.req,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(
        matches!(checked.verification, override_gen::VerificationState::Failed(ref e) if !e.is_empty()),
        "{:?}",
        checked.verification
    );
}

#[tokio::test]
async fn f1_empty_protected_set_confirms_only_the_target() {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(&tc, MONO, "NoteHead", "font-size").await;
    let ids = fixture.ids("NoteHead");
    let proposal = fixture.propose(
        &ids[0],
        "font-size",
        DesiredValue::Number(3.0),
        EditIntent::SingleObject,
        vec![],
        true,
    );
    let checked = override_gen::verify(
        proposal,
        &fixture.entry,
        &fixture.req,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        checked.verification,
        override_gen::VerificationState::Passed
    );
}

#[tokio::test]
async fn f4_endpoint_postfixes_stay_attached() {
    range_case(&MONO.replace("c4 d4 e4", "c4( d4 e4)-."), 2, false, 0.0).await;
}

#[tokio::test]
async fn f4_an_endpoint_in_a_chord_includes_the_entire_moment() {
    range_case(&MONO.replace("e4", "<e g>4"), 2, false, 0.0).await;
}

#[tokio::test]
async fn f4_range_can_end_at_the_last_event_in_the_context() {
    range_case(MONO, 4, false, 0.0).await;
}

// Fault injection is entirely external to production: a test-only compiler proxy edits the
// newly completed stream before the unmodified public `verify` consumer opens it.
#[cfg(unix)]
fn fault_toolchain(fixture: &Fixture, mode: &str) -> Toolchain {
    use std::os::unix::fs::PermissionsExt;
    fn quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
    let proxy = fixture.req.working_dir.join("lilypond-proxy").unwrap();
    let captures = fixture.req.working_dir.join("captures").unwrap();
    std::fs::create_dir_all(captures.as_std_path()).unwrap();
    let script = format!(
        r#"#!/bin/sh
{binary} "$@"
result=$?
if [ "$result" -eq 0 ] && [ -n "$LILYFORGE_TRACE_PATH" ] && [ -f "$LILYFORGE_TRACE_PATH" ]; then
  cp "$LILYFORGE_TRACE_PATH" {captures}/original-$$.trace
  awk -v mode={mode} '
    mode == "truncate" {{ if (NR > 1) print last; last=$0; next }}
    index($0, "(kind . property-observed)") && index($0, "(moment (1 . 4)") && index($0, "(ordinal . 0)") {{
      if (mode == "delete") next
      if (mode == "corrupt") sub(/\(seq \. [0-9]+\)/, "(invalid-seq . 0)")
      if (mode == "unresolved" || mode == "unrepresentable") sub(/\(value .*$/, "(value . " mode "))")
    }}
    {{ print }}
    END {{ if (mode == "truncate") print substr(last, 1, length(last)-1) }}
  ' "$LILYFORGE_TRACE_PATH" > "$LILYFORGE_TRACE_PATH.injected"
  mv "$LILYFORGE_TRACE_PATH.injected" "$LILYFORGE_TRACE_PATH"
  cp "$LILYFORGE_TRACE_PATH" {captures}/delivered-$$.trace
fi
exit "$result"
"#,
        binary = quote(fixture.req.toolchain.binary().as_utf8_path().as_str()),
        captures = quote(captures.as_utf8_path().as_str()),
        mode = quote(mode)
    );
    std::fs::write(proxy.as_std_path(), script).unwrap();
    std::fs::set_permissions(proxy.as_std_path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    Toolchain::identify(
        &proxy,
        &lilytool::ProbeOptions::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

#[cfg(unix)]
async fn fault_case(mode: &str, intent: EditIntent) {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(&tc, MONO, "NoteHead", "font-size").await;
    let ids = fixture.ids("NoteHead");
    assert_eq!(
        value(&fixture.events, &ids[1], "font-size"),
        Some(&PropertyValue::Number(0.0))
    );
    let proposal = fixture.propose(
        &ids[0],
        "font-size",
        DesiredValue::Number(3.0),
        intent,
        vec![ids[1].clone()],
        true,
    );
    // Confirm the real scope and any violation independently before losing the record.
    let clean = fixture
        .edited_events(&proposal, "NoteHead", "font-size")
        .await;
    let expected = if proposal.request.intent == EditIntent::ContextRemainder {
        3.0
    } else {
        0.0
    };
    assert_eq!(
        value(&clean, &ids[1], "font-size"),
        Some(&PropertyValue::Number(expected))
    );
    let mut req = fixture.req.clone();
    req.toolchain = fault_toolchain(&fixture, mode);
    let checked = override_gen::verify(proposal, &fixture.entry, &req, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        checked.verification,
        override_gen::VerificationState::Inconclusive
    );
    let captures = fixture.req.working_dir.join("captures").unwrap();
    let mut count = 0;
    for file in std::fs::read_dir(captures.as_std_path())
        .unwrap()
        .map(Result::unwrap)
        .filter(|e| e.file_name().to_string_lossy().starts_with("delivered-"))
    {
        let mut reader = TraceReader::new(std::fs::File::open(file.path()).unwrap()).unwrap();
        let records = reader.records().collect::<Vec<_>>();
        let completeness = reader.into_header().completeness;
        if matches!(mode, "unresolved" | "unrepresentable") {
            assert_eq!(completeness, TraceCompleteness::Complete);
            assert!(records.iter().all(Result::is_ok));
        } else {
            assert!(
                matches!(completeness, TraceCompleteness::Partial(_)),
                "{mode}: {completeness:?}"
            );
        }
        assert!(records
            .iter()
            .any(|r| r.as_ref().is_ok_and(|e| e.concerns(&ids[0]))));
        if mode == "corrupt" {
            assert_eq!(records.iter().filter(|r| r.is_err()).count(), 1);
            assert!(
                records
                    .iter()
                    .any(|r| r.as_ref().is_ok_and(|e| e.concerns(&ids[4]))),
                "valid later records survive"
            );
        }
        count += 1;
    }
    assert_eq!(
        count, 2,
        "both actual verification streams were injected and consumed"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn f7_b_corrupt_protected_record_propagates_partial_to_verify() {
    fault_case("corrupt", EditIntent::SingleObject).await;
}

#[cfg(unix)]
#[tokio::test]
async fn f7_c_truncated_final_record_prevents_certification() {
    fault_case("truncate", EditIntent::SingleObject).await;
}

#[cfg(unix)]
#[tokio::test]
async fn f7_d_linear_corruption_cannot_hide_an_observed_illicit_change() {
    fault_case("corrupt", EditIntent::ContextRemainder).await;
}

#[cfg(unix)]
#[tokio::test]
async fn f7_deleted_required_record_prevents_certification() {
    fault_case("delete", EditIntent::SingleObject).await;
}

#[cfg(unix)]
#[tokio::test]
async fn f1_unresolved_property_is_missing_evidence_not_a_violation() {
    fault_case("unresolved", EditIntent::SingleObject).await;
}

#[cfg(unix)]
#[tokio::test]
async fn f1_unrepresentable_property_is_missing_evidence_not_a_violation() {
    fault_case("unrepresentable", EditIntent::SingleObject).await;
}

async fn single_scope(
    source: &str,
    typ: &str,
    property: &str,
    target_index: usize,
    tweak_legal: bool,
    expected_form: override_gen::OverrideForm,
) {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(&tc, source, typ, property).await;
    let ids = fixture.ids(typ);
    let target = &ids[target_index];
    let protected = ids.iter().filter(|id| *id != target).cloned().collect();
    let proposal = fixture.propose(
        target,
        property,
        DesiredValue::Number(3.0),
        EditIntent::SingleObject,
        protected,
        tweak_legal,
    );
    assert_eq!(proposal.form, expected_form);
    let events = fixture.edited_events(&proposal, typ, property).await;
    for id in &ids {
        if id == target {
            assert_eq!(
                value(&events, id, property),
                Some(&PropertyValue::Number(3.0)),
                "{}\n{events:?}",
                proposal.diff
            );
        } else {
            assert_eq!(
                value(&events, id, property),
                value(&fixture.events, id, property),
                "scope: {id:?}"
            );
        }
    }
    let checked = override_gen::verify(
        proposal,
        &fixture.entry,
        &fixture.req,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        checked.verification,
        override_gen::VerificationState::Passed
    );
}

#[tokio::test]
async fn f2_isolated_notehead_tweak_compiles_and_preserves_scope() {
    single_scope(
        MONO,
        "NoteHead",
        "font-size",
        1,
        true,
        override_gen::OverrideForm::Tweak,
    )
    .await;
}

#[tokio::test]
async fn f2_chord_notehead_tweak_changes_only_the_selected_head() {
    single_scope(
        "\\version \"2.26.0\"\n{ \\override NoteHead.font-size = #0 <c e g>4 a4 }\n",
        "NoteHead",
        "font-size",
        1,
        true,
        override_gen::OverrideForm::Tweak,
    )
    .await;
}

#[tokio::test]
async fn f2_directed_slur_event_supports_the_existing_caller_tweak() {
    single_scope(
        "\\version \"2.26.0\"\n{ c4( d4 e4 f4) }\n",
        "Slur",
        "thickness",
        0,
        true,
        override_gen::OverrideForm::Tweak,
    )
    .await;
}

#[tokio::test]
async fn f2_once_fallback_identity_shift_is_inconclusive() {
    let Some(tc) = lilyfixtures::require_lilypond() else {
        return;
    };
    let fixture = Fixture::new(
        &tc,
        "\\version \"2.26.0\"\n{ c4( d4 e4 f4) }\n",
        "Slur",
        "thickness",
    )
    .await;
    let ids = fixture.ids("Slur");
    let proposal = fixture.propose(
        &ids[0],
        "thickness",
        DesiredValue::Number(3.0),
        EditIntent::SingleObject,
        vec![],
        false,
    );
    assert_eq!(proposal.form, override_gen::OverrideForm::OnceOverride);
    let events = fixture.edited_events(&proposal, "Slur", "thickness").await;
    assert_eq!(value(&events, &ids[0], "thickness"), None);
    assert!(events.iter().any(|e| matches!(&e.kind, TraceEventKind::PropertyObserved { value: Some(PropertyValue::Number(n)), .. } if (*n - 3.0).abs() < 1e-6)));
    let checked = override_gen::verify(
        proposal,
        &fixture.entry,
        &fixture.req,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        checked.verification,
        override_gen::VerificationState::Inconclusive
    );
}
