// SPDX-License-Identifier: MIT OR Apache-2.0

//! Runtime/static correlation: the checked moment adapter and [`CorrelationIndex`], the staged
//! candidate resolution [`chain::provenance`](super::chain::provenance) consumes.
//!
//! # What "candidate" means here
//!
//! A candidate is a static [`OverrideSite`] whose grob name and property path match the query.
//! [`CorrelationIndex::candidates`] does **not** decide which one is causally responsible — that
//! decision, with its evidence, belongs to [`super::chain`]. This module's job is narrower and
//! mechanical: replay the documented per-property-path override stack
//! (`lilyparse::semantic::overrides`'s own module documentation: `Override`/`Once` push,
//! `Revert` pops, `Set`/`Tweak` never enter the stack) so every site's own stack-relative fate —
//! buried under a later push, popped by a revert, or left on top — is visible, and check static
//! context compatibility against the runtime `GrobId`'s own context path. Both are real, inspected
//! facts; neither is a guess dressed up as one.
//!
//! # A known, documented scope limit
//!
//! Cross-file `\include` ordering is honoured through the caller-supplied file order (typically
//! `lilyparse::db::Snapshot::compilation_unit_closure`, which is already deterministic and
//! include-aware) rather than by this module re-deriving it — `OverrideSite` itself carries no
//! `FileId`, only a `lilyparse::semantic::overrides` caller already knows which file produced which
//! sites. `docs/GROBTRACE.md` records this as the scope implemented here.

use std::collections::HashMap;

use groblens::manifest::{GrobId, UNATTACHED_CONTEXT};
use groblens::sourcemap::GrobSourceMap;
use lilycore::id::FileId;
use lilycore::span::Span;
use lilyparse::semantic::{ContextTree, OverrideKind, OverrideSite};

/// A static override/tweak/set/revert site, tagged with the file it came from — the minimum
/// extra identity `OverrideSite` itself does not carry (see the module documentation).
#[derive(Debug, Clone)]
pub struct SourceSite {
    /// Which file this site was parsed from.
    pub file: FileId,
    /// The site itself.
    pub site: OverrideSite,
    /// This file's position in the compilation unit's include-resolved closure order — lower
    /// sorts earlier. The caller supplies this (see the module documentation); it is never
    /// inferred by re-walking includes here.
    pub file_order: usize,
}

impl SourceSite {
    /// This site's full source position, for ordering against a [`groblens::sourcemap`] span.
    #[must_use]
    pub fn span(&self) -> Span {
        Span {
            file: self.file,
            range: self.site.scope,
        }
    }
}

/// Where one candidate site landed in the documented per-property-path stack replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackFate {
    /// On top of the stack after every site up to (and including) this one has been replayed —
    /// eligible to be the winner, subject to the context/scope checks
    /// [`super::chain::provenance`] still applies.
    Top,
    /// Pushed, then buried under a later `Override`/`Once` push that was never itself reverted
    /// back down to this one.
    Superseded,
    /// Popped by a later `\revert`.
    Reverted,
    /// A compatible persistent statement follows this grob's mapped attachment in the same
    /// file. Kept as evidence, but excluded from the stack at that source point.
    AfterTarget,
    /// A `\once` site: eligible only for grobs at its own musical moment — this module cannot
    /// check that itself (it has no moment data), so it is reported `Top`-eligible and the moment
    /// check is left to `super::chain`, which does have the runtime grob's moment.
    OnceEligible,
}

/// One candidate, with its stack fate and static context compatibility already evaluated.
#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    /// The candidate site.
    pub source: &'a SourceSite,
    /// Where it landed in the stack replay.
    pub stack_fate: StackFate,
    /// Whether its static context is compatible with the runtime grob's own context path, and
    /// why.
    pub context: ContextCompatibility,
}

