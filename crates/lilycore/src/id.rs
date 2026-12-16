// SPDX-License-Identifier: MIT OR Apache-2.0

//! Typed identifiers, string interning, and the machinery for declaring more of both downstream.
//!
//! **Owns**: [`FileId`], [`Symbol`], [`Interner`], the [`id!`](crate::id!) macro that declares
//! further typed identifiers, and the display adapters that turn an opaque identifier into
//! something a human can read.
//!
//! **Does not own**: what any identifier refers to. A [`FileId`] means nothing without the
//! [`Vfs`](crate::vfs::Vfs) that issued it, and this module deliberately cannot resolve one.
//!
//! # Why none of these types implement `Display`
//!
//! An opaque index is never the right thing to show a user, and a `Display` impl is an invitation
//! to show it. Both [`FileId`] and [`Symbol`] therefore have `Debug` — which prints the raw index,
//! honestly, for tree dumps and test failures — and no `Display`. To render one, pass the context
//! that can resolve it: [`FileId::display`] takes a [`FilePaths`], and [`Interner::display`] takes
//! the interner itself. Neither identifier stores that context, because an identifier that carried
//! a reference to its resolver would be neither `Copy` nor cheap, and could not be put in a
//! [`Span`](crate::span::Span).

use std::fmt;
use std::sync::Arc;

use rustc_hash::FxHashMap;

