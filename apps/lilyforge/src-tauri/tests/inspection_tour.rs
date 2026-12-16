// SPDX-License-Identifier: GPL-3.0-or-later

//! Qualify the shipped example through the same bridge calls as the IDE, against real LilyPond.

#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{path::Path, sync::Arc, time::Duration};

use lilybridge::bus::{Delivery, EventBus, TopicFilter};
use lilybridge::dispatch::Dispatcher;
use lilybridge::envelope::Request;
use lilybridge::handlers::{
    register_grob_handlers, register_shell_handlers, ShellDirs, ShellState,
};
use lilycore::vfs::VfsPath;
use serde_json::{json, Value};

async fn request(dispatcher: &Dispatcher, method: &str, params: Value) -> Value {
    dispatcher
        .dispatch(Request::new(method, params))
        .await
        .outcome
        .into_std()
        .unwrap_or_else(|error| panic!("{method}: {error:?}"))
}

#[tokio::test]
// Keep the assertions in the order a user follows this one real engraving/verification journey.
#[allow(clippy::too_many_lines)]
async fn inspection_tour_verifies_a_scoped_slur_edit_without_writing_sources() {
    let temp = tempfile::tempdir().unwrap();
    // Match point-and-click's canonical paths (macOS's temporary /var is a /private/var symlink).
    // Windows returns a verbatim `\\?\C:\…` path, which LilyPond cannot open: drop the prefix.
    let resolved = temp.path().canonicalize().unwrap();
    let directory = match resolved
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
    {
        Some(plain) if cfg!(windows) => std::path::PathBuf::from(plain),
        _ => resolved,
    };
    let root = VfsPath::new(directory.to_str().unwrap()).unwrap();
    let project = directory.join("Inspection Tour — 测试");
    std::fs::create_dir(&project).unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/inspection-tour");
    for file in ["score.ly", "phrases.ily"] {
        std::fs::copy(example.join(file), project.join(file)).unwrap();
    }
    let before = std::fs::read(project.join("phrases.ily")).unwrap();
    let events = Arc::new(EventBus::new(64));
    let mut queue = events.subscribe(TopicFilter::exact("build/queue-changed"));
    let state = Arc::new(ShellState::new(
        ShellDirs {
            config_dir: root.join("config").unwrap(),
            data_dir: root.join("data").unwrap(),
            cache_dir: root.join("cache").unwrap(),
        },
        events,
    ));
    let mut dispatcher = Dispatcher::new();
    register_shell_handlers(&mut dispatcher, &state);
    register_grob_handlers(&mut dispatcher, &state);
    request(
        &dispatcher,
        "project/open",
        json!({ "path": project.to_str().unwrap() }),
    )
    .await;
    let accepted = request(
        &dispatcher,
        "build/run",
        json!({ "trust": true, "instrumented": true }),
    )
    .await;
    let build = accepted["id"].clone();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(Delivery::Event(event)) = queue.recv().await {
                if event.payload["history"]
                    .as_array()
                    .is_some_and(|entries| entries.iter().any(|entry| entry["id"] == build))
                {
                    break;
                }
            }
        }
    })
    .await
    .expect("the real tour build finished");
    let queried = request(
        &dispatcher,
        "grob/query",
        json!({ "build": build, "kind": "Slur" }),
    )
    .await;
    let slurs = queried["grobs"].as_array().expect("real Slur records");
    assert_eq!(slurs.len(), 2, "the tour must engrave exactly two slurs");
    let first = slurs
        .iter()
        .find(|slur| slur["id"]["moment"]["main"]["numer"] == 0)
        .expect("first-measure slur");
    let second = slurs
        .iter()
        .find(|slur| slur["id"]["moment"]["main"]["numer"] != 0)
        .expect("second-measure slur");
    let source = VfsPath::new(project.join("phrases.ily").to_str().unwrap())
        .unwrap()
        .to_uri();
    let provenance = request(
        &dispatcher,
        "trace/provenance",
        json!({
            "build": build, "source": source, "grob": first["id"],
            "property-path": ["thickness"], "with-trace": true,
        }),
    )
    .await;
    assert!(
        provenance["chain"].is_object(),
        "the included override has a provenance chain"
    );
    assert!(
        provenance["chain"].to_string().contains("phrases.ily"),
        "provenance must lead to the include"
    );
    assert!(provenance["chain"]["contributions"].as_array().unwrap().iter().any(|contribution|
        contribution["origin"] == "override" && contribution["source"].to_string().contains("phrases.ily")),
        "the chain must expose the explicit included override, not only a builtin default: {provenance}");
    let winner = usize::try_from(
        provenance["chain"]["winner"]
            .as_u64()
            .expect("unambiguous first-slur provenance"),
    )
    .expect("small contribution index");
    assert_eq!(
        provenance["chain"]["contributions"][winner]["origin"], "override",
        "the later revert must not erase the first slur's actual override: {provenance}"
    );
    assert!(
        provenance["chain"]["contributions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|contribution| contribution["origin"] == "property-observed"
                && contribution["value"]["value"] == 2.0),
        "the probe must corroborate the first slur's real thickness: {provenance}"
    );
    let comparison = request(
        &dispatcher,
        "trace/provenance",
        json!({
            "build": build, "source": source, "grob": second["id"],
            "property-path": ["thickness"],
        }),
    )
    .await;
    assert_eq!(
        comparison["chain"]["winner"], 0,
        "the second slur must correctly resolve to its reverted default: {comparison}"
    );
    let intent = json!({ "grob": first["id"], "property-path": ["thickness"],
        "desired-value": { "kind": "number", "value": 3.0 }, "intent": { "kind": "single-object" } });
    let proposed = request(
        &dispatcher,
        "trace/propose",
        json!({
            "build": build, "source": source, "request": intent,
        }),
    )
    .await;
    let proposal = &proposed["proposal"];
    assert!(
        proposal.is_object(),
        "the first slur must support a scoped proposal: {proposed}"
    );
    assert_eq!(proposal["file"], source);
    assert!(
        proposal["protected-non-targets"]
            .as_array()
            .unwrap()
            .contains(&second["id"]),
        "verification must protect the second slur"
    );
    let mut verifying = intent;
    verifying["source-revision"] = proposal["source-revision"].clone();
    let verified = request(
        &dispatcher,
        "trace/verify",
        json!({
            "build": build, "source": source, "request": verifying,
        }),
    )
    .await;
    assert_eq!(
        verified["proposal"]["verification"]["kind"], "passed",
        "the documented scoped change must verify, including protected objects: {verified}"
    );
    assert_eq!(
        std::fs::read(project.join("phrases.ily")).unwrap(),
        before,
        "proposing and verifying must never save the source"
    );
    assert_eq!(
        std::fs::read(project.join("score.ly")).unwrap(),
        std::fs::read(example.join("score.ly")).unwrap()
    );
    let guide = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/book/src/user-guide/inspection-tour.md"),
    )
    .unwrap();
    for file in ["score.ly", "phrases.ily"] {
        assert!(
            guide.contains(&std::fs::read_to_string(example.join(file)).unwrap()),
            "the offline copy of {file} must match the canonical example"
        );
    }
}
