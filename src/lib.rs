//! Shared editorial Markdown parser, syntax highlighter, color table, and math
//! glyph layout for web and native renderers.
//!
//! No I/O, no async runtime, and no C build dependencies, so it builds cleanly
//! for desktop Linux/macOS, Android JNI, and lightweight launchers alike.
//!
//! Input is first disarmed ([`disarm`]), turned into shared `pieces`, and then
//! written as HTML (`html`) or built into a [`Document`] (`tree`). Standalone
//! `::widget[…]` lines become slots ([`claim_slots`], [`without_slots`]), and
//! long documents can be split into segments (`split`).

pub mod colors;
mod details;
pub mod disarm;
mod export_text;
pub mod highlight;
mod html;
#[cfg(feature = "math-layout")]
mod math;
mod mathml;
mod notes;
mod pieces;
mod plain;
mod slots;
mod split;
mod tokens;
mod tree;
#[cfg(feature = "typst-math")]
pub mod typst_math;

pub use colors::CODE_COLORS_JSON;
pub use export_text::{collapse_plain_text, markdown_to_plain_text};
pub use highlight::{highlight_lines_cached, try_cached_lines};
pub use html::{
    CodeButtons, CodeHighlightCache, HtmlOptions, ImageMode, MathEngine, RenderedAnswer, Segment,
    render_answer, render_markdown, render_markdown_cached, render_markdown_for_export,
    render_markdown_with, render_markdown_with_cached,
};
#[cfg(feature = "math-layout")]
pub use math::{EULER_MATH_FONT, MathItem, MathLayout, layout_math};
#[cfg(feature = "math")]
pub use math::{PathOp, glyph_outline};
pub use notes::ParseOptions;
pub use pieces::{CalloutKind, without_unfinished_slot};
pub use plain::plain_text;
pub use slots::{SlotClaims, claim_slots, without_slots};
pub use split::{BlockKind, OpenHeading};
pub use tree::{Alignment, Block, Document, Inline, ListItem, parse, parse_with};