/// Declare a typed identifier: a `Copy` newtype over `u32` with a raw-value escape hatch.
///
/// Every identifier that crosses a LilyForge API boundary is a newtype
/// ([`docs/CONVENTIONS.md`][conv] §1.3). This macro exists so that the nine crates above this one
/// declare theirs — `BuildId`, `GrobId`, `ProjectId`, `ToolchainId` — identically, rather than each
/// reinventing the same six trait derives and occasionally forgetting `Ord`.
///
/// [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md
///
/// The generated type derives `Debug`, `Clone`, `Copy`, `PartialEq`, `Eq`, `PartialOrd`, `Ord` and
/// `Hash`, and has `from_raw`/`as_raw`. It deliberately does **not** derive `Default` (identifier
/// zero is not a sensible default), does not implement `Display` (see the module documentation),
/// and does not derive `serde` traits: the caller's crate owns its own feature flags, and a macro
/// cannot see them. A crate that wants them writes them in the attribute position.
///
/// # Examples
///
/// ```
/// lilycore::id! {
///     /// A build, unique within one scheduler.
///     pub struct BuildId;
/// }
///
/// let first = BuildId::from_raw(0);
/// let second = BuildId::from_raw(1);
/// assert!(first < second);
/// assert_eq!(second.as_raw(), 1);
/// ```
///
/// Attributes, including `cfg_attr` for the caller's own features, pass through:
///
/// ```
/// lilycore::id! {
///     /// A grob, unique within one manifest.
///     #[derive(Default)]
///     pub struct GrobId;
/// }
/// assert_eq!(GrobId::default().as_raw(), 0);
/// ```
#[macro_export]
macro_rules! id {
    (
        $(#[$attr:meta])*
        $vis:vis struct $name:ident;
    ) => {
        $(#[$attr])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(transparent)]
        $vis struct $name(u32);

        impl $name {
            /// Build an identifier from its raw index.
            ///
            /// The index is meaningful only within whatever issued it. This constructor exists for
            /// deserialisation and for tests; ordinary code obtains identifiers from the component
            /// that owns them.
            #[must_use]
            $vis const fn from_raw(raw: u32) -> Self {
                Self(raw)
            }

            /// The identifier's raw index.
            ///
            /// For serialisation and tests. Comparing raw indices across two issuing components is
            /// a defect.
            #[must_use]
            $vis const fn as_raw(self) -> u32 {
                self.0
            }
        }
    };
}

/// A file within one [`Vfs`](crate::vfs::Vfs) instance.
///
/// Cheap, `Copy`, and the thing every [`Span`](crate::span::Span) carries so that a position knows
/// which file it is in — the property that lets a diagnostic raised while analysing an `\include`d
/// file be reported against that file rather than against the entry point.
///
/// # Invariants
///
/// - **Instance-scoped.** A `FileId` is an index into the [`Vfs`](crate::vfs::Vfs) that issued it.
///   It is not a path, it is not a hash of a path, and it is not stable across processes, across
///   sessions, or between two `Vfs` instances in the same process. **Never persist one**, and never
///   compare two that came from different instances. `Vfs` returns
///   [`CoreError::UnknownFileId`](crate::error::CoreError::UnknownFileId) for a foreign identifier
///   rather than silently resolving it to the wrong file.
/// - **Stable for the lifetime of its `Vfs`.** Once issued for a path, the same path yields the
///   same identifier, and the identifier is never reissued for a different path.
///
/// # Panics
///
/// None. Every operation on a `FileId` is total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[repr(transparent)]
pub struct FileId(u32);

impl FileId {
    /// Build a `FileId` from its raw index.
    ///
    /// For deserialisation — `lilybridge` sends identifiers across the process boundary within one
    /// session — and for tests that need a span without a filesystem. Constructing one and handing
    /// it to a [`Vfs`](crate::vfs::Vfs) that did not issue it is a defect, and is reported as
    /// [`CoreError::UnknownFileId`](crate::error::CoreError::UnknownFileId).
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// The identifier's raw index.
    #[must_use]
    pub const fn as_raw(self) -> u32 {
        self.0
    }

    /// Render this identifier through a resolver that knows its path.
    ///
    /// The adapter borrows the resolver rather than the identifier storing it, so that `FileId`
    /// stays `Copy` and two bytes' worth of a span stays two bytes' worth of a span.
    ///
    /// An identifier the resolver does not know renders as `<unknown file 7>` rather than failing:
    /// this is a display adapter, and a log line is not the place to discover a bug in identifier
    /// provenance. The typed error for that case comes from the operation that used the
    /// identifier, not from printing it.
    ///
    /// # Examples
    ///
    /// ```
    /// use lilycore::id::{FileId, FilePaths};
    ///
    /// struct OneFile;
    /// impl FilePaths for OneFile {
    ///     fn file_path(&self, id: FileId) -> Option<&str> {
    ///         (id.as_raw() == 0).then_some("/scores/hymn.ly")
    ///     }
    /// }
    ///
    /// assert_eq!(FileId::from_raw(0).display(&OneFile).to_string(), "/scores/hymn.ly");
    /// assert_eq!(FileId::from_raw(3).display(&OneFile).to_string(), "<unknown file 3>");
    /// ```
    pub fn display<R: FilePaths + ?Sized>(self, resolver: &R) -> FileIdDisplay<'_, R> {
        FileIdDisplay { id: self, resolver }
    }
}

/// Something that can resolve a [`FileId`] to a printable path.
///
/// Implemented by [`Vfs`](crate::vfs::Vfs). It exists as a trait, rather than as a method on `Vfs`,
/// so that this module does not depend on the virtual filesystem and so that a test can resolve
/// identifiers without one.
pub trait FilePaths {
    /// The path of `id`, or `None` if this resolver did not issue it.
    fn file_path(&self, id: FileId) -> Option<&str>;
}

/// The [`Display`](fmt::Display) adapter returned by [`FileId::display`].
#[derive(Debug, Clone, Copy)]
pub struct FileIdDisplay<'a, R: FilePaths + ?Sized> {
    id: FileId,
    resolver: &'a R,
}

impl<R: FilePaths + ?Sized> fmt::Display for FileIdDisplay<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.resolver.file_path(self.id) {
            Some(path) => f.write_str(path),
            None => write!(f, "<unknown file {}>", self.id.0),
        }
    }
}

/// An interned string: `Copy`, compared and hashed in constant time.
///
/// `lilyparse` interns every identifier, grob name, property name and context name it sees, so that
/// the semantic model compares them by index instead of by content. A `Symbol` is that index.
///
/// # Invariants
///
/// - **Interner-scoped.** A `Symbol` is an index into the [`Interner`] that produced it, with the
///   same warnings that apply to [`FileId`]. [`Interner::resolve`] returns `None` for a foreign
///   symbol.
/// - **Ordering is insertion order, not lexicographic order.** `Ord` compares raw indices, which
///   makes it a cheap, stable, deterministic total order — and makes it the wrong order for
///   anything a user reads. Sorting completions or diagnostics by `Symbol` produces output ordered
///   by the accident of which token the lexer met first. Resolve to `&str` and sort on that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(transparent)]
pub struct Symbol(u32);

