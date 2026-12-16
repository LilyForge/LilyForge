// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`OverrideSite`] tracking: `\override`/`\set`/`\tweak`/`\revert`, each with real scope and
//! source site.
//!
//! # The static half only
//!
//! This is the **static** half of property provenance. It records where an override/set/tweak/
//! revert was *issued* and in what context it was issued, not what value a grob property actually
//! takes at layout time — a callback-computed property's real value requires running LilyPond
//! (`groblens`/`grobtrace`), which this crate never does (ADR-0002). Do not mistake
//! [`OverrideSite`] for the full provenance chain those crates build; `docs/ARCHITECTURE.md` §5.3's
//! walkthrough is what the dynamic half adds on top of this.
//!
//! # Per-property-path stack semantics
//!
//! `docs/GLOSSARY.md`'s `\revert` entry: an `\override` pushes, a `\revert` pops (restoring
//! whatever was pushed before, which may be another override, not necessarily the grob
//! description's default). [`replay_stack`] gives the stack contents at any point in the site
//! sequence for one `(grob, property_path)` key; it does not attempt to resolve what a callback
//! would compute for the value now on top, for the same reason stated above.
//!
//! `\once \override`/`\once \set` is modelled as [`OverrideKind::Once`] — an unconditional push
//! (per `docs/GLOSSARY.md`'s own description of `\once`'s equivalence to "override immediately
//! followed by a revert"), not as a separate push-then-pop pair, since this crate has no notion of
//! "the end of the current musical moment" to pop at without executing the surrounding music,
//! which is exactly the boundary ADR-0002 draws.
//!
//! `\tweak` attaches to one music event rather than the context's stack (`docs/GLOSSARY.md`'s own
//! distinction) — it still gets an [`OverrideSite`] here, but [`OverrideKind::Tweak`] marks it as
//! not participating in [`replay_stack`]'s per-property-path stack at all.

use std::collections::BTreeSet;

use lilycore::span::TextRange;

use crate::ast::{
    AstNode, OnceModifier, OverrideStmt, PropertyPath, RevertStmt, SetStmt, TweakStmt,
};
use crate::semantic::context_tree::enclosing_context;
use crate::semantic::ContextTree;
use crate::syntax::{SyntaxKind, SyntaxNode};

/// Which of `\override`/`\once`/`\tweak`/`\set`/`\revert` issued one [`OverrideSite`].
///
/// `\unset` is not modelled as its own kind here — see this module's rustdoc for the standing scope
/// this matches: exactly these five kinds; a future need may extend this enum without breaking the
/// shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverrideKind {
    /// `\override Grob.property = value`.
    Override,
    /// `\once \override`/`\once \set`.
    Once,
    /// `\tweak property value`.
    Tweak,
    /// `\set Context.property = value`.
    Set,
    /// `\revert Grob.property`.
    Revert,
}

/// Which explicit context an [`OverrideSite`] was issued in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContextRef {
    /// The nearest enclosing `\new`/`\context` construct's declared type, or `None` if the site
    /// is not inside one (top-level, or an implicitly created context this static pass cannot
    /// see).
    pub context_type: Option<String>,
    /// The index of the enclosing construct in the [`ContextTree`] it was resolved against, if
    /// any.
    pub node: Option<usize>,
}

/// One `\override`/`\once`/`\tweak`/`\set`/`\revert` statement, with its real scope and source
/// site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverrideSite {
    /// The grob this site names — the first segment of its property path. For `\set`/a bare
    /// `\tweak property`, this may be empty: see [`OverrideSite::property_path`].
    pub grob: String,
    /// The remaining path segments after the grob (or, when [`OverrideSite::grob`] is empty,
    /// every segment).
    pub property_path: Vec<String>,
    /// The context this site was issued in, resolved via [`ContextTree`].
    pub context: ContextRef,
    /// The full span of the statement.
    pub scope: TextRange,
    /// For a [`OverrideKind::Once`] site, the span of the music expression the `\once` actually
    /// takes effect on — the first following sibling that is not itself another override-shaped
    /// statement. `None` for every other kind, and for a `\once` with no following music in its
    /// own parent expression.
    ///
    /// This exists because [`OverrideSite::scope`] cannot answer "which music does this affect"
    /// for `\once`: the span of `\once \override NoteHead.color = #red` never contains the note
    /// that follows it, so a consumer testing containment against `scope` concludes — wrongly —
    /// that the `\once` applies to no grob at all. A `\tweak` needs no equivalent: LilyPond gives
    /// the music event it decorates an origin *inside* the `\tweak`'s own text, so containment
    /// against `scope` already answers correctly there.
    pub applies_to: Option<TextRange>,
    /// For an [`OverrideKind::Override`] or [`OverrideKind::Revert`] site, the music that follows
    /// it in its own parent expression, from the first following music element through the
    /// expression's end. `None` for every other kind, and when nothing follows.
    ///
    /// A persistent override acts on whichever context instance that music is interpreted in,
    /// and the source alone cannot say which: `lower = { \override NoteHead.color = #red d4 }`
    /// names no staff, and only the `\new Staff \lower` somewhere else decides it. The grobs a
    /// build created from this span can — `grobtrace` reads their context paths as the witness of
    /// where the override was issued.
    pub followed_by: Option<TextRange>,
    /// Which construct produced this site.
    pub kind: OverrideKind,
}

