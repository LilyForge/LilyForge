// SPDX-License-Identifier: MIT OR Apache-2.0

//! Third-party notices and the software bill of materials for one release build.
//!
//! Both are computed from what actually ships. On the Rust side that is the normal (not build, not
//! dev) dependency closure of the three distributed binaries, resolved for the build's own target,
//! so a Windows-only crate is not claimed on Linux. On the JavaScript side it is every package the
//! frontend's lockfile marks as a production dependency. Each component must declare a licence
//! expression; one that does not fails the build rather than shipping unattributed.
//!
//! The notices carry every licence file the component itself ships, de-duplicated by content. The
//! SBOM is `CycloneDX` 1.5 JSON, deterministic for a given commit and `SOURCE_DATE_EPOCH`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::{bail, Context as _, Result};
use camino::{Utf8Path, Utf8PathBuf};
use cargo_metadata::{DependencyKind, MetadataCommand, PackageId};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::context::Context;

/// The binaries a release distributes; their dependency closure is what the notices cover.
const SHIPPED_PACKAGES: [&str; 3] = ["lilyforge", "lilyforge-cli", "lilyls-server"];

/// The frontend whose production dependencies are bundled into the desktop application.
const FRONTEND: &str = "apps/lilyforge";

/// A licence text is not read beyond this size; no real one comes close.
const MAX_LICENCE_BYTES: u64 = 512 * 1024;

/// Which ecosystem a component comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ecosystem {
    Cargo,
    Npm,
}

/// One third-party component of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Component {
    pub(crate) ecosystem: Ecosystem,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) licence: String,
    pub(crate) source: Option<String>,
    /// `(algorithm, lowercase hex)`, from the lockfile.
    pub(crate) hash: Option<(&'static str, String)>,
    /// The licence files the component ships, `(file name, text)`.
    pub(crate) licence_texts: Vec<(String, String)>,
}

impl Component {
    /// The component's package URL.
    pub(crate) fn purl(&self) -> String {
        match self.ecosystem {
            Ecosystem::Cargo => format!("pkg:cargo/{}@{}", self.name, self.version),
            Ecosystem::Npm => format!("pkg:npm/{}@{}", self.name.replace('@', "%40"), self.version),
        }
    }
}

/// Every third-party component of a build for `target`, Rust first, each list sorted by name.
///
/// # Errors
///
/// If `cargo metadata` fails, a lockfile cannot be read, the frontend's dependencies are not
/// installed, or any component declares no licence.
pub(crate) fn components(context: &Context, target: &str) -> Result<Vec<Component>> {
    let mut components = cargo_components(context, target)?;
    components.extend(npm_components(context)?);

    let unlicensed: Vec<String> = components
        .iter()
        .filter(|component| component.licence.trim().is_empty())
        .map(|component| format!("{} {}", component.name, component.version))
        .collect();
    if !unlicensed.is_empty() {
        bail!(
            "these components declare no licence, so they cannot be attributed: {}",
            unlicensed.join(", ")
        );
    }
    Ok(components)
}