/// The result of comparing an override site's static context to a runtime grob's context path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextCompatibility {
    /// The site has no explicit enclosing `\context`/`\new` block (ambient context) — compatible
    /// by default, unless a directed `Context.Grob.property` form named a type absent from the
    /// runtime path.
    Ambient,
    /// The site's static context type appears in the runtime grob's context path.
    Matches {
        /// The static context type that matched.
        context_type: String,
    },
    /// The site's static context type does not appear anywhere in the runtime grob's context
    /// path.
    Mismatch {
        /// The static context type that failed to match.
        context_type: String,
    },
    /// The build shows the site acting on a different context *instance*: every grob of the
    /// queried type that the music following it produced was engraved in another context than
    /// the queried grob's own. Same type, different staff — `upper` and `lower` both have a
    /// `Voice`, and a type comparison cannot tell them apart.
    OtherInstance {
        /// The context path those grobs were engraved in.
        issued_in: Vec<String>,
    },
}

impl ContextCompatibility {
    /// Whether this compatibility result permits the site to be considered.
    #[must_use]
    pub fn is_compatible(&self) -> bool {
        !matches!(self, Self::Mismatch { .. } | Self::OtherInstance { .. })
    }
}

/// Joins a file's static [`ContextTree`]/[`OverrideSite`] list with a runtime [`GrobId`].
#[derive(Debug)]
pub struct CorrelationIndex<'a> {
    context_trees: HashMap<FileId, &'a ContextTree>,
    sites: &'a [SourceSite],
    source_map: Option<&'a GrobSourceMap>,
}

impl<'a> CorrelationIndex<'a> {
    /// Build an index over every site in `sites`, resolving static context ancestry through
    /// `context_trees` (one tree per file the sites came from).
    #[must_use]
    pub fn build(context_trees: HashMap<FileId, &'a ContextTree>, sites: &'a [SourceSite]) -> Self {
        Self {
            context_trees,
            sites,
            source_map: None,
        }
    }

    /// Let the build's own grob↔source map decide which context *instance* a persistent override
    /// was issued in (see [`ContextCompatibility::OtherInstance`]). Without one, compatibility is
    /// judged on context types alone.
    #[must_use]
    pub fn with_source_map(mut self, source_map: Option<&'a GrobSourceMap>) -> Self {
        self.source_map = source_map;
        self
    }

    /// Every candidate whose grob name and property path could affect `grob`, in file-then-source
    /// order, each staged with its stack fate and context compatibility.
    #[must_use]
    pub fn candidates(&self, grob: &GrobId, property_path: &[String]) -> Vec<Candidate<'a>> {
        let mut ordered: Vec<&SourceSite> = self
            .sites
            .iter()
            .filter(|s| site_matches_property(&s.site, &grob.grob_type, property_path))
            .collect();
        ordered.sort_by_key(|s| (s.file_order, s.site.scope.start()));
        let contexts: Vec<ContextCompatibility> = ordered
            .iter()
            .map(|source| self.context_compatibility(source, grob))
            .collect();

        // Each context has its own stack: an override acting on another context neither buries
        // nor is buried by one acting on this grob's. The incompatible sites are replayed among
        // themselves so each still reports a fate, but they never touch the compatible stack.
        let target = self.source_map.and_then(|map| map.span_of(grob));
        // A later push or revert must not rewrite an earlier object's history. Bound the
        // compatible stack by its mapped source point; cross-file ordering stays the caller's
        // contract, and incompatible contexts retain their independent diagnostic replay.
        let mut fates: Vec<StackFate> = ordered
            .iter()
            .zip(&contexts)
            .map(|(source, context)| {
                if context.is_compatible()
                    && matches!(
                        source.site.kind,
                        OverrideKind::Override | OverrideKind::Revert
                    )
                    && target.is_some_and(|at| {
                        at.file == source.file && source.site.scope.start() > at.range.start()
                    })
                {
                    StackFate::AfterTarget
                } else {
                    StackFate::Reverted
                }
            })
            .collect();
        for compatible in [true, false] {
            let members: Vec<usize> = (0..ordered.len())
                .filter(|&i| {
                    contexts[i].is_compatible() == compatible && fates[i] != StackFate::AfterTarget
                })
                .collect();
            replay(&ordered, &members, &mut fates);
        }

