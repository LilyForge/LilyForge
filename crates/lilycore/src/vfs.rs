// SPDX-License-Identifier: MIT OR Apache-2.0

//! The virtual filesystem: normalised paths, `file://` URIs, unsaved-buffer overlays, and watching.
//!
//! **Owns**: [`VfsPath`], the [`FileSystem`] abstraction with its two implementations, [`Vfs`]
//! itself, and — behind the `watch` feature — [`FileWatcher`].
//!
//! **Does not own**: writing. **[`Vfs`] never writes to disk.** It reads through a [`FileSystem`],
//! and it holds unsaved content in memory as overlays. Saving a buffer is the caller's
//! responsibility, because saving is a user-visible act with a trust decision and an atomicity
//! requirement attached to it, and burying it behind `set_overlay` would make "the editor has
//! unsaved changes" indistinguishable from "the editor has written to the user's disk". This is a
//! boundary a later change could easily blur, and it is stated here so that it is not blurred by
//! accident.
//!
//! It also does not own the project model: which files belong together, what an entry point is, and
//! how `\include` resolves are `lilyproject`'s.
//!
//! # Overlays: unsaved buffers are the normal case
//!
//! A language server holds the authoritative content of every file the editor has open, and disk has
//! not seen any of it. That is not an edge case to be bolted on — it is what the VFS is for. An
//! *overlay* is content for a [`FileId`] that takes precedence over the file's bytes on disk.
//!
//! The rule when the two disagree, which is where the subtlety is:
//!
//! > **A file with an overlay ignores disk events for its content, but the event is still reported.**
//!
//! [`Vfs::contents`] keeps returning the overlay, and [`Vfs::version`] does not move, because the
//! content the VFS presents did not change. The [`FileWatcher`] still delivers the event, so that
//! the language server can tell the user their file changed underneath them — which is information
//! they need and which discarding the event would destroy.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

use camino::{Utf8Path, Utf8PathBuf};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use rustc_hash::FxHashMap;

use crate::error::{CoreError, IoOperation, Result, UriProblem};
use crate::id::{FileId, FilePaths};
use crate::text::Text;

#[cfg(feature = "watch")]
mod watch;

#[cfg(feature = "watch")]
pub use self::watch::{FileEvent, FileEventBatch, FileEventKind, FileWatcher};

/// The bytes left unencoded in a `file://` URI path segment.
///
/// Everything except the RFC 3986 unreserved set plus `:`, which is kept literal so that a Windows
/// drive letter renders as `file:///C:/…` — the form `url::Url::from_file_path`, VS Code and every
/// other LSP client emit. Sub-delimiters that would be legal unencoded are encoded anyway: over-
/// encoding always decodes back to the same bytes, and under-encoding does not.
const URI_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b':');

/// An absolute, normalised, UTF-8 path.
///
/// # Invariants
///
/// - **Absolute**, in a sense that does not depend on the host platform. A `VfsPath` is one of:
///   a POSIX path rooted at `/`; a Windows path rooted at a drive, `C:/`; or a UNC path rooted at a
///   share, `//server/share`. **All three are representable on all three platforms**, which is not
///   what [`Utf8Path::is_absolute`] does — it answers for the host — and is deliberate: it is what
///   makes the Windows URI round-trip testable on Linux, and a `file:///C:/…` URI arriving over LSP
///   parseable by a server running anywhere.
/// - **Normalised lexically, without touching the filesystem.** `.` and empty components are
///   removed and `..` is resolved by popping. No `stat`, no `readlink`, no current directory: a
///   language server must not consult process-global mutable state to interpret a path, and
///   normalisation must give the same answer for a file that does not exist yet. Symlink resolution
///   is the separate, explicit [`resolve_symlinks`].
/// - **Separators are `/`.** A `\` in the input is treated as a separator and rewritten. Windows
///   accepts `/` everywhere, so the normalised form is usable as-is on all three platforms.
/// - **Nothing is case-folded, and no component is otherwise respelled.** The path keeps the
///   spelling it was given, so that it displays as the user wrote it and so that a case-only
///   difference remains *visible* — see [`CaseSensitivity`]. Case-insensitive comparison is a
///   property of the [`Vfs`], not of the path.
///
/// # Panics
///
/// None.
///
/// # Examples
///
/// ```
/// use lilycore::vfs::VfsPath;
///
/// let path = VfsPath::new("/scores/./parts/../hymn.ly")?;
/// assert_eq!(path.as_str(), "/scores/hymn.ly");
///
/// // A Windows path, on any platform.
/// let windows = VfsPath::new(r"C:\Scores\hymn.ly")?;
/// assert_eq!(windows.as_str(), "C:/Scores/hymn.ly");
/// assert_eq!(windows.to_uri(), "file:///C:/Scores/hymn.ly");
///
/// // Relative paths are refused: there is no current directory to resolve them against.
/// assert!(VfsPath::new("hymn.ly").is_err());
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(into = "String", try_from = "String"))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(with = "String"))]
pub struct VfsPath {
    /// The normalised form. See the invariants.
    inner: Utf8PathBuf,
}

/// Which kind of root a path is anchored at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Root {
    /// `/`: a POSIX absolute path.
    Posix,
    /// `C:`: a Windows drive.
    Drive,
    /// `//server/share`: a UNC share.
    Unc,
}

impl VfsPath {
    /// Normalise `path`, which must be absolute.
    ///
    /// # Errors
    ///
    /// - [`CoreError::RelativePath`] if the path has none of the three recognised roots. This
    ///   includes the drive-relative Windows form `C:file`, which means "relative to the current
    ///   directory of drive C" and therefore is not absolute.
    /// - [`CoreError::PathEscapesRoot`] if its `..` components climb above its root.
    pub fn new(path: impl AsRef<Utf8Path>) -> Result<Self> {
        let original = path.as_ref();
        let text = original.as_str().replace('\\', "/");

        let (prefix, rest, root) = split_root(&text).ok_or_else(|| CoreError::RelativePath {
            path: original.to_owned(),
        })?;

        let mut components: Vec<&str> = Vec::new();
        for component in rest.split('/') {
            match component {
                "" | "." => {}
                ".." => {
                    if components.pop().is_none() {
                        return Err(CoreError::PathEscapesRoot {
                            path: original.to_owned(),
                        });
                    }
                }
                other => components.push(other),
            }
        }

        let mut normalised = String::with_capacity(text.len());
        normalised.push_str(prefix);
        // A POSIX or UNC root already ends where the first separator belongs; a drive root does not.
        if root == Root::Posix && components.is_empty() {
            normalised.push('/');
        }
        if root == Root::Drive && components.is_empty() {
            normalised.push('/');
        }
        for component in &components {
            normalised.push('/');
            normalised.push_str(component);
        }

        Ok(Self {
            inner: Utf8PathBuf::from(normalised),
        })
    }

