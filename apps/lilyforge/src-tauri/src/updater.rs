// SPDX-License-Identifier: GPL-3.0-or-later

//! Checking for, downloading and installing a newer LilyForge.
//!
//! Nothing here runs unless the user asks for it: a check they start themselves, or the check at
//! start-up that the `updates.check-on-startup` setting turns on and that is off by default.
//! LilyForge works fully without ever calling this module.
//!
//! Every update is verified by `tauri-plugin-updater` against the public key in `tauri.conf.json`
//! before anything is installed; a package whose signature does not match is refused with an
//! error, never installed with a warning. The private key that produces those signatures never
//! exists in this repository or in the application.
//!
//! The two channels are two manifests: `stable` follows the latest published release, `beta` a
//! manifest kept on a fixed pre-release tag. Which one is read is the user's choice, passed with
//! every call rather than remembered here, so this module holds no settings of its own.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter as _, State, Url};
use tauri_plugin_updater::{Update, UpdaterExt as _};
use tokio::sync::Notify;

/// The manifest the stable channel reads.
const STABLE_ENDPOINT: &str =
    "https://github.com/LilyForge/LilyForge/releases/latest/download/latest.json";

/// The manifest the beta channel reads: an asset of the fixed `updater-beta` pre-release.
const BETA_ENDPOINT: &str =
    "https://github.com/LilyForge/LilyForge/releases/download/updater-beta/latest.json";

/// The event download progress is reported on.
pub(crate) const UPDATE_PROGRESS_EVENT: &str = "lilyforge://update-progress";

/// Which release stream to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum UpdateChannel {
    /// Published releases only.
    Stable,
    /// Betas and release candidates as well.
    Beta,
}

impl UpdateChannel {
    const fn endpoint(self) -> &'static str {
        match self {
            Self::Stable => STABLE_ENDPOINT,
            Self::Beta => BETA_ENDPOINT,
        }
    }
}

/// A newer version, as offered to the user before anything is downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateOffer {
    /// The version running now.
    pub(crate) current_version: String,
    /// The version on offer.
    pub(crate) version: String,
    /// The channel it came from.
    pub(crate) channel: UpdateChannel,
    /// The release notes, as published.
    pub(crate) notes: Option<String>,
    /// The publication date, RFC 3339.
    pub(crate) date: Option<String>,
}

/// Download progress, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    downloaded: u64,
    /// The package size, when the server reported one.
    total: Option<u64>,
    /// `true` once the download is complete and the package is being verified and installed.
    installing: bool,
}

/// What the updater remembers between a check and an install.
#[derive(Default)]
pub(crate) struct UpdaterState {
    /// The update the last check found, which is the only one `install_update` may install.
    offered: Mutex<Option<Update>>,
    /// Set while an install runs; notifying it abandons the download.
    running: Mutex<Option<Arc<Notify>>>,
}

// `Update` does not implement `Debug`; the version it carries is what a log needs.
impl std::fmt::Debug for UpdaterState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UpdaterState")
            .field(
                "offered",
                &lock(&self.offered)
                    .as_ref()
                    .map(|update| update.version.clone()),
            )
            .field("running", &lock(&self.running).is_some())
            .finish()
    }
}

/// Ask `channel` whether a newer version exists.
///
/// # Errors
///
/// If the manifest cannot be fetched or parsed. Being offline is an error the user sees, not a
/// silent "no update".
#[tauri::command]
pub(crate) async fn check_for_update(
    app: AppHandle,
    state: State<'_, UpdaterState>,
    channel: UpdateChannel,
) -> Result<Option<UpdateOffer>, String> {
    let endpoint = Url::parse(channel.endpoint()).map_err(|error| error.to_string())?;
    let update = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .and_then(tauri_plugin_updater::UpdaterBuilder::build)
        .map_err(|error| format!("the updater could not be prepared: {error}"))?
        .check()
        .await
        .map_err(|error| format!("the update check failed: {error}"))?;

    let offer = update.as_ref().map(|update| UpdateOffer {
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        channel,
        notes: update.body.clone(),
        date: update.date.map(|date| date.to_string()),
    });
    *lock(&state.offered) = update;
    Ok(offer)
}

/// Download, verify and install the version the last check offered.
///
/// `version` must name that offer, so an install can never pick up a different package than the
/// one the user was shown. The running application is left as it is; the frontend asks the user to
/// restart through the usual shutdown path, which saves their work first.
///
/// # Errors
///
/// If nothing was offered or `version` does not match the offer, if an install is already
/// running, if the download fails or is cancelled, or if the signature does not verify. In every
/// case the installed application is untouched.
#[tauri::command]
pub(crate) async fn install_update(
    app: AppHandle,
    state: State<'_, UpdaterState>,
    version: String,
) -> Result<(), String> {
    let update = lock(&state.offered)
        .clone()
        .filter(|update| update.version == version)
        .ok_or_else(|| format!("version {version} was not offered by the last update check"))?;

    let cancel = Arc::new(Notify::new());
    {
        let mut running = lock(&state.running);
        if running.is_some() {
            return Err("an update is already being installed".to_owned());
        }
        *running = Some(Arc::clone(&cancel));
    }

    let mut downloaded = 0_u64;
    let progress_app = app.clone();
    let finished_app = app.clone();
    let outcome = tokio::select! {
        result = update.download_and_install(
            move |chunk, total| {
                downloaded = downloaded.saturating_add(u64::try_from(chunk).unwrap_or(u64::MAX));
                emit(&progress_app, UpdateProgress { downloaded, total, installing: false });
            },
            move || emit(&finished_app, UpdateProgress { downloaded: 0, total: None, installing: true }),
        ) => result.map_err(|error| format!("the update was not installed: {error}")),
        () = cancel.notified() => Err("the update was cancelled; nothing was installed".to_owned()),
    };

    *lock(&state.running) = None;
    if outcome.is_ok() {
        *lock(&state.offered) = None;
    }
    outcome
}

/// Abandon a running download. Does nothing when none is running.
// `State<'_, T>` by value: the parameter shape `#[tauri::command]` extraction expects.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub(crate) fn cancel_update(state: State<'_, UpdaterState>) {
    if let Some(cancel) = lock(&state.running).as_ref() {
        cancel.notify_one();
    }
}

fn emit(app: &AppHandle, progress: UpdateProgress) {
    if let Err(error) = app.emit(UPDATE_PROGRESS_EVENT, progress) {
        tracing::warn!(%error, "could not report update progress to the frontend");
    }
}

/// A poisoned lock still holds a usable value here: each field is replaced whole, never left
/// half-written.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a test should fail loudly on a bad fixture"
)]
mod tests {
    use super::*;

    #[test]
    fn each_channel_reads_its_own_https_manifest_on_the_project_repository() {
        for channel in [UpdateChannel::Stable, UpdateChannel::Beta] {
            let url = Url::parse(channel.endpoint()).expect("a valid endpoint");
            assert_eq!(url.scheme(), "https");
            assert_eq!(url.host_str(), Some("github.com"));
            assert!(url.path().starts_with("/LilyForge/LilyForge/releases/"));
            assert!(url.path().ends_with("/latest.json"));
        }
        assert_ne!(
            UpdateChannel::Stable.endpoint(),
            UpdateChannel::Beta.endpoint()
        );
    }

    #[test]
    fn channels_cross_the_bridge_in_lower_case() {
        let channel: UpdateChannel = serde_json::from_str("\"beta\"").expect("a channel");
        assert_eq!(channel, UpdateChannel::Beta);
        assert!(serde_json::from_str::<UpdateChannel>("\"nightly\"").is_err());
    }
}