impl Symbol {
    /// Build a `Symbol` from its raw index.
    ///
    /// For deserialisation and tests, with the same caveats as [`FileId::from_raw`].
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// The symbol's raw index, which is its insertion order in its interner.
    #[must_use]
    pub const fn as_raw(self) -> u32 {
        self.0
    }
}

/// A string interner: many equal strings in, one allocation and one [`Symbol`] out.
///
/// # Performance
///
/// The lookup table is a [`rustc_hash::FxHashMap`]. `FxHash` is not a keyed hash and is not
/// resistant to deliberate collisions; it is chosen because the keys are LilyPond identifiers from
/// a file the user is editing, interning happens per token on every keystroke, and the default
/// `SipHash` is roughly an order of magnitude slower on short keys. A source file crafted to
/// collide would slow its own author's editor down and nothing else, which is not a threat this
/// crate defends against. Where a hash map is exposed to untrusted input elsewhere in the
/// ecosystem, the default hasher is used instead.
///
/// Each interned string is stored once, behind an [`Arc<str>`], and shared between the index and
/// the lookup table rather than duplicated.
///
/// # Invariants
///
/// - Symbols are handed out in ascending order from zero, with no gaps.
/// - A string interned twice yields the same symbol.
/// - A symbol, once issued, resolves to the same string for the interner's whole life. Nothing is
///   ever removed; an interner grows monotonically and is dropped wholesale.
///
/// # Examples
///
/// ```
/// use lilycore::id::Interner;
///
/// let mut interner = Interner::new();
/// let stem = interner.intern("Stem");
/// let again = interner.intern("Stem");
/// let beam = interner.intern("Beam");
///
/// assert_eq!(stem, again);
/// assert_ne!(stem, beam);
/// assert_eq!(interner.resolve(stem), Some("Stem"));
/// // Insertion order, not alphabetical order.
/// assert!(stem < beam);
/// ```
#[derive(Debug, Clone, Default)]
pub struct Interner {
    strings: Vec<Arc<str>>,
    lookup: FxHashMap<Arc<str>, Symbol>,
}

impl Interner {
    /// An empty interner.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty interner with room for `capacity` distinct strings.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            strings: Vec::with_capacity(capacity),
            lookup: FxHashMap::with_capacity_and_hasher(capacity, rustc_hash::FxBuildHasher),
        }
    }

    /// Intern `s`, returning its symbol.
    ///
    /// Idempotent: interning an already-interned string allocates nothing and returns the existing
    /// symbol.
    ///
    /// # Panics
    ///
    /// None. An interner holding `u32::MAX` distinct strings — over four billion identifiers in one
    /// editing session — would have to reuse a symbol to continue; instead the last symbol is
    /// returned again for every subsequent new string, and a `warn` is logged once. That degrades a
    /// case that cannot arise in practice, rather than aborting the process for it.
    pub fn intern(&mut self, s: &str) -> Symbol {
        if let Some(&symbol) = self.lookup.get(s) {
            return symbol;
        }

        let Ok(index) = u32::try_from(self.strings.len()) else {
            // Unreachable in practice: it needs 2^32 distinct interned strings. Handled rather
            // than asserted, because `docs/CONVENTIONS.md` §1.4 admits no panic on any input.
            tracing::warn!(
                interned = self.strings.len(),
                "the interner is full; further distinct strings share the last symbol"
            );
            return Symbol(u32::MAX);
        };

        let shared: Arc<str> = Arc::from(s);
        let symbol = Symbol(index);
        self.strings.push(Arc::clone(&shared));
        self.lookup.insert(shared, symbol);
        symbol
    }

    /// The string behind `symbol`, or `None` if this interner did not issue it.
    ///
    /// # Why `Option`
    ///
    /// Not `resolve(&self, sym: Symbol) -> &str`: that signature could only be honoured by
    /// panicking on a symbol from another interner, which [`docs/CONVENTIONS.md`][conv] §1.4
    /// forbids. Returning `Option` moves the decision to the caller, which is where it belongs:
    /// `lilyparse` resolving its own symbols can treat `None` as the bug it is, while a debug
    /// renderer can print a placeholder.
    ///
    /// [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md
    #[must_use]
    pub fn resolve(&self, symbol: Symbol) -> Option<&str> {
        self.strings.get(symbol.0 as usize).map(AsRef::as_ref)
    }

    /// The symbol for `s`, if it has been interned, without interning it.
    ///
    /// For lookups against a database built earlier — asking whether a name is a known grob name
    /// should not add it to the interner.
    #[must_use]
    pub fn get(&self, s: &str) -> Option<Symbol> {
        self.lookup.get(s).copied()
    }

    /// How many distinct strings are interned.
    #[must_use]
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    /// Whether nothing has been interned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// Render `symbol` through this interner.
    ///
    /// An unknown symbol renders as `<unknown symbol 7>`, for the reason given on
    /// [`FileId::display`].
    #[must_use]
    pub fn display(&self, symbol: Symbol) -> SymbolDisplay<'_> {
        SymbolDisplay {
            symbol,
            interner: self,
        }
    }
}

