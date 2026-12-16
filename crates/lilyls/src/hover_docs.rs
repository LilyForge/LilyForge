// SPDX-License-Identifier: MIT OR Apache-2.0

//! Render the Texinfo subset in extracted builtin descriptions as portable LSP Markdown.
//! Unknown braced commands retain their text; this is not a manual or HTML renderer.

use std::fmt::Write as _;

pub(crate) fn markdown(source: &str) -> String {
    let mut result = String::new();
    let mut example = false;
    // A braced command may be wrapped across source lines; hold them until it closes.
    let mut pending = String::new();
    for line in source.lines() {
        if !example {
            // Texinfo comments are not part of the text.
            if line.trim() == "@c" || line.trim_start().starts_with("@c ") {
                continue;
            }
            if open_commands(&pending) > 0 || open_commands(line) > 0 {
                if !pending.is_empty() {
                    pending.push(' ');
                }
                pending.push_str(line);
                if open_commands(&pending) > 0 {
                    continue;
                }
            }
        }
        let joined = std::mem::take(&mut pending);
        let line = if joined.is_empty() { line } else { &joined };
        match line.trim() {
            "@example" | "@smallexample" | "@verbatim" => {
                example = true;
                result.push_str("\n```lilypond\n");
            }
            "@end example" | "@end smallexample" | "@end verbatim" => {
                example = false;
                result.push_str("```\n\n");
            }
            "@itemize" | "@itemize @bullet" | "@enumerate" | "@end itemize" | "@end enumerate"
            | "@indentedblock" | "@end indentedblock" => {
                result.push('\n');
            }
            _ if example => {
                result.push_str(&inline(line, false, 0));
                result.push('\n');
            }
            _ => {
                if let Some(item) = line.trim_start().strip_prefix("@item ") {
                    result.push_str("- ");
                    result.push_str(&inline(item, true, 0));
                } else {
                    result.push_str(&inline(line, true, 0));
                }
                result.push('\n');
            }
        }
    }
    if !pending.is_empty() {
        result.push_str(&inline(&pending, true, 0));
        result.push('\n');
    }
    if example {
        result.push_str("```\n");
    }
    result.trim().to_owned()
}

/// How many `@name{` groups `text` opens without closing. A bare `{` is ordinary text.
fn open_commands(text: &str) -> usize {
    let mut chars = text.chars();
    let mut depth = 0_usize;
    let mut in_command = false;
    while let Some(ch) = chars.next() {
        match ch {
            '@' => {
                let mut rest = chars.clone();
                if matches!(rest.next(), Some('@' | '{' | '}')) {
                    chars = rest;
                } else {
                    in_command = true;
                    continue;
                }
            }
            '{' if in_command || depth > 0 => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if in_command && ch.is_ascii_alphabetic() => continue,
            _ => {}
        }
        in_command = false;
    }
    depth
}

fn inline(source: &str, styled: bool, depth: usize) -> String {
    if depth > 32 {
        return source.to_owned();
    }
    let mut out = String::new();
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '@' {
            out.push(ch);
            continue;
        }
        if let Some(escaped @ ('@' | '{' | '}')) = chars.peek().copied() {
            chars.next();
            out.push(escaped);
            continue;
        }
        // `@:` only tunes TeX's spacing after a period.
        if chars.peek() == Some(&':') {
            chars.next();
            continue;
        }
        let mut command = String::new();
        while chars.peek().is_some_and(char::is_ascii_alphabetic) {
            if let Some(ch) = chars.next() {
                command.push(ch);
            }
        }
        if chars.peek() != Some(&'{') {
            out.push('@');
            out.push_str(&command);
            continue;
        }
        chars.next();
        let mut body = String::new();
        let mut nesting = 1;
        while let Some(ch) = chars.next() {
            // Escaped braces are literal content, not a nested Texinfo group.
            if ch == '@' && chars.peek().is_some_and(|ch| matches!(ch, '@' | '{' | '}')) {
                body.push(ch);
                if let Some(escaped) = chars.next() {
                    body.push(escaped);
                }
                continue;
            }
            match ch {
                '{' => nesting += 1,
                '}' => nesting -= 1,
                _ => {}
            }
            if nesting == 0 {
                break;
            }
            body.push(ch);
        }
        let code = matches!(
            command.as_str(),
            "code" | "samp" | "file" | "command" | "option" | "env" | "kbd" | "key"
        );
        let content = inline(&body, styled && !code, depth + 1);
        match command.as_str() {
            "dots" | "ldots" => out.push('…'),
            "bullet" => out.push('•'),
            "arrow" => out.push('→'),
            "tie" => out.push(' '),
            "var" | "emph" | "i" if styled => {
                let _ = write!(out, "*{content}*");
            }
            "strong" | "b" if styled => {
                let _ = write!(out, "**{content}**");
            }
            _ if code && styled => {
                // A delimiter longer than any run in the content keeps Scheme backticks literal.
                let width = content
                    .split(|ch| ch != '`')
                    .map(str::len)
                    .max()
                    .unwrap_or(0)
                    + 1;
                let fence = "`".repeat(width);
                let _ = write!(out, "{fence} {content} {fence}");
            }
            _ => out.push_str(&content),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::markdown;

    #[test]
    fn variables_and_nested_code_are_readable() {
        assert_eq!(
            markdown("Make @var{music} relative to @var{pitch}."),
            "Make *music* relative to *pitch*."
        );
        assert_eq!(
            markdown("Use @code{(foo @var{bar})}."),
            "Use ` (foo bar) `."
        );
    }

    #[test]
    fn braces_unicode_and_unknown_wrappers_preserve_the_text() {
        assert_eq!(
            markdown("@strong{Café @emph{dolce}} @@ @{x@} @unknown{kept}"),
            "**Café *dolce*** @ {x} kept"
        );
    }

    #[test]
    fn code_with_backticks_uses_a_safe_delimiter() {
        assert_eq!(markdown("@code{`(a b)}"), "`` `(a b) ``");
    }

    #[test]
    fn examples_and_lists_remain_structured() {
        assert_eq!(markdown("@example\n\\relative c' { c4 }\n@end example\n@itemize @bullet\n@item First\n@item Second\n@end itemize"), "```lilypond\n\\relative c' { c4 }\n```\n\n\n- First\n- Second");
    }

    #[test]
    fn wrapped_groups_comments_and_spacing_commands_are_resolved() {
        assert_eq!(
            markdown("approx.@: 1 @arrow{} (@samp{pos\nsymm}).\n@c TODO\nEnd."),
            "approx. 1 → (` pos symm `).\nEnd."
        );
        assert_eq!(
            markdown("@indentedblock\n@code{a}\n@end indentedblock"),
            "` a `"
        );
    }

    #[test]
    fn empty_or_incomplete_documentation_is_safe() {
        assert_eq!(markdown(""), "");
        assert_eq!(markdown("@var{unfinished"), "*unfinished*");
        assert_eq!(markdown("@example\nc4"), "```lilypond\nc4\n```");
    }
}