/// A [`ContextNode`](crate::semantic::ContextNode)'s span, keyed for exact lookup — `(u32, u32)`
/// rather than [`TextRange`] itself, since `TextRange` is not `Ord`.
type SpanKey = (u32, u32);

fn span_key(range: TextRange) -> SpanKey {
    (range.start().to_u32(), range.end().to_u32())
}

fn context_span_index(tree: &ContextTree) -> std::collections::BTreeMap<SpanKey, usize> {
    tree.nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (span_key(node.span), index))
        .collect()
}

fn resolve_context(
    node: &SyntaxNode,
    tree: &ContextTree,
    context_spans: &std::collections::BTreeMap<SpanKey, usize>,
) -> ContextRef {
    let Some(ancestor) = enclosing_context(node) else {
        return ContextRef::default();
    };
    let index = context_spans.get(&span_key(ancestor.text_range())).copied();
    let context_type = index.and_then(|i| tree.nodes[i].context_type.clone());
    ContextRef {
        context_type,
        node: index,
    }
}

/// The `\once \override`/`\once \set` case: one [`OverrideSite`] for the whole `\once` construct,
/// and the wrapped statement's own span recorded in `once_covered` so the plain-statement match
/// arm below skips it rather than double-counting it.
fn handle_once_modifier(
    node: &SyntaxNode,
    tree: &ContextTree,
    context_spans: &std::collections::BTreeMap<SpanKey, usize>,
    once_covered: &mut BTreeSet<SpanKey>,
) -> Option<OverrideSite> {
    let once = OnceModifier::cast(node.clone())?;
    let inner = once.statement()?;
    let covered = span_key(inner.text_range());
    let path = match inner.kind() {
        SyntaxKind::OverrideStmt => OverrideStmt::cast(inner).and_then(|s| s.path()),
        SyntaxKind::SetStmt => SetStmt::cast(inner).and_then(|s| s.path()),
        // `\once \omit …` and the rest change no property this pass tracks.
        _ => return None,
    };
    once_covered.insert(covered);
    let (grob, property_path) = split_path(path);
    Some(OverrideSite {
        grob,
        property_path,
        context: resolve_context(once.syntax(), tree, context_spans),
        scope: once.syntax().text_range(),
        applies_to: following_music_span(node),
        followed_by: None,
        kind: OverrideKind::Once,
    })
}

/// The span of the music expression a `\once` at `node` takes effect on: the first following
/// sibling in the same parent expression that is not itself an override-shaped statement.
///
/// Consecutive modifiers are skipped rather than treated as the target — `\once \override A
/// \once \override B c4` has both sites applying to `c4`, not to each other. A `\once` with no
/// following sibling at all (the last thing in its expression) yields `None`: it affects nothing,
/// and saying so is the honest answer, not picking an unrelated node further out.
fn following_music_span(node: &SyntaxNode) -> Option<TextRange> {
    let parent = node.parent()?;
    let own = node.text_range();
    // Bound to a local: `children()` borrows `parent`, so the iterator must be consumed before
    // `parent` is dropped at the end of this function.
    let target = parent
        .children()
        .skip_while(|child| child.text_range() != own)
        .skip(1)
        .find(|child| !NOT_MUSIC.contains(&child.kind()));
    target.map(|node| first_moment_of(node).text_range())
}

