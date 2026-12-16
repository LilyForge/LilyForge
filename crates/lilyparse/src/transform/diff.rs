// SPDX-License-Identifier: MIT OR Apache-2.0

//! Unified diffs of a transformation's edits.
//!
//! Computed from the edits themselves, not by comparing texts line by line: which lines changed is
//! already known exactly, so there is nothing for a diff algorithm to rediscover, and a line that
//! happens to repeat elsewhere in a score is never mistaken for a moved one. The output is the
//! ordinary `git diff` shape with three lines of context, so a person reads it the way they read
//! every other diff and a tool can apply it with `patch`.

use std::fmt::Write as _;

use lilycore::text::TextEdit;

/// Lines of unchanged context around each change.
const CONTEXT: usize = 3;

#[derive(Debug, Clone, Copy)]
struct Block {
    old_first: usize,
    old_last: usize,
    new_first: usize,
    new_last: usize,
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(index, _)| index + 1))
        .collect()
}

fn line_of(starts: &[usize], offset: usize) -> usize {
    match starts.binary_search(&offset) {
        Ok(line) => line,
        Err(next) => next.saturating_sub(1),
    }
}

fn lines(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        out.pop();
    }
    out
}

/// The unified diff turning `original` into the result of `edits`, labelled with `path`.
/// `created` marks a document that does not exist yet. Returns an empty string for no edits.
#[must_use]
#[allow(clippy::too_many_lines)] // Blocks, then hunks: one pass whose state is the hunk being written.
pub fn unified_diff(path: &str, original: &str, edits: &[TextEdit], created: bool) -> String {
    let changed: Vec<&TextEdit> = edits
        .iter()
        .filter(|edit| !(edit.range.is_empty() && edit.new_text.is_empty()))
        .collect();
    if changed.is_empty() {
        return String::new();
    }
    let mut new_text = String::with_capacity(original.len());
    let mut position = 0usize;
    let mut new_spans = Vec::with_capacity(changed.len());
    for edit in &changed {
        let (start, end) = (edit.range.start().to_usize(), edit.range.end().to_usize());
        new_text.push_str(original.get(position..start).unwrap_or(""));
        let new_start = new_text.len();
        new_text.push_str(&edit.new_text);
        new_spans.push((new_start, new_text.len()));
        position = end;
    }
    new_text.push_str(original.get(position..).unwrap_or(""));

    let old_starts = line_starts(original);
    let new_starts = line_starts(&new_text);
    let old_lines = lines(original);
    let new_lines = lines(&new_text);

    let mut blocks: Vec<Block> = Vec::new();
    for (edit, (new_start, new_end)) in changed.iter().zip(new_spans) {
        let block = Block {
            old_first: line_of(&old_starts, edit.range.start().to_usize()),
            old_last: line_of(&old_starts, edit.range.end().to_usize()),
            new_first: line_of(&new_starts, new_start),
            new_last: line_of(&new_starts, new_end),
        };
        match blocks.last_mut() {
            Some(previous) if block.old_first <= previous.old_last => {
                previous.old_last = previous.old_last.max(block.old_last);
                previous.new_last = previous.new_last.max(block.new_last);
            }
            _ => blocks.push(block),
        }
    }

    let mut out = String::new();
    if created {
        let _ = writeln!(out, "--- /dev/null\n+++ b/{path}");
    } else {
        let _ = writeln!(out, "--- a/{path}\n+++ b/{path}");
    }

    let mut index = 0;
    while index < blocks.len() {
        let mut last = index;
        while last + 1 < blocks.len()
            && blocks[last + 1].old_first <= blocks[last].old_last + 1 + 2 * CONTEXT
        {
            last += 1;
        }
        let first_block = blocks[index];
        let last_block = blocks[last];
        let old_from = if created {
            0
        } else {
            first_block.old_first.saturating_sub(CONTEXT)
        };
        let old_to = if created {
            0
        } else {
            (last_block.old_last + CONTEXT).min(old_lines.len().saturating_sub(1))
        };
        let lead = first_block.old_first - old_from;
        let new_from = first_block.new_first.saturating_sub(lead);
        let trail = old_to.saturating_sub(last_block.old_last);
        let new_to = (last_block.new_last + trail).min(new_lines.len().saturating_sub(1));
        let old_count = if created || old_lines.is_empty() {
            0
        } else {
            old_to - old_from + 1
        };
        let new_count = if new_lines.is_empty() {
            0
        } else {
            new_to - new_from + 1
        };
        let _ = writeln!(
            out,
            "@@ -{},{} +{},{} @@",
            if old_count == 0 {
                old_from
            } else {
                old_from + 1
            },
            old_count,
            if new_count == 0 {
                new_from
            } else {
                new_from + 1
            },
            new_count
        );
        let mut cursor = old_from;
        for block in &blocks[index..=last] {
            if !created {
                for line in old_lines.iter().take(block.old_first).skip(cursor) {
                    let _ = writeln!(out, " {line}");
                }
                for line in old_lines
                    .iter()
                    .take(block.old_last + 1)
                    .skip(block.old_first)
                {
                    let _ = writeln!(out, "-{line}");
                }
            }
            for line in new_lines
                .iter()
                .take(block.new_last + 1)
                .skip(block.new_first)
            {
                let _ = writeln!(out, "+{line}");
            }
            cursor = block.old_last + 1;
        }
        if !created {
            for line in old_lines.iter().take(old_to + 1).skip(cursor) {
                let _ = writeln!(out, " {line}");
            }
        }
        index = last + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::fmt::Write as _;

    use lilycore::span::{TextRange, TextSize};

    use super::*;

    fn edit(start: u32, end: u32, text: &str) -> TextEdit {
        TextEdit::new(
            TextRange::new(TextSize::from(start), TextSize::from(end)).unwrap(),
            text,
        )
    }

    #[test]
    fn one_changed_line_has_three_lines_of_context_each_side() {
        let original = "a\nb\nc\nd\ne\nf\ng\nh\n";
        // `d` → `D`
        let diff = unified_diff("x.ly", original, &[edit(6, 7, "D")], false);
        assert_eq!(
            diff,
            "--- a/x.ly\n+++ b/x.ly\n@@ -1,7 +1,7 @@\n a\n b\n c\n-d\n+D\n e\n f\n g\n"
        );
    }

    #[test]
    fn two_distant_changes_are_two_hunks_and_near_ones_are_one() {
        let original = (0..20).fold(String::new(), |mut out, n| {
            let _ = writeln!(out, "l{n}");
            out
        });
        let at = |needle: &str| u32::try_from(original.find(needle).unwrap()).unwrap();
        let l2 = at("l2\n");
        let l15 = at("l15\n");
        let diff = unified_diff(
            "x.ly",
            &original,
            &[edit(l2, l2 + 2, "L2"), edit(l15, l15 + 3, "L15")],
            false,
        );
        assert_eq!(diff.matches("@@ -").count(), 2, "{diff}");
        let l4 = at("l4\n");
        let diff = unified_diff(
            "x.ly",
            &original,
            &[edit(l2, l2 + 2, "L2"), edit(l4, l4 + 2, "L4")],
            false,
        );
        assert_eq!(diff.matches("@@ -").count(), 1, "{diff}");
        assert!(diff.contains(" l3\n"), "{diff}");
    }

    #[test]
    fn an_inserted_line_and_a_created_file() {
        let original = "a\nb\n";
        let diff = unified_diff("x.ly", original, &[edit(2, 2, "new\n")], false);
        // The line the insertion lands on is shown as replaced: the diff stays exact and
        // applicable, if one line less economical than a text-comparing diff.
        assert_eq!(
            diff,
            "--- a/x.ly\n+++ b/x.ly\n@@ -1,2 +1,3 @@\n a\n-b\n+new\n+b\n"
        );
        let diff = unified_diff("new.ly", "", &[edit(0, 0, "x = { c }\n")], true);
        assert_eq!(
            diff,
            "--- /dev/null\n+++ b/new.ly\n@@ -0,0 +1,1 @@\n+x = { c }\n"
        );
    }

    #[test]
    fn no_edits_no_diff() {
        assert_eq!(unified_diff("x.ly", "a\n", &[], false), "");
    }
}