/// The [`Display`](fmt::Display) adapter returned by [`Interner::display`].
#[derive(Debug, Clone, Copy)]
pub struct SymbolDisplay<'a> {
    symbol: Symbol,
    interner: &'a Interner,
}

impl fmt::Display for SymbolDisplay<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.interner.resolve(self.symbol) {
            Some(s) => f.write_str(s),
            None => write!(f, "<unknown symbol {}>", self.symbol.0),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn interning_is_idempotent_and_allocates_once() {
        let mut interner = Interner::new();
        let a = interner.intern("Stem");
        let b = interner.intern("Stem");
        assert_eq!(a, b);
        assert_eq!(interner.len(), 1);
    }

    #[test]
    fn symbols_are_issued_in_insertion_order() {
        let mut interner = Interner::new();
        // Reverse-alphabetical input, so that insertion order and lexicographic order disagree.
        let zebra = interner.intern("zebra");
        let apple = interner.intern("apple");
        assert!(
            zebra < apple,
            "Ord must be insertion order, not lexicographic"
        );
        assert_eq!(zebra.as_raw(), 0);
        assert_eq!(apple.as_raw(), 1);
    }

    #[test]
    fn a_foreign_symbol_resolves_to_none_rather_than_panicking() {
        let mut mine = Interner::new();
        let _ = mine.intern("Stem");

        let mut theirs = Interner::new();
        let _ = theirs.intern("Beam");
        let _ = theirs.intern("Slur");
        let foreign = theirs.intern("Tie");

        assert_eq!(mine.resolve(foreign), None);
        assert_eq!(mine.display(foreign).to_string(), "<unknown symbol 2>");
    }

    #[test]
    fn get_does_not_intern() {
        let mut interner = Interner::new();
        assert_eq!(interner.get("Stem"), None);
        assert!(interner.is_empty());
        let stem = interner.intern("Stem");
        assert_eq!(interner.get("Stem"), Some(stem));
    }

    #[test]
    fn with_capacity_behaves_like_new() {
        let mut interner = Interner::with_capacity(16);
        assert!(interner.is_empty());
        assert_eq!(interner.intern("Stem").as_raw(), 0);
    }

    #[test]
    fn file_ids_round_trip_through_their_raw_index() {
        let id = FileId::from_raw(41);
        assert_eq!(id.as_raw(), 41);
        assert_eq!(format!("{id:?}"), "FileId(41)");
    }

    struct Paths(Vec<&'static str>);

    impl FilePaths for Paths {
        fn file_path(&self, id: FileId) -> Option<&str> {
            self.0.get(id.as_raw() as usize).copied()
        }
    }

    #[test]
    fn file_id_display_uses_the_resolver_and_degrades_visibly() {
        let paths = Paths(vec!["/scores/hymn.ly", "/scores/parts/violin.ily"]);
        assert_eq!(
            FileId::from_raw(1).display(&paths).to_string(),
            "/scores/parts/violin.ily"
        );
        assert_eq!(
            FileId::from_raw(9).display(&paths).to_string(),
            "<unknown file 9>"
        );
    }

    id! {
        /// A declared identifier, used to prove the macro compiles and derives what it claims.
        struct TestId;
    }

    #[test]
    fn the_id_macro_produces_an_ordered_copy_newtype() {
        let a = TestId::from_raw(1);
        let b = TestId::from_raw(2);
        let copy = a;
        assert_eq!(a, copy);
        assert!(a < b);
        assert_eq!(b.as_raw(), 2);
        let mut set = std::collections::HashSet::new();
        assert!(set.insert(a));
        assert!(!set.insert(copy));
    }
}
