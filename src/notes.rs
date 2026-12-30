//! Note-oriented Markdown extensions (Obsidian-style):
//! - `[[target]]` / `[[target|alias]]` wikilinks and `![[target]]` embeds
//! - `==highlighted==` inline marks
//! - `#tag` / `#nested/tag` inline tags
//!
//! All extensions are opt-in through [`ParseOptions`] so standard [`crate::parse`]
//! remains strictly identical across CommonMark/GFM consumers.

use crate::disarm::{FenceState, find_closing_backticks, is_allowed_image_extension};
use crate::tree::{Block, Inline};

/// Controls optional note-syntax extensions and code highlighting during [`crate::parse_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseOptions {
    /// Keep non-URL local image targets in `Inline::Image { url: Some(path), .. }`.
    /// Consumers must still resolve paths only through an explicit allowlist.
    pub local_images: bool,
    /// Parse `==highlighted==` into [`Inline::Highlight`].
    pub highlights: bool,
    /// Parse `[[target|alias]]` wikilinks and `![[target]]` embeds.
    pub wikilinks: bool,
    /// Parse `#tag` / `#nested/tag` into [`Inline::Tag`].
    pub tags: bool,
    /// Syntax-highlight fenced code blocks during parsing.
    ///
    /// Set to `false` to skip `syntect` during parsing (leaving
    /// `Block::Code { lines, .. }` empty while preserving `lang` and `raw`) so
    /// callers can inspect [`crate::highlight::try_cached_lines`] or highlight
    /// asynchronously on a background thread.
    pub highlight_code: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            local_images: false,
            highlights: false,
            wikilinks: false,
            tags: false,
            highlight_code: true,
        }
    }
}

impl ParseOptions {
    /// Preset for local Markdown notes (Obsidian vaults and similar).
    pub const fn notes() -> Self {
        Self {
            local_images: true,
            highlights: true,
            wikilinks: true,
            tags: true,
            highlight_code: true,
        }
    }

    /// Enable or disable synchronous syntax highlighting of code blocks during parsing.
    pub const fn with_highlighting(mut self, enabled: bool) -> Self {
        self.highlight_code = enabled;
        self
    }
}

/// Rewrite `[[target|alias]]` and `![[target]]` outside fenced code blocks,
/// inline code spans, and math into CommonMark links/images so spaces and
/// underscores inside targets never trigger emphasis or break parsing.
pub(crate) fn preprocess_wikilinks(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut fence = FenceState::default();
    let mut in_math = false;
    for line in markdown.split_inclusive('\n') {
        if fence.step(line, in_math) {
            out.push_str(line);
            continue;
        }
        out.push_str(&rewrite_line_wikilinks(line, &mut in_math));
    }
    out
}