    /// The path as a string, in the normalised form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.inner.as_str()
    }

    /// The path as a [`Utf8Path`], for the `camino` API.
    #[must_use]
    pub fn as_utf8_path(&self) -> &Utf8Path {
        &self.inner
    }

    /// The path as a [`std::path::Path`], for `std::fs` and for spawning processes.
    #[must_use]
    pub fn as_std_path(&self) -> &std::path::Path {
        self.inner.as_std_path()
    }

    /// Which kind of root this path is anchored at.
    fn root(&self) -> Root {
        // The path was normalised by `new`, so it has one of the three roots.
        split_root(self.inner.as_str()).map_or(Root::Posix, |(_, _, root)| root)
    }

    /// The root of this path: `/`, `C:/`, or `//server/share`.
    #[must_use]
    pub fn root_path(&self) -> Self {
        let text = self.inner.as_str();
        let prefix = split_root(text).map_or("/", |(prefix, _, root)| {
            if root == Root::Unc {
                prefix
            } else {
                &text[..prefix.len()]
            }
        });
        let mut owned = prefix.to_owned();
        if self.root() != Root::Unc && !owned.ends_with('/') {
            owned.push('/');
        }
        Self {
            inner: Utf8PathBuf::from(owned),
        }
    }

    /// Whether this path is its own root.
    #[must_use]
    pub fn is_root(&self) -> bool {
        *self == self.root_path()
    }

    /// The containing directory, or `None` for a root.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        let root = self.root_path();
        // The root without its trailing separator, which is the shortest a parent may be.
        let floor = root.as_str().trim_end_matches('/').len();
        let text = self.inner.as_str();
        let cut = text.rfind('/')?;
        let candidate = text.get(..cut)?;
        if candidate.len() <= floor {
            // The parent is the root itself, in whichever spelling the root has.
            return Some(root);
        }
        Some(Self {
            inner: Utf8PathBuf::from(candidate),
        })
    }

    /// The final component, or `None` for a root.
    #[must_use]
    pub fn file_name(&self) -> Option<&str> {
        if self.is_root() {
            None
        } else {
            self.inner.file_name()
        }
    }

    /// The extension of the final component, without its dot.
    #[must_use]
    pub fn extension(&self) -> Option<&str> {
        self.inner.extension()
    }

    /// Resolve `relative` against this path, or against its parent when it is a file.
    ///
    /// The operation `\include` needs: a relative path in an included file resolves against the
    /// directory of the file that included it.
    ///
    /// # Errors
    ///
    /// [`CoreError::PathEscapesRoot`] if the result would climb above the root.
    pub fn join(&self, relative: impl AsRef<Utf8Path>) -> Result<Self> {
        let relative = relative.as_ref();
        // An absolute argument replaces the base, as `Path::join` does and as `\include` expects.
        if let Ok(absolute) = Self::new(relative) {
            return Ok(absolute);
        }
        Self::new(self.inner.join(relative))
    }

    /// Whether `self` is `base` or lies inside it, comparing whole components.
    ///
    /// Component-wise, so that `/scores2` does not count as being inside `/scores`.
    #[must_use]
    pub fn starts_with(&self, base: &Self) -> bool {
        self.inner.starts_with(&base.inner)
    }

    /// The part of `self` below `base`, or `None` if `self` is not inside `base`.
    #[must_use]
    pub fn strip_prefix(&self, base: &Self) -> Option<Utf8PathBuf> {
        self.inner
            .strip_prefix(&base.inner)
            .ok()
            .map(Utf8Path::to_owned)
    }

    /// The key this path is interned under in a [`Vfs`] with the given case sensitivity.
    fn lookup_key(&self, case: CaseSensitivity) -> String {
        match case {
            CaseSensitivity::Sensitive => self.inner.as_str().to_owned(),
            // ASCII-only folding: it is what both case-insensitive filesystems LilyForge targets
            // actually do for the paths in question, and full Unicode folding would additionally
            // conflate paths that those filesystems keep distinct.
            CaseSensitivity::Insensitive => self.inner.as_str().to_ascii_lowercase(),
        }
    }

    /// Build a `file://` URI for this path.
    ///
    /// Round-trips through [`from_uri`](Self::from_uri) for every path, on every platform.
    ///
    /// # Examples
    ///
    /// ```
    /// use lilycore::vfs::VfsPath;
    ///
    /// assert_eq!(VfsPath::new("/scores/hymn.ly")?.to_uri(), "file:///scores/hymn.ly");
    /// assert_eq!(VfsPath::new("C:/My Scores/Träumerei.ly")?.to_uri(),
    ///            "file:///C:/My%20Scores/Tr%C3%A4umerei.ly");
    /// assert_eq!(VfsPath::new("//studio/scores/hymn.ly")?.to_uri(),
    ///            "file://studio/scores/hymn.ly");
    /// # Ok::<_, lilycore::error::CoreError>(())
    /// ```
    #[must_use]
    pub fn to_uri(&self) -> String {
        let text = self.inner.as_str();
        let mut uri = String::with_capacity(text.len() + 8);
        uri.push_str("file://");

        // A UNC share becomes the URI's authority, which is what RFC 8089 §3 describes and what
        // Windows itself accepts.
        let body = match self.root() {
            Root::Unc => text.strip_prefix("//").unwrap_or(text),
            Root::Posix | Root::Drive => {
                uri.push('/');
                text.strip_prefix('/').unwrap_or(text)
            }
        };

        let mut first = true;
        for segment in body.split('/') {
            if !first {
                uri.push('/');
            }
            first = false;
            uri.extend(utf8_percent_encode(segment, URI_SEGMENT));
        }

        uri
    }

    /// Parse a `file://` URI.
    ///
    /// Accepts what LSP clients, Monaco and Tauri actually emit: an upper- or lower-case scheme, an
    /// empty or `localhost` authority, a Windows drive letter with the colon either literal or
    /// percent-encoded, a UNC share as the authority, and percent-encoding anywhere.
    ///
    /// Each path segment is decoded **separately**, which is the difference between parsing a URI and
    /// running a string replacement over it: a `%2F` decodes within its own segment, and is then
    /// **refused** with [`UriProblem::EncodedSeparator`], because it denotes a `/` inside a filename
    /// and no filesystem LilyForge runs on permits one. Decoding the whole path at once would instead
    /// have turned it into a separator and silently produced a different path.
    ///
    /// # Errors
    ///
    /// [`CoreError::Uri`], carrying a [`UriProblem`] that says which of the six ways the URI was
    /// unusable — including the byte offset of a malformed `%` escape.
    ///
    /// # Examples
    ///
    /// ```
    /// use lilycore::vfs::VfsPath;
    ///
    /// assert_eq!(VfsPath::from_uri("file:///scores/hymn.ly")?.as_str(), "/scores/hymn.ly");
    /// // A drive letter, however the client encoded the colon.
    /// assert_eq!(VfsPath::from_uri("file:///c%3A/scores/hymn.ly")?.as_str(), "c:/scores/hymn.ly");
    /// // `localhost` is the same as an empty authority.
    /// assert_eq!(VfsPath::from_uri("file://localhost/scores")?.as_str(), "/scores");
    /// # Ok::<_, lilycore::error::CoreError>(())
    /// ```
    pub fn from_uri(uri: &str) -> Result<Self> {
        let fail = |reason| {
            Err(CoreError::Uri {
                uri: uri.to_owned(),
                reason,
            })
        };

        let Some((scheme, after_scheme)) = uri.split_once(':') else {
            return fail(UriProblem::NotFileScheme);
        };
        if !scheme.eq_ignore_ascii_case("file") {
            return fail(UriProblem::NotFileScheme);
        }
        let Some(after_slashes) = after_scheme.strip_prefix("//") else {
            return fail(UriProblem::MissingAuthoritySeparator);
        };

        // Anything after `?` or `#` is not part of the path.
        let after_slashes = after_slashes
            .split_once(['?', '#'])
            .map_or(after_slashes, |(before, _)| before);

        let (authority, raw_path) = match after_slashes.find('/') {
            Some(cut) => after_slashes.split_at(cut),
            None => (after_slashes, ""),
        };

        let offset_of = |slice: &str| slice.as_ptr() as usize - uri.as_ptr() as usize;

        let mut path = String::with_capacity(raw_path.len());
        if authority.is_empty() || authority.eq_ignore_ascii_case("localhost") {
            if raw_path.is_empty() {
                return fail(UriProblem::NotAbsolute);
            }
        } else {
            // A UNC share: the authority is the host, and the first path segment is the share.
            let host = decode_segment(authority, offset_of(authority), uri)?;
            if raw_path.trim_matches('/').is_empty() {
                return fail(UriProblem::UnusableAuthority);
            }
            path.push_str("//");
            path.push_str(&host);
        }

        for segment in raw_path.split('/') {
            if segment.is_empty() {
                continue;
            }
            let offset = offset_of(segment);
            let decoded = decode_segment(segment, offset, uri)?;
            if decoded.contains('/') || decoded.contains('\\') {
                return fail(UriProblem::EncodedSeparator { offset });
            }
            path.push('/');
            path.push_str(&decoded);
        }

        // `file:///` is the POSIX root, and so is `file://localhost/`.
        if path.is_empty() {
            path.push('/');
        }

        // `file:///C:/x` decodes to `/C:/x`; the leading separator is the URI's, not the path's.
        let trimmed = match path.strip_prefix('/') {
            Some(rest) if split_root(rest).is_some_and(|(_, _, root)| root == Root::Drive) => rest,
            _ => path.as_str(),
        };

        if trimmed.is_empty() {
            return fail(UriProblem::NotAbsolute);
        }

        Self::new(trimmed).map_err(|error| match error {
            CoreError::RelativePath { .. } => CoreError::Uri {
                uri: uri.to_owned(),
                reason: UriProblem::NotAbsolute,
            },
            other => other,
        })
    }
}

