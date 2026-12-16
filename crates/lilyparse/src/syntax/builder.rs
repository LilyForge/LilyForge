// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`TreeBuilder`]: the event-sink API the parser drives, and the interning pool
//! that makes [`crate::syntax::green::GreenNode`]/[`crate::syntax::green::GreenToken`] equality
//! mean what the green-tree module documentation says it means.
//!
//! # The interning pool is per build, not global-and-shared
//!
//! Each `TreeBuilder` owns its own node and token pools, discarded when it is dropped. The
//! alternative — one pool shared across every file a session ever lexes — was considered and
//! rejected:
//!
//! - It would only help interning **across** files (a `\bold` token in `a.ly` sharing an
//!   allocation with a `\bold` token in `b.ly`), which is a smaller win than interning **within**
//!   one file — the motivating example, an empty markup argument list appearing thousands of times
//!   in a single real score, is already fully captured by a per-build pool.
//! - A shared pool needs synchronisation (a `Mutex` or an `RwLock`) the moment more than one file
//!   is lexed at once, which is exactly what the incremental query engine does. A per-build pool
//!   has **no** contention between files lexed in parallel — each `TreeBuilder` is a plain,
//!   non-`Sync` value with no shared state to guard — at the cost of not sharing allocations across
//!   files at all.
//!
//! This is a real tradeoff, named explicitly: a future need that finds cross-file interning worth
//! its synchronisation cost has to build a shared pool as new work, not flip a flag here.
//!
//! # Token text is interned uniformly, regardless of length
//!
//! A "intern only short, repeated tokens like `{`; store long, likely-unique ones (a string
//! literal) plainly" heuristic was considered and rejected in favour of interning every token's
//! text through the same pool. The reasoning: a unique string costs exactly one allocation either
//! way (interned or not — the first, and only, occurrence still has to be stored somewhere), so the
//! heuristic only ever saves a hash-map probe on the *unique* side while still paying it on the
//! *repeated* side, and a hash-map probe is not the cost that matters — the allocation is. Uniform
//! interning is also simpler to reason about and to test (this module's own interning proof does
//! not need to special-case token length).

use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::syntax::green::{GreenChild, GreenNode, GreenToken};
use crate::syntax::kind::SyntaxKind;

/// The identity `TreeBuilder`'s node-interning pool keys on: a node's kind plus, for each child,
/// whether it is a node or a token and that child's own already-canonical identity.
///
/// Built from already-interned children, which is what makes comparing *identity* here as
/// correct as comparing full structure would be — see `crate::syntax::green`'s module
/// documentation for why.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct InternKey {
    kind: SyntaxKind,
    children: Box<[ChildKey]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ChildKey {
    Node(usize),
    Token(usize),
}

impl ChildKey {
    fn of(child: &GreenChild) -> Self {
        match child {
            GreenChild::Node(node) => Self::Node(node.ptr_key()),
            GreenChild::Token(token) => Self::Token(token.ptr_key()),
        }
    }
}

/// One node under construction: its kind, and its children so far.
#[derive(Debug)]
struct Frame {
    kind: SyntaxKind,
    children: Vec<GreenChild>,
}

/// Builds a [`GreenNode`] tree from a flat sequence of `start_node`/`token`/`finish_node` events —
/// the event-sink API `crate::parser::parse` drives with real grammar productions.
///
/// # Unbalanced calls do not panic
///
/// `docs/CONVENTIONS.md` §1.4 and this crate's own no-panic contract apply to `TreeBuilder` too,
/// even though its only callers are this crate's own code (never arbitrary user input): a `token`
/// call with no node yet started, or a `finish` with unfinished nodes remaining, degrades rather
/// than panics — see each method's documentation for exactly what it does. Correct callers (the
/// only ones this crate ships) never observe the degraded behaviour.
#[derive(Debug)]
pub struct TreeBuilder {
    stack: Vec<Frame>,
    /// The most recently finished node with no enclosing frame to receive it — in a correctly
    /// balanced sequence of events, this is set exactly once, by the final `finish_node` that
    /// closes the outermost node, and is what `finish` returns.
    last_finished: Option<GreenNode>,
    node_pool: FxHashMap<InternKey, GreenNode>,
    token_pool: FxHashMap<Box<str>, Arc<str>>,
}