fn rewrite_line_wikilinks(line: &str, in_math: &mut bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        if *in_math {
            if let Some(end) = rest.find("$$") {
                out.push_str(&rest[..end + 2]);
                rest = &rest[end + 2..];
                *in_math = false;
            } else {
                out.push_str(rest);
                break;
            }
            continue;
        }
        let Some(pos) = rest.find(['`', '$', '\\', '!', '[']) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];

        if rest.starts_with('`') {
            let run = rest.len() - rest.trim_start_matches('`').len();
            let end = find_closing_backticks(&rest.as_bytes()[run..], run)
                .map(|c| run + c)
                .unwrap_or(run);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if rest.starts_with("$$") {
            if let Some(end) = rest[2..].find("$$") {
                out.push_str(&rest[..2 + end + 2]);
                rest = &rest[2 + end + 2..];
            } else {
                *in_math = true;
                out.push_str(rest);
                break;
            }
        } else if rest.starts_with('$') {
            if let Some(end) = rest[1..].find('$')
                && end > 0
                && !rest[1..].starts_with(char::is_whitespace)
            {
                out.push_str(&rest[..1 + end + 1]);
                rest = &rest[1 + end + 1..];
            } else {
                out.push('$');
                rest = &rest[1..];
            }
        } else if rest.starts_with('\\') && rest.len() > 1 {
            let ch = rest[1..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&rest[..1 + ch]);
            rest = &rest[1 + ch..];
        } else if let Some(after) = rest.strip_prefix("![[")
            && let Some(end) = find_wikilink_end(after)
        {
            let inner = &after[..end];
            let (target, alias) = split_target_alias(inner);
            let target = target.trim();
            if !target.is_empty() {
                if is_allowed_image_extension(target) {
                    let alt = alias
                        .filter(|a| !a.chars().all(|c| c.is_ascii_digit() || c == 'x'))
                        .unwrap_or(target);
                    out.push_str("![");
                    push_escaped_label(&mut out, alt);
                    out.push_str("](<");
                    out.push_str(target);
                    out.push_str(">)");
                } else {
                    let label = alias.unwrap_or(target);
                    out.push('[');
                    push_escaped_label(&mut out, label);
                    out.push_str("](<embed:");
                    out.push_str(target);
                    out.push_str(">)");
                }
                rest = &after[end + 2..];
                continue;
            }
            out.push_str("![[");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("[[")
            && let Some(end) = find_wikilink_end(after)
        {
            let inner = &after[..end];
            let (target, alias) = split_target_alias(inner);
            let target = target.trim();
            if !target.is_empty() {
                let label = alias.unwrap_or_else(|| {
                    target
                        .rsplit_once('/')
                        .map_or(target, |(_, name)| name)
                        .trim_start_matches('#')
                });
                let label = if label.is_empty() { target } else { label };
                out.push('[');
                push_escaped_label(&mut out, label);
                out.push_str("](<wikilink:");
                out.push_str(target);
                out.push_str(">)");
                rest = &after[end + 2..];
                continue;
            }
            out.push_str("[[");
            rest = after;
        } else {
            let ch = rest.chars().next().map_or(1, char::len_utf8);
            out.push_str(&rest[..ch]);
            rest = &rest[ch..];
        }
    }
    out
}

fn find_wikilink_end(s: &str) -> Option<usize> {
    let end = s.find("]]")?;
    let inner = &s[..end];
    if inner.contains('\n')
        || inner.contains('[')
        || inner.contains(']')
        || inner.contains('<')
        || inner.contains('>')
    {
        return None;
    }
    Some(end)
}

fn split_target_alias(inner: &str) -> (&str, Option<&str>) {
    match inner.split_once('|') {
        Some((target, alias)) => {
            let alias = alias.trim();
            (target, (!alias.is_empty()).then_some(alias))
        }
        None => (inner, None),
    }
}

fn push_escaped_label(out: &mut String, label: &str) {
    for ch in label.chars() {
        if matches!(ch, '\\' | '[' | ']' | '*' | '_' | '`' | '~' | '<' | '>') {
            out.push('\\');
        }
        out.push(ch);
    }
}

/// Apply `==highlight==` and `#tag` post-processing across parsed blocks.
pub(crate) fn postprocess_blocks(blocks: &mut [Block], options: ParseOptions) {
    if !options.highlights && !options.tags {
        return;
    }
    for block in blocks {
        match block {
            Block::Heading { content, .. } => {
                // Highlights are valid in headings; `#tag` is not parsed inside headings.
                if options.highlights {
                    *content = parse_highlights(std::mem::take(content));
                }
            }
            Block::Paragraph { content } => {
                postprocess_inlines(content, options, false);
            }
            Block::List { items, .. } => {
                for item in items {
                    postprocess_blocks(&mut item.blocks, options);
                }
            }
            Block::Quote { blocks }
            | Block::Callout { blocks, .. }
            | Block::Footnote { blocks, .. } => {
                postprocess_blocks(blocks, options);
            }
            Block::Details {
                summary, blocks, ..
            } => {
                postprocess_inlines(summary, options, false);
                postprocess_blocks(blocks, options);
            }
            Block::Table { header, rows, .. } => {
                for cell in header {
                    postprocess_inlines(cell, options, false);
                }
                for row in rows {
                    for cell in row {
                        postprocess_inlines(cell, options, false);
                    }
                }
            }
            Block::Rule | Block::Code { .. } | Block::Math { .. } | Block::WidgetSlot { .. } => {}
        }
    }
}

