// SPDX-License-Identifier: MIT OR Apache-2.0

//! Regression: real rendered slurs must be hit-testable away from their reference point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::BufReader;

use groblens::geometry::StaffSize;
use groblens::inject::ProbeRegistry;
use groblens::manifest::ManifestReader;
use groblens::model::GrobTree;
use groblens::query::SpatialIndex;
use groblens::svg::{parse_transform_attr, Affine2, SvgIndex};
use lilycore::vfs::VfsPath;

fn check_slurs(music: &str, expected: usize) {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let registry = ProbeRegistry::committed();
    let probe = registry
        .probe_source(toolchain.version())
        .expect("supported probe");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("score.ly");
    let probe_path = dir.path().join("probe.ly");
    let manifest = dir.path().join("manifest.scm");
    std::fs::write(&source, format!("\\version \"2.24.0\"\n{music}\n")).unwrap();
    std::fs::write(&probe_path, probe).unwrap();
    let output = lilyfixtures::run_lilypond(
        std::process::Command::new(toolchain.binary().as_str())
            .args(["-dbackend=svg", "-dno-point-and-click"])
            .arg(format!("-dinclude-settings={}", probe_path.display()))
            .arg("-o")
            .arg(dir.path().join("score"))
            .arg(&source)
            .env("LILYFORGE_MANIFEST_PATH", &manifest),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (header, reader) =
        ManifestReader::new(BufReader::new(std::fs::File::open(manifest).unwrap())).unwrap();
    let records = reader.records().collect::<Result<Vec<_>, _>>().unwrap();
    let svg_path = dir.path().join("score.svg");
    let svg =
        SvgIndex::build(&[VfsPath::new(camino::Utf8Path::from_path(&svg_path).unwrap()).unwrap()])
            .unwrap();
    let mut tree = GrobTree::from_manifest(
        &records,
        StaffSize::from_header_value(header.staff_space_points),
    );
    tree.apply_svg_pages(&svg);
    tree.apply_svg_positions(&svg);
    let spatial = SpatialIndex::build(&tree, 1);
    let text = std::fs::read_to_string(svg_path).unwrap();
    let document = roxmltree::Document::parse(&text).unwrap();
    let slurs: Vec<_> = svg
        .elements()
        .filter(|element| matches!(element.id.grob_type.as_str(), "Slur" | "PhrasingSlur"))
        .collect();
    assert_eq!(slurs.len(), expected);
    for element in slurs {
        let group = document
            .descendants()
            .find(|node| {
                node.attribute("data-grob-type") == Some(element.id.grob_type.as_str())
                    && node.attribute("data-grob-moment")
                        == Some(element.id.moment.to_string().as_str())
                    && node.attribute("data-grob-piece")
                        == Some(
                            element
                                .id
                                .piece
                                .map_or_else(|| "-".to_owned(), |p| p.to_string())
                                .as_str(),
                        )
            })
            .unwrap();
        let path = group
            .descendants()
            .find(|node| node.has_tag_name("path"))
            .unwrap();
        let point = curve_midpoint(path);
        let hits = spatial.hits(point, 0.5);
        assert_eq!(
            hits.first().map(|hit| &hit.id),
            Some(&element.id),
            "the hover card displays only the first hit"
        );
        let hit = hits
            .iter()
            .find(|hit| hit.id == element.id)
            .expect("hover must find the rendered slur at its curve midpoint");
        assert!(hit.bounds.min.0 <= point.0 && point.0 <= hit.bounds.max.0);
        assert!(hit.bounds.min.1 <= point.1 && point.1 <= hit.bounds.max.1);
        assert!(hit.bounds.max.0 - hit.bounds.min.0 > 1.0);
        assert!(!spatial
            .hit_test((hit.bounds.max.0 + 1.0, hit.bounds.max.1 + 1.0), 0.5)
            .contains(&element.id));
    }
}

/// Independent oracle: evaluate the first cubic emitted by LilyPond at t=1/2.
fn curve_midpoint(path: roxmltree::Node<'_, '_>) -> (f64, f64) {
    let data = path.attribute("d").unwrap();
    let (start, rest) = data.strip_prefix('M').unwrap().split_once('C').unwrap();
    let end = rest
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let numbers: Vec<f64> = start
        .split_whitespace()
        .chain(rest[..end].split_whitespace())
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(numbers.len(), 8);
    let local = (
        (numbers[0] + 3.0 * numbers[2] + 3.0 * numbers[4] + numbers[6]) / 8.0,
        (numbers[1] + 3.0 * numbers[3] + 3.0 * numbers[5] + numbers[7]) / 8.0,
    );
    let ancestors: Vec<_> = path.ancestors().collect();
    let transform = ancestors
        .iter()
        .rev()
        .filter_map(|node| node.attribute("transform"))
        .fold(Affine2::identity(), |acc, attr| {
            acc.compose(&parse_transform_attr(attr))
        });
    transform.apply(local.0, local.1)
}

#[test]
fn continuous_slur_hover_covers_the_rendered_curve() {
    check_slurs("{ c'4( d' e' f') }", 1);
}

#[test]
fn broken_slur_hover_covers_both_systems() {
    check_slurs("{ c'4( d' e' f' \\break g'2 a') }", 2);
}

#[test]
fn dashed_phrasing_slur_hover_covers_the_rendered_curve() {
    check_slurs("{ \\phrasingSlurDashed c'4\\( d' e' f'\\) }", 1);
}
