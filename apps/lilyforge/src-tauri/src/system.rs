// SPDX-License-Identifier: GPL-3.0-or-later

//! What only the application itself can do: say how this build identifies itself and what platform
//! it runs on, and ask the user, in a native dialog, where to save.
//!
//! The report is assembled and redacted by the frontend from data the bridge already serves; it is
//! written only where the user chose in a native dialog, so no path ever arrives from the webview,
//! and it is never sent anywhere.

use std::sync::Arc;

use lilybridge::handlers::ShellState;
use lilycore::vfs::VfsPath;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt as _;

/// A report larger than this is not something the frontend produces; refusing it bounds the write.
const MAX_REPORT_BYTES: usize = 4 * 1024 * 1024;

/// The identity of this build and the machine it runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SystemInfo {
    version: &'static str,
    commit: Option<&'static str>,
    source: &'static str,
    profile: &'static str,
    target: &'static str,
    os: &'static str,
    arch: &'static str,
    /// The system webview's version, when the platform reports one.
    webview: Option<String>,
}

/// This build and this machine.
#[tauri::command]
pub(crate) fn system_info() -> SystemInfo {
    let build = lilycore::build_info::BuildInfo::current();
    SystemInfo {
        version: build.version,
        commit: build.commit,
        source: build.source.as_str(),
        profile: build.profile,
        target: build.target,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        webview: wry::webview_version().ok(),
    }
}

/// Ask where to save `text`, then save it. Resolves to the chosen file's name, or `None` when the
/// user cancelled.
///
/// # Errors
///
/// If the report is implausibly large or the file cannot be written.
#[tauri::command]
pub(crate) async fn save_diagnostic_report(
    app: AppHandle,
    text: String,
) -> Result<Option<String>, String> {
    if text.len() > MAX_REPORT_BYTES {
        return Err("the report is too large to save".to_owned());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Some(chosen) = app
            .dialog()
            .file()
            .set_file_name("lilyforge-diagnostics.md")
            .add_filter("Markdown", &["md"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = chosen
            .into_path()
            .map_err(|error| format!("the chosen location is not a file path: {error}"))?;
        std::fs::write(&path, text.as_bytes())
            .map_err(|error| format!("the report could not be written: {error}"))?;
        Ok(path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| format!("saving the report panicked: {error}"))?
}

/// One entry of a save dialog's file-type list.
#[derive(Debug, Deserialize)]
pub(crate) struct SaveFilter {
    name: String,
    extensions: Vec<String>,
}

/// Ask where to save, and let this session write there. Resolves to the chosen path, or `None`
/// when the user cancelled.
///
/// The dialog is opened here rather than by the webview because the answer is a permission: the
/// bridge writes outside the project only to a path approved this way, so a page that asked the
/// dialog plugin directly, or made the path up, would obtain nothing.
///
/// # Errors
///
/// If the chosen location is not an absolute UTF-8 file path.
#[tauri::command]
pub(crate) async fn choose_save_path(
    app: AppHandle,
    shell_state: State<'_, Arc<ShellState>>,
    suggested: String,
    filters: Vec<SaveFilter>,
) -> Result<Option<String>, String> {
    let chosen = tauri::async_runtime::spawn_blocking(move || {
        let (directory, name) = suggestion(&suggested);
        let mut dialog = app.dialog().file().set_file_name(name);
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        for filter in &filters {
            let extensions: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
            dialog = dialog.add_filter(&filter.name, &extensions);
        }
        dialog.blocking_save_file()
    })
    .await
    .map_err(|error| format!("the save dialog panicked: {error}"))?;
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    let path = chosen
        .into_path()
        .map_err(|error| format!("the chosen location is not a file path: {error}"))?;
    let text = path
        .to_str()
        .ok_or_else(|| format!("{} is not a UTF-8 path", path.display()))?;
    let path =
        VfsPath::new(text).map_err(|error| format!("{text} is not a usable path: {error}"))?;
    shell_state.approve_destination(path.clone());
    Ok(Some(path.to_string()))
}

/// A suggested path as the two things a dialog takes: the directory to start in, when the path
/// names one that exists, and the file name.
fn suggestion(path: &str) -> (Option<&std::path::Path>, &str) {
    let path = std::path::Path::new(path);
    let directory = path
        .parent()
        .filter(|directory| directory.is_absolute() && directory.is_dir());
    let name = path.file_name().and_then(|name| name.to_str());
    (directory, name.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn system_info_reports_this_build_and_this_platform() {
        let info = system_info();
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(info.os, std::env::consts::OS);
        assert!(!info.target.is_empty());
        assert!(["clean", "dirty", "unknown"].contains(&info.source));
    }

    #[test]
    fn a_suggestion_names_a_directory_only_when_there_is_one() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("score.ly");
        let (start, name) = suggestion(path.to_str().unwrap());
        assert_eq!(start, Some(directory.path()));
        assert_eq!(name, "score.ly");
        assert_eq!(suggestion("score.pdf"), (None, "score.pdf"));
        assert_eq!(suggestion(""), (None, ""));
    }
}