fn postprocess_inlines(inlines: &mut Vec<Inline>, options: ParseOptions, in_link: bool) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Strong { content }
            | Inline::Emphasis { content }
            | Inline::Strike { content }
            | Inline::Highlight { content } => postprocess_inlines(content, options, in_link),
            Inline::Link { content, .. } => postprocess_inlines(content, options, true),
            _ => {}
        }
    }
    if options.highlights {
        *inlines = parse_highlights(std::mem::take(inlines));
    }
    if options.tags && !in_link {
        *inlines = parse_tags(std::mem::take(inlines));
    }
}

enum HighlightPiece {
    Marker,
    Node(Inline),
}

/// Pair `==...==` delimiters across sibling `Inline` nodes (including spans
/// containing `Strong`, `Emphasis`, `Code`, etc.).
fn parse_highlights(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut pieces = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            Inline::Text { text } if text.contains("==") => {
                let mut rest = text.as_str();
                while let Some(pos) = rest.find("==") {
                    if pos > 0 {
                        pieces.push(HighlightPiece::Node(Inline::Text {
                            text: rest[..pos].to_string(),
                        }));
                    }
                    pieces.push(HighlightPiece::Marker);
                    rest = &rest[pos + 2..];
                }
                if !rest.is_empty() {
                    pieces.push(HighlightPiece::Node(Inline::Text {
                        text: rest.to_string(),
                    }));
                }
            }
            other => pieces.push(HighlightPiece::Node(other)),
        }
    }

    let mut slots: Vec<Option<HighlightPiece>> = pieces.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(slots.len());
    let mut i = 0;
    while i < slots.len() {
        match slots[i].take() {
            Some(HighlightPiece::Marker) => {
                // Find the next closing marker with non-empty content and non-whitespace edges.
                let close = ((i + 1)..slots.len()).find(|&j| {
                    matches!(slots[j], Some(HighlightPiece::Marker))
                        && j > i + 1
                        && !starts_with_whitespace(slots[i + 1].as_ref())
                        && !ends_with_whitespace(slots[j - 1].as_ref())
                });
                if let Some(close) = close {
                    let mut inner = Vec::with_capacity(close - i - 1);
                    for slot in &mut slots[i + 1..close] {
                        if let Some(HighlightPiece::Node(node)) = slot.take() {
                            inner.push(node);
                        }
                    }
                    slots[close] = None;
                    out.push(Inline::Highlight { content: inner });
                    i = close + 1;
                } else {
                    push_text(&mut out, "==");
                    i += 1;
                }
            }
            Some(HighlightPiece::Node(Inline::Text { text })) => {
                push_text(&mut out, &text);
                i += 1;
            }
            Some(HighlightPiece::Node(node)) => {
                out.push(node);
                i += 1;
            }
            None => i += 1,
        }
    }
    out
}

fn starts_with_whitespace(piece: Option<&HighlightPiece>) -> bool {
    matches!(
        piece,
        Some(HighlightPiece::Node(Inline::Text { text })) if text.starts_with(char::is_whitespace)
    )
}

fn ends_with_whitespace(piece: Option<&HighlightPiece>) -> bool {
    matches!(
        piece,
        Some(HighlightPiece::Node(Inline::Text { text })) if text.ends_with(char::is_whitespace)
    )
}

fn push_text(out: &mut Vec<Inline>, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(Inline::Text { text }) = out.last_mut() {
        text.push_str(s);
    } else {
        out.push(Inline::Text {
            text: s.to_string(),
        });
    }
}