        ordered
            .into_iter()
            .zip(fates)
            .zip(contexts)
            .map(|((source, stack_fate), context)| Candidate {
                source,
                stack_fate,
                context,
            })
            .collect()
    }

    fn context_compatibility(&self, source: &SourceSite, grob: &GrobId) -> ContextCompatibility {
        let by_type = self.type_compatibility(source, grob);
        if !by_type.is_compatible() {
            return by_type;
        }
        match self.issued_in(source, grob) {
            Some(issued_in) => ContextCompatibility::OtherInstance { issued_in },
            None => by_type,
        }
    }

    /// Where the build shows a persistent site acting, when that is provably not `grob`'s own
    /// context — `None` whenever the evidence does not settle it.
    ///
    /// The witnesses are the grobs *of `grob`'s own type* that the music following the site
    /// produced: they come from the same engraver as `grob`, so their context path is the one the
    /// site's push landed in. Grobs of other types in the same music are not witnesses — a
    /// pedal bracket or a rehearsal mark lives in a staff or the score, and would match every
    /// voice beneath it. No witness, or any witness sharing `grob`'s path, leaves the type answer
    /// standing: the same music engraved in two staves witnesses both.
    fn issued_in(&self, source: &SourceSite, grob: &GrobId) -> Option<Vec<String>> {
        if !matches!(
            source.site.kind,
            OverrideKind::Override | OverrideKind::Revert
        ) || is_unattached(&grob.context_path)
        {
            return None;
        }
        let followed_by = source.site.followed_by?;
        let mut witnesses: Vec<Vec<String>> = self
            .source_map?
            .grobs_at(Span {
                file: source.file,
                range: followed_by,
            })
            .into_iter()
            .filter(|witness| {
                witness.grob_type == grob.grob_type && !is_unattached(&witness.context_path)
            })
            .map(|witness| witness.context_path)
            .collect();
        if witnesses.contains(&grob.context_path) {
            return None;
        }
        witnesses.sort();
        witnesses.into_iter().next()
    }

    fn type_compatibility(&self, source: &SourceSite, grob: &GrobId) -> ContextCompatibility {
        let Some(node_index) = source.site.context.node else {
            return match &source.site.context.context_type {
                Some(context_type)
                    if !grob
                        .context_path
                        .iter()
                        .any(|seg| segment_is_type(seg, context_type)) =>
                {
                    ContextCompatibility::Mismatch {
                        context_type: context_type.clone(),
                    }
                }
                Some(context_type) => ContextCompatibility::Matches {
                    context_type: context_type.clone(),
                },
                None => ContextCompatibility::Ambient,
            };
        };
        let Some(tree) = self.context_trees.get(&source.file) else {
            return ContextCompatibility::Ambient;
        };
        let Some(node) = tree.nodes.get(node_index) else {
            return ContextCompatibility::Ambient;
        };
        let Some(context_type) = &node.context_type else {
            return ContextCompatibility::Ambient;
        };
        if grob
            .context_path
            .iter()
            .any(|seg| segment_is_type(seg, context_type))
        {
            ContextCompatibility::Matches {
                context_type: context_type.clone(),
            }
        } else {
            ContextCompatibility::Mismatch {
                context_type: context_type.clone(),
            }
        }
    }
}