impl Default for TreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeBuilder {
    /// A fresh builder with an empty interning pool.
    #[must_use]
    pub fn new() -> Self {
        Self {
            stack: Vec::new(),
            last_finished: None,
            node_pool: FxHashMap::default(),
            token_pool: FxHashMap::default(),
        }
    }

    /// Begin a new node of `kind`. Every `start_node` must be matched by a later `finish_node`;
    /// nodes nest in call order, like braces.
    pub fn start_node(&mut self, kind: SyntaxKind) {
        self.stack.push(Frame {
            kind,
            children: Vec::new(),
        });
    }

    /// Append a leaf token of `kind` with exact source text `text` to the node currently under
    /// construction.
    ///
    /// If no node has been started yet, the token is silently dropped — see the type
    /// documentation's *Unbalanced calls* note. Every correct caller in this crate calls
    /// `start_node` before its first `token`.
    pub fn token(&mut self, kind: SyntaxKind, text: &str) {
        let interned = self.intern_text(text);
        let token = GreenToken::new_interned(kind, interned);
        self.push_child(GreenChild::Token(token));
    }

    /// Finish the node currently under construction, attaching it as a child of its enclosing
    /// node (or, if it was the outermost node, making it available to [`TreeBuilder::finish`]).
    ///
    /// A `finish_node` with no matching open node is silently ignored — see the type
    /// documentation's *Unbalanced calls* note.
    pub fn finish_node(&mut self) {
        let Some(frame) = self.stack.pop() else {
            return;
        };
        let node = self.intern_node(frame.kind, frame.children);
        self.push_child(GreenChild::Node(node));
    }

    /// Finish building and return the root [`GreenNode`].
    ///
    /// Any node left unfinished (a `start_node` with no matching `finish_node`) is closed
    /// automatically, outermost last, rather than panicking — a defect in the caller (this
    /// crate's own code) that this method survives instead of taking the whole analysis down
    /// with it. If `start_node` was never called at all, returns an empty
    /// [`SyntaxKind::SourceFile`] node, which is the only kind this crate can name without more
    /// context than `finish` has.
    #[must_use]
    pub fn finish(mut self) -> GreenNode {
        while self.stack.len() > 1 {
            self.finish_node();
        }
        if self.stack.len() == 1 {
            self.finish_node();
        }
        self.last_finished
            .take()
            .unwrap_or_else(|| GreenNode::new_interned(SyntaxKind::SourceFile, Box::new([])))
    }

    fn push_child(&mut self, child: GreenChild) {
        if let Some(frame) = self.stack.last_mut() {
            frame.children.push(child);
        } else if let GreenChild::Node(node) = child {
            // Nothing is open to receive this node: it must be the just-finished outermost node,
            // en route to `finish`'s return value. Token pushes with no open frame are dropped,
            // per the type documentation.
            self.last_finished = Some(node);
        }
    }

    fn intern_text(&mut self, text: &str) -> Arc<str> {
        if let Some(existing) = self.token_pool.get(text) {
            return Arc::clone(existing);
        }
        let interned: Arc<str> = Arc::from(text);
        self.token_pool
            .insert(Box::from(text), Arc::clone(&interned));
        interned
    }

    fn intern_node(&mut self, kind: SyntaxKind, children: Vec<GreenChild>) -> GreenNode {
        let key = InternKey {
            kind,
            children: children.iter().map(ChildKey::of).collect(),
        };
        if let Some(existing) = self.node_pool.get(&key) {
            return existing.clone();
        }
        let node = GreenNode::new_interned(kind, children.into_boxed_slice());
        self.node_pool.insert(key, node.clone());
        node
    }
}
