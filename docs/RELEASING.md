# Releasing

> **Purpose**: how a LilyForge release is planned, built, verified and published, and which
> secrets each step needs.
> **Audience**: the maintainer preparing a release.

Every step is run by hand. Nothing in this repository publishes, tags or uploads on its own, and
no workflow is triggered by a push or a tag.

## 1. Version and plan

`[workspace.package].version` in `Cargo.toml` is the only product version. Crates inherit it, and
the desktop bundle reads it because `tauri.conf.json` declares none.

```bash
cargo xtask release set-version 0.9.0-beta.1
cargo xtask release check
```

`set-version` writes the version everywhere that cannot inherit it (internal dependency
requirements, the npm manifests and their lockfiles) and refreshes `Cargo.lock`. `check`, which
also runs in CI, fails if any of them disagree.

| Channel | Versions it accepts |
|---|---|
| `beta` | `X.Y.Z-beta.N` and `X.Y.Z-rc.N` |
| `stable` | `X.Y.Z` only |

Write the release notes in `docs/releases/<version>.md`. They become the text of the GitHub release
and of the update dialog, which shows them as plain text: keep them short, with full links. The
release workflow refuses to build a release without them. Bring [KNOWN-ISSUES.md](KNOWN-ISSUES.md)
up to date in the same change.

In the changelogs, the heading of the version is followed by *Unreleased* until the release is
published, and by the date after that.

Commit the version change, then write the plan:

```bash
cargo xtask release plan --version 0.9.0-beta.1 --channel beta
```

The plan records the commit, the channel and the SHA-256 of every lockfile in
`target/lilyforge-release/release-plan.json`. It refuses a tree with uncommitted changes. `--test`
accepts one, and marks the plan, and everything built from it, as a test build that is never
published.

## 2. Build, on each platform

```bash
npm ci --prefix apps/lilyforge
cargo xtask release build
```

On the machine it runs on, this builds with the `dist` profile and writes
`target/lilyforge-release/<version>/<target>/`:

| File | What it is |
|---|---|
| `LilyForge_<version>_aarch64.dmg` (macOS), `LilyForge_<version>_x64-setup.exe` (Windows), `.AppImage` and `.deb` (Linux) | The desktop application |
| `lilyforge-cli-<version>-<target>.tar.gz` (`.zip` on Windows) | The command-line tool and the language server, with the licences and notices |
| `THIRD_PARTY_NOTICES.md` | Every third-party component shipped, its licence and its licence texts |
| `sbom.cdx.json` | The same components as a CycloneDX 1.5 software bill of materials |
| `SHA256SUMS` | The checksum of every file above |
| `build.json` | The plan, the target, the signing state and the artifact list |
| `private/…-debug-symbols.tar.gz` | Debug symbols for crash analysis. Archived, **never published** |

The build refuses to run without a plan for the current commit and version. Local paths are
remapped out of every binary, and a binary that still names the build machine's home directory
fails the build. `lilyforge --version` and `lilyls-server` report the commit, the tree state and
the profile they were built from.

`--skip-desktop` builds only the command-line tools.

## 3. Signing

### The updater signature

Every update is verified against the public key in `apps/lilyforge/src-tauri/tauri.conf.json`
before it is installed. The matching private key and its password belong to the maintainer and
never enter this repository.

To generate a key pair (once):

```bash
cd apps/lilyforge
npx tauri signer generate -w ~/.tauri/lilyforge-updater.key
```

Keep the private key and its password in a password manager and an offline copy. Losing them means
existing installations can no longer be updated automatically; leaking them lets someone else
ship updates to every user.

For a local build that produces update packages, set both in the environment. In the release workflow
they are secrets of the same names in the `release` environment, **and only there**: never repository
or organisation secrets, which any workflow could read.

| Variable | Value |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | The private key file's path or contents |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Its password |

With them set, `release build` also produces the update archives and their `.sig` files, and
`build.json` records `"updater-signed": true`. The workflow does not build that way: its builds never
see the key, and a later job signs what they made.

### Platform signatures

LilyForge releases are **not** signed with an Apple Developer ID or a Windows Authenticode
certificate. `build.json` records `"platform-signature": "unsigned"`, and the release notes must
say so. The consequences for users, and how to open the application anyway, are in
[INSTALLATION.md](INSTALLATION.md).