fn cargo_components(context: &Context, target: &str) -> Result<Vec<Component>> {
    let metadata = MetadataCommand::new()
        .manifest_path(context.path("Cargo.toml"))
        .other_options(vec![
            "--filter-platform".to_owned(),
            target.to_owned(),
            "--locked".to_owned(),
        ])
        .exec()
        .context("running `cargo metadata`")?;
    let resolve = metadata
        .resolve
        .as_ref()
        .context("`cargo metadata` resolved nothing")?;

    let roots: Vec<&PackageId> = metadata
        .workspace_packages()
        .into_iter()
        .filter(|package| SHIPPED_PACKAGES.contains(&package.name.as_str()))
        .map(|package| &package.id)
        .collect();
    if roots.len() != SHIPPED_PACKAGES.len() {
        bail!("not every shipped package is a workspace member: {SHIPPED_PACKAGES:?}");
    }

    let nodes: BTreeMap<&PackageId, _> =
        resolve.nodes.iter().map(|node| (&node.id, node)).collect();
    let mut reached: BTreeSet<&PackageId> = BTreeSet::new();
    let mut pending = roots;
    while let Some(id) = pending.pop() {
        if !reached.insert(id) {
            continue;
        }
        let node = nodes
            .get(id)
            .context("a package missing from the resolve graph")?;
        for dependency in &node.deps {
            if dependency
                .dep_kinds
                .iter()
                .any(|kind| kind.kind == DependencyKind::Normal)
            {
                pending.push(&dependency.pkg);
            }
        }
    }

    let checksums = lock_checksums(&std::fs::read_to_string(context.path("Cargo.lock"))?)?;
    let members: BTreeSet<&PackageId> = metadata.workspace_members.iter().collect();
    let mut components: Vec<Component> = metadata
        .packages
        .iter()
        .filter(|package| reached.contains(&package.id) && !members.contains(&package.id))
        .map(|package| {
            let directory = package.manifest_path.parent().unwrap_or(Utf8Path::new("."));
            let mut texts = licence_files(directory);
            if let Some(file) = &package.license_file {
                let path = directory.join(file);
                if let Some(text) = read_licence(&path) {
                    let name = path.file_name().unwrap_or("LICENSE").to_owned();
                    if !texts.iter().any(|(existing, _)| *existing == name) {
                        texts.push((name, text));
                    }
                }
            }
            Component {
                ecosystem: Ecosystem::Cargo,
                name: package.name.to_string(),
                version: package.version.to_string(),
                licence: package.license.clone().unwrap_or_default(),
                source: package.repository.clone(),
                hash: checksums
                    .get(&(package.name.to_string(), package.version.to_string()))
                    .map(|checksum| ("SHA-256", checksum.clone())),
                licence_texts: texts,
            }
        })
        .collect();
    components.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(components)
}

fn npm_components(context: &Context) -> Result<Vec<Component>> {
    let frontend = context.path(FRONTEND);
    let lock: Value = serde_json::from_str(
        &std::fs::read_to_string(frontend.join("package-lock.json"))
            .context("reading the frontend's package-lock.json")?,
    )
    .context("parsing the frontend's package-lock.json")?;
    if !frontend.join("node_modules").is_dir() {
        bail!("`{FRONTEND}/node_modules` is missing; run `npm ci` there first");
    }

    let packages = lock
        .get("packages")
        .and_then(Value::as_object)
        .context("the frontend lockfile has no `packages`")?;
    let mut components = Vec::new();
    for (path, entry) in packages {
        let Some(name) = path.rsplit_once("node_modules/").map(|(_, name)| name) else {
            continue;
        };
        let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
        // Development-only packages never reach the bundle; a `link` is this project's own
        // generated client, which carries this project's licence.
        if flag("dev") || flag("devOptional") || flag("link") {
            continue;
        }
        let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
        components.push(Component {
            ecosystem: Ecosystem::Npm,
            name: name.to_owned(),
            version: text("version").unwrap_or_default(),
            licence: text("license").unwrap_or_default(),
            source: text("resolved"),
            hash: text("integrity").and_then(|integrity| sri_hex(&integrity)),
            licence_texts: licence_files(&frontend.join(path)),
        });
    }
    components.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(components)
}

/// `(name, version)` → checksum, from `Cargo.lock`.
fn lock_checksums(lock: &str) -> Result<BTreeMap<(String, String), String>> {
    let table: toml::Table = lock.parse().context("parsing Cargo.lock")?;
    let mut checksums = BTreeMap::new();
    for package in table
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let field = |key: &str| package.get(key).and_then(toml::Value::as_str);
        if let (Some(name), Some(version), Some(checksum)) =
            (field("name"), field("version"), field("checksum"))
        {
            checksums.insert((name.to_owned(), version.to_owned()), checksum.to_owned());
        }
    }
    Ok(checksums)
}

/// The licence files at the top of a package directory, by name, sorted.
fn licence_files(directory: &Utf8Path) -> Vec<(String, String)> {
    let Ok(entries) = directory.read_dir_utf8() else {
        return Vec::new();
    };
    let mut files: Vec<(String, String)> = entries
        .filter_map(Result::ok)
        .filter(|entry| is_licence_name(entry.file_name()))
        .filter_map(|entry| {
            read_licence(entry.path()).map(|text| (entry.file_name().to_owned(), text))
        })
        .collect();
    files.sort();
    files
}

fn is_licence_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "LICENSE",
        "LICENCE",
        "COPYING",
        "NOTICE",
        "COPYRIGHT",
        "UNLICENSE",
    ]
    .iter()
    .any(|prefix| upper.starts_with(prefix))
}

fn read_licence(path: &Utf8Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_LICENCE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
}

