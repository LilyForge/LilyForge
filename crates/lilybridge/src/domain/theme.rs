// SPDX-License-Identifier: MIT OR Apache-2.0

//! `themes/*` — installed colour themes (`docs/THEMES.md`).

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::theme::{
    InstalledThemeDto, ThemeInstallParamsDto, ThemeInstallResultDto, ThemeListResultDto,
    ThemeProblemDto, ThemeUninstallParamsDto, ThemeUninstallResultDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};
use crate::theme::{self, InstalledThemes, ThemeError};

/// Register every `themes/*` method.
pub fn register_theme_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("themes/list", handle_list);
    route!("themes/install", handle_install);
    route!("themes/uninstall", handle_uninstall);
}

async fn handle_list(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    token.check().map_err(|_| BridgeError::cancelled())?;
    let dir = themes_dir(&state)?;
    let result = tokio::task::spawn_blocking(move || list(&dir))
        .await
        .map_err(|error| BridgeError::internal(format!("theme loading panicked: {error}")))??;
    to_value(&result)
}

async fn handle_install(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ThemeInstallParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let source = VfsPath::new(&params.source)
        .map_err(|error| BridgeError::invalid_request(format!("invalid theme path: {error}")))?;
    let _writer = state.theme_writer.lock().await;
    token.check().map_err(|_| BridgeError::cancelled())?;
    let dir = themes_dir(&state)?;
    let result = tokio::task::spawn_blocking(move || {
        let outcome = theme::install(&dir, &source).map_err(input_error)?;
        Ok::<_, BridgeError>(ThemeInstallResultDto {
            list: list(&dir)?,
            installed: outcome
                .family
                .themes
                .iter()
                .map(|variant| format!("{}/{}", outcome.family.id, variant.id))
                .collect(),
            family_name: outcome.family.name,
            replaced: outcome.replaced,
        })
    })
    .await
    .map_err(|error| BridgeError::internal(format!("theme install panicked: {error}")))??;
    to_value(&result)
}

async fn handle_uninstall(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ThemeUninstallParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let _writer = state.theme_writer.lock().await;
    token.check().map_err(|_| BridgeError::cancelled())?;
    let dir = themes_dir(&state)?;
    let result = tokio::task::spawn_blocking(move || {
        let removed = theme::uninstall(&dir, &params.id).map_err(input_error)?;
        Ok::<_, BridgeError>(ThemeUninstallResultDto {
            list: list(&dir)?,
            removed,
        })
    })
    .await
    .map_err(|error| BridgeError::internal(format!("theme removal panicked: {error}")))??;
    to_value(&result)
}

fn themes_dir(state: &ShellState) -> Result<VfsPath, BridgeError> {
    theme::themes_dir(&state.dirs.config_dir)
        .map_err(|error| BridgeError::internal(format!("invalid themes directory: {error}")))
}

fn list(dir: &VfsPath) -> Result<ThemeListResultDto, BridgeError> {
    let installed =
        theme::load_installed(dir).map_err(|error| BridgeError::internal(error.to_string()))?;
    Ok(project(dir, installed))
}

fn project(dir: &VfsPath, installed: InstalledThemes) -> ThemeListResultDto {
    let themes = installed
        .families
        .iter()
        .flat_map(|family| {
            let family = &family.theme;
            family.themes.iter().map(move |variant| InstalledThemeDto {
                id: format!("{}/{}", family.id, variant.id),
                family: family.id.clone(),
                family_name: family.name.clone(),
                name: variant.name.clone(),
                author: family.author.clone(),
                base: variant.base,
                properties: variant
                    .colors
                    .entries()
                    .map(|(key, value)| (key.property.to_owned(), value.to_ascii_lowercase()))
                    .collect(),
            })
        })
        .collect();
    let problems = installed
        .problems
        .into_iter()
        .map(|problem| ThemeProblemDto {
            id: problem
                .file
                .as_std_path()
                .file_stem()
                .and_then(std::ffi::OsStr::to_str)
                .filter(|stem| theme::is_theme_id(stem))
                .map(str::to_owned),
            file: problem.file.to_string(),
            message: problem.message,
        })
        .collect();
    ThemeListResultDto {
        themes,
        problems,
        directory: dir.to_string(),
    }
}

fn input_error(error: ThemeError) -> BridgeError {
    match error {
        ThemeError::Io(message) => BridgeError::internal(message),
        other => BridgeError::invalid_request(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::bus::EventBus;
    use crate::envelope::Request;
    use crate::handlers::{register_shell_handlers, ShellDirs};

    fn harness() -> (tempfile::TempDir, Dispatcher, VfsPath) {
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
        register_theme_handlers(&mut dispatcher, &state);
        (directory, dispatcher, root)
    }

    async fn request(dispatcher: &Dispatcher, method: &str, params: Value) -> Value {
        dispatcher
            .dispatch(Request::new(method, params))
            .await
            .outcome
            .into_std()
            .unwrap()
    }

    const NORD: &str = r##"{
        "schema-version": 1,
        "id": "nord",
        "name": "Nord",
        "themes": [
            { "id": "dark", "name": "Nord Dark", "base": "dark",
              "colors": { "accent": "#88C0D0", "element-hover": "#ffffff14" } }
        ]
    }"##;

    #[tokio::test]
    async fn install_list_and_uninstall_through_the_dispatcher() {
        let (_directory, dispatcher, root) = harness();
        let empty: ThemeListResultDto =
            serde_json::from_value(request(&dispatcher, "themes/list", Value::Null).await).unwrap();
        assert!(empty.themes.is_empty());
        assert!(empty.directory.ends_with("themes"));

        let source = root.join("nord.json").unwrap();
        std::fs::write(source.as_std_path(), NORD).unwrap();
        let installed: ThemeInstallResultDto = serde_json::from_value(
            request(
                &dispatcher,
                "themes/install",
                serde_json::json!({ "source": source.as_str() }),
            )
            .await,
        )
        .unwrap();
        assert_eq!(installed.installed, vec!["nord/dark"]);
        assert!(!installed.replaced);
        let theme = &installed.list.themes[0];
        assert_eq!(theme.family_name, "Nord");
        // Lowercased on the way out, so the frontend and Monaco see one spelling.
        assert_eq!(theme.properties["--color-accent"], "#88c0d0");
        assert_eq!(theme.properties["--color-element-hover"], "#ffffff14");
        assert_eq!(theme.properties.len(), 2);

        let removed: ThemeUninstallResultDto = serde_json::from_value(
            request(
                &dispatcher,
                "themes/uninstall",
                serde_json::json!({ "id": "nord" }),
            )
            .await,
        )
        .unwrap();
        assert!(removed.removed);
        assert!(removed.list.themes.is_empty());
    }

    #[tokio::test]
    async fn an_invalid_file_is_refused_with_the_field_that_is_wrong() {
        let (_directory, dispatcher, root) = harness();
        let source = root.join("bad.json").unwrap();
        std::fs::write(source.as_std_path(), NORD.replace("#88C0D0", "teal")).unwrap();
        let response = dispatcher
            .dispatch(Request::new(
                "themes/install",
                serde_json::json!({ "source": source.as_str() }),
            ))
            .await
            .outcome
            .into_std();
        let error = response.unwrap_err();
        assert!(
            error.message.contains("themes[0].colors.accent"),
            "{}",
            error.message
        );
    }
}