Integrity does not depend on a platform signature: the checksums, the SBOM and the updater
signature are published with every release.

## 4. The release workflow

`.github/workflows/release.yml` runs the steps above on all three platforms. It is started by hand
from the Actions tab, or with:

```bash
gh workflow run release.yml -f version=0.9.0-beta.1 -f channel=beta -f test=false -f sign=true -f draft-release=true
```

| Job | What it does |
|---|---|
| `plan` | Refuses inputs that do not agree, runs `release check`, and writes the plan every build uses |
| `build` | `release build` on macOS, Windows and Linux hosted runners, without the signing key and without a cache; uploads the packages and, unless `test` is ticked, the debug symbols separately |
| `sign` | Only when `sign` is ticked, after approval: signs each platform's update package with the updater key and checks the signature against the public key installed copies trust |
| `stage` | Verifies every `SHA256SUMS`, refuses builds of different commits, records in `build.json` whether the build is signed, and for a signed one writes `latest.json` with `cargo xtask release manifest` |
| `draft` | Only when `draft-release` and `sign` are ticked and `test` is not, from `main`, after approval: creates a **draft** release with the staged files. `THIRD_PARTY_NOTICES.md` and `sbom.cdx.json` carry the target's name there, and one `SHA256SUMS` covers every platform |

Nothing is published by the workflow: a draft is invisible until a maintainer publishes it. Without
`sign`, the packages are an unsigned test build, `build.json` records `"updater-signed": false`, and
there is nothing the updater would accept.

### The `release` environment

`sign` and `draft` run in the GitHub environment named `release`. Create it **before** the first
signed run (Settings → Environments), because GitHub creates a missing one without any protection:

- a required reviewer, so that each of the two jobs waits for an approval;
- deployment branches limited to `main`;
- the two secrets of §3.

The workflow's artifacts are temporary: the plan is kept for one day and everything else for three.
The draft release is what keeps the packages.

`cargo xtask release manifest` refuses builds that name different versions, commits, channels or
statuses, builds without an updater signature, and test builds unless `--test` is given.

## 5. Publish

1. Run the workflow with `test` unticked, and `sign` and `draft-release` ticked, then download the draft's
   assets and, within three days, the `debug-symbols-<os>` artifacts.
2. Qualify the packages on clean machines with [PACKAGE-QUALIFICATION.md](PACKAGE-QUALIFICATION.md).
3. Check the draft release: its notes say the packages are not platform-signed, and `latest.json` is
   attached when the build was signed for the updater.
4. Publish the draft. For the beta channel, also replace `latest.json` on the fixed `updater-beta`
   pre-release with this release's, so beta users are offered it.

Keep each release's debug-symbol archive with the maintainer's own records.

### The beta channel's fixed release

Installed copies that follow the beta channel read one address, which never changes: the
`latest.json` attached to a pre-release tagged `updater-beta`. Until it exists, a check on that
channel fails with an error and changes nothing. Create it once, after the first beta is published:

```bash
gh release download v0.9.0-beta.1 --pattern latest.json --dir target/updater-beta
gh release create updater-beta target/updater-beta/latest.json --prerelease --title "Beta update channel" --notes "Read by LilyForge itself. Download a beta from its own release."
```

For each later beta or release candidate, download that release's `latest.json` in the same way and
replace the file:

```bash
gh release upload updater-beta target/updater-beta/latest.json --clobber
```

The stable channel needs no such step: GitHub serves the latest release that is not a pre-release.

## 6. Withdraw a release

When a published version loses work, runs code without trust, or cannot be opened:

1. **Stop offering it.** Beta: put the previous release's `latest.json` back on `updater-beta`, or
   delete the asset if there is none. Stable: mark the previous release as the latest one.
2. **Say so.** Put a warning at the top of the release's notes, with what happens and what to do,
   and add the problem to [KNOWN-ISSUES.md](KNOWN-ISSUES.md). Use a security advisory if it is a
   vulnerability.
3. **Keep the packages and the tag**, unless the files themselves are harmful: somebody may need
   them to get their work back. A tag is never moved and a version is never built twice.
4. **Publish a fixed version with a higher number.** The updater never goes back, so this is what
   reaches the copies already installed.

Nobody is moved back automatically. [UPDATES.md](UPDATES.md) tells users how to go back by hand.
