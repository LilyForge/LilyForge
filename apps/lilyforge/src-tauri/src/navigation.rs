// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the window may go: LilyForge's own pages and the manuals it serves, nowhere else.
//!
//! The interface is one page that never navigates. A score can hold a link (`\with-url`), so
//! without this a click in the preview could replace LilyForge with a web site that looks like it.

use tauri::plugin::TauriPlugin;
use tauri::{Manager as _, Runtime, Url};

/// The plugin that refuses every other navigation, in the window and in its frames.
pub(crate) fn guard<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("navigation-guard")
        .on_navigation(|webview, url| {
            let development = webview.config().build.dev_url.as_ref();
            let allowed = is_allowed(url, development.filter(|_| tauri::is_dev()));
            if !allowed {
                tracing::warn!(scheme = url.scheme(), "refused to leave the application");
            }
            allowed
        })
        .build()
}

/// Whether `url` belongs to this application. `development` is the development server, when there
/// is one.
fn is_allowed(url: &Url, development: Option<&Url>) -> bool {
    match url.scheme() {
        "tauri" | "lilyforge-docs" => url.host_str() == Some("localhost"),
        // How Windows spells the same two origins.
        "http" | "https"
            if matches!(
                url.host_str(),
                Some("tauri.localhost" | "lilyforge-docs.localhost")
            ) =>
        {
            url.port().is_none()
        }
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        _ => development.is_some_and(|server| server.origin() == url.origin()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn allowed(url: &str, development: Option<&str>) -> bool {
        let development = development.map(|url| Url::parse(url).unwrap());
        is_allowed(&Url::parse(url).unwrap(), development.as_ref())
    }

    #[test]
    fn the_application_and_its_manuals_are_reachable() {
        for url in [
            "tauri://localhost",
            "tauri://localhost/index.html#panel",
            "http://tauri.localhost/",
            "lilyforge-docs://localhost/Documentation/notation/index.html",
            "http://lilyforge-docs.localhost/LilyForge/index.html",
            "about:blank",
            "about:srcdoc",
        ] {
            assert!(allowed(url, None), "{url}");
        }
    }

    #[test]
    fn everything_else_is_refused() {
        for url in [
            "https://example.org/",
            "https://tauri.localhost.example.org/",
            "https://tauri.localhost@example.org/",
            "http://tauri.localhost:8080/",
            "http://localhost:1420/",
            "textedit:///score.ly:1:0:0",
            "file:///etc/hosts",
            "javascript:alert(1)",
            "data:text/html,hello",
        ] {
            assert!(!allowed(url, None), "{url}");
        }
    }

    #[test]
    fn a_development_build_reaches_its_own_server_only() {
        let server = Some("http://localhost:1420");
        assert!(allowed("http://localhost:1420/harness.html", server));
        assert!(!allowed("http://localhost:3000/", server));
        assert!(!allowed("https://example.org/", server));
    }
}