/// Statements that create no music of their own: the siblings [`following_music_span`] and
/// [`rest_of_expression_span`] step over.
const NOT_MUSIC: &[SyntaxKind] = &[
    SyntaxKind::OnceModifier,
    SyntaxKind::OverrideStmt,
    SyntaxKind::SetStmt,
    SyntaxKind::UnsetStmt,
    SyntaxKind::RevertStmt,
    SyntaxKind::TweakStmt,
];

/// The span of everything a persistent `\override`/`\revert` at `node` is followed by in its own
/// parent expression: from the first following music element through the last sibling. `None`
/// when no music follows it there.
fn rest_of_expression_span(node: &SyntaxNode) -> Option<TextRange> {
    let parent = node.parent()?;
    let own = node.text_range();
    let following: Vec<SyntaxNode> = parent
        .children()
        .skip_while(|child| child.text_range() != own)
        .skip(1)
        .skip_while(|child| NOT_MUSIC.contains(&child.kind()))
        .collect();
    let first = following.first()?;
    let last = following.last()?;
    Some(first.text_range().cover(last.text_range()))
}

/// Narrow a `\once`'s target from a `{ … }` group to the first element inside it: `\once
/// \override NoteHead.color = #red { c4 d4 }` colours `c4` only, and reporting the whole group
/// would claim the `\once` reached `d4` too.
///
/// Only sequential grouping is descended through, because only there is "the first moment" a
/// single element. A simultaneous `<< … >>` first moment spans every voice's own first event, and
/// a `\repeat`/`\tuplet`/`\new` body has its own structure — for those the whole expression's
/// span is returned, an honest **upper bound** on what the `\once` reached rather than a guess at
/// which element inside it did. `docs/GROBTRACE.md` §1.3 records this limit.
fn first_moment_of(node: SyntaxNode) -> SyntaxNode {
    let mut current = node;
    loop {
        if current.kind() != SyntaxKind::SequentialMusic {
            return current;
        }
        let first = current.children().next();
        match first {
            Some(child) => current = child,
            None => return current,
        }
    }
}

/// The `\override`/`\set`/`\revert`/`\tweak` case: a plain statement, not wrapped in `\once`.
fn simple_site(
    node: &SyntaxNode,
    tree: &ContextTree,
    context_spans: &std::collections::BTreeMap<SpanKey, usize>,
    kind: OverrideKind,
    path: Option<PropertyPath>,
) -> OverrideSite {
    let (grob, property_path) = if kind == OverrideKind::Tweak {
        split_tweak_path(path)
    } else {
        split_path(path)
    };
    OverrideSite {
        grob,
        property_path,
        context: resolve_context(node, tree, context_spans),
        scope: node.text_range(),
        applies_to: None,
        followed_by: match kind {
            OverrideKind::Override | OverrideKind::Revert => rest_of_expression_span(node),
            OverrideKind::Once | OverrideKind::Set | OverrideKind::Tweak => None,
        },
        kind,
    }
}

/// Collect every override/set/tweak/revert site in `root`, in source order, resolving each one's
/// context against `tree`.
#[must_use]
pub fn collect_override_sites(root: &SyntaxNode, tree: &ContextTree) -> Vec<OverrideSite> {
    let context_spans = context_span_index(tree);
    let mut sites = Vec::new();
    let mut once_covered: BTreeSet<SpanKey> = BTreeSet::new();

    for node in root.descendants() {
        let covered = once_covered.contains(&span_key(node.text_range()));
        match node.kind() {
            SyntaxKind::OnceModifier => {
                if let Some(site) =
                    handle_once_modifier(&node, tree, &context_spans, &mut once_covered)
                {
                    sites.push(site);
                }
            }
            SyntaxKind::OverrideStmt if !covered => {
                if let Some(stmt) = OverrideStmt::cast(node.clone()) {
                    sites.push(simple_site(
                        &node,
                        tree,
                        &context_spans,
                        OverrideKind::Override,
                        stmt.path(),
                    ));
                }
            }
            SyntaxKind::SetStmt if !covered => {
                if let Some(stmt) = SetStmt::cast(node.clone()) {
                    sites.push(simple_site(
                        &node,
                        tree,
                        &context_spans,
                        OverrideKind::Set,
                        stmt.path(),
                    ));
                }
            }
            SyntaxKind::RevertStmt => {
                if let Some(stmt) = RevertStmt::cast(node.clone()) {
                    sites.push(simple_site(
                        &node,
                        tree,
                        &context_spans,
                        OverrideKind::Revert,
                        stmt.path(),
                    ));
                }
            }
            SyntaxKind::TweakStmt => {
                if let Some(stmt) = TweakStmt::cast(node.clone()) {
                    sites.push(simple_site(
                        &node,
                        tree,
                        &context_spans,
                        OverrideKind::Tweak,
                        stmt.path(),
                    ));
                }
            }
            _ => {}
        }
    }

    sites.sort_by_key(|site| (site.scope.start(), site.scope.end()));
    sites
}

