// SPDX-License-Identifier: MIT OR Apache-2.0

//! Which files of a documentation tree may be handed to a webview, and how a relative link is
//! resolved inside it.
//!
//! # Why this exists as a policy rather than as a path join
//!
//! The manuals are HTML that links to its own neighbours: a page says `href="rhythms.html"` and
//! `src="../8c/lily-e8ec9c7f.png"`, and 256 image directories sit beside the manual directories.
//! To render a page faithfully, something has to resolve those links — and the thing asking is a
//! webview showing files the *user* chose by setting `documentation.root`.
//!
//! So the question is not "does this path exist" but "is this file one a documentation browser may
//! be given". Three rules, and all three are refusals:
//!
//! 1. **The link is relative, and stays relative.** An absolute path, a Windows drive letter or a
//!    `..` component is refused before the filesystem is touched at all.
//! 2. **The resolved file is inside the root, after symbolic links are followed.** A link inside
//!    the tree pointing at `/etc/passwd` resolves out of the root and is refused — checked against
//!    the *canonical* root, since a root reached through a link would otherwise never match.
//! 3. **Its extension is one a manual is made of.** Not a general file server: no `.ly`, no `.pdf`,
//!    no extensionless files, nothing this list does not name.
//!
//! Rule 3 is what makes the first two worth having. Without it, "inside the root" would still hand
//! a webview whatever a user unpacked there.

use lilycore::vfs::{FileKind, FileSystem, VfsPath};

/// The file types a documentation browser may be served, and their media types.
///
/// Everything a `texi2any` manual is built from, and nothing else. The PDFs beside each manual are
/// deliberately absent: they are a separate reading experience, they are large, and a viewer for
/// them is not what the documentation browser is.
const SERVABLE: [(&str, &str); 8] = [
    ("html", "text/html; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("svg", "image/svg+xml"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
];

/// Why a request for a documentation file was refused.
///
/// Distinct variants because they are distinct things to log: the first two are a browser
/// following a link the manuals do not contain, and the third is the one that would matter if it
/// ever happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeRefusal {
    /// The request named an absolute path, a parent directory, or something else that is not a
    /// relative link within the tree.
    NotARelativeLink,
    /// Nothing is there, or it is a directory.
    NotAFile,
    /// It resolves outside the documentation root once symbolic links are followed.
    OutsideTheRoot,
    /// A manual is not made of this kind of file.
    NotServable,
}

impl std::fmt::Display for ServeRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotARelativeLink => "it is not a relative link within the documentation tree",
            Self::NotAFile => "there is no such file",
            Self::OutsideTheRoot => "it resolves outside the documentation root",
            Self::NotServable => "a manual is not made of that kind of file",
        })
    }
}

/// The media type for a servable file name, or `None` if a manual is not made of it.
#[must_use]
pub fn media_type(name: &str) -> Option<&'static str> {
    let extension = std::path::Path::new(name).extension()?.to_str()?;
    SERVABLE
        .iter()
        .find(|(candidate, _)| extension.eq_ignore_ascii_case(candidate))
        .map(|(_, media)| *media)
}