/// Replay the documented per-property-path override stack over `members` — indices into
/// `ordered`, in source order — writing each member's fate into `fates`.
fn replay(ordered: &[&SourceSite], members: &[usize], fates: &mut [StackFate]) {
    let mut stack: Vec<usize> = Vec::new();
    for &i in members {
        match ordered[i].site.kind {
            OverrideKind::Override => {
                if let Some(&top) = stack.last() {
                    fates[top] = StackFate::Superseded;
                }
                stack.push(i);
                fates[i] = StackFate::Top;
            }
            OverrideKind::Once => {
                // `\once` never buries a persistent override and is never itself buried by
                // one — it is eligible only at its own moment, which this module cannot
                // check (see `StackFate::OnceEligible`).
                fates[i] = StackFate::OnceEligible;
            }
            OverrideKind::Revert => {
                if let Some(top) = stack.pop() {
                    fates[top] = StackFate::Reverted;
                }
                // A revert restores the *previous* stack entry, not the default — the exact
                // per-property-path stack semantics `lilyparse::semantic::overrides`'s own
                // module documentation states and `docs/GLOSSARY.md`'s `\revert` entry
                // repeats. That previous entry was marked `Superseded` when the just-reverted
                // one was pushed on top of it; restore it to `Top` now that it is current
                // again.
                if let Some(&new_top) = stack.last() {
                    fates[new_top] = StackFate::Top;
                }
                // A revert with nothing to pop is not itself a candidate value — leave its
                // own fate at the default `Reverted`; `super::chain` reports it only if asked
                // to explain "why did this property not change here".
            }
            OverrideKind::Set | OverrideKind::Tweak => {
                // Never enter the grob-property stack — `lilyparse::semantic::overrides`'s
                // own documented contract. `Tweak` is still a candidate (matched by
                // `site_matches_property` above when it targets this grob/property), just
                // never a `Top`/`Superseded`/`Reverted` participant; its own eligibility is
                // event-attachment, not stack position, so it is always reported `Top`-shaped
                // (a single, standalone contribution) via `StackFate::OnceEligible`'s same
                // "check moment/event, not stack" shape.
                fates[i] = StackFate::OnceEligible;
            }
        }
    }
    // Every current stack member that was never superseded or popped is the final winner among
    // persistent overrides; already marked `Top` when pushed, so nothing further to do here — a
    // subsequent Superseded write above already downgraded anything buried.
}

fn is_unattached(context_path: &[String]) -> bool {
    context_path
        .iter()
        .all(|segment| segment == UNATTACHED_CONTEXT)
}

/// A `GrobId::context_path` segment is either a bare type (`"Staff"`) or `"Type=name"` — matches
/// a static context type against either shape.
fn segment_is_type(segment: &str, context_type: &str) -> bool {
    segment == context_type || segment.split('=').next() == Some(context_type)
}

fn site_matches_property(site: &OverrideSite, grob_type: &str, property_path: &[String]) -> bool {
    let grob_matches = site.grob.is_empty() || site.grob == grob_type;
    grob_matches && site.property_path == property_path
}

/// Adapter module boundary: kept as a submodule name (`format_adapter`) purely so
/// `correlate.rs`'s own `use` above reads as "the moment adapter", without exposing the exact
/// rational-arithmetic details inline in this already-long file.
pub(super) mod format_adapter {
    use lilyparse::music::Moment as SemanticMoment;

    use crate::trace::TraceMoment;
    use groblens::manifest::ProbeMoment;

    /// Why an exact-rational moment could not be adapted between `groblens`, `grobtrace`'s own
    /// trace format, and `lilyparse`'s independent `Moment` types.
    ///
    /// Every one of these three types is, today, a `{ main, grace }` pair of the exact same
    /// `num_rational::Ratio<i64>` — confirmed directly (attempting a generic conversion trait over
    /// all three produced a `conflicting implementations` compiler error, because they are not
    /// merely structurally compatible, they are the identical Rust type). This adapter therefore
    /// cannot fail *today*, but keeps a `Result` API and this error type deliberately, per this
    /// crate's own "checked adapter, no floating-point conversion" requirement: if any of the
    /// three types ever diverges (a narrower or wrapping representation), this is the one place
    /// that would need to start rejecting an out-of-range value instead of silently truncating,
    /// and every caller already handles the `Result`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
    pub enum MomentAdapterError {
        /// A numerator or denominator did not fit the target type's range.
        #[error("a moment component does not fit the target representation")]
        OutOfRange,
    }

    /// The checked `ProbeMoment` <-> `lilyparse::music::Moment` adapter, owned here because this is
    /// the only crate that depends on both `groblens` and `lilyparse`.
    #[derive(Debug)]
    pub struct TraceMomentAdapter;

    impl TraceMomentAdapter {
        /// `groblens::manifest::ProbeMoment` to `lilyparse::music::Moment`.
        ///
        /// # Errors
        ///
        /// [`MomentAdapterError::OutOfRange`] — see that variant's documentation. Not reachable
        /// today; see the module documentation.
        pub fn probe_to_semantic(m: ProbeMoment) -> Result<SemanticMoment, MomentAdapterError> {
            Ok(SemanticMoment {
                main: m.main,
                grace: m.grace,
            })
        }