/// Extract `#tag` / `#nested/tag` tokens from plain text nodes.
fn parse_tags(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            Inline::Highlight { content } => out.push(Inline::Highlight {
                content: parse_tags(content),
            }),
            Inline::Text { text } if text.contains('#') => {
                split_text_tags(&text, &mut out);
            }
            other => out.push(other),
        }
    }
    out
}

fn split_text_tags(text: &str, out: &mut Vec<Inline>) {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let preceded_by_boundary = i == 0
                || text[..i]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | ',' | ';'));
            if preceded_by_boundary && let Some(tag_end) = scan_tag_name(&text[i + 1..]) {
                if i > start {
                    push_text(out, &text[start..i]);
                }
                let name = &text[i + 1..i + 1 + tag_end];
                out.push(Inline::Tag {
                    name: name.to_string(),
                });
                i = i + 1 + tag_end;
                start = i;
                continue;
            }
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    if start < text.len() {
        push_text(out, &text[start..]);
    }
}

/// Length of an Obsidian tag name following `#`. Must contain at least one
/// non-digit letter/underscore, cannot start or end with `/`, and uses
/// alphanumeric, `_`, `-`, or `/` characters.
fn scan_tag_name(rest: &str) -> Option<usize> {
    let mut end = 0;
    let mut has_letter = false;
    let mut prev_slash = false;
    for (idx, ch) in rest.char_indices() {
        let valid = ch.is_alphanumeric() || matches!(ch, '_' | '-' | '/');
        if !valid {
            break;
        }
        if ch == '/' && (idx == 0 || prev_slash) {
            break;
        }
        if ch.is_alphabetic() || ch == '_' {
            has_letter = true;
        }
        prev_slash = ch == '/';
        end = idx + ch.len_utf8();
    }
    let trimmed = rest[..end].trim_end_matches('/');
    if trimmed.is_empty() || !has_letter {
        return None;
    }
    Some(trimmed.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{parse, parse_with};

    #[test]
    fn default_parse_leaves_note_syntax_untouched() {
        let md = "See [[Note_A]], ==mark==, #tag, and ![pic](/tmp/a.png).";
        let doc = parse(md);
        let Block::Paragraph { content } = &doc.blocks[0] else {
            panic!("{doc:?}");
        };
        assert!(
            !content
                .iter()
                .any(|i| matches!(i, Inline::Highlight { .. } | Inline::Tag { .. }))
        );
        assert!(
            content
                .iter()
                .any(|i| matches!(i, Inline::Image { url: None, .. }))
        );
    }

    #[test]
    fn notes_options_parse_wikilinks_embeds_highlights_tags_and_local_images() {
        let md = "\
See [[Folder/My_Note#Top]] and [[Other|Custom Alias]].

![[my_diagram_2026.png|400]] and ![[Embedded Note]].

This is ==very **important**== and `==not code==` and == unclosed.

Tagged #garden/spring and #todo_1, not #123 or `#code` or [link](#frag).";
        let doc = parse_with(md, ParseOptions::notes());
        assert_eq!(doc.blocks.len(), 4);

        // Paragraph 1: wikilinks
        let Block::Paragraph { content } = &doc.blocks[0] else {
            panic!("{doc:?}");
        };
        assert!(content.iter().any(|i| matches!(
            i,
            Inline::Link { url, content }
                if url == "wikilink:Folder/My_Note#Top"
                && matches!(&content[..], [Inline::Text { text }] if text == "My_Note#Top")
        )));
        assert!(content.iter().any(|i| matches!(
            i,
            Inline::Link { url, content }
                if url == "wikilink:Other"
                && matches!(&content[..], [Inline::Text { text }] if text == "Custom Alias")
        )));

        // Paragraph 2: image embed + note embed
        let Block::Paragraph { content } = &doc.blocks[1] else {
            panic!("{doc:?}");
        };
        assert!(content.iter().any(|i| matches!(
            i,
            Inline::Image { url: Some(u), alt }
                if u == "my_diagram_2026.png" && alt == "my_diagram_2026.png"
        )));
        assert!(content.iter().any(|i| matches!(
            i,
            Inline::Link { url, .. } if url == "embed:Embedded Note"
        )));

        // Paragraph 3: highlight with nested bold, code untouched, unclosed literal
        let Block::Paragraph { content } = &doc.blocks[2] else {
            panic!("{doc:?}");
        };
        assert!(content.iter().any(|i| matches!(
            i,
            Inline::Highlight { content }
                if matches!(
                    &content[..],
                    [Inline::Text { text }, Inline::Strong { .. }] if text == "very "
                )
        )));
        assert!(content.iter().any(|i| matches!(
            i,
            Inline::Code { text } if text == "==not code=="
        )));

        // Paragraph 4: tags parsed, #123 and `#code` and link ignored
        let Block::Paragraph { content } = &doc.blocks[3] else {
            panic!("{doc:?}");
        };
        let tags: Vec<&str> = content
            .iter()
            .filter_map(|i| match i {
                Inline::Tag { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(tags, ["garden/spring", "todo_1"]);
    }

    #[test]
    fn code_blocks_and_math_ignore_wikilinks() {
        let md = "```md\n[[keep]] ![[img.png]]\n```\n\n$a = [[1]]$";
        let doc = parse_with(md, ParseOptions::notes());
        let Block::Code { raw, .. } = &doc.blocks[0] else {
            panic!("{doc:?}");
        };
        assert_eq!(raw, "[[keep]] ![[img.png]]");
        let Block::Paragraph { content } = &doc.blocks[1] else {
            panic!("{doc:?}");
        };
        assert!(matches!(&content[..], [Inline::Math { tex }] if tex == "a = [[1]]"));
    }

    #[test]
    fn notes_without_highlighting_defers_code_blocks_without_loading_syntect() {
        assert!(ParseOptions::default().highlight_code);
        assert!(ParseOptions::notes().highlight_code);
        let opts = ParseOptions::notes().with_highlighting(false);
        assert!(!opts.highlight_code);
        assert!(opts.local_images && opts.highlights && opts.wikilinks && opts.tags);

        let md = "See [[Note]] ==now==.\n\n```rust\nfn greet(name: &str) {\n    println!(\"hi {name}\");\n}\n```\n";

        const CHILD: &str = "MR_TEST_DEFERRED_HIGHLIGHT";
        if std::env::var_os(CHILD).is_some() {
            assert!(!crate::highlight::is_syntax_set_initialized());
            let doc = parse_with(md, opts);
            assert!(
                !crate::highlight::is_syntax_set_initialized(),
                "parse_with(..., with_highlighting(false)) must not initialize SYNTAX_SET"
            );
            let Block::Code { lang, raw, lines } = &doc.blocks[1] else {
                panic!("{doc:?}");
            };
            assert_eq!(lang, "rust");
            assert_eq!(
                raw,
                "fn greet(name: &str) {\n    println!(\"hi {name}\");\n}"
            );
            assert!(lines.is_empty());
            assert!(crate::highlight::try_cached_lines(raw, lang).is_none());
            for plain_lang in ["", "text", "txt", "plain"] {
                assert!(crate::highlight::try_cached_lines("a\nb", plain_lang).is_some());
            }
            assert!(
                !crate::highlight::is_syntax_set_initialized(),
                "try_cached_lines must not initialize SYNTAX_SET"
            );
            return;
        }

        let doc = parse_with(md, opts);
        let Block::Code { lang, raw, lines } = &doc.blocks[1] else {
            panic!("{doc:?}");
        };
        assert_eq!(lang, "rust");
        assert_eq!(
            raw,
            "fn greet(name: &str) {\n    println!(\"hi {name}\");\n}"
        );
        assert!(lines.is_empty());

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "notes::tests::notes_without_highlighting_defers_code_blocks_without_loading_syntect",
                "--exact",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
    }
}