/// The SHA-512 of a Subresource Integrity string, as hex.
fn sri_hex(integrity: &str) -> Option<(&'static str, String)> {
    let encoded = integrity.strip_prefix("sha512-")?;
    Some(("SHA-512", hex(&base64_decode(encoded)?)))
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0_u32;
    let mut bits = 0_u32;
    for byte in text.bytes().filter(|byte| *byte != b'=') {
        let value =
            u32::try_from(ALPHABET.iter().position(|candidate| *candidate == byte)?).ok()?;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
        }
    }
    Some(output)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut output, byte| {
        let _ = write!(output, "{byte:02x}");
        output
    })
}

/// The human-readable notices.
pub(crate) fn notices(version: &str, components: &[Component]) -> String {
    let mut output = format!(
        "# Third-party notices\n\nLilyForge {version} includes the third-party software listed \
         below, under the licences shown. GNU LilyPond is not included; it is installed \
         separately.\n"
    );

    for (ecosystem, heading) in [
        (Ecosystem::Cargo, "Rust crates"),
        (Ecosystem::Npm, "JavaScript packages"),
    ] {
        let selected: Vec<&Component> = components
            .iter()
            .filter(|component| component.ecosystem == ecosystem)
            .collect();
        let _ = write!(
            output,
            "\n## {heading} ({})\n\n| Name | Version | Licence | Source |\n|---|---|---|---|\n",
            selected.len()
        );
        for component in selected {
            let _ = writeln!(
                output,
                "| {} | {} | {} | {} |",
                component.name,
                component.version,
                component.licence,
                component.source.as_deref().unwrap_or("")
            );
        }
    }

    // One copy of each distinct text, with every component that ships it.
    let mut texts: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let mut without_text = Vec::new();
    for component in components {
        if component.licence_texts.is_empty() {
            without_text.push(format!(
                "{} {} ({})",
                component.name, component.version, component.licence
            ));
        }
        for (_, text) in &component.licence_texts {
            let key = hex(&Sha256::digest(text.trim().as_bytes()));
            texts
                .entry(key)
                .or_insert_with(|| (text.trim().to_owned(), Vec::new()))
                .1
                .push(format!("{} {}", component.name, component.version));
        }
    }

    output.push_str("\n## Licence texts\n");
    let mut ordered: Vec<(String, Vec<String>)> = texts.into_values().collect();
    ordered.sort_by(|a, b| a.1.cmp(&b.1));
    for (text, users) in ordered {
        let _ = write!(
            output,
            "\n### Used by {}\n\n````text\n{text}\n````\n",
            users.join(", ")
        );
    }
    if !without_text.is_empty() {
        let _ = write!(
            output,
            "\n## Components that ship no licence file\n\nThese declare their licence only in their \
             package metadata; the standard text of that licence applies.\n\n- {}\n",
            without_text.join("\n- ")
        );
    }
    output
}

/// The `CycloneDX` 1.5 document.
pub(crate) fn sbom(
    version: &str,
    commit: &str,
    source_date_epoch: u64,
    product_licence: &str,
    components: &[Component],
) -> Value {
    let serial = hex(&Sha256::digest(
        format!("LilyForge {version} {commit}").as_bytes(),
    ));
    let uuid = format!(
        "{}-{}-5{}-8{}-{}",
        &serial[0..8],
        &serial[8..12],
        &serial[13..16],
        &serial[17..20],
        &serial[20..32]
    );
    let product = format!("pkg:generic/lilyforge@{version}");
    json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": format!("urn:uuid:{uuid}"),
        "version": 1,
        "metadata": {
            "timestamp": rfc3339(source_date_epoch),
            "tools": { "components": [{ "type": "application", "name": "cargo xtask release" }] },
            "component": {
                "type": "application",
                "bom-ref": product,
                "name": "LilyForge",
                "version": version,
                "licenses": [{ "expression": product_licence }],
                "externalReferences": [{ "type": "vcs", "url": "https://github.com/LilyForge/LilyForge" }],
                "properties": [{ "name": "lilyforge:commit", "value": commit }],
            },
        },
        "components": components.iter().map(|component| {
            let mut entry = json!({
                "type": "library",
                "bom-ref": component.purl(),
                "name": component.name,
                "version": component.version,
                "purl": component.purl(),
                "licenses": [{ "expression": component.licence }],
            });
            if let Some((algorithm, content)) = &component.hash {
                entry["hashes"] = json!([{ "alg": algorithm, "content": content }]);
            }
            entry
        }).collect::<Vec<_>>(),
    })
}