fn split_path(path: Option<PropertyPath>) -> (String, Vec<String>) {
    let Some(path) = path else {
        return (String::new(), Vec::new());
    };
    let mut segments = path.segments().map(|token| token.text().to_owned());
    let Some(grob) = segments.next() else {
        return (String::new(), Vec::new());
    };
    (grob, segments.collect())
}

/// [`split_path`]'s counterpart for `\tweak`: a single-segment path (the ordinary
/// `\tweak property value` shape) is the property alone, with no grob — only a directed
/// `\tweak Grob.property value` names a grob explicitly.
fn split_tweak_path(path: Option<PropertyPath>) -> (String, Vec<String>) {
    let Some(path) = path else {
        return (String::new(), Vec::new());
    };
    let segments: Vec<String> = path
        .segments()
        .map(|token| token.text().to_owned())
        .collect();
    if segments.len() <= 1 {
        (String::new(), segments)
    } else {
        let mut iter = segments.into_iter();
        let grob = iter.next().unwrap_or_default();
        (grob, iter.collect())
    }
}

/// The stack contents for one `(grob, property_path)` key, after replaying `sites` in order.
///
/// Only [`OverrideKind::Override`], [`OverrideKind::Once`] and [`OverrideKind::Revert`]
/// participate: `\once \override` pushes exactly as `\override` does (see this module's rustdoc
/// for why it is not additionally popped here), `\revert` pops, and the result is the sequence of
/// values still in effect, most recent last. `\set`/`\tweak` sites for the same path are ignored,
/// since they are not part of the grob-property override stack `docs/GLOSSARY.md`'s `\revert`
/// entry describes.
#[must_use]
pub fn replay_stack<'a>(
    sites: impl IntoIterator<Item = &'a OverrideSite>,
    grob: &str,
    property_path: &[String],
) -> Vec<&'a OverrideSite> {
    let mut stack: Vec<&OverrideSite> = Vec::new();
    for site in sites {
        if site.grob != grob || site.property_path != property_path {
            continue;
        }
        match site.kind {
            OverrideKind::Override | OverrideKind::Once => stack.push(site),
            OverrideKind::Revert => {
                stack.pop();
            }
            OverrideKind::Set | OverrideKind::Tweak => {}
        }
    }
    stack
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::text::Text;

    use super::*;
    use crate::builtins::{BuiltinDb, BuiltinDbVersion};
    use crate::parser::parse;

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded")
    }

    fn sites_for(source: &str) -> Vec<OverrideSite> {
        let text = Text::from_str(source).expect("valid text");
        let parse_result = parse(&text);
        let tree = ContextTree::build(&parse_result.syntax(), db());
        collect_override_sites(&parse_result.syntax(), &tree)
    }

    #[test]
    fn a_plain_override_is_recorded_with_grob_and_property() {
        let sites = sites_for("{ \\override NoteHead.color = #red c4 }");
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].grob, "NoteHead");
        assert_eq!(sites[0].property_path, vec!["color".to_owned()]);
        assert_eq!(sites[0].kind, OverrideKind::Override);
    }

    /// The regression `crates/grobtrace`'s provenance chain needed: a `\once` site's own `scope`
    /// stops at the end of the `\once \override ...` statement, so a consumer asking "does this
    /// site cover the grob that came from *that* note" against `scope` always answered no, and no
    /// `\once` was ever attributed to anything. `applies_to` is the span that answers it.
    #[test]
    fn a_once_site_records_the_span_of_the_music_it_affects() {
        let source = "{ c4 \\once \\override NoteHead.color = #red d4 e4 }";
        let sites = sites_for(source);
        assert_eq!(sites.len(), 1);
        let applies_to = sites[0].applies_to.expect("a following music event");
        // The next event after the site, and only it — never the one after that.
        let start: usize = applies_to.start().to_u32() as usize;
        let end: usize = applies_to.end().to_u32() as usize;
        assert_eq!(&source[start..end], "d4");
        // And `scope` still means what it always did: the statement itself.
        assert!(!sites[0].scope.contains_range(applies_to));
    }

    #[test]
    fn a_once_site_reaches_past_a_second_modifier_to_the_music_both_affect() {
        let source =
            "{ \\once \\override NoteHead.color = #red \\once \\override Stem.thickness = #4 c4 }";
        let sites = sites_for(source);
        assert_eq!(sites.len(), 2);
        for site in &sites {
            let applies_to = site.applies_to.expect("a following music event");
            let start: usize = applies_to.start().to_u32() as usize;
            let end: usize = applies_to.end().to_u32() as usize;
            assert_eq!(&source[start..end], "c4");
        }
    }

    #[test]
    fn a_once_before_a_group_targets_the_first_element_not_the_whole_group() {
        let source = "{ \\once \\override NoteHead.color = #red { c4 d4 } e4 }";
        let sites = sites_for(source);
        assert_eq!(sites.len(), 1);
        let applies_to = sites[0].applies_to.expect("a following music expression");
        let start: usize = applies_to.start().to_u32() as usize;
        let end: usize = applies_to.end().to_u32() as usize;
        assert_eq!(
            &source[start..end],
            "c4",
            "not the whole `{{ c4 d4 }}` group"
        );
    }

    #[test]
    fn a_once_site_with_no_following_music_affects_nothing_rather_than_guessing() {
        let sites = sites_for("{ c4 \\once \\override NoteHead.color = #red }");
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].applies_to, None);
    }

    #[test]
    fn a_plain_override_has_no_applies_to_span() {
        let sites = sites_for("{ \\override NoteHead.color = #red c4 }");
        assert_eq!(sites[0].applies_to, None);
    }

    /// The span `grobtrace` reads the override's context instance from: the rest of its own
    /// expression, never the music before it and never anything outside its braces.
    #[test]
    fn a_plain_override_records_the_music_that_follows_it_in_its_expression() {
        let source = "{ { c4 \\override NoteHead.color = #red \\set fontSize = #1 d4 e4 } f4 }";
        let sites = sites_for(source);
        let site = sites
            .iter()
            .find(|site| site.kind == OverrideKind::Override)
            .expect("the override");
        let followed_by = site.followed_by.expect("music follows it");
        let start: usize = followed_by.start().to_u32() as usize;
        let end: usize = followed_by.end().to_u32() as usize;
        assert_eq!(&source[start..end], "d4 e4");
    }

    #[test]
    fn an_override_with_nothing_after_it_is_followed_by_nothing() {
        let sites = sites_for("{ c4 \\override NoteHead.color = #red }");
        assert_eq!(sites[0].followed_by, None);
    }

    #[test]
    fn once_override_is_its_own_kind_not_a_plain_override() {
        let sites = sites_for("{ \\once \\override NoteHead.color = #red c4 }");
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].kind, OverrideKind::Once);
        assert_eq!(sites[0].grob, "NoteHead");
    }

    #[test]
    fn override_and_revert_replay_as_a_stack() {
        let sites = sites_for(
            "{ \\override NoteHead.color = #red \\override NoteHead.color = #blue \
              \\revert NoteHead.color c4 }",
        );
        assert_eq!(sites.len(), 3);
        let path = vec!["color".to_owned()];
        let stack = replay_stack(&sites, "NoteHead", &path);
        assert_eq!(stack.len(), 1);
        assert_eq!(stack[0].scope.start(), sites[0].scope.start());
    }

    #[test]
    fn a_mis_scoped_override_is_recorded_with_the_actual_wrong_context() {
        let sites = sites_for("{ \\new Voice { \\override Beam.color = #red c4 } }");
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].context.context_type.as_deref(), Some("Voice"));
    }

    #[test]
    fn a_tweak_does_not_participate_in_the_override_stack() {
        // The parser's grammar parses `\tweak` as its own item preceding the note it modifies
        // (`crate::parser::music::Parser::parse_command_music_item`), not as a postfix `-\tweak`.
        let sites = sites_for("{ \\tweak color #red c4 }");
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].kind, OverrideKind::Tweak);
        // A bare `\tweak property value` names no grob: the property alone.
        assert_eq!(sites[0].grob, "");
        assert_eq!(sites[0].property_path, vec!["color".to_owned()]);
        let stack = replay_stack(&sites, &sites[0].grob, &sites[0].property_path);
        assert!(stack.is_empty());
    }
}