impl std::fmt::Display for VfsPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.inner.as_str())
    }
}

impl TryFrom<String> for VfsPath {
    type Error = CoreError;

    fn try_from(value: String) -> Result<Self> {
        Self::new(Utf8PathBuf::from(value))
    }
}

impl From<VfsPath> for String {
    fn from(path: VfsPath) -> Self {
        path.inner.into_string()
    }
}

/// Split a normalised-separator path into its root prefix, the remainder, and which root it is.
fn split_root(text: &str) -> Option<(&str, &str, Root)> {
    if let Some(rest) = text.strip_prefix("//") {
        // `//host/share/...`
        let mut parts = rest.splitn(3, '/');
        let host = parts.next().filter(|host| !host.is_empty())?;
        let share = parts.next().filter(|share| !share.is_empty())?;
        let tail = parts.next().unwrap_or("");
        // The prefix is `//host/share`, which is 2 + host + 1 + share bytes of `text`.
        let prefix_len = 2 + host.len() + 1 + share.len();
        return Some((text.get(..prefix_len)?, tail, Root::Unc));
    }

    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        // A drive must be followed by a separator: `C:file` is drive-relative, not absolute.
        return match bytes.get(2) {
            Some(b'/') => Some((text.get(..2)?, text.get(3..)?, Root::Drive)),
            None => Some((text.get(..2)?, "", Root::Drive)),
            Some(_) => None,
        };
    }

    if let Some(rest) = text.strip_prefix('/') {
        return Some(("", rest, Root::Posix));
    }

    None
}

/// Percent-decode one URI path segment, validating the escapes.
fn decode_segment(segment: &str, offset: usize, uri: &str) -> Result<String> {
    let bytes = segment.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let valid = bytes
                .get(index + 1..index + 3)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit));
            if !valid {
                return Err(CoreError::Uri {
                    uri: uri.to_owned(),
                    reason: UriProblem::MalformedPercentEncoding {
                        offset: offset + index,
                    },
                });
            }
            index += 3;
        } else {
            index += 1;
        }
    }

    let decoded = percent_decode_str(segment).collect::<Vec<u8>>();
    String::from_utf8(decoded).map_err(|error| CoreError::Uri {
        uri: uri.to_owned(),
        reason: UriProblem::NonUtf8AfterDecoding {
            valid_up_to: error.utf8_error().valid_up_to(),
        },
    })
}

/// Resolve every symbolic link in `path`, consulting the filesystem.
///
/// Separate from [`VfsPath::new`] on purpose: normalisation must be pure, must work for files that do
/// not exist, and must give the same answer on every machine. Resolution does none of those things,
/// so it is a named operation a caller asks for when it genuinely wants the physical path — deciding
/// whether two `\include` paths reached the same file, for instance.
///
/// # Errors
///
/// [`CoreError::Io`] if the path does not exist or cannot be traversed, and
/// [`CoreError::NonUtf8Path`] if the resolved path is not valid UTF-8.
pub fn resolve_symlinks(path: &VfsPath) -> Result<VfsPath> {
    let resolved = std::fs::canonicalize(path.as_std_path())
        .map_err(|error| CoreError::io(IoOperation::Metadata, path.as_utf8_path(), error))?;

    let text = resolved.to_str().ok_or_else(|| CoreError::NonUtf8Path {
        path: resolved.to_string_lossy().into_owned(),
    })?;

    // Windows `canonicalize` returns an extended-length path. `\\?\C:\x` is `C:\x`, and
    // `\\?\UNC\host\share` is `\\host\share`; both forms confuse every consumer downstream.
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(text).to_owned(),
    };

    VfsPath::new(Utf8PathBuf::from(text))
}

/// How a [`FileWatcher`] behaves.
///
/// Lives here rather than in the `watch` submodule, and derives `serde` unconditionally, because it
/// is part of [`CoreConfig`](crate::config::CoreConfig): a build with the `watch` feature off still
/// has to parse a configuration file that mentions the watcher, and the alternative — a setting that
/// exists or not depending on a feature — would make the generated JSON Schema depend on how the
/// crate was compiled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WatcherConfig {
    /// How long to wait, in milliseconds, for a burst to finish before emitting a batch.
    ///
    /// A save is several events on every platform, and a `git checkout` is thousands. Too short and
    /// the analysis runs on a half-written file; too long and the editor feels stale. The unit is in
    /// the name because a bare `debounce = 200` in a configuration file is ambiguous.
    pub debounce_ms: u64,
    /// How many batches may be queued before the watcher starts dropping them and reporting
    /// `possibly_missed_events`.
    pub queue_capacity: usize,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            debounce_ms: 200,
            queue_capacity: 64,
        }
    }
}

impl WatcherConfig {
    /// The debounce window.
    #[must_use]
    pub const fn debounce(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.debounce_ms)
    }
}

/// Whether paths that differ only in case name the same file.
///
/// A property of the [`Vfs`] instance rather than of the platform, because the platform is only the
/// default. macOS is case-insensitive on a stock installation and case-sensitive on an APFS volume
/// formatted that way; a Linux workspace may live on an SMB mount. Getting it wrong makes an
/// `\include "Parts/Violin.ily"` that names `parts/violin.ily` work on one developer's machine and
/// fail on another's, and the point of modelling it explicitly is that the mismatch can be
/// *diagnosed* — see [`Vfs::case_mismatch`] — instead of silently working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CaseSensitivity {
    /// `Parts/Violin.ily` and `parts/violin.ily` are different files.
    Sensitive,
    /// They are the same file.
    Insensitive,
}

impl CaseSensitivity {
    /// The default for the platform this build is running on.
    ///
    /// `Insensitive` on Windows and macOS, `Sensitive` everywhere else. A guess about the
    /// *platform*, not a fact about the *volume*, which is why it is overridable.
    #[must_use]
    pub const fn default_for_platform() -> Self {
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            Self::Insensitive
        } else {
            Self::Sensitive
        }
    }
}

/// What kind of thing a path names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// A regular file.
    File,
    /// A directory.
    Directory,
    /// A symbolic link. Not followed: see [`FileSystem::metadata`].
    Symlink,
}

/// What a [`FileSystem`] can say about a path without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileMetadata {
    /// The size in bytes.
    pub len: u64,
    /// When it was last modified, if the platform reports it.
    pub modified: Option<SystemTime>,
    /// What kind of thing it is.
    pub kind: FileKind,
}

/// Read access to a filesystem, real or otherwise.
///
/// # Why this is a trait
///
/// So that **every test in this crate and in every crate above it can run entirely in memory**. That
/// is not a convenience: a test corpus on disk means tests that depend on the developer's home
/// directory, tests that are slow enough that nobody runs them, and tests whose failures depend on
/// what a previous test left behind. [`MemoryFileSystem`] is what makes the rest of the ecosystem
/// testable, and it is the reason this abstraction exists at the bottom of the stack rather than
/// being introduced when it first hurts.
///
/// The trait is read-only. Writing is not the VFS's business; see the module documentation.
pub trait FileSystem: Send + Sync + std::fmt::Debug {
    /// Read a file's bytes.
    ///
    /// # Errors
    ///
    /// [`CoreError::Io`] naming the path and the operation.
    fn read(&self, path: &VfsPath) -> Result<Vec<u8>>;

    /// Whether anything exists at `path`.
    fn exists(&self, path: &VfsPath) -> bool;

    /// The immediate children of a directory, in ascending path order.
    ///
    /// # Errors
    ///
    /// [`CoreError::Io`] if the directory cannot be read.
    fn read_dir(&self, path: &VfsPath) -> Result<Vec<VfsPath>>;

    /// What `path` names.
    ///
    /// Describes the path itself, **not** what a symbolic link points at: a link reports
    /// [`FileKind::Symlink`] and the link's own size. Following one is the explicit
    /// [`resolve_symlinks`].
    ///
    /// # Errors
    ///
    /// [`CoreError::Io`] if the path cannot be queried.
    fn metadata(&self, path: &VfsPath) -> Result<FileMetadata>;
}