        /// `lilyparse::music::Moment` to `groblens::manifest::ProbeMoment`.
        ///
        /// # Errors
        ///
        /// [`MomentAdapterError::OutOfRange`] — see that variant's documentation. Not reachable
        /// today; see the module documentation.
        pub fn semantic_to_probe(m: SemanticMoment) -> Result<ProbeMoment, MomentAdapterError> {
            Ok(ProbeMoment {
                main: m.main,
                grace: m.grace,
            })
        }

        /// [`crate::trace::TraceMoment`] to `groblens::manifest::ProbeMoment` — the trace stream's
        /// own moment type is structurally identical to the manifest's, but nominally distinct
        /// (see `trace::format`'s module documentation), so this conversion exists for the same
        /// reason the other two do.
        ///
        /// # Errors
        ///
        /// [`MomentAdapterError::OutOfRange`] — see the module documentation; not reachable today.
        pub fn trace_to_probe(m: TraceMoment) -> Result<ProbeMoment, MomentAdapterError> {
            Ok(ProbeMoment {
                main: m.main,
                grace: m.grace,
            })
        }
    }
}

pub use format_adapter::{MomentAdapterError, TraceMomentAdapter};

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use groblens::manifest::{GrobId, ProbeMoment};
    use lilycore::id::FileId;
    use lilycore::text::Text;
    use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};

    use super::*;

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("the embedded 2.26 db")
    }

    fn sites_for(source: &str) -> (ContextTree, Vec<SourceSite>) {
        let text = Text::from_str(source).expect("valid UTF-8 fixture source");
        let parse = lilyparse::parse(&text);
        let root = parse.syntax();
        let tree = ContextTree::build(&root, db());
        let raw = lilyparse::semantic::collect_override_sites(&root, &tree);
        let file = FileId::from_raw(0);
        let sites = raw
            .into_iter()
            .map(|site| SourceSite {
                file,
                site,
                file_order: 0,
            })
            .collect();
        (tree, sites)
    }

    fn note_head(context_path: &[&str]) -> GrobId {
        GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: context_path.iter().map(|s| (*s).to_owned()).collect(),
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    /// Two stacked overrides followed by a revert restores the *first* override, not the default —
    /// the revert's own fate stays `Reverted`, but the entry it uncovers goes back to `Top`, not
    /// staying `Superseded`.
    #[test]
    fn a_revert_restores_the_previous_push_not_the_default() {
        let (tree, sites) = sites_for(
            "{ \\override NoteHead.color = #red c4 \\override NoteHead.color = #blue d4 \
             \\revert NoteHead.color e4 }",
        );
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites);

        let grob = note_head(&[]);
        let property = vec!["color".to_owned()];
        let candidates = index.candidates(&grob, &property);

        assert_eq!(candidates.len(), 3, "two overrides and the revert");
        assert_eq!(
            candidates[0].stack_fate,
            StackFate::Top,
            "the first override is restored"
        );
        assert_eq!(
            candidates[1].stack_fate,
            StackFate::Reverted,
            "the second was reverted"
        );
        assert_eq!(
            candidates[2].stack_fate,
            StackFate::Reverted,
            "the revert's own fate"
        );
    }

    /// A third push after the revert supersedes the restored first override again.
    #[test]
    fn a_push_after_a_revert_supersedes_the_restored_entry() {
        let (tree, sites) = sites_for(
            "{ \\override NoteHead.color = #red c4 \\override NoteHead.color = #blue d4 \
             \\revert NoteHead.color e4 \\override NoteHead.color = #green f4 }",
        );
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites);

        let candidates = index.candidates(&note_head(&[]), &[String::from("color")]);
        assert_eq!(candidates.len(), 4);
        assert_eq!(candidates[0].stack_fate, StackFate::Superseded);
        assert_eq!(candidates[1].stack_fate, StackFate::Reverted);
        assert_eq!(candidates[2].stack_fate, StackFate::Reverted);
        assert_eq!(
            candidates[3].stack_fate,
            StackFate::Top,
            "the newest push wins"
        );
    }

    #[test]
    fn mapped_grobs_replay_only_persistent_statements_before_their_attachment() {
        let source = "{ \\override NoteHead.color = #red c4 \\override NoteHead.color = #blue d4 \
            \\revert NoteHead.color e4 }";
        let (tree, sites) = sites_for(source);
        let file = FileId::from_raw(0);
        let grobs: Vec<GrobId> = (0..3)
            .map(|ordinal| GrobId {
                ordinal,
                ..note_head(&[])
            })
            .collect();
        let map: GrobSourceMap = grobs
            .iter()
            .zip(["c4", "d4", "e4"])
            .map(|(grob, note)| {
                let at = lilycore::span::TextSize::from_usize(source.find(note).unwrap()).unwrap();
                (grob.clone(), Span::empty(file, at))
            })
            .collect();
        let index = CorrelationIndex::build(HashMap::from([(file, &tree)]), &sites)
            .with_source_map(Some(&map));
        let property = [String::from("color")];
        let fates = |grob| {
            index
                .candidates(grob, &property)
                .into_iter()
                .map(|candidate| candidate.stack_fate)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            fates(&grobs[0]),
            vec![
                StackFate::Top,
                StackFate::AfterTarget,
                StackFate::AfterTarget
            ]
        );
        assert_eq!(
            fates(&grobs[1]),
            vec![
                StackFate::Superseded,
                StackFate::Top,
                StackFate::AfterTarget
            ]
        );
        assert_eq!(
            fates(&grobs[2]),
            vec![StackFate::Top, StackFate::Reverted, StackFate::Reverted]
        );
    }

    /// A matching-property override issued inside an explicit context the runtime grob's own
    /// context path does not contain is `Mismatch`, never silently accepted.
    #[test]
    fn an_override_in_the_wrong_context_is_a_mismatch() {
        let (tree, sites) = sites_for(
            "{ \\new Staff { \\override NoteHead.color = #red c4 } \\new Lyrics { d4 } }",
        );
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites);

        // A grob whose runtime context path never mentions `Staff` at all.
        let grob = note_head(&["Voice", "Lyrics", "Score"]);
        let candidates = index.candidates(&grob, &[String::from("color")]);
        assert_eq!(candidates.len(), 1);
        assert!(matches!(
            candidates[0].context,
            ContextCompatibility::Mismatch { .. }
        ));
        assert!(!candidates[0].context.is_compatible());
    }

    /// The mirror case: a runtime context path that does contain the override's own static
    /// context type is `Matches`.
    #[test]
    fn an_override_in_the_right_context_matches() {
        let (tree, sites) = sites_for("{ \\new Staff { \\override NoteHead.color = #red c4 } }");
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites);

        let grob = note_head(&["Voice", "Staff", "Score"]);
        let candidates = index.candidates(&grob, &[String::from("color")]);
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].context.is_compatible());
    }

    /// `\set`/`\tweak` never enter the grob-property stack — both are reported, neither is
    /// `Top`/`Superseded`/`Reverted`.
    #[test]
    fn set_and_tweak_never_join_the_override_stack() {
        let (tree, sites) = sites_for(
            "{ \\tweak color #red c4 \\set fontSize = #-2 d4 \\override NoteHead.color = #blue e4 }",
        );
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites);

        let candidates = index.candidates(&note_head(&[]), &[String::from("color")]);
        // Only the tweak and the override target `color`; `\set fontSize` does not match this
        // property path at all and is correctly excluded by `site_matches_property`.
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].stack_fate, StackFate::OnceEligible);
        assert_eq!(candidates[1].stack_fate, StackFate::Top);
    }

    /// Two staves fed from two variables, an override in only one of them — the Grob Inspector
    /// case that reported `lower`'s override as the winner for a note in `upper`.
    const TWO_STAVES: &str = "upper = { c4 \\override NoteHead.color = #blue d4 }\n\
         lower = { c4 \\override NoteHead.color = #red d4 }\n\
         \\score { \\new PianoStaff << \\new Staff = \"upper\" \\upper \
         \\new Staff = \"lower\" \\lower >> }";

    const UPPER: &[&str] = &["Voice", "Staff=upper", "PianoStaff", "Score"];
    const LOWER: &[&str] = &["Voice", "Staff=lower", "PianoStaff", "Score"];

    /// The `d4` `NoteHead` each variable produced, anchored where the build's `textedit:` would put
    /// it, in the staff that variable was engraved in.
    fn two_staves_source_map() -> (GrobSourceMap, GrobId, GrobId) {
        let anchor = |nth: usize| {
            let offset = TWO_STAVES.match_indices("d4").nth(nth).expect("two d4s").0;
            let at = lilycore::span::TextSize::from(u32::try_from(offset).expect("small"));
            Span {
                file: FileId::from_raw(0),
                range: lilycore::span::TextRange::new(at, at).expect("empty range"),
            }
        };
        let upper_d = GrobId {
            ordinal: 1,
            ..note_head(UPPER)
        };
        let lower_d = GrobId {
            ordinal: 1,
            ..note_head(LOWER)
        };
        let map = [(upper_d.clone(), anchor(0)), (lower_d.clone(), anchor(1))]
            .into_iter()
            .collect();
        (map, upper_d, lower_d)
    }

    #[test]
    fn an_override_engraved_in_another_staff_is_another_instance() {
        let (tree, sites) = sites_for(TWO_STAVES);
        let (map, upper_d, lower_d) = two_staves_source_map();
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites).with_source_map(Some(&map));
        let color = [String::from("color")];

        // From `upper`'s note: its own override applies, `lower`'s acted on the other staff —
        // and, being on another stack, does not bury `upper`'s either.
        let candidates = index.candidates(&upper_d, &color);
        assert_eq!(candidates.len(), 2);
        assert!(candidates[0].context.is_compatible());
        assert_eq!(candidates[0].stack_fate, StackFate::Top);
        assert_eq!(
            candidates[1].context,
            ContextCompatibility::OtherInstance {
                issued_in: LOWER.iter().map(|s| (*s).to_owned()).collect(),
            }
        );

        // And the mirror image from `lower`'s note.
        let candidates = index.candidates(&lower_d, &color);
        assert!(!candidates[0].context.is_compatible());
        assert!(candidates[1].context.is_compatible());
        assert_eq!(candidates[1].stack_fate, StackFate::Top);
    }

    /// Without the build's source map there is no witness, and the type answer stands — no
    /// mismatch is invented from missing evidence.
    #[test]
    fn without_a_source_map_the_instance_is_not_judged() {
        let (tree, sites) = sites_for(TWO_STAVES);
        let (_, upper_d, _) = two_staves_source_map();
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites);

        let candidates = index.candidates(&upper_d, &[String::from("color")]);
        assert!(candidates.iter().all(|c| c.context.is_compatible()));
    }

    /// One variable engraved in two staves witnesses both — the override acts in each.
    #[test]
    fn music_engraved_in_two_staves_witnesses_both() {
        let source = "m = { c4 \\override NoteHead.color = #red d4 }\n\
                      \\score { << \\new Staff = \"a\" \\m \\new Staff = \"b\" \\m >> }";
        let (tree, sites) = sites_for(source);
        let offset = source.find("d4").expect("d4");
        let at = lilycore::span::TextSize::from(u32::try_from(offset).expect("small"));
        let anchor = Span {
            file: FileId::from_raw(0),
            range: lilycore::span::TextRange::new(at, at).expect("empty range"),
        };
        let in_a = note_head(&["Voice", "Staff=a", "Score"]);
        let in_b = note_head(&["Voice", "Staff=b", "Score"]);
        let map: GrobSourceMap = [(in_a.clone(), anchor), (in_b.clone(), anchor)]
            .into_iter()
            .collect();
        let mut trees = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let index = CorrelationIndex::build(trees, &sites).with_source_map(Some(&map));

        for grob in [&in_a, &in_b] {
            let candidates = index.candidates(grob, &[String::from("color")]);
            assert!(
                candidates[0].context.is_compatible(),
                "{:?}",
                grob.context_path
            );
        }
    }
}
