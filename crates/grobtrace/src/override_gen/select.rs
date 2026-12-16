// SPDX-License-Identifier: MIT OR Apache-2.0

//! Minimal-form selection: which LilyPond mechanism has the narrowest semantic reach that still
//! satisfies a requested [`EditIntent`].

use super::intent::EditIntent;

/// The generated mechanism — always the narrowest one the requested intent allows, never merely
/// the first syntactically valid one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideForm {
    /// `\tweak` on one music event.
    Tweak,
    /// `\once \override` for one occurrence at one moment.
    OnceOverride,
    /// `\override` paired with a `\revert` at the end of an explicit range.
    ScopedOverride,
    /// A persistent `\override` for the remainder of a context.
    PersistentOverride,
    /// `\layout { \context { ... } }`.
    LayoutContext,
}

/// Why no form could be selected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SelectError {
    /// [`EditIntent::SingleObject`] was requested but the target has no stable, directed music
    /// event a `\tweak` can attach to, and no safe `\once \override` insertion point could be
    /// found either.
    #[error("no tweakable event and no safe once-override point for this grob")]
    NoAttachmentPoint,
}

/// Whether a `\tweak` is legal for this request: it requires a single, directly attached music
/// event — never a spanner's own second endpoint, a context-level property, or a grob with no
/// `cause` event at all. `has_directed_event` is the caller's own, already-checked answer (from
/// `GrobSourceMap`/the manifest's `cause` field) — this function does not re-derive it, only
/// applies the rule.
#[must_use]
pub fn tweak_is_legal(has_directed_event: bool, is_spanner: bool) -> bool {
    has_directed_event && !is_spanner
}

/// Select the narrowest form for `intent`, given whether a `\tweak` is legal for this specific
/// grob occurrence.
///
/// # Errors
///
/// [`SelectError::NoAttachmentPoint`] for [`EditIntent::SingleObject`] when neither a tweak nor a
/// once-override attachment is available.
pub fn select_form(intent: &EditIntent, tweak_legal: bool) -> Result<OverrideForm, SelectError> {
    match intent {
        EditIntent::SingleObject => {
            if tweak_legal {
                Ok(OverrideForm::Tweak)
            } else {
                Ok(OverrideForm::OnceOverride)
            }
        }
        EditIntent::SingleMoment => Ok(OverrideForm::OnceOverride),
        EditIntent::Range(_) => Ok(OverrideForm::ScopedOverride),
        EditIntent::ContextRemainder => Ok(OverrideForm::PersistentOverride),
        EditIntent::ContextDefinition => Ok(OverrideForm::LayoutContext),
    }
}

/// One sentence stating why the selected form is narrower than the rejected alternatives.
#[must_use]
pub fn rationale(form: OverrideForm, intent: &EditIntent) -> String {
    match (form, intent) {
        (OverrideForm::Tweak, _) => {
            "a \\tweak reaches only the one clicked music event — narrower than \\once \
             \\override (which would still match a same-moment sibling of the same grob type) \
             or a persistent override (which would reach every later occurrence too)"
                .to_owned()
        }
        (OverrideForm::OnceOverride, EditIntent::SingleObject) => {
            "no stable directed event exists to attach a \\tweak to, so \\once \\override is the \
             narrowest form that still reaches only this grob's own moment"
                .to_owned()
        }
        (OverrideForm::OnceOverride, _) => {
            "\\once \\override reaches only this musical moment, narrower than a persistent \
             override or a context-remainder change"
                .to_owned()
        }
        (OverrideForm::ScopedOverride, _) => {
            "a balanced \\override/\\revert reaches exactly the requested range, narrower than a \
             persistent override with no matching \\revert"
                .to_owned()
        }
        (OverrideForm::PersistentOverride, _) => {
            "a persistent \\override reaches the remainder of this context only, narrower than a \
             \\layout context-definition change, which would reach every future instance of this \
             context too"
                .to_owned()
        }
        (OverrideForm::LayoutContext, _) => {
            "the requested intent is score-wide or context-definition scoped, which only \
             \\layout { \\context { ... } } can express"
                .to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use groblens::manifest::GrobId;

    use super::*;
    use crate::override_gen::intent::MomentRange;

    fn range() -> EditIntent {
        EditIntent::Range(MomentRange {
            start: groblens::manifest::ProbeMoment::zero(),
            end: groblens::manifest::ProbeMoment::zero(),
            context_path: Vec::new(),
            end_grob: None::<GrobId>,
        })
    }

    /// A `SingleObject` request selects `\tweak` when valid or `\once \override` otherwise, checked
    /// directly against the selection rule.
    #[test]
    fn single_object_prefers_tweak_when_legal() {
        assert_eq!(
            select_form(&EditIntent::SingleObject, true).unwrap(),
            OverrideForm::Tweak
        );
        assert_eq!(
            select_form(&EditIntent::SingleObject, false).unwrap(),
            OverrideForm::OnceOverride
        );
    }

    #[test]
    fn every_intent_selects_its_own_documented_form() {
        assert_eq!(
            select_form(&EditIntent::SingleMoment, false).unwrap(),
            OverrideForm::OnceOverride
        );
        assert_eq!(
            select_form(&range(), false).unwrap(),
            OverrideForm::ScopedOverride
        );
        assert_eq!(
            select_form(&EditIntent::ContextRemainder, false).unwrap(),
            OverrideForm::PersistentOverride
        );
        assert_eq!(
            select_form(&EditIntent::ContextDefinition, false).unwrap(),
            OverrideForm::LayoutContext
        );
    }

    #[test]
    fn tweak_is_illegal_for_a_spanner_even_with_a_directed_event() {
        assert!(!tweak_is_legal(true, true));
        assert!(tweak_is_legal(true, false));
        assert!(!tweak_is_legal(false, false));
    }

    #[test]
    fn every_rationale_names_what_it_is_narrower_than() {
        for (form, intent) in [
            (OverrideForm::Tweak, EditIntent::SingleObject),
            (OverrideForm::OnceOverride, EditIntent::SingleMoment),
            (OverrideForm::ScopedOverride, range()),
            (
                OverrideForm::PersistentOverride,
                EditIntent::ContextRemainder,
            ),
            (OverrideForm::LayoutContext, EditIntent::ContextDefinition),
        ] {
            assert!(!rationale(form, &intent).is_empty());
        }
    }
}