/// The real filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsFileSystem;

impl FileSystem for OsFileSystem {
    fn read(&self, path: &VfsPath) -> Result<Vec<u8>> {
        std::fs::read(path.as_std_path())
            .map_err(|error| CoreError::io(IoOperation::Read, path.as_utf8_path(), error))
    }

    fn exists(&self, path: &VfsPath) -> bool {
        path.as_std_path().symlink_metadata().is_ok()
    }

    /// Entries whose names are not valid UTF-8 are **omitted**, each with a `warn`.
    ///
    /// The alternative — failing the whole listing — would make one oddly named file break the scan
    /// of an entire workspace, which is a worse outcome than a warned-about omission. The warning is
    /// what stops the omission being silent.
    fn read_dir(&self, path: &VfsPath) -> Result<Vec<VfsPath>> {
        let entries = std::fs::read_dir(path.as_std_path())
            .map_err(|error| CoreError::io(IoOperation::ReadDir, path.as_utf8_path(), error))?;

        let mut children = Vec::new();
        for entry in entries {
            let entry = entry
                .map_err(|error| CoreError::io(IoOperation::ReadDir, path.as_utf8_path(), error))?;
            let child = entry.path();
            let Some(text) = child.to_str() else {
                tracing::warn!(
                    entry = %child.to_string_lossy(),
                    "skipping a directory entry whose name is not valid UTF-8"
                );
                continue;
            };
            match VfsPath::new(Utf8Path::new(text)) {
                Ok(child) => children.push(child),
                Err(error) => tracing::warn!(%error, "skipping an unusable directory entry"),
            }
        }

        children.sort();
        Ok(children)
    }

    fn metadata(&self, path: &VfsPath) -> Result<FileMetadata> {
        let metadata = path
            .as_std_path()
            .symlink_metadata()
            .map_err(|error| CoreError::io(IoOperation::Metadata, path.as_utf8_path(), error))?;

        let kind = if metadata.file_type().is_symlink() {
            FileKind::Symlink
        } else if metadata.is_dir() {
            FileKind::Directory
        } else {
            FileKind::File
        };

        Ok(FileMetadata {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            kind,
        })
    }
}

/// A filesystem held in memory, for tests and for fixtures.
///
/// Directories are implied by the paths of the files in it: inserting `/scores/parts/violin.ily`
/// makes `/scores` and `/scores/parts` exist as directories. That keeps a fixture to one call per
/// file instead of one per file and one per ancestor.
///
/// # Examples
///
/// ```
/// use lilycore::vfs::{FileSystem, MemoryFileSystem, VfsPath};
///
/// let fs = MemoryFileSystem::new();
/// fs.insert_str(VfsPath::new("/scores/hymn.ly")?, "\\version \"2.26.0\"\n");
///
/// assert!(fs.exists(&VfsPath::new("/scores")?));
/// assert_eq!(fs.read_dir(&VfsPath::new("/scores")?)?, vec![VfsPath::new("/scores/hymn.ly")?]);
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
#[derive(Debug, Default)]
pub struct MemoryFileSystem {
    /// Interior mutability, because [`FileSystem`] takes `&self` and a fixture is populated after
    /// the filesystem has been shared. A `RwLock` rather than a `Mutex` so that concurrent readers —
    /// which is what the concurrency tests exercise — do not serialise.
    files: RwLock<BTreeMap<VfsPath, Arc<[u8]>>>,
}

impl MemoryFileSystem {
    /// An empty filesystem.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace a file.
    pub fn insert(&self, path: VfsPath, contents: impl Into<Arc<[u8]>>) {
        if let Ok(mut files) = self.files.write() {
            files.insert(path, contents.into());
        }
    }

    /// Add or replace a file from a string.
    pub fn insert_str(&self, path: VfsPath, contents: &str) {
        self.insert(path, Arc::<[u8]>::from(contents.as_bytes()));
    }

    /// Remove a file. Returns whether it was there.
    pub fn remove(&self, path: &VfsPath) -> bool {
        self.files
            .write()
            .is_ok_and(|mut files| files.remove(path).is_some())
    }

    /// How many files there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.read().map_or(0, |files| files.len())
    }

    /// Whether there are no files.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether any file lies inside `path`, which is what makes `path` a directory.
    fn is_directory(&self, path: &VfsPath) -> bool {
        self.files.read().is_ok_and(|files| {
            files
                .keys()
                .any(|file| file != path && file.starts_with(path))
        })
    }
}

impl FileSystem for MemoryFileSystem {
    fn read(&self, path: &VfsPath) -> Result<Vec<u8>> {
        let files = self.files.read().map_err(|_| {
            CoreError::io(
                IoOperation::Read,
                path.as_utf8_path(),
                std::io::Error::other("the in-memory filesystem's lock is poisoned"),
            )
        })?;

        files.get(path).map(|bytes| bytes.to_vec()).ok_or_else(|| {
            CoreError::io(
                IoOperation::Read,
                path.as_utf8_path(),
                std::io::Error::from(std::io::ErrorKind::NotFound),
            )
        })
    }

    fn exists(&self, path: &VfsPath) -> bool {
        self.files
            .read()
            .is_ok_and(|files| files.contains_key(path))
            || self.is_directory(path)
    }

    fn read_dir(&self, path: &VfsPath) -> Result<Vec<VfsPath>> {
        let files = self.files.read().map_err(|_| {
            CoreError::io(
                IoOperation::ReadDir,
                path.as_utf8_path(),
                std::io::Error::other("the in-memory filesystem's lock is poisoned"),
            )
        })?;

        let mut children: Vec<VfsPath> = Vec::new();
        for file in files.keys() {
            if file == path || !file.starts_with(path) {
                continue;
            }
            // The immediate child of `path` on the way to `file`.
            let mut candidate = file.clone();
            while let Some(parent) = candidate.parent() {
                if &parent == path {
                    break;
                }
                candidate = parent;
            }
            if !children.contains(&candidate) {
                children.push(candidate);
            }
        }

        if children.is_empty() && !self.is_directory(path) {
            return Err(CoreError::io(
                IoOperation::ReadDir,
                path.as_utf8_path(),
                std::io::Error::from(std::io::ErrorKind::NotFound),
            ));
        }

        children.sort();
        Ok(children)
    }

    fn metadata(&self, path: &VfsPath) -> Result<FileMetadata> {
        if let Ok(files) = self.files.read() {
            if let Some(bytes) = files.get(path) {
                return Ok(FileMetadata {
                    len: bytes.len() as u64,
                    modified: None,
                    kind: FileKind::File,
                });
            }
        }

        if self.is_directory(path) {
            return Ok(FileMetadata {
                len: 0,
                modified: None,
                kind: FileKind::Directory,
            });
        }

        Err(CoreError::io(
            IoOperation::Metadata,
            path.as_utf8_path(),
            std::io::Error::from(std::io::ErrorKind::NotFound),
        ))
    }
}

/// The store: paths interned to [`FileId`]s, content read through a [`FileSystem`], and overlays for
/// unsaved buffers.
///
/// # Concurrency
///
/// `Vfs` is `Send + Sync` and holds **no lock of its own**. The mutating operations take
/// `&mut self`, so a shared instance lives behind the caller's `Arc<RwLock<Vfs>>` — which is
/// deliberate, and works because of what [`contents`](Self::contents) returns: an owned [`Text`],
/// which is a cheap clone of a rope. A reader acquires the read lock, clones the snapshot, releases
/// the lock, and then works for as long as it likes against a value no writer can change. That is
/// the pattern `lilyparse`'s query database generalises to everything it derives, and it is why an
/// internal lock would buy nothing: the contention it would hide is not where the time goes.
///
/// Two consequences to state plainly:
///
/// - **[`contents`](Self::contents) on a file with no overlay does blocking I/O** (AC-5). Under an
///   external `RwLock` that happens while the read lock is held, which other readers tolerate — a
///   read lock is shared — and writers do not. The interactive case, an open buffer, has an overlay
///   and never touches the disk.
/// - **No lock is held across an `await`.** Nothing in this type is async, and the reason
///   [`contents`](Self::contents) returns an owned value rather than a reference is so that a caller
///   cannot accidentally hold a borrow of the `Vfs` into an async block.
#[derive(Debug)]
pub struct Vfs {
    fs: Arc<dyn FileSystem>,
    case: CaseSensitivity,
    /// Indexed by [`FileId`]'s raw value. Append-only: an identifier is never reissued.
    paths: Vec<VfsPath>,
    /// Interning table, keyed by [`VfsPath::lookup_key`].
    lookup: FxHashMap<String, FileId>,
    overlays: FxHashMap<FileId, Text>,
    /// Indexed by [`FileId`]'s raw value, parallel to `paths`.
    versions: Vec<u64>,
}