/// Resolve `relative` inside `root`, refusing anything a documentation browser may not have.
///
/// Returns the file to read and the media type to send with it.
///
/// **Blocks** on filesystem metadata and on symbolic-link resolution.
///
/// # Errors
///
/// A [`ServeRefusal`] saying which of the three rules refused it. There is no variant for "the
/// file could not be read": that is the caller's own I/O failure, not a policy decision.
pub fn resolve(
    filesystem: &dyn FileSystem,
    root: &VfsPath,
    relative: &str,
) -> Result<(VfsPath, &'static str), ServeRefusal> {
    // Every leading slash is stripped, not just one: the caller is a URI-scheme handler, whose
    // `uri().path()` is always `/…`, so a leading slash carries no meaning here. The consequence
    // is deliberate and is what the tests pin — an absolute-looking request such as
    // `/etc/hosts.html` is resolved *inside the documentation root*, where there is no such file,
    // rather than refused for looking absolute and rather than reaching the real `/etc`.
    let relative = relative.trim_start_matches('/');
    if relative.is_empty() {
        return Err(ServeRefusal::NotARelativeLink);
    }
    // Refused before the filesystem is touched: a component that climbs, an absolute path, and a
    // Windows drive letter or UNC prefix, which `Utf8Path` would happily accept as a *new* root.
    let climbs = relative
        .split(['/', '\\'])
        .any(|component| component == ".." || component.is_empty());
    if climbs || relative.starts_with('/') || relative.contains(':') {
        return Err(ServeRefusal::NotARelativeLink);
    }

    let media = media_type(relative).ok_or(ServeRefusal::NotServable)?;
    let candidate = root
        .join(relative)
        .map_err(|_| ServeRefusal::NotARelativeLink)?;

    let metadata = filesystem
        .metadata(&candidate)
        .map_err(|_| ServeRefusal::NotAFile)?;
    if metadata.kind == FileKind::Directory {
        return Err(ServeRefusal::NotAFile);
    }

    // Against the *canonical* root: a documentation tree reached through a symbolic link — a
    // Homebrew prefix, or a checkout under `/tmp` on macOS, where `/tmp` is itself a link — would
    // otherwise never contain its own files.
    let canonical_root = lilycore::vfs::resolve_symlinks(root).unwrap_or_else(|_| root.clone());
    let canonical =
        lilycore::vfs::resolve_symlinks(&candidate).unwrap_or_else(|_| candidate.clone());
    if !canonical.starts_with(&canonical_root) {
        return Err(ServeRefusal::OutsideTheRoot);
    }

    Ok((canonical, media))
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io::Write as _;

    use lilycore::vfs::OsFileSystem;

    use super::*;

    /// A real tree on the real filesystem: this module's whole job is symbolic links and
    /// canonicalisation, and a `MemoryFileSystem` has neither.
    fn tree() -> (tempfile::TempDir, VfsPath) {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let root = directory.path().join("html");
        std::fs::create_dir_all(root.join("Documentation/notation")).expect("a manual directory");
        std::fs::create_dir_all(root.join("Documentation/8c")).expect("an image directory");
        std::fs::write(
            root.join("Documentation/notation/writing-pitches.html"),
            "<html></html>",
        )
        .expect("a page");
        std::fs::write(
            root.join("Documentation/8c/lily-e8ec9c7f.png"),
            [0x89, b'P'],
        )
        .expect("an image");
        std::fs::write(root.join("Documentation/notation/example.ly"), "c4 d4")
            .expect("a source file");
        std::fs::write(
            directory.path().join("secret.html"),
            "<html>not yours</html>",
        )
        .expect("a file outside the root");

        let path =
            VfsPath::new(root.to_str().expect("a UTF-8 temporary path")).expect("an absolute path");
        (directory, path)
    }

    #[test]
    fn a_page_and_the_image_it_links_to_are_both_servable() {
        let (_guard, root) = tree();

        let (page, media) = resolve(
            &OsFileSystem,
            &root,
            "Documentation/notation/writing-pitches.html",
        )
        .expect("a page a manual is made of");
        assert_eq!(media, "text/html; charset=utf-8");
        assert!(page.as_str().ends_with("writing-pitches.html"));

        // Exactly the shape a real page writes: `src="../8c/lily-e8ec9c7f.png"`, which a browser
        // resolves against the page's own directory before asking for it.
        let (_image, media) = resolve(&OsFileSystem, &root, "Documentation/8c/lily-e8ec9c7f.png")
            .expect("the engraved example");
        assert_eq!(media, "image/png");
    }

    #[test]
    fn climbing_out_of_the_tree_is_refused_before_the_filesystem_is_touched() {
        let (_guard, root) = tree();

        for climb in [
            "../secret.html",
            "Documentation/../../secret.html",
            "Documentation/notation/../../../secret.html",
            r"..\secret.html",
        ] {
            assert_eq!(
                resolve(&OsFileSystem, &root, climb),
                Err(ServeRefusal::NotARelativeLink),
                "{climb} climbs out"
            );
        }
    }

    #[test]
    fn an_absolute_looking_request_is_resolved_inside_the_root_not_against_the_machine() {
        let (_guard, root) = tree();
        // The caller is a URI-scheme handler: its path always begins with `/`, so a leading slash
        // is stripped and carries no meaning. What matters is where the result lands.
        std::fs::create_dir_all(root.as_std_path().join("etc")).expect("a directory");
        std::fs::write(
            root.as_std_path().join("etc/hosts.html"),
            "<html>ours</html>",
        )
        .expect("a decoy inside the tree");

        let (resolved, _media) =
            resolve(&OsFileSystem, &root, "/etc/hosts.html").expect("the file inside the tree");
        assert!(
            resolved.starts_with(
                &lilycore::vfs::resolve_symlinks(&root).unwrap_or_else(|_| root.clone())
            ),
            "an absolute-looking path lands inside the root, never at the machine's own /etc: \
             {resolved}"
        );

        // A Windows drive letter or a UNC prefix would make `Utf8Path::join` produce a *new* root,
        // so those are refused outright rather than resolved.
        assert_eq!(
            resolve(&OsFileSystem, &root, r"C:\Windows\system.html"),
            Err(ServeRefusal::NotARelativeLink)
        );
    }

    /// Link `link` to `target`, on whichever platform this is.
    ///
    /// **Only the platform call is behind `cfg`.** Everything the caller does with the result —
    /// the skip message, the assertions — is compiled everywhere, so every platform's clippy sees
    /// it. The first version of this test put an `eprintln!` inside a `#[cfg(windows)]` block and
    /// tripped `clippy::print_stderr` on the one leg that compiled it, which is the same mistake
    /// a Windows-only retry loop once made.
    fn symlink_file(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link)
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_file(target, link)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (target, link);
            Err(std::io::Error::other("no symbolic links on this platform"))
        }
    }

    #[test]
    fn a_symbolic_link_out_of_the_tree_is_refused_after_it_is_followed() {
        let (guard, root) = tree();
        let escape = root.as_std_path().join("Documentation/escape.html");
        let target = guard.path().join("secret.html");

        if let Err(error) = symlink_file(&target, &escape) {
            // Creating one on Windows needs Developer Mode or an elevated process. Skipping is
            // honest; asserting nothing would not be.
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(
                stderr,
                "lilytool: SKIPPING — this session cannot create a symbolic link ({error}), so \
                 the escape case is not exercised here."
            );
            return;
        }

        assert_eq!(
            resolve(&OsFileSystem, &root, "Documentation/escape.html"),
            Err(ServeRefusal::OutsideTheRoot),
            "the path is inside the tree and the file is not"
        );
    }

    #[test]
    fn a_manual_is_not_made_of_every_file_that_happens_to_be_there() {
        let (_guard, root) = tree();

        assert_eq!(
            resolve(&OsFileSystem, &root, "Documentation/notation/example.ly"),
            Err(ServeRefusal::NotServable),
            "a source file inside the tree is still not part of a manual"
        );
        assert_eq!(
            media_type("notation.pdf"),
            None,
            "the PDFs are deliberately out"
        );
        assert_eq!(
            media_type("VERSION"),
            None,
            "an extensionless file is not servable"
        );
        assert_eq!(
            media_type("Writing-Pitches.HTML"),
            Some("text/html; charset=utf-8"),
            "the extension test is case-insensitive, as a filesystem may be"
        );
    }

    #[test]
    fn a_directory_and_a_missing_file_are_both_not_a_file() {
        let (_guard, root) = tree();

        assert_eq!(
            resolve(&OsFileSystem, &root, "Documentation/notation/nothing.html"),
            Err(ServeRefusal::NotAFile)
        );
        // A directory named like a page: refused as "not a file", not served as an index.
        std::fs::create_dir_all(root.as_std_path().join("Documentation/pretend.html"))
            .expect("a directory");
        assert_eq!(
            resolve(&OsFileSystem, &root, "Documentation/pretend.html"),
            Err(ServeRefusal::NotAFile)
        );
    }

    #[test]
    fn an_empty_or_root_request_is_refused_rather_than_defaulted_to_an_index() {
        let (_guard, root) = tree();

        for empty in ["", "/", "//"] {
            assert_eq!(
                resolve(&OsFileSystem, &root, empty),
                Err(ServeRefusal::NotARelativeLink),
                "{empty:?} names no file, and guessing one is how a file server grows"
            );
        }
    }
}
