// SPDX-License-Identifier: MIT OR Apache-2.0

//! The grob model — [`GrobNode`]/[`GrobTree`] with dual X/Y parentage and broken-spanner-aware
//! [`GrobTree::pieces`], and property snapshots classified against `groblens`'s own generated
//! [`DefaultGrobProperties`].

mod properties;
mod tree;

pub use properties::{classify, Classified, DefaultGrobProperties, PropertySnapshot};
pub use tree::{GrobNode, GrobTree};