impl Vfs {
    /// A store reading through `fs`, comparing paths according to `case`.
    #[must_use]
    pub fn new(fs: Arc<dyn FileSystem>, case: CaseSensitivity) -> Self {
        Self {
            fs,
            case,
            paths: Vec::new(),
            lookup: FxHashMap::default(),
            overlays: FxHashMap::default(),
            versions: Vec::new(),
        }
    }

    /// A store over an empty [`MemoryFileSystem`], case-sensitive.
    ///
    /// The form tests use. Case-sensitive regardless of platform, so that a test asserts the same
    /// thing everywhere; a test that wants the other behaviour asks for it.
    #[must_use]
    pub fn in_memory() -> (Self, Arc<MemoryFileSystem>) {
        let fs = Arc::new(MemoryFileSystem::new());
        let shared: Arc<dyn FileSystem> = fs.clone();
        let vfs = Self::new(shared, CaseSensitivity::Sensitive);
        (vfs, fs)
    }

    /// How paths are compared in this store.
    #[must_use]
    pub const fn case_sensitivity(&self) -> CaseSensitivity {
        self.case
    }

    /// The [`FileSystem`] this store reads through.
    ///
    /// For `lilyproject::scan`, which walks a project root — listing directories, reading metadata,
    /// reading a `.gitignore`'s bytes — none of which is a buffer [`Vfs`] tracks by [`FileId`], so
    /// none of it is reachable through `contents`. Every other `Vfs` method stays the right tool
    /// for anything that *is* a tracked buffer; this exists for the walk that discovers what should
    /// become one.
    #[must_use]
    pub fn filesystem(&self) -> &dyn FileSystem {
        self.fs.as_ref()
    }

    /// The identifier for `path`, interning it if it is new.
    ///
    /// Stable for the lifetime of this instance: the same path always yields the same identifier, and
    /// an identifier is never reissued for a different path.
    ///
    /// In a [`CaseSensitivity::Insensitive`] store, a path that differs from a known one only in case
    /// resolves to the known one's identifier and logs a `warn`. That is what the platform does, and
    /// pretending otherwise would break editors on macOS; what stops it being silent is the `warn`
    /// and [`case_mismatch`](Self::case_mismatch), which lets `lilyproject` raise a diagnostic
    /// against the `\include` that will fail on a colleague's Linux machine.
    pub fn file_id(&mut self, path: &VfsPath) -> FileId {
        let key = path.lookup_key(self.case);
        if let Some(&existing) = self.lookup.get(&key) {
            if let Some(stored) = self.paths.get(existing.as_raw() as usize) {
                if stored != path {
                    tracing::warn!(
                        requested = %path,
                        stored = %stored,
                        "a path differing only in case resolves to an existing file; this \
                         \\include will not resolve on a case-sensitive filesystem"
                    );
                }
            }
            return existing;
        }

        let Ok(raw) = u32::try_from(self.paths.len()) else {
            // Unreachable in practice: it needs 2^32 distinct paths in one session. Handled rather
            // than asserted, per `docs/CONVENTIONS.md` §1.4.
            tracing::warn!(files = self.paths.len(), "the virtual filesystem is full");
            return FileId::from_raw(u32::MAX);
        };

        let id = FileId::from_raw(raw);
        self.paths.push(path.clone());
        self.versions.push(0);
        self.lookup.insert(key, id);
        tracing::debug!(file_id = raw, path = %path, "interned a path");
        id
    }

    /// The identifier for `path` if it is already known, without interning it.
    ///
    /// What a watcher event needs: it arrives with a path, and resolving it must not add every
    /// unrelated file the user touches to the store.
    #[must_use]
    pub fn existing_file_id(&self, path: &VfsPath) -> Option<FileId> {
        self.lookup.get(&path.lookup_key(self.case)).copied()
    }

    /// The path `id` was interned under, or `None` if this store did not issue it.
    #[must_use]
    pub fn path(&self, id: FileId) -> Option<&VfsPath> {
        self.paths.get(id.as_raw() as usize)
    }

    /// The stored spelling of `path`, when this store knows it under a different case.
    ///
    /// `None` when the path is unknown, or known under exactly the spelling given. The way a
    /// case-only difference becomes diagnosable rather than merely working on the machine it was
    /// written on.
    #[must_use]
    pub fn case_mismatch(&self, path: &VfsPath) -> Option<&VfsPath> {
        let id = self.existing_file_id(path)?;
        let stored = self.path(id)?;
        (stored != path).then_some(stored)
    }

    /// The content of `id`: its overlay if it has one, otherwise its bytes on disk.
    ///
    /// # Errors
    ///
    /// - [`CoreError::UnknownFileId`] if this store did not issue `id`.
    /// - [`CoreError::Io`] if the file has no overlay and cannot be read.
    /// - [`CoreError::InvalidUtf8`] if its bytes are not valid UTF-8, naming the file and the offset.
    ///
    /// # Performance
    ///
    /// An overlaid file costs a rope clone and nothing else. A file on disk costs a read and a
    /// UTF-8 validation every time: this store deliberately does **not** cache disk content,
    /// because a cache would need invalidating, and the thing that would invalidate it is the
    /// watcher, whose events are best-effort on every platform. A caller that wants a cache builds
    /// one where it can also decide the staleness policy — which is what `lilyparse`'s query
    /// database is.
    pub fn contents(&self, id: FileId) -> Result<Text> {
        if let Some(overlay) = self.overlays.get(&id) {
            return Ok(overlay.clone());
        }

        let path = self
            .path(id)
            .ok_or(CoreError::UnknownFileId { raw: id.as_raw() })?;
        tracing::debug!(file_id = id.as_raw(), path = %path, "reading from disk");
        let bytes = self.fs.read(path)?;
        Text::from_bytes(&bytes, path.as_utf8_path())
    }

    /// Set `id`'s overlay: the editor has content for this file that disk has not seen.
    ///
    /// Bumps the version. Replacing an overlay with an identical one still bumps it, because the
    /// caller told us the document changed and this store is not the right place to decide it did
    /// not.
    pub fn set_overlay(&mut self, id: FileId, text: Text) {
        self.overlays.insert(id, text);
        self.bump(id);
        tracing::debug!(file_id = id.as_raw(), "overlay set");
    }

    /// Remove `id`'s overlay: the buffer was closed, so disk is authoritative again.
    ///
    /// Bumps the version if there was an overlay, since the content the store presents has changed.
    /// Does nothing if there was not.
    pub fn remove_overlay(&mut self, id: FileId) {
        if self.overlays.remove(&id).is_some() {
            self.bump(id);
            tracing::debug!(file_id = id.as_raw(), "overlay removed");
        }
    }

    /// Whether `id` has an overlay.
    ///
    /// The question "am I looking at disk or at an unsaved buffer?", which matters as soon as
    /// anything is reported to the user: a diagnostic against a file the user has not saved needs
    /// saying so, and a build compiles what is on disk.
    #[must_use]
    pub fn has_overlay(&self, id: FileId) -> bool {
        self.overlays.contains_key(&id)
    }

    /// `id`'s content version: zero when interned, incremented on every change to the content this
    /// store presents.
    ///
    /// Returns zero for an identifier this store did not issue, which is indistinguishable from a
    /// never-modified file; use [`path`](Self::path) to tell them apart when it matters.
    #[must_use]
    pub fn version(&self, id: FileId) -> u64 {
        self.versions
            .get(id.as_raw() as usize)
            .copied()
            .unwrap_or(0)
    }