/// `seconds` since the Unix epoch, as an RFC 3339 UTC timestamp.
pub(crate) fn rfc3339(seconds: u64) -> String {
    let days = seconds / 86_400;
    let time = seconds % 86_400;
    // Howard Hinnant's days-to-civil algorithm, on unsigned arithmetic since the epoch is after
    // year 0.
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3_600,
        time % 3_600 / 60,
        time % 60
    )
}

/// The licence files at the repository root, which describe LilyForge itself.
pub(crate) fn own_licence_files(context: &Context) -> Result<Vec<Utf8PathBuf>> {
    let mut files: Vec<Utf8PathBuf> = context
        .workspace_root()
        .read_dir_utf8()
        .context("reading the repository root")?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().starts_with("LICENSE"))
        .map(|entry| entry.path().to_owned())
        .collect();
    files.sort();
    if files.is_empty() {
        bail!("the repository root has no LICENSE file");
    }
    Ok(files)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test should fail loudly on a bad fixture"
)]
mod tests {
    use super::*;

    fn component(name: &str, licence: &str, text: Option<&str>) -> Component {
        Component {
            ecosystem: Ecosystem::Cargo,
            name: name.to_owned(),
            version: "1.0.0".to_owned(),
            licence: licence.to_owned(),
            source: None,
            hash: Some(("SHA-256", "ab".repeat(32))),
            licence_texts: text
                .map(|text| vec![("LICENSE".to_owned(), text.to_owned())])
                .unwrap_or_default(),
        }
    }

    #[test]
    fn timestamps_are_utc_rfc3339() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_762_765_200), "2025-11-10T09:00:00Z");
    }

    #[test]
    fn npm_scopes_are_percent_encoded_in_package_urls() {
        let mut scoped = component("@babel/runtime", "MIT", None);
        scoped.ecosystem = Ecosystem::Npm;
        assert_eq!(scoped.purl(), "pkg:npm/%40babel/runtime@1.0.0");
        assert_eq!(
            component("serde", "MIT", None).purl(),
            "pkg:cargo/serde@1.0.0"
        );
    }

    #[test]
    fn integrity_strings_decode_to_hex() {
        // `sha512-` of the empty input.
        let (algorithm, hex) = sri_hex(
            "sha512-z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg==",
        )
        .unwrap();
        assert_eq!(algorithm, "SHA-512");
        assert!(hex.starts_with("cf83e1357eefb8bd"));
        assert_eq!(hex.len(), 128);
        assert!(sri_hex("sha1-abc").is_none());
    }

    #[test]
    fn identical_licence_texts_are_printed_once() {
        let components = [
            component("a", "MIT", Some("same text")),
            component("b", "MIT", Some("same text\n")),
            component("c", "Apache-2.0", None),
        ];
        let rendered = notices("1.0.0", &components);
        assert_eq!(rendered.matches("same text").count(), 1);
        assert!(rendered.contains("### Used by a 1.0.0, b 1.0.0"));
        assert!(rendered.contains("- c 1.0.0 (Apache-2.0)"));
    }

    #[test]
    fn the_sbom_is_deterministic_and_carries_every_component() {
        let components = [component("a", "MIT", None)];
        let first = sbom("1.0.0", "abc", 0, "GPL-3.0-or-later", &components);
        let second = sbom("1.0.0", "abc", 0, "GPL-3.0-or-later", &components);
        assert_eq!(first, second);
        assert_eq!(first["components"][0]["purl"], "pkg:cargo/a@1.0.0");
        assert_eq!(first["components"][0]["hashes"][0]["alg"], "SHA-256");
        let serial = first["serialNumber"].as_str().unwrap();
        assert_eq!(serial.len(), "urn:uuid:".len() + 36);
        assert_ne!(
            serial,
            sbom("1.0.1", "abc", 0, "x", &components)["serialNumber"]
        );
    }

    #[test]
    fn licence_file_names_are_recognised_case_insensitively() {
        for name in [
            "LICENSE",
            "license-mit",
            "LICENCE.txt",
            "COPYING",
            "NOTICE.md",
            "UNLICENSE",
        ] {
            assert!(is_licence_name(name), "{name}");
        }
        assert!(!is_licence_name("README.md"));
    }
}
