// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`SchemeRequest`] — everything a dedicated evaluation needs, and nothing it constructs for
//! itself. Trust is a decision the caller already made (`lilybuild::trust::gate`, exactly the
//! existing build entry points' own pattern) — this crate never renders a prompt.
//!
//! No separate `toolchain` field: [`super::process::eval`]'s caller-supplied
//! `lilybuild::request::BuildRequest` already names one (`BuildRequest::toolchain`), and that is
//! the value that actually determines which binary is spawned — duplicating it here would let the
//! two disagree.

use std::time::Duration;

use lilycore::vfs::VfsPath;

/// The exact evaluation environment a `SchemeRequest` reconstructs — an isolated wrapper `.ly`
/// file that `\include`s the same closure the user's own build would, so a context-dependent
/// expression (one referring to `\paper`-block settings, say) evaluates against real state rather
/// than a bare interpreter.
#[derive(Debug, Clone)]
pub struct EvalContext {
    /// The score file whose build context this evaluation reconstructs, when the expression
    /// should run in the context of a specific score rather than a bare Guile top level.
    pub entry: Option<VfsPath>,
    /// Include search paths matching the original build's own `-I` closure.
    pub include_paths: Vec<VfsPath>,
}

impl EvalContext {
    /// A bare top-level evaluation context — no score, no includes.
    #[must_use]
    pub fn bare() -> Self {
        Self {
            entry: None,
            include_paths: Vec::new(),
        }
    }
}

/// A request to evaluate one Scheme expression in a dedicated process.
#[derive(Debug, Clone)]
pub struct SchemeRequest {
    /// The exact expression text — never parsed or semantically inspected by this crate; LilyPond's
    /// own `eval` is what runs it.
    pub expression: String,
    /// The evaluation context.
    pub context: EvalContext,
    /// Whether the trust policy already allows this evaluation to proceed —
    /// `lilybuild::trust::gate`'s own result, computed by the caller exactly as every other build
    /// entry point already does (`docs/SECURITY-BUILD.md` §2.2). [`super::process::eval`] refuses
    /// unconditionally when this is not [`lilybuild::trust::TrustDecision::Proceed`].
    pub trust: lilybuild::trust::TrustDecision,
    /// The wall-clock timeout and (aspirational, per `docs/SECURITY-BUILD.md` §2.5) memory
    /// ceiling.
    pub limits: lilybuild::trust::ResourceLimits,
}

impl SchemeRequest {
    /// A request to evaluate `expression`, already trust-gated by the caller.
    #[must_use]
    pub fn new(expression: impl Into<String>, trust: lilybuild::trust::TrustDecision) -> Self {
        Self {
            expression: expression.into(),
            context: EvalContext::bare(),
            trust,
            limits: lilybuild::trust::ResourceLimits {
                timeout: Duration::from_secs(10),
                memory_ceiling: None,
            },
        }
    }

    /// Set the evaluation context.
    #[must_use]
    pub fn with_context(mut self, context: EvalContext) -> Self {
        self.context = context;
        self
    }

    /// Set the resource limits.
    #[must_use]
    pub fn with_limits(mut self, limits: lilybuild::trust::ResourceLimits) -> Self {
        self.limits = limits;
        self
    }
}