    /// Record that `id` changed on disk.
    ///
    /// Called by whatever consumes [`FileWatcher`] events. **The version moves only if the file has
    /// no overlay**: an overlaid file's visible content is the overlay, which the disk change did not
    /// touch. The event itself is still the caller's to report to the user — see the module
    /// documentation's overlay rule.
    pub fn notify_changed(&mut self, id: FileId) {
        if self.has_overlay(id) {
            tracing::debug!(
                file_id = id.as_raw(),
                "a disk change to an overlaid file leaves its content and version alone"
            );
            return;
        }
        self.bump(id);
    }

    /// How many paths are interned.
    #[must_use]
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// Whether nothing is interned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Every identifier this store has issued, in ascending order.
    pub fn file_ids(&self) -> impl Iterator<Item = FileId> + '_ {
        (0..self.paths.len()).filter_map(|raw| u32::try_from(raw).ok().map(FileId::from_raw))
    }

    /// Increment a file's version, saturating rather than wrapping.
    fn bump(&mut self, id: FileId) {
        if let Some(version) = self.versions.get_mut(id.as_raw() as usize) {
            *version = version.saturating_add(1);
        }
    }
}

impl FilePaths for Vfs {
    fn file_path(&self, id: FileId) -> Option<&str> {
        self.path(id).map(VfsPath::as_str)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    #[test]
    fn normalisation_is_lexical_and_removes_nothing_else() {
        assert_eq!(path("/scores/./hymn.ly").as_str(), "/scores/hymn.ly");
        assert_eq!(
            path("/scores//parts///violin.ily").as_str(),
            "/scores/parts/violin.ily"
        );
        assert_eq!(path("/scores/parts/../hymn.ly").as_str(), "/scores/hymn.ly");
        assert_eq!(path("/scores/parts/..").as_str(), "/scores");
        assert_eq!(path("/").as_str(), "/");
        assert_eq!(path("/.").as_str(), "/");
        // Case is preserved; nothing is folded.
        assert_eq!(path("/Scores/Hymn.LY").as_str(), "/Scores/Hymn.LY");
        // A trailing separator is not information.
        assert_eq!(path("/scores/").as_str(), "/scores");
    }

    #[test]
    fn normalisation_is_idempotent() {
        for input in [
            "/scores/./parts/../hymn.ly",
            "/",
            "C:/",
            r"C:\Scores\..\hymn.ly",
            "//studio/scores/parts/../hymn.ly",
            "/a/b/c",
        ] {
            let once = path(input);
            let twice = VfsPath::new(once.as_utf8_path()).unwrap();
            assert_eq!(once, twice, "normalising {input:?} twice changed it");
        }
    }

    #[test]
    fn a_relative_path_is_refused() {
        for input in [
            "hymn.ly",
            "./hymn.ly",
            "../hymn.ly",
            "",
            "C:hymn.ly",
            "//studio",
        ] {
            let error = VfsPath::new(input).unwrap_err();
            assert!(
                matches!(error, CoreError::RelativePath { .. }),
                "{input:?} produced {error:?}"
            );
        }
    }

    #[test]
    fn climbing_above_the_root_is_refused() {
        for input in ["/..", "/scores/../..", "C:/.."] {
            let error = VfsPath::new(input).unwrap_err();
            assert!(
                matches!(error, CoreError::PathEscapesRoot { .. }),
                "{input:?} produced {error:?}"
            );
        }
    }

    #[test]
    fn all_three_roots_are_representable_on_every_platform() {
        assert_eq!(path("/scores").root_path().as_str(), "/");
        assert_eq!(path("C:/Scores/hymn.ly").root_path().as_str(), "C:/");
        assert_eq!(
            path("//studio/scores/hymn.ly").root_path().as_str(),
            "//studio/scores"
        );

        assert!(path("/").is_root());
        assert!(path("C:/").is_root());
        assert!(path("//studio/scores").is_root());
        assert!(!path("/scores").is_root());
    }

    #[test]
    fn backslashes_are_separators() {
        assert_eq!(
            path(r"C:\Scores\parts\violin.ily").as_str(),
            "C:/Scores/parts/violin.ily"
        );
        assert_eq!(
            path(r"\\studio\scores\hymn.ly").as_str(),
            "//studio/scores/hymn.ly"
        );
    }

    #[test]
    fn parent_stops_at_the_root() {
        assert_eq!(path("/scores/hymn.ly").parent(), Some(path("/scores")));
        assert_eq!(path("/scores").parent(), Some(path("/")));
        assert_eq!(path("/").parent(), None);
        assert_eq!(path("C:/Scores").parent(), Some(path("C:/")));
        assert_eq!(path("C:/").parent(), None);
        assert_eq!(
            path("//studio/scores/hymn.ly").parent(),
            Some(path("//studio/scores"))
        );
        assert_eq!(path("//studio/scores").parent(), None);
    }

    #[test]
    fn file_name_and_extension() {
        assert_eq!(path("/scores/hymn.ly").file_name(), Some("hymn.ly"));
        assert_eq!(path("/scores/hymn.ly").extension(), Some("ly"));
        assert_eq!(path("/scores/hymn").extension(), None);
        assert_eq!(path("/").file_name(), None);
    }

    #[test]
    fn join_resolves_relative_and_is_replaced_by_absolute() {
        let base = path("/scores/parts");
        assert_eq!(
            base.join("violin.ily").unwrap(),
            path("/scores/parts/violin.ily")
        );
        assert_eq!(base.join("../hymn.ly").unwrap(), path("/scores/hymn.ly"));
        assert_eq!(
            base.join("/elsewhere/x.ly").unwrap(),
            path("/elsewhere/x.ly")
        );
        assert!(base.join("../../../..").is_err());
    }

    #[test]
    fn starts_with_compares_whole_components() {
        assert!(path("/scores/hymn.ly").starts_with(&path("/scores")));
        assert!(path("/scores").starts_with(&path("/scores")));
        assert!(!path("/scores2/hymn.ly").starts_with(&path("/scores")));
        assert_eq!(
            path("/scores/parts/violin.ily").strip_prefix(&path("/scores")),
            Some(Utf8PathBuf::from("parts/violin.ily"))
        );
        assert_eq!(path("/elsewhere").strip_prefix(&path("/scores")), None);
    }

    #[test]
    fn uris_round_trip_for_every_root_and_every_awkward_character() {
        let cases = [
            "/scores/hymn.ly",
            "/scores/My Scores/hymn.ly",
            "/scores/Träumerei.ly",
            "/scores/\u{1d11e}.ly",
            "/scores/a#b?c.ly",
            "/scores/100% done.ly",
            "/scores/a+b&c=d.ly",
            "/scores/a'b(c).ly",
            "C:/Scores/hymn.ly",
            "C:/My Scores/Träumerei.ly",
            "c:/scores/hymn.ly",
            "//studio/scores/hymn.ly",
            "//studio/My Scores/Träumerei.ly",
            "/",
            "C:/",
        ];

        for case in cases {
            let original = path(case);
            let uri = original.to_uri();
            let restored = VfsPath::from_uri(&uri)
                .unwrap_or_else(|error| panic!("{uri} did not parse back: {error}"));
            assert_eq!(restored, original, "via {uri}");
        }
    }

    /// This must hold on Windows, macOS and Linux alike, which is possible only because `VfsPath`
    /// is absolute in a platform-independent sense.
    #[test]
    fn a_windows_uri_with_a_space_and_a_non_ascii_character_round_trips_anywhere() {
        let original = path("C:/My Scores/Träumerei.ly");
        let uri = original.to_uri();
        assert_eq!(uri, "file:///C:/My%20Scores/Tr%C3%A4umerei.ly");
        assert_eq!(VfsPath::from_uri(&uri).unwrap(), original);

        let unc = path("//studio/My Scores/Träumerei.ly");
        assert_eq!(unc.to_uri(), "file://studio/My%20Scores/Tr%C3%A4umerei.ly");
        assert_eq!(VfsPath::from_uri(&unc.to_uri()).unwrap(), unc);
    }

    #[test]
    fn the_forms_real_clients_emit_are_accepted() {
        // A percent-encoded drive colon, as some clients send.
        assert_eq!(
            VfsPath::from_uri("file:///c%3A/scores/hymn.ly").unwrap(),
            path("c:/scores/hymn.ly")
        );
        // An upper-case scheme.
        assert_eq!(
            VfsPath::from_uri("FILE:///scores/hymn.ly").unwrap(),
            path("/scores/hymn.ly")
        );
        // `localhost` as the authority.
        assert_eq!(
            VfsPath::from_uri("file://localhost/scores/hymn.ly").unwrap(),
            path("/scores/hymn.ly")
        );
        // A query and a fragment are not part of the path.
        assert_eq!(
            VfsPath::from_uri("file:///scores/hymn.ly?v=2").unwrap(),
            path("/scores/hymn.ly")
        );
        assert_eq!(
            VfsPath::from_uri("file:///scores/hymn.ly#L4").unwrap(),
            path("/scores/hymn.ly")
        );
    }

    #[test]
    fn an_encoded_separator_is_refused_rather_than_misread() {
        // `%2F` denotes a `/` inside a filename. Reading it as a separator would silently yield
        // `/scores/a/b.ly`, which is a different file; keeping it would yield a path nothing can
        // open. Both are worse than saying so.
        let error = VfsPath::from_uri("file:///scores/a%2Fb.ly").unwrap_err();
        assert!(
            matches!(
                error,
                CoreError::Uri {
                    reason: UriProblem::EncodedSeparator { .. },
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn an_unusable_uri_says_exactly_what_is_wrong() {
        type Check = fn(&UriProblem) -> bool;
        let cases: [(&str, Check); 6] = [
            ("http://example.invalid/x", |reason| {
                matches!(reason, UriProblem::NotFileScheme)
            }),
            ("/scores/hymn.ly", |reason| {
                matches!(reason, UriProblem::NotFileScheme)
            }),
            ("file:/scores/hymn.ly", |reason| {
                matches!(reason, UriProblem::MissingAuthoritySeparator)
            }),
            ("file://studio", |reason| {
                matches!(reason, UriProblem::UnusableAuthority)
            }),
            ("file:///scores/a%zz.ly", |reason| {
                matches!(reason, UriProblem::MalformedPercentEncoding { offset: 16 })
            }),
            ("file:", |reason| {
                matches!(reason, UriProblem::MissingAuthoritySeparator)
            }),
        ];

        for (uri, expected) in cases {
            match VfsPath::from_uri(uri) {
                Err(CoreError::Uri {
                    uri: reported,
                    reason,
                }) => {
                    assert_eq!(reported, uri);
                    assert!(expected(&reason), "{uri:?} produced {reason:?}");
                }
                other => panic!("{uri:?} should not parse, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_malformed_escape_offset_points_at_the_percent() {
        let uri = "file:///scores/a%zz.ly";
        match VfsPath::from_uri(uri) {
            Err(CoreError::Uri {
                reason: UriProblem::MalformedPercentEncoding { offset },
                ..
            }) => {
                assert_eq!(uri.get(offset..=offset), Some("%"));
            }
            other => panic!("expected a malformed-escape error, got {other:?}"),
        }
    }

    #[test]
    fn a_percent_decoded_path_that_is_not_utf8_is_refused() {
        let error = VfsPath::from_uri("file:///scores/%ff.ly").unwrap_err();
        assert!(matches!(
            error,
            CoreError::Uri {
                reason: UriProblem::NonUtf8AfterDecoding { .. },
                ..
            }
        ));
    }

    #[test]
    fn case_sensitivity_defaults_per_platform() {
        let expected = if cfg!(any(target_os = "windows", target_os = "macos")) {
            CaseSensitivity::Insensitive
        } else {
            CaseSensitivity::Sensitive
        };
        assert_eq!(CaseSensitivity::default_for_platform(), expected);
    }

    #[test]
    fn a_case_sensitive_store_keeps_two_spellings_apart() {
        let (mut vfs, _fs) = Vfs::in_memory();
        let lower = vfs.file_id(&path("/scores/violin.ily"));
        let upper = vfs.file_id(&path("/scores/Violin.ily"));
        assert_ne!(lower, upper);
        assert_eq!(vfs.case_mismatch(&path("/scores/Violin.ily")), None);
    }

    #[test]
    fn an_insensitive_store_unifies_them_and_reports_the_difference() {
        let fs = Arc::new(MemoryFileSystem::new());
        let mut vfs = Vfs::new(fs, CaseSensitivity::Insensitive);

        let stored = path("/scores/violin.ily");
        let first = vfs.file_id(&stored);
        let differently_cased = path("/scores/Violin.ily");
        let second = vfs.file_id(&differently_cased);

        assert_eq!(
            first, second,
            "on a case-insensitive volume these are one file"
        );
        assert_eq!(
            vfs.case_mismatch(&differently_cased),
            Some(&stored),
            "and the difference must be diagnosable"
        );
        assert_eq!(vfs.case_mismatch(&stored), None);
        assert_eq!(vfs.case_mismatch(&path("/scores/unknown.ily")), None);
    }

    #[test]
    fn interning_is_stable_and_identifiers_are_never_reissued() {
        let (mut vfs, _fs) = Vfs::in_memory();
        let a = vfs.file_id(&path("/scores/a.ly"));
        let b = vfs.file_id(&path("/scores/b.ly"));
        assert_eq!(vfs.file_id(&path("/scores/a.ly")), a);
        assert_ne!(a, b);
        assert_eq!(vfs.path(a), Some(&path("/scores/a.ly")));
        assert_eq!(vfs.len(), 2);
        assert_eq!(vfs.file_ids().collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(vfs.existing_file_id(&path("/scores/c.ly")), None);
        assert_eq!(vfs.len(), 2, "existing_file_id must not intern");
    }

    #[test]
    fn a_foreign_file_id_is_reported_rather_than_resolved() {
        let (vfs, _fs) = Vfs::in_memory();
        let error = vfs.contents(FileId::from_raw(7)).unwrap_err();
        assert!(matches!(error, CoreError::UnknownFileId { raw: 7 }));
        assert_eq!(vfs.path(FileId::from_raw(7)), None);
    }

    #[test]
    fn an_overlay_shadows_disk_and_removing_it_restores_disk() {
        let (mut vfs, fs) = Vfs::in_memory();
        let file = path("/scores/hymn.ly");
        fs.insert_str(file.clone(), "on disk\n");
        let id = vfs.file_id(&file);

        assert!(!vfs.has_overlay(id));
        assert_eq!(vfs.contents(id).unwrap().to_string(), "on disk\n");
        assert_eq!(vfs.version(id), 0);

        vfs.set_overlay(id, Text::from_str("unsaved\n").unwrap());
        assert!(vfs.has_overlay(id));
        assert_eq!(vfs.contents(id).unwrap().to_string(), "unsaved\n");
        assert_eq!(vfs.version(id), 1);

        vfs.remove_overlay(id);
        assert!(!vfs.has_overlay(id));
        assert_eq!(vfs.contents(id).unwrap().to_string(), "on disk\n");
        assert_eq!(vfs.version(id), 2);

        // Removing an overlay that is not there changes nothing.
        vfs.remove_overlay(id);
        assert_eq!(vfs.version(id), 2);
    }

    /// The other half: a disk change to an overlaid file leaves the returned content alone.
    #[test]
    fn a_disk_change_to_an_overlaid_file_changes_neither_content_nor_version() {
        let (mut vfs, fs) = Vfs::in_memory();
        let file = path("/scores/hymn.ly");
        fs.insert_str(file.clone(), "on disk\n");
        let id = vfs.file_id(&file);
        vfs.set_overlay(id, Text::from_str("unsaved\n").unwrap());
        let version = vfs.version(id);

        // Somebody else rewrote the file, and the watcher told us.
        fs.insert_str(file, "changed underneath\n");
        vfs.notify_changed(id);

        assert_eq!(vfs.contents(id).unwrap().to_string(), "unsaved\n");
        assert_eq!(
            vfs.version(id),
            version,
            "the presented content did not change"
        );
    }

    #[test]
    fn a_disk_change_to_a_file_without_an_overlay_bumps_the_version() {
        let (mut vfs, fs) = Vfs::in_memory();
        let file = path("/scores/hymn.ly");
        fs.insert_str(file.clone(), "one\n");
        let id = vfs.file_id(&file);
        assert_eq!(vfs.version(id), 0);

        fs.insert_str(file, "two\n");
        vfs.notify_changed(id);
        assert_eq!(vfs.version(id), 1);
        assert_eq!(vfs.contents(id).unwrap().to_string(), "two\n");
    }

    #[test]
    fn reading_a_missing_file_names_it() {
        let (mut vfs, _fs) = Vfs::in_memory();
        let id = vfs.file_id(&path("/scores/absent.ly"));
        match vfs.contents(id) {
            Err(CoreError::Io {
                operation: IoOperation::Read,
                path,
                ..
            }) => {
                assert_eq!(path.as_str(), "/scores/absent.ly");
            }
            other => panic!("expected an Io error, got {other:?}"),
        }
    }

    #[test]
    fn reading_a_file_that_is_not_utf8_names_the_offset() {
        let (mut vfs, fs) = Vfs::in_memory();
        let file = path("/scores/latin1.ly");
        fs.insert(file.clone(), Arc::<[u8]>::from(&b"c d \xff e"[..]));
        let id = vfs.file_id(&file);
        match vfs.contents(id) {
            Err(CoreError::InvalidUtf8 {
                path, valid_up_to, ..
            }) => {
                assert_eq!(path.as_str(), "/scores/latin1.ly");
                assert_eq!(valid_up_to, 4);
            }
            other => panic!("expected InvalidUtf8, got {other:?}"),
        }
    }

    #[test]
    fn the_memory_filesystem_implies_directories() {
        let fs = MemoryFileSystem::new();
        fs.insert_str(path("/scores/parts/violin.ily"), "a");
        fs.insert_str(path("/scores/parts/viola.ily"), "b");
        fs.insert_str(path("/scores/hymn.ly"), "c");

        assert!(fs.exists(&path("/scores")));
        assert!(fs.exists(&path("/scores/parts")));
        assert!(fs.exists(&path("/scores/hymn.ly")));
        assert!(!fs.exists(&path("/elsewhere")));
        assert_eq!(
            fs.metadata(&path("/scores/parts")).unwrap().kind,
            FileKind::Directory
        );
        assert_eq!(
            fs.metadata(&path("/scores/hymn.ly")).unwrap().kind,
            FileKind::File
        );
        assert_eq!(fs.metadata(&path("/scores/hymn.ly")).unwrap().len, 1);

        assert_eq!(
            fs.read_dir(&path("/scores")).unwrap(),
            vec![path("/scores/hymn.ly"), path("/scores/parts")]
        );
        assert_eq!(
            fs.read_dir(&path("/scores/parts")).unwrap(),
            vec![
                path("/scores/parts/viola.ily"),
                path("/scores/parts/violin.ily")
            ]
        );
        assert!(fs.read_dir(&path("/elsewhere")).is_err());
        assert!(fs.metadata(&path("/elsewhere")).is_err());

        assert_eq!(fs.len(), 3);
        assert!(fs.remove(&path("/scores/hymn.ly")));
        assert!(!fs.remove(&path("/scores/hymn.ly")));
        assert_eq!(fs.len(), 2);
        assert!(!fs.is_empty());
    }

    #[test]
    fn a_vfs_resolves_file_ids_for_display() {
        let (mut vfs, _fs) = Vfs::in_memory();
        let id = vfs.file_id(&path("/scores/hymn.ly"));
        assert_eq!(id.display(&vfs).to_string(), "/scores/hymn.ly");
        assert_eq!(
            FileId::from_raw(9).display(&vfs).to_string(),
            "<unknown file 9>"
        );
    }

    /// Concurrent readers must see consistent snapshots while overlays are being set, and must not
    /// deadlock. The snapshot property is what makes the external-lock design work: a reader clones
    /// a `Text` and is then independent of the writer.
    #[test]
    fn concurrent_readers_see_consistent_snapshots_while_overlays_change() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let (mut vfs, fs) = Vfs::in_memory();
        let file = path("/scores/hymn.ly");
        fs.insert_str(file.clone(), "on disk\n");
        let id = vfs.file_id(&file);
        let vfs = Arc::new(RwLock::new(vfs));
        let stop = Arc::new(AtomicBool::new(false));

        let readers: Vec<_> = (0..4)
            .map(|_| {
                let vfs = Arc::clone(&vfs);
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || {
                    let mut seen = 0usize;
                    // `|| seen == 0` is what makes the assertion below about the property this
                    // test names rather than about the scheduler. The writer's five hundred
                    // revisions can finish before a reader thread is first scheduled — on the
                    // macOS runner they did, and `a reader never ran` failed two `features` jobs
                    // the day those jobs moved onto that machine. Every reader now takes at least
                    // one snapshot whatever the timing, and what is asserted is that no snapshot
                    // is ever torn.
                    while !stop.load(Ordering::Relaxed) || seen == 0 {
                        // Take the snapshot, drop the lock, then work.
                        let snapshot = {
                            let guard = vfs.read().expect("the lock must not be poisoned");
                            guard.contents(id).expect("the file is known")
                        };
                        let content = snapshot.to_string();
                        assert!(
                            content == "on disk\n" || content.starts_with("unsaved "),
                            "a reader observed a torn snapshot: {content:?}"
                        );
                        // The snapshot must not change under us.
                        assert_eq!(snapshot.to_string(), content);
                        seen += 1;
                    }
                    seen
                })
            })
            .collect();

        for revision in 0..500 {
            let mut guard = vfs.write().expect("the lock must not be poisoned");
            if revision % 2 == 0 {
                guard.set_overlay(
                    id,
                    Text::from_str(&format!("unsaved {revision}\n")).expect("a small document"),
                );
            } else {
                guard.remove_overlay(id);
            }
        }

        stop.store(true, Ordering::Relaxed);
        for reader in readers {
            let seen = reader.join().expect("no reader may panic");
            assert!(seen > 0, "a reader took no snapshot at all");
        }
    }

    #[test]
    fn the_os_filesystem_reads_a_real_directory() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let root =
            VfsPath::new(Utf8Path::from_path(temp.path()).expect("tempfile produces UTF-8 paths"))
                .expect("a temporary directory is absolute");

        let file = root.join("hymn.ly").unwrap();
        std::fs::write(file.as_std_path(), "\\version \"2.26.0\"\n").expect("the write succeeds");
        std::fs::create_dir(root.join("parts").unwrap().as_std_path())
            .expect("the directory is created");

        let fs = OsFileSystem;
        assert!(fs.exists(&file));
        assert!(!fs.exists(&root.join("absent.ly").unwrap()));
        assert_eq!(fs.read(&file).unwrap(), b"\\version \"2.26.0\"\n");
        assert_eq!(fs.metadata(&file).unwrap().kind, FileKind::File);
        assert_eq!(
            fs.metadata(&root.join("parts").unwrap()).unwrap().kind,
            FileKind::Directory
        );
        assert!(fs.metadata(&file).unwrap().modified.is_some());

        let children = fs.read_dir(&root).unwrap();
        assert!(children.contains(&file), "{children:?}");
        assert!(fs.read_dir(&root.join("absent").unwrap()).is_err());
    }

    #[test]
    fn resolve_symlinks_returns_a_usable_path() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let root =
            VfsPath::new(Utf8Path::from_path(temp.path()).expect("tempfile produces UTF-8 paths"))
                .expect("a temporary directory is absolute");
        let file = root.join("hymn.ly").unwrap();
        std::fs::write(file.as_std_path(), "c d e\n").expect("the write succeeds");

        let resolved = resolve_symlinks(&file).expect("the file exists");
        // The extended-length prefix Windows adds must not survive into a `VfsPath`.
        assert!(!resolved.as_str().contains('?'), "{resolved}");
        assert_eq!(resolved.file_name(), Some("hymn.ly"));
        assert!(resolve_symlinks(&root.join("absent.ly").unwrap()).is_err());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_path_round_trips_through_json_and_validates_on_the_way_in() {
        let original = path("/scores/hymn.ly");
        let json = serde_json::to_string(&original).unwrap();
        assert_eq!(json, "\"/scores/hymn.ly\"");
        assert_eq!(serde_json::from_str::<VfsPath>(&json).unwrap(), original);
        // Normalisation happens on the way in, and a relative path is refused.
        assert_eq!(
            serde_json::from_str::<VfsPath>("\"/scores/./hymn.ly\"").unwrap(),
            original
        );
        assert!(serde_json::from_str::<VfsPath>("\"hymn.ly\"").is_err());
    }
}
