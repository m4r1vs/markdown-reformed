//! Native GTK4 editorial Markdown renderer backed by [`markdown_reformed`].
//!
//! Renders parsed [`Block`]s into GTK4 widgets with Reforma 1969 OpenType
//! typography, EN/DE soft-hyphenated justified prose, Flexoki syntax-highlighted
//! code blocks, GPU vector Euler Math via `skrifa` + `gsk::PathBuilder`,
//! callouts, interactive `<details>`, aligned tables, task lists, footnotes,
//! clickable links, smartcase Find highlighting, and pluggable host hooks.

pub mod css;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gtk4::{gdk, glib, graphene, gsk, pango, prelude::*, subclass::prelude::*};
use hypher::{Lang, hyphenate};
use markdown_reformed::{
    Alignment, Block, CalloutKind, Inline, ListItem, MathItem, MathLayout, ParseOptions, PathOp,
    colors as code_colors, glyph_outline, highlight::TokenRun, layout_math, parse_with,
};

pub use css::base_css;

/// Semantic colors passed from the host theme (Material 3 / Flexoki).
#[derive(Debug, Clone)]
pub struct Palette {
    pub dark: bool,
    pub primary: String,
    pub on_surface: String,
    pub on_surface_variant: String,
    pub error: String,
    pub find_fg: String,
    pub find_bg: String,
    pub find_active_fg: String,
    pub find_active_bg: String,
}

impl Default for Palette {
    fn default() -> Self {
        Self::light()
    }
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            primary: "#66800B".into(),
            on_surface: "#100F0F".into(),
            on_surface_variant: "#575653".into(),
            error: "#AF3029".into(),
            find_fg: "#100F0F".into(),
            find_bg: "#F6E2A0".into(),
            find_active_fg: "#FFFCF0".into(),
            find_active_bg: "#BC5215".into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            primary: "#879A39".into(),
            on_surface: "#CECDC3".into(),
            on_surface_variant: "#878580".into(),
            error: "#D14D41".into(),
            find_fg: "#100F0F".into(),
            find_bg: "#D0A215".into(),
            find_active_fg: "#100F0F".into(),
            find_active_bg: "#DA702C".into(),
        }
    }
}

/// Options controlling a GTK4 Markdown render pass.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Base `rem` unit in pixels (`16.0` for wide reading columns, `13.6` for split panes).
    pub base_rem: f32,
    /// Available horizontal width in pixels (used for sizing embedded images).
    pub max_width: i32,
    /// Maximum height in pixels for standalone embedded images.
    pub max_image_height: f64,
    /// Justify top-level paragraphs with EN/DE soft hyphenation.
    pub justify: bool,
    /// Style the opening letter of the first prose paragraph as an editorial Drop Cap.
    pub drop_cap: bool,
    /// Allow text selection on rendered labels and code blocks.
    pub selectable: bool,
    /// Show the code-block toolbar (language header + Copy/Run buttons).
    pub code_toolbar: bool,
    /// Show `▶ Run` button for runnable shell/Python code blocks when `on_run_code` is set.
    pub code_runnable: bool,
    /// Optional Find-in-page query string (smartcase when `find_case_sensitive` is false).
    pub find_query: Option<String>,
    /// Optional 0-based global match index to emphasize as the active Find match.
    pub active_find_match: Option<usize>,
    /// Obsidian-style extensions (`ParseOptions::notes()` vs default).
    pub parse_options: ParseOptions,
    /// Host theme colors.
    pub palette: Palette,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            base_rem: 16.0,
            max_width: 720,
            max_image_height: 440.0,
            justify: true,
            drop_cap: false,
            selectable: true,
            code_toolbar: true,
            code_runnable: false,
            find_query: None,
            active_find_match: None,
            parse_options: ParseOptions::default(),
            palette: Palette::light(),
        }
    }
}

/// Link click callback.
pub type UrlCallback = Rc<dyn Fn(&str)>;
/// Copy-code callback receiving raw code text.
pub type CopyCallback = Rc<dyn Fn(&str)>;
/// Run-code callback receiving `(code_index, lang, raw_code, output_container)`.
pub type RunCodeCallback = Rc<dyn Fn(usize, &str, &str, &gtk4::Box)>;
/// Footnote reference click callback receiving footnote label.
pub type FootnoteCallback = Rc<dyn Fn(&str)>;
/// Optional inline action widget attached next to a link inside a list item
/// (e.g., "Send to reMarkable" under reading-list headings).
pub type LinkActionCallback = Rc<dyn Fn(&str, &[String]) -> Option<gtk4::Widget>>;
/// Image resolver callback receiving `(url, remote, container)`. Returns `true`
/// if it populated `container` (synchronously or asynchronously); returns `false`
/// to render the default disarmed/fallback chip.
pub type ImageResolverCallback = Rc<dyn Fn(&str, bool, &gtk4::Box) -> bool>;

/// Host integration hooks for interactive GTK4 Markdown views.
#[derive(Clone, Default)]
pub struct RenderHooks {
    pub on_open_url: Option<UrlCallback>,
    pub on_copy_code: Option<CopyCallback>,
    pub on_run_code: Option<RunCodeCallback>,
    pub on_footnote: Option<FootnoteCallback>,
    pub on_link_action: Option<LinkActionCallback>,
    pub resolve_image: Option<ImageResolverCallback>,
    /// Preserves `<details>` open state across streaming re-renders, keyed by details index.
    pub details_state: Rc<RefCell<HashMap<usize, bool>>>,
}

/// One Find-in-page match produced during rendering.
#[derive(Clone)]
pub struct FindMatch {
    pub widget: gtk4::Widget,
    pub index: usize,
}

/// Metadata collected across one or more [`render_block_slice`] calls for a document/turn.
#[derive(Default)]
pub struct RenderSession {
    pub code_index: usize,
    pub details_index: usize,
    pub find_count: usize,
    pub applied_drop_cap: bool,
    pub headings: Vec<(u8, String)>,
    pub find_matches: Vec<FindMatch>,
    pub footnote_targets: HashMap<String, gtk4::Widget>,
    pub code_outputs: HashMap<usize, gtk4::Box>,
    pub selectable_labels: Vec<gtk4::Label>,
}

impl RenderSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the currently selected text across any rendered selectable label, if any.
    pub fn selected_text(&self) -> Option<String> {
        for label in &self.selectable_labels {
            if let Some((start, end)) = label.selection_bounds() {
                let text = label.text();
                let chars: Vec<char> = text.chars().collect();
                let s = (start.min(end).max(0) as usize).min(chars.len());
                let e = (start.max(end).max(0) as usize).min(chars.len());
                if s < e {
                    let picked: String = chars[s..e]
                        .iter()
                        .copied()
                        .filter(|&c| c != '\u{00AD}' && c != '\u{FFFC}' && c != '\u{2009}')
                        .collect();
                    if !picked.trim().is_empty() {
                        return Some(picked);
                    }
                }
            }
        }
        None
    }

    fn heading_titles(&self) -> Vec<String> {
        self.headings.iter().map(|(_, t)| t.clone()).collect()
    }

    fn push_heading(&mut self, level: u8, title: String) {
        while self.headings.last().is_some_and(|(l, _)| *l >= level) {
            self.headings.pop();
        }
        self.headings.push((level, title));
    }
}

/// Parse `source` and render all blocks into `container`.
pub fn render_markdown(
    container: &gtk4::Box,
    source: &str,
    options: &RenderOptions,
    hooks: &RenderHooks,
) -> RenderSession {
    let doc = parse_with(source, options.parse_options);
    let mut session = RenderSession::new();
    render_block_slice(container, &doc.blocks, source, options, hooks, &mut session);
    session
}

/// Render a slice of parsed [`Block`]s into `container`, advancing `session` so
/// code indices, `<details>` persistence, Find matches, headings, and footnotes
/// stay continuous across interleaved widget slots.
pub fn render_block_slice(
    container: &gtk4::Box,
    blocks: &[Block],
    lang_hint_source: &str,
    options: &RenderOptions,
    hooks: &RenderHooks,
    session: &mut RenderSession,
) {
    let lang = detect_lang(lang_hint_source);
    let renderer = BlockRenderer {
        opts: options,
        hooks,
        lang,
    };
    for block in blocks {
        if let Some(widget) = renderer.render_block(block, options.justify, false, 0, session) {
            container.append(&widget);
        }
    }
}

/// Pre-warm the syntax highlighter on a background thread.
pub fn warm_up() {
    std::thread::spawn(markdown_reformed::highlight::warm_up);
}

fn is_runnable_lang(lang: &str) -> bool {
    matches!(lang, "sh" | "bash" | "zsh" | "shell" | "python" | "py")
}

// ---- Sizing helpers

#[derive(Clone, Copy)]
struct Metrics {
    rem: f32,
}

impl Metrics {
    fn new(rem: f32) -> Self {
        Self { rem }
    }
    fn prose(&self) -> f32 {
        self.rem * 1.25
    }
    fn code(&self) -> f32 {
        self.rem * 0.92
    }
    fn heading(&self, level: u8) -> f32 {
        self.rem
            * match level {
                1 => 2.0,
                2 => 1.56,
                3 => 1.3,
                4 => 1.15,
                _ => 1.05,
            }
    }
    fn callout_body(&self) -> f32 {
        self.rem * 1.12
    }
    fn table_cell(&self) -> f32 {
        self.rem * 1.03
    }
    fn display_math(&self) -> f32 {
        self.rem * 1.26
    }
}

// ---- Pre-rendered GPU vector math

#[derive(Clone)]
struct BuiltMath {
    path: gsk::Path,
    rules: Vec<graphene::Rect>,
    width: f32,
    ascent: f32,
    descent: f32,
}

impl BuiltMath {
    fn build(layout: &MathLayout, px: f32) -> Self {
        let builder = gsk::PathBuilder::new();
        let mut rules = Vec::new();
        for item in &layout.items {
            match *item {
                MathItem::Glyph { id, x, y, size } => {
                    if let Some(ops) = glyph_outline(id, size * px) {
                        let (ox, oy) = (x * px, y * px);
                        for op in ops {
                            match op {
                                PathOp::MoveTo(px0, py0) => builder.move_to(ox + px0, oy + py0),
                                PathOp::LineTo(px0, py0) => builder.line_to(ox + px0, oy + py0),
                                PathOp::QuadTo(cx, cy, px0, py0) => {
                                    builder.quad_to(ox + cx, oy + cy, ox + px0, oy + py0)
                                }
                                PathOp::CurveTo(cx0, cy0, cx1, cy1, px0, py0) => builder.cubic_to(
                                    ox + cx0,
                                    oy + cy0,
                                    ox + cx1,
                                    oy + cy1,
                                    ox + px0,
                                    oy + py0,
                                ),
                                PathOp::Close => builder.close(),
                            }
                        }
                    }
                }
                MathItem::Rule {
                    x,
                    y,
                    width,
                    height,
                } => {
                    rules.push(graphene::Rect::new(
                        x * px,
                        y * px,
                        (width * px).max(0.75),
                        (height * px).max(0.75),
                    ));
                }
            }
        }
        Self {
            path: builder.to_path(),
            rules,
            width: layout.width * px,
            ascent: layout.ascent * px,
            descent: layout.descent * px,
        }
    }

    fn draw(&self, snapshot: &gtk4::Snapshot, fg: &gdk::RGBA) {
        snapshot.append_fill(&self.path, gsk::FillRule::Winding, fg);
        for rule in &self.rules {
            snapshot.append_color(fg, rule);
        }
    }
}

mod math_imp {
    use super::*;

    #[derive(Default)]
    pub struct MathWidget {
        pub(super) built: RefCell<Option<BuiltMath>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MathWidget {
        const NAME: &'static str = "MarkdownReformedMathWidget";
        type Type = super::MathWidget;
        type ParentType = gtk4::Widget;
        fn class_init(class: &mut Self::Class) {
            class.set_css_name("mathview");
        }
    }

    impl ObjectImpl for MathWidget {}

    impl WidgetImpl for MathWidget {
        fn measure(&self, orientation: gtk4::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let Some(built) = self.built.borrow().clone() else {
                return (0, 0, -1, -1);
            };
            let (size, baseline) = match orientation {
                gtk4::Orientation::Horizontal => (built.width.ceil() as i32 + 4, -1),
                _ => (
                    (built.ascent + built.descent).ceil() as i32 + 4,
                    built.ascent.ceil() as i32 + 2,
                ),
            };
            (size.max(1), size.max(1), baseline, baseline)
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let Some(built) = self.built.borrow().clone() else {
                return;
            };
            let widget = self.obj();
            let fg = widget.color();
            let x = ((widget.width() as f32 - built.width) / 2.0).max(2.0);
            let y = built.ascent + 2.0;
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x, y));
            built.draw(snapshot, &fg);
            snapshot.restore();
        }
    }
}

glib::wrapper! {
    pub struct MathWidget(ObjectSubclass<math_imp::MathWidget>)
        @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl MathWidget {
    fn new(built: BuiltMath) -> Self {
        let w: Self = glib::Object::new();
        *w.imp().built.borrow_mut() = Some(built);
        w.set_halign(gtk4::Align::Center);
        w
    }
}

// ---- Inline rich text with embedded GPU vector math and clickable links

#[derive(Clone)]
struct InlineMathSlot {
    byte_index: usize,
    built: BuiltMath,
    struck: bool,
    fg: Option<gdk::RGBA>,
}

#[derive(Clone)]
enum LinkTarget {
    Url(String),
    Footnote(String),
}

#[derive(Clone)]
struct LinkSpan {
    range: Range<usize>,
    target: LinkTarget,
}

mod rich_imp {
    use super::*;

    #[derive(Default)]
    pub struct RichLine {
        pub label: RefCell<Option<gtk4::Label>>,
        pub(super) slots: RefCell<Vec<InlineMathSlot>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RichLine {
        const NAME: &'static str = "MarkdownReformedRichLine";
        type Type = super::RichLine;
        type ParentType = gtk4::Box;
    }

    impl ObjectImpl for RichLine {}
    impl BoxImpl for RichLine {}

    impl WidgetImpl for RichLine {
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            self.parent_snapshot(snapshot);
            let slots = self.slots.borrow();
            if slots.is_empty() {
                return;
            }
            let Some(label) = self.label.borrow().clone() else {
                return;
            };
            let layout = label.layout();
            let origin = label
                .compute_point(&*self.obj(), &graphene::Point::zero())
                .unwrap_or_default();
            let (ox, oy) = label.layout_offsets();
            let (dx, dy) = (origin.x() + ox as f32, origin.y() + oy as f32);
            let scale = pango::SCALE as f32;
            let default_fg = label.color();

            let mut lines = Vec::new();
            let mut iter = layout.iter();
            loop {
                if let Some(line) = iter.line_readonly() {
                    let start = line.start_index() as usize;
                    let end = start + line.length() as usize;
                    lines.push((start, end, iter.baseline() as f32 / scale));
                }
                if !iter.next_line() {
                    break;
                }
            }

            for slot in slots.iter() {
                let pos = layout.index_to_pos(slot.byte_index as i32);
                let x = pos.x() as f32 / scale + 1.5;
                let baseline = lines
                    .iter()
                    .find(|(s, e, _)| slot.byte_index >= *s && slot.byte_index < *e)
                    .map(|(_, _, b)| *b)
                    .unwrap_or_else(|| pos.y() as f32 / scale + slot.built.ascent);
                let fg = slot.fg.unwrap_or(default_fg);
                snapshot.save();
                snapshot.translate(&graphene::Point::new(dx + x, dy + baseline));
                slot.built.draw(snapshot, &fg);
                if slot.struck {
                    let y = -slot.built.ascent * 0.35;
                    let thick = (slot.built.ascent * 0.09).max(1.0);
                    snapshot
                        .append_color(&fg, &graphene::Rect::new(0.0, y, slot.built.width, thick));
                }
                snapshot.restore();
            }
        }
    }
}

glib::wrapper! {
    pub struct RichLine(ObjectSubclass<rich_imp::RichLine>)
        @extends gtk4::Box, gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Orientable;
}

impl RichLine {
    fn new(label: gtk4::Label, slots: Vec<InlineMathSlot>) -> Self {
        let w: Self = glib::Object::builder()
            .property("orientation", gtk4::Orientation::Vertical)
            .build();
        w.append(&label);
        *w.imp().label.borrow_mut() = Some(label);
        *w.imp().slots.borrow_mut() = slots;
        w
    }
}

// ---- Height-for-width table container
// A `ScrolledWindow` that may scroll sideways measures its child's height without a width, and a
// `Grid` then answers for its narrowest columns: many times the height that it is drawn with.

mod table_imp {
    use super::*;

    #[derive(Default)]
    pub struct TableFrame {
        pub(super) scroll: RefCell<Option<gtk4::ScrolledWindow>>,
        pub(super) grid: RefCell<Option<gtk4::Grid>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TableFrame {
        const NAME: &'static str = "MarkdownReformedTableFrame";
        type Type = super::TableFrame;
        type ParentType = gtk4::Widget;
        fn class_init(class: &mut Self::Class) {
            class.set_css_name("box");
        }
    }

    impl ObjectImpl for TableFrame {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for TableFrame {
        fn request_mode(&self) -> gtk4::SizeRequestMode {
            gtk4::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk4::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (Some(scroll), Some(grid)) =
                (self.scroll.borrow().clone(), self.grid.borrow().clone())
            else {
                return (0, 0, -1, -1);
            };
            let (scroll_min, scroll_nat, _, _) = scroll.measure(orientation, -1);
            if orientation == gtk4::Orientation::Horizontal {
                return (scroll_min, scroll_nat, -1, -1);
            }
            // As the viewport allocates it: the given width, or its minimum and then it scrolls
            let (grid_min, grid_nat, _, _) = grid.measure(gtk4::Orientation::Horizontal, -1);
            let width = if for_size < 0 {
                grid_nat
            } else {
                for_size.max(grid_min)
            };
            let height = grid.measure(orientation, width).1.max(scroll_min);
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(scroll) = self.scroll.borrow().as_ref() {
                scroll.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    /// The frame of a table: as tall as the rows of its grid at the width that it gets, and
    /// scrolling sideways where the grid needs more. Carries the class `md-table-scroll`. Rows can
    /// still be attached to the grid later.
    pub struct TableFrame(ObjectSubclass<table_imp::TableFrame>)
        @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl TableFrame {
    pub fn new(grid: &gtk4::Grid) -> Self {
        // Not `External`, which takes the wheel from the page while the pointer is on the table
        let scroll = gtk4::ScrolledWindow::builder()
            .child(grid)
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .focusable(false)
            .build();
        let w: Self = glib::Object::new();
        w.set_css_classes(&["md-table-scroll"]);
        w.set_overflow(gtk4::Overflow::Hidden);
        w.set_hexpand(true);
        scroll.set_parent(&w);
        *w.imp().scroll.borrow_mut() = Some(scroll);
        *w.imp().grid.borrow_mut() = Some(grid.clone());
        w
    }
}

// ---- Color & Find helpers

fn parse_hex(hex: &str) -> (u16, u16, u16) {
    let h = hex.trim().trim_start_matches('#');
    if h.len() >= 6 {
        let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(128);
        let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(128);
        let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(128);
        return (u16::from(r) * 257, u16::from(g) * 257, u16::from(b) * 257);
    }
    (0x8080, 0x8080, 0x8080)
}

fn parse_rgba(hex: &str) -> gdk::RGBA {
    gdk::RGBA::parse(hex).unwrap_or_else(|_| gdk::RGBA::new(0.5, 0.5, 0.5, 1.0))
}

fn insert_attr(list: &pango::AttrList, mut attr: pango::Attribute, start: usize, end: usize) {
    if start >= end {
        return;
    }
    attr.set_start_index(start as u32);
    attr.set_end_index(end as u32);
    list.insert(attr);
}

/// Smartcase substring finder: case-insensitive unless `query` contains uppercase letters.
pub fn find_next_match(haystack: &str, query: &str) -> Option<(usize, usize)> {
    if query.is_empty() {
        return None;
    }
    let case_sensitive = query.chars().any(|c| c.is_uppercase());
    if case_sensitive {
        let at = haystack.find(query)?;
        return Some((at, at + query.len()));
    }
    let q_lower: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if q_lower.is_empty() {
        return None;
    }
    let h_chars: Vec<(usize, char)> = haystack.char_indices().collect();
    for start_idx in 0..h_chars.len() {
        let mut qi = 0usize;
        let mut hi = start_idx;
        let mut end_byte = h_chars[start_idx].0;
        let mut matched = true;
        while qi < q_lower.len() {
            if hi >= h_chars.len() {
                matched = false;
                break;
            }
            let (b_idx, ch) = h_chars[hi];
            let mut ch_lower = ch.to_lowercase();
            let mut all_ok = true;
            for lc in ch_lower.by_ref() {
                if qi >= q_lower.len() || q_lower[qi] != lc {
                    all_ok = false;
                    break;
                }
                qi += 1;
            }
            if !all_ok {
                matched = false;
                break;
            }
            end_byte = b_idx + ch.len_utf8();
            hi += 1;
        }
        if matched && qi == q_lower.len() {
            return Some((h_chars[start_idx].0, end_byte));
        }
    }
    None
}

// ---- Language detection and soft-hyphenation (EN + DE)

pub fn detect_lang(text: &str) -> Lang {
    let (mut de, mut en) = (0i32, 0i32);
    for ch in text.chars() {
        if matches!(ch, 'ä' | 'ö' | 'ü' | 'Ä' | 'Ö' | 'Ü' | 'ß') {
            de += 2;
        }
    }
    for word in text.split(|c: char| !c.is_alphabetic()).take(400) {
        match word.to_ascii_lowercase().as_str() {
            "und" | "der" | "die" | "das" | "nicht" | "mit" | "ein" | "eine" | "ist" | "auf"
            | "auch" | "sich" | "werden" | "oder" => de += 1,
            "the" | "and" | "that" | "with" | "from" | "this" | "have" | "which" | "there"
            | "their" | "would" | "about" => en += 1,
            _ => {}
        }
    }
    if de > en { Lang::German } else { Lang::English }
}

fn hyphenate_piece(piece: &str, lang: Lang, out: &mut String) {
    let mut start = 0usize;
    let mut in_word = false;
    for (idx, ch) in piece.char_indices() {
        let alpha = ch.is_alphabetic();
        if alpha && !in_word {
            out.push_str(&piece[start..idx]);
            start = idx;
            in_word = true;
        } else if !alpha && in_word {
            push_hyphenated_word(&piece[start..idx], lang, out);
            start = idx;
            in_word = false;
        }
    }
    if in_word {
        push_hyphenated_word(&piece[start..], lang, out);
    } else {
        out.push_str(&piece[start..]);
    }
}

fn push_hyphenated_word(word: &str, lang: Lang, out: &mut String) {
    if word.chars().count() < 6 {
        out.push_str(word);
        return;
    }
    let mut first = true;
    for syllable in hyphenate(word, lang) {
        if !first {
            out.push('\u{00AD}');
        }
        out.push_str(syllable);
        first = false;
    }
}

// ---- Inline attribute builder

#[derive(Clone, Copy, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    link: bool,
    highlight: bool,
}

struct InlineBuilder<'a> {
    text: String,
    attrs: pango::AttrList,
    slots: Vec<InlineMathSlot>,
    links: Vec<LinkSpan>,
    found_indices: Vec<usize>,
    opts: &'a RenderOptions,
    lang: Option<Lang>,
    base_px: f32,
    code_px: f32,
}

impl<'a> InlineBuilder<'a> {
    fn new(opts: &'a RenderOptions, lang: Option<Lang>, base_px: f32, code_px: f32) -> Self {
        Self {
            text: String::new(),
            attrs: pango::AttrList::new(),
            slots: Vec::new(),
            links: Vec::new(),
            found_indices: Vec::new(),
            opts,
            lang,
            base_px,
            code_px,
        }
    }

    fn push_inlines(
        &mut self,
        inlines: &[Inline],
        style: InlineStyle,
        session: &mut RenderSession,
    ) {
        for inline in inlines {
            match inline {
                Inline::Text { text } => self.push_text(text, style, true, session),
                Inline::SoftBreak => self.text.push(' '),
                Inline::HardBreak => self.text.push('\n'),
                Inline::Strong { content } => {
                    self.push_inlines(
                        content,
                        InlineStyle {
                            bold: true,
                            ..style
                        },
                        session,
                    );
                }
                Inline::Emphasis { content } => {
                    self.push_inlines(
                        content,
                        InlineStyle {
                            italic: true,
                            ..style
                        },
                        session,
                    );
                }
                Inline::Strike { content } => {
                    self.push_inlines(
                        content,
                        InlineStyle {
                            strike: true,
                            ..style
                        },
                        session,
                    );
                }
                Inline::Highlight { content } => {
                    self.push_inlines(
                        content,
                        InlineStyle {
                            highlight: true,
                            ..style
                        },
                        session,
                    );
                }
                Inline::Link { url, content } => {
                    let start = self.text.len();
                    self.push_inlines(
                        content,
                        InlineStyle {
                            link: true,
                            ..style
                        },
                        session,
                    );
                    let end = self.text.len();
                    if start < end {
                        let target = if let Some(anchor) = url.strip_prefix('#') {
                            LinkTarget::Footnote(anchor.to_string())
                        } else {
                            LinkTarget::Url(url.clone())
                        };
                        self.links.push(LinkSpan {
                            range: start..end,
                            target,
                        });
                    }
                }
                Inline::Code { text } => self.push_code(text, style, session),
                Inline::Tag { name } => self.push_tag(name, session),
                Inline::FootnoteRef { label, number } => self.push_footnote_ref(label, *number),
                Inline::Math { tex } | Inline::DisplayMath { tex } => {
                    self.push_math(tex, style, session);
                }
                Inline::Image { url, alt } => {
                    let label = if alt.trim().is_empty() {
                        "image"
                    } else {
                        alt.trim()
                    };
                    let start = self.text.len();
                    self.push_disarmed_inline(label);
                    let end = self.text.len();
                    if let Some(u) = url
                        && start < end
                    {
                        self.links.push(LinkSpan {
                            range: start..end,
                            target: LinkTarget::Url(u.clone()),
                        });
                    }
                }
            }
        }
    }

    fn apply_style(&self, start: usize, end: usize, style: InlineStyle) {
        if style.bold {
            insert_attr(
                &self.attrs,
                pango::AttrInt::new_weight(pango::Weight::Bold).into(),
                start,
                end,
            );
        }
        if style.italic {
            insert_attr(
                &self.attrs,
                pango::AttrInt::new_style(pango::Style::Italic).into(),
                start,
                end,
            );
        }
        if style.strike {
            insert_attr(
                &self.attrs,
                pango::AttrInt::new_strikethrough(true).into(),
                start,
                end,
            );
        }
        if style.link {
            let (r, g, b) = parse_hex(&self.opts.palette.primary);
            insert_attr(
                &self.attrs,
                pango::AttrColor::new_foreground(r, g, b).into(),
                start,
                end,
            );
            insert_attr(
                &self.attrs,
                pango::AttrInt::new_underline(pango::Underline::Single).into(),
                start,
                end,
            );
        }
        if style.highlight {
            let (r, g, b) = if self.opts.palette.dark {
                (0xd0d0, 0xa2a2, 0x1515)
            } else {
                (0xadad, 0x8383, 0x0101)
            };
            let alpha = if self.opts.palette.dark {
                0x4800
            } else {
                0x3d00
            };
            insert_attr(
                &self.attrs,
                pango::AttrColor::new_background(r, g, b).into(),
                start,
                end,
            );
            insert_attr(
                &self.attrs,
                pango::AttrInt::new_background_alpha(alpha).into(),
                start,
                end,
            );
        }
    }

    fn apply_find_highlight(&mut self, start: usize, end: usize, session: &mut RenderSession) {
        let idx = session.find_count;
        session.find_count += 1;
        self.found_indices.push(idx);
        let active = self.opts.active_find_match == Some(idx);
        let (fr, fg, fb) = parse_hex(if active {
            &self.opts.palette.find_active_fg
        } else {
            &self.opts.palette.find_fg
        });
        let (br, bg, bb) = parse_hex(if active {
            &self.opts.palette.find_active_bg
        } else {
            &self.opts.palette.find_bg
        });
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_foreground(fr, fg, fb).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_background(br, bg, bb).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrInt::new_weight(pango::Weight::Bold).into(),
            start,
            end,
        );
    }

    fn push_text(
        &mut self,
        text: &str,
        style: InlineStyle,
        allow_hyphen: bool,
        session: &mut RenderSession,
    ) {
        let mut rest = text;
        let hyphen_lang = if allow_hyphen && !style.link {
            self.lang
        } else {
            None
        };
        let query = self.opts.find_query.as_deref().unwrap_or("");
        while !query.is_empty()
            && let Some((at, end)) = find_next_match(rest, query)
        {
            if at > 0 {
                let s = self.text.len();
                if let Some(lang) = hyphen_lang {
                    hyphenate_piece(&rest[..at], lang, &mut self.text);
                } else {
                    self.text.push_str(&rest[..at]);
                }
                self.apply_style(s, self.text.len(), style);
            }
            let s = self.text.len();
            self.text.push_str(&rest[at..end]);
            self.apply_style(s, self.text.len(), style);
            self.apply_find_highlight(s, self.text.len(), session);
            rest = &rest[end..];
        }
        if !rest.is_empty() {
            let s = self.text.len();
            if let Some(lang) = hyphen_lang {
                hyphenate_piece(rest, lang, &mut self.text);
            } else {
                self.text.push_str(rest);
            }
            self.apply_style(s, self.text.len(), style);
        }
    }

    fn push_code(&mut self, code: &str, style: InlineStyle, session: &mut RenderSession) {
        let start = self.text.len();
        self.text.push('\u{2009}');
        self.push_text(
            code,
            InlineStyle {
                italic: false,
                ..style
            },
            false,
            session,
        );
        self.text.push('\u{2009}');
        let end = self.text.len();
        insert_attr(
            &self.attrs,
            pango::AttrString::new_family("JetBrains Mono, JetBrainsMono Nerd Font, monospace")
                .into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrSize::new_size_absolute((self.code_px * pango::SCALE as f32) as i32).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrFontFeatures::new("normal").into(),
            start,
            end,
        );
        let (r, g, b) = parse_hex(&self.opts.palette.on_surface_variant);
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_background(r, g, b).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrInt::new_background_alpha(0x2200).into(),
            start,
            end,
        );
    }

    fn push_tag(&mut self, name: &str, session: &mut RenderSession) {
        let start = self.text.len();
        self.text.push('\u{2009}');
        self.push_text(&format!("#{name}"), InlineStyle::default(), false, session);
        self.text.push('\u{2009}');
        let end = self.text.len();
        insert_attr(
            &self.attrs,
            pango::AttrString::new_family("JetBrains Mono, JetBrainsMono Nerd Font, monospace")
                .into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrSize::new_size_absolute((self.code_px * 0.92 * pango::SCALE as f32) as i32)
                .into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrFontFeatures::new("normal").into(),
            start,
            end,
        );
        let (fr, fg, fb) = parse_hex(&self.opts.palette.on_surface_variant);
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_foreground(fr, fg, fb).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_background(fr, fg, fb).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrInt::new_background_alpha(0x2000).into(),
            start,
            end,
        );
    }

    fn push_disarmed_inline(&mut self, alt: &str) {
        let start = self.text.len();
        self.text.push_str(&format!("\u{2009}󰋩 {alt}\u{2009}"));
        let end = self.text.len();
        insert_attr(
            &self.attrs,
            pango::AttrString::new_family(
                "JetBrains Mono, JetBrainsMono Nerd Font, Symbols Nerd Font, monospace",
            )
            .into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrSize::new_size_absolute((self.code_px * 0.88 * pango::SCALE as f32) as i32)
                .into(),
            start,
            end,
        );
        let (r, g, b) = parse_hex(&self.opts.palette.primary);
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_foreground(r, g, b).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_background(r, g, b).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrInt::new_background_alpha(0x1a00).into(),
            start,
            end,
        );
    }

    fn push_footnote_ref(&mut self, label: &str, number: usize) {
        let start = self.text.len();
        self.text.push_str(&number.to_string());
        let end = self.text.len();
        let (r, g, b) = parse_hex(&self.opts.palette.primary);
        insert_attr(
            &self.attrs,
            pango::AttrColor::new_foreground(r, g, b).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrSize::new_size_absolute((self.base_px * 0.68 * pango::SCALE as f32) as i32)
                .into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrInt::new_rise((self.base_px * 0.38 * pango::SCALE as f32) as i32).into(),
            start,
            end,
        );
        insert_attr(
            &self.attrs,
            pango::AttrInt::new_weight(pango::Weight::Bold).into(),
            start,
            end,
        );
        self.links.push(LinkSpan {
            range: start..end,
            target: LinkTarget::Footnote(label.to_string()),
        });
    }

    fn push_math(&mut self, tex: &str, style: InlineStyle, session: &mut RenderSession) {
        let px = self.base_px * 1.06;
        let Some(layout) = layout_math(tex, false) else {
            self.push_code(tex, style, session);
            return;
        };
        let built = BuiltMath::build(&layout, px);
        let start = self.text.len();
        self.text.push('\u{FFFC}');
        let end = self.text.len();
        let s = pango::SCALE as f32;
        let pad = 3.0;
        let w = ((built.width + pad) * s).ceil() as i32;
        let asc = (built.ascent.max(self.base_px * 0.78) * s).ceil() as i32;
        let desc = (built.descent * s).ceil() as i32;
        let rect = pango::Rectangle::new(0, -asc, w, (asc + desc).max(1));
        insert_attr(
            &self.attrs,
            pango::AttrShape::new(&rect, &rect).into(),
            start,
            end,
        );
        let fg = if style.link {
            Some(parse_rgba(&self.opts.palette.primary))
        } else {
            None
        };
        self.slots.push(InlineMathSlot {
            byte_index: start,
            built,
            struck: style.strike,
            fg,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_with(
        self,
        classes: &[&str],
        justify: bool,
        align: gtk4::Justification,
        xalign: f32,
        wrap: bool,
        max_chars: i32,
        hooks: &RenderHooks,
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        let label = gtk4::Label::builder()
            .css_classes(classes)
            .xalign(xalign)
            .yalign(0.0)
            .max_width_chars(max_chars)
            .hexpand(true)
            .wrap(wrap)
            .wrap_mode(pango::WrapMode::WordChar)
            .justify(if justify {
                gtk4::Justification::Fill
            } else {
                align
            })
            .selectable(self.opts.selectable)
            .build();
        label.set_text(&self.text);

        let full = pango::AttrList::new();
        let mut feat: pango::Attribute =
            pango::AttrFontFeatures::new("\"liga\", \"dlig\", \"salt\", \"ss07\"").into();
        feat.set_start_index(0);
        feat.set_end_index(self.text.len() as u32);
        full.insert(feat);
        full.splice(&self.attrs, 0, 0);
        label.set_attributes(Some(&full));

        if self.opts.selectable {
            session.selectable_labels.push(label.clone());
        }

        if !self.links.is_empty() {
            attach_link_controllers(&label, self.links, hooks);
        }

        let widget: gtk4::Widget = if self.slots.is_empty() {
            label.upcast()
        } else {
            RichLine::new(label, self.slots).upcast()
        };

        for idx in self.found_indices {
            session.find_matches.push(FindMatch {
                widget: widget.clone(),
                index: idx,
            });
        }
        widget
    }

    fn finish(
        self,
        classes: &[&str],
        justify: bool,
        align: gtk4::Justification,
        xalign: f32,
        hooks: &RenderHooks,
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        self.finish_with(classes, justify, align, xalign, true, 0, hooks, session)
    }
}

fn hit_test_link<'a>(
    label: &gtk4::Label,
    x: f64,
    y: f64,
    links: &'a [LinkSpan],
) -> Option<&'a LinkTarget> {
    let (ox, oy) = label.layout_offsets();
    let px = ((x - ox as f64) * pango::SCALE as f64) as i32;
    let py = ((y - oy as f64) * pango::SCALE as f64) as i32;
    let (inside, index, _trailing) = label.layout().xy_to_index(px, py);
    if !inside || index < 0 {
        return None;
    }
    let idx = index as usize;
    links
        .iter()
        .find(|s| s.range.contains(&idx))
        .map(|s| &s.target)
}

fn attach_link_controllers(label: &gtk4::Label, links: Vec<LinkSpan>, hooks: &RenderHooks) {
    let links = Rc::new(links);
    let press_xy = Rc::new(Cell::new((0.0_f64, 0.0_f64)));

    let motion = gtk4::EventControllerMotion::new();
    let links_m = links.clone();
    motion.connect_motion(glib::clone!(
        #[weak]
        label,
        move |_, x, y| {
            if hit_test_link(&label, x, y, &links_m).is_some() {
                label.set_cursor_from_name(Some("pointer"));
            } else {
                label.set_cursor_from_name(if label.is_selectable() {
                    Some("text")
                } else {
                    None
                });
            }
        }
    ));
    label.add_controller(motion);

    let click = gtk4::GestureClick::new();
    let press_xy_p = press_xy.clone();
    click.connect_pressed(move |_, _, x, y| {
        press_xy_p.set((x, y));
    });
    let on_url = hooks.on_open_url.clone();
    let on_fn = hooks.on_footnote.clone();
    click.connect_released(glib::clone!(
        #[weak]
        label,
        move |_, _, x, y| {
            let (px, py) = press_xy.get();
            if (x - px).hypot(y - py) > 5.0 {
                return;
            }
            if let Some((a, b)) = label.selection_bounds()
                && a != b
            {
                return;
            }
            let Some(target) = hit_test_link(&label, x, y, &links) else {
                return;
            };
            match target {
                LinkTarget::Url(url) => {
                    if let Some(cb) = &on_url {
                        cb(url);
                    }
                }
                LinkTarget::Footnote(id) => {
                    if let Some(cb) = &on_fn {
                        cb(id);
                    }
                }
            }
        }
    ));
    label.add_controller(click);
}

// ---- Plain text extraction helper

fn inlines_plain(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Text { text } | Inline::Code { text } => out.push_str(text),
            Inline::Math { tex } | Inline::DisplayMath { tex } => out.push_str(tex),
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
            Inline::Strong { content }
            | Inline::Emphasis { content }
            | Inline::Strike { content }
            | Inline::Highlight { content }
            | Inline::Link { content, .. } => inlines_plain(content, out),
            Inline::Tag { name } => {
                out.push('#');
                out.push_str(name);
            }
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::FootnoteRef { .. } => {}
        }
    }
}

fn collect_links_in_blocks(blocks: &[Block], out: &mut Vec<String>) {
    for b in blocks {
        match b {
            Block::Paragraph { content } | Block::Heading { content, .. } => {
                collect_links_in_inlines(content, out);
            }
            _ => {}
        }
    }
}

fn collect_links_in_inlines(inlines: &[Inline], out: &mut Vec<String>) {
    for inline in inlines {
        match inline {
            Inline::Link { url, content } => {
                if url.starts_with("http://") || url.starts_with("https://") {
                    out.push(url.clone());
                }
                collect_links_in_inlines(content, out);
            }
            Inline::Strong { content }
            | Inline::Emphasis { content }
            | Inline::Strike { content }
            | Inline::Highlight { content } => collect_links_in_inlines(content, out),
            _ => {}
        }
    }
}

/// Extract the leading alphabetic letter from `inlines` for an editorial Drop Cap.
fn split_drop_cap(inlines: &[Inline]) -> Option<(char, Vec<Inline>)> {
    let first = inlines.first()?;
    let Inline::Text { text } = first else {
        return None;
    };
    let trimmed = text.trim_start();
    let ch = trimmed.chars().next()?;
    if !ch.is_alphabetic() {
        return None;
    }
    let rest_str = &trimmed[ch.len_utf8()..];
    let mut out = Vec::with_capacity(inlines.len());
    if !rest_str.is_empty() {
        out.push(Inline::Text {
            text: rest_str.to_string(),
        });
    }
    out.extend_from_slice(&inlines[1..]);
    Some((ch, out))
}

// ---- Block renderer

struct BlockRenderer<'a> {
    opts: &'a RenderOptions,
    hooks: &'a RenderHooks,
    lang: Lang,
}

impl<'a> BlockRenderer<'a> {
    fn metrics(&self) -> Metrics {
        Metrics::new(self.opts.base_rem)
    }

    fn render_block(
        &self,
        block: &Block,
        justify_para: bool,
        in_callout: bool,
        list_depth: usize,
        session: &mut RenderSession,
    ) -> Option<gtk4::Widget> {
        let m = self.metrics();
        match block {
            Block::WidgetSlot { .. } => None,
            Block::Heading { level, content } => {
                let mut title_plain = String::new();
                inlines_plain(content, &mut title_plain);
                session.push_heading(*level, title_plain);

                let px = m.heading(*level);
                let mut b = InlineBuilder::new(self.opts, None, px, m.code());
                b.push_inlines(content, InlineStyle::default(), session);
                let class = match level {
                    1 => "md-h1",
                    2 => "md-h2",
                    3 => "md-h3",
                    4 => "md-h4",
                    _ => "md-h5",
                };
                Some(b.finish(
                    &["md-heading", class],
                    false,
                    gtk4::Justification::Left,
                    0.0,
                    self.hooks,
                    session,
                ))
            }
            Block::Paragraph { content } => {
                Some(self.render_paragraph(content, justify_para, in_callout, list_depth, session))
            }
            Block::Rule => {
                let rule = gtk4::Box::builder()
                    .css_classes(["md-hr"])
                    .height_request(2)
                    .width_request(120)
                    .halign(gtk4::Align::Center)
                    .build();
                Some(rule.upcast())
            }
            Block::Math { tex } => Some(self.render_display_math(tex)),
            Block::Code { lang, raw, lines } => {
                let idx = session.code_index;
                session.code_index += 1;
                Some(self.render_code(idx, lang, raw, lines, session))
            }
            Block::List {
                start,
                tight,
                items,
            } => Some(self.render_list(*start, *tight, items, list_depth, session)),
            Block::Quote { blocks } => {
                let box_ = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .css_classes(["md-quote"])
                    .build();
                for child in blocks {
                    if let Some(w) = self.render_block(child, false, false, list_depth, session) {
                        box_.append(&w);
                    }
                }
                Some(box_.upcast())
            }
            Block::Callout {
                kind,
                title,
                blocks,
            } => {
                let kind_class = match kind {
                    CalloutKind::Caution => "md-callout-caution",
                    _ => "md-callout-accent",
                };
                let box_ = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .css_classes(["md-callout", kind_class])
                    .build();
                let head = gtk4::Label::builder()
                    .label(title.to_uppercase())
                    .css_classes(["md-callout-title"])
                    .xalign(0.0)
                    .build();
                box_.append(&head);
                let body = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .css_classes(["md-callout-body"])
                    .build();
                for child in blocks {
                    if let Some(w) = self.render_block(child, false, true, list_depth, session) {
                        body.append(&w);
                    }
                }
                box_.append(&body);
                Some(box_.upcast())
            }
            Block::Details {
                open,
                summary,
                blocks,
            } => {
                let idx = session.details_index;
                session.details_index += 1;
                Some(self.render_details(idx, *open, summary, blocks, list_depth, session))
            }
            Block::Table {
                alignments,
                header,
                rows,
            } => Some(self.render_table(alignments, header, rows, session)),
            Block::Footnote {
                label,
                number,
                blocks,
            } => {
                let row = gtk4::Box::builder()
                    .css_classes(["md-footnote"])
                    .spacing(8)
                    .build();
                let num = gtk4::Label::builder()
                    .label(format!("{number}."))
                    .css_classes(["md-footnote-num"])
                    .valign(gtk4::Align::Start)
                    .build();
                let col = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .hexpand(true)
                    .build();
                for child in blocks {
                    if let Some(w) = self.render_block(child, false, true, list_depth, session) {
                        col.append(&w);
                    }
                }
                row.append(&num);
                row.append(&col);
                let widget: gtk4::Widget = row.upcast();
                session
                    .footnote_targets
                    .insert(label.clone(), widget.clone());
                Some(widget)
            }
        }
    }

    fn render_paragraph(
        &self,
        content: &[Inline],
        justify: bool,
        in_callout: bool,
        list_depth: usize,
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        if let [Inline::Image { url, alt }] = content {
            return self.render_image_block(url.as_deref(), alt);
        }
        if content
            .iter()
            .any(|i| matches!(i, Inline::DisplayMath { .. }))
        {
            let col = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .css_classes(["md-p-group"])
                .build();
            let mut seg = Vec::new();
            for item in content {
                if let Inline::DisplayMath { tex } = item {
                    if !seg.is_empty() && !is_whitespace_only(&seg) {
                        col.append(&self.render_inline_paragraph(
                            &seg, justify, in_callout, list_depth, session,
                        ));
                    }
                    seg.clear();
                    col.append(&self.render_display_math(tex));
                } else {
                    seg.push(item.clone());
                }
            }
            if !seg.is_empty() && !is_whitespace_only(&seg) {
                col.append(
                    &self.render_inline_paragraph(&seg, justify, in_callout, list_depth, session),
                );
            }
            return col.upcast();
        }
        self.render_inline_paragraph(content, justify, in_callout, list_depth, session)
    }

    fn render_inline_paragraph(
        &self,
        content: &[Inline],
        justify: bool,
        in_callout: bool,
        list_depth: usize,
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        let m = self.metrics();
        if self.opts.drop_cap
            && !session.applied_drop_cap
            && !in_callout
            && list_depth == 0
            && let Some((ch, rest)) = split_drop_cap(content)
        {
            session.applied_drop_cap = true;
            let row = gtk4::Box::builder()
                .css_classes(["md-drop-cap-row"])
                .spacing(0)
                .build();
            let cap = gtk4::Label::builder()
                .label(ch.to_string())
                .css_classes(["md-drop-cap-letter"])
                .valign(gtk4::Align::Start)
                .build();
            let mut b =
                InlineBuilder::new(self.opts, justify.then_some(self.lang), m.prose(), m.code());
            b.push_inlines(&rest, InlineStyle::default(), session);
            let body = b.finish(
                &["md-p"],
                justify,
                gtk4::Justification::Left,
                0.0,
                self.hooks,
                session,
            );
            row.append(&cap);
            row.append(&body);
            return row.upcast();
        }

        let px = if in_callout {
            m.callout_body()
        } else {
            m.prose()
        };
        let mut b = InlineBuilder::new(self.opts, justify.then_some(self.lang), px, m.code());
        b.push_inlines(content, InlineStyle::default(), session);
        let classes: &[&str] = if in_callout {
            &["md-p", "md-p-callout"]
        } else {
            &["md-p"]
        };
        b.finish(
            classes,
            justify,
            gtk4::Justification::Left,
            0.0,
            self.hooks,
            session,
        )
    }

    fn render_image_block(&self, url: Option<&str>, alt: &str) -> gtk4::Widget {
        let holder = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(["md-image"])
            .halign(gtk4::Align::Center)
            .build();
        if let (Some(target), Some(resolver)) = (url, &self.hooks.resolve_image) {
            let remote = target.starts_with("http://") || target.starts_with("https://");
            if resolver(target, remote, &holder) {
                return holder.upcast();
            }
        }
        let chip = gtk4::Box::builder()
            .css_classes(["md-disarmed-image"])
            .spacing(6)
            .halign(gtk4::Align::Start)
            .build();
        chip.append(
            &gtk4::Label::builder()
                .label("󰋩")
                .css_classes(["md-disarmed-icon"])
                .build(),
        );
        let label = if alt.trim().is_empty() {
            "Image"
        } else {
            alt.trim()
        };
        chip.append(
            &gtk4::Label::builder()
                .label(label)
                .ellipsize(pango::EllipsizeMode::End)
                .max_width_chars(48)
                .build(),
        );
        if let (Some(target), Some(on_url)) = (url, &self.hooks.on_open_url)
            && (target.starts_with("http://") || target.starts_with("https://"))
        {
            chip.set_cursor_from_name(Some("pointer"));
            let url_owned = target.to_string();
            let cb = on_url.clone();
            let click = gtk4::GestureClick::new();
            click.connect_released(move |_, _, _, _| cb(&url_owned));
            chip.add_controller(click);
        }
        chip.upcast()
    }

    fn render_display_math(&self, tex: &str) -> gtk4::Widget {
        let card = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(["md-math-display"])
            .build();
        if let Some(layout) = layout_math(tex, true) {
            let built = BuiltMath::build(&layout, self.metrics().display_math());
            let widget = MathWidget::new(built);
            let scroll = gtk4::ScrolledWindow::builder()
                .child(&widget)
                .hscrollbar_policy(gtk4::PolicyType::Automatic)
                .vscrollbar_policy(gtk4::PolicyType::Never)
                .propagate_natural_height(true)
                .focusable(false)
                .build();
            card.append(&scroll);
        } else {
            let fallback = gtk4::Label::builder()
                .label(tex)
                .css_classes(["md-math-fallback"])
                .halign(gtk4::Align::Center)
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .selectable(self.opts.selectable)
                .build();
            card.append(&fallback);
        }
        card.upcast()
    }

    fn render_code(
        &self,
        code_index: usize,
        lang: &str,
        raw: &str,
        lines: &[Vec<TokenRun>],
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        let cached = if lines.is_empty() {
            markdown_reformed::highlight::try_cached_lines(raw, lang)
        } else {
            None
        };
        let lines = cached.as_deref().unwrap_or(lines);
        let line_count = if lines.is_empty() {
            raw.trim_end_matches('\n').split('\n').count().max(1)
        } else {
            lines.len().max(1)
        };
        let gutter_text: String = (1..=line_count)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let gutter = gtk4::Label::builder()
            .label(&gutter_text)
            .css_classes(["md-code-gutter"])
            .xalign(1.0)
            .yalign(0.0)
            .valign(gtk4::Align::Start)
            .build();

        let mut code_text = String::new();
        let attrs = pango::AttrList::new();
        for (idx, line) in lines.iter().enumerate() {
            if idx > 0 {
                code_text.push('\n');
            }
            for run in line {
                let start = code_text.len();
                code_text.push_str(&run.text);
                let end = code_text.len();
                let look = code_colors::look(run.token);
                let (r, g, b) = parse_hex(look.color(self.opts.palette.dark));
                insert_attr(
                    &attrs,
                    pango::AttrColor::new_foreground(r, g, b).into(),
                    start,
                    end,
                );
                if look.bold {
                    insert_attr(
                        &attrs,
                        pango::AttrInt::new_weight(pango::Weight::Bold).into(),
                        start,
                        end,
                    );
                }
                if look.italic {
                    insert_attr(
                        &attrs,
                        pango::AttrInt::new_style(pango::Style::Italic).into(),
                        start,
                        end,
                    );
                }
            }
        }
        if lines.is_empty() && !raw.is_empty() {
            code_text.push_str(raw.trim_end_matches('\n'));
        }

        let mut found_here = Vec::new();
        if let Some(query) = self.opts.find_query.as_deref()
            && !query.is_empty()
        {
            let mut offset = 0usize;
            while offset < code_text.len() {
                let Some((at, end)) = find_next_match(&code_text[offset..], query) else {
                    break;
                };
                let (s, e) = (offset + at, offset + end);
                let idx = session.find_count;
                session.find_count += 1;
                found_here.push(idx);
                let active = self.opts.active_find_match == Some(idx);
                let (fr, fg, fb) = parse_hex(if active {
                    &self.opts.palette.find_active_fg
                } else {
                    &self.opts.palette.find_fg
                });
                let (br, bg, bb) = parse_hex(if active {
                    &self.opts.palette.find_active_bg
                } else {
                    &self.opts.palette.find_bg
                });
                insert_attr(
                    &attrs,
                    pango::AttrColor::new_foreground(fr, fg, fb).into(),
                    s,
                    e,
                );
                insert_attr(
                    &attrs,
                    pango::AttrColor::new_background(br, bg, bb).into(),
                    s,
                    e,
                );
                insert_attr(
                    &attrs,
                    pango::AttrInt::new_weight(pango::Weight::Bold).into(),
                    s,
                    e,
                );
                offset = e;
            }
        }

        let code = gtk4::Label::builder()
            .css_classes(["md-code-text"])
            .xalign(0.0)
            .yalign(0.0)
            .selectable(self.opts.selectable)
            .build();
        code.set_text(&code_text);
        code.set_attributes(Some(&attrs));
        if self.opts.selectable {
            session.selectable_labels.push(code.clone());
        }

        let scroll = gtk4::ScrolledWindow::builder()
            .child(&code)
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .propagate_natural_height(true)
            .hexpand(true)
            .focusable(false)
            .build();

        let body = gtk4::Box::builder().css_classes(["md-code-body"]).build();
        body.append(&gutter);
        body.append(&scroll);

        let outer = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(["md-code-block"])
            .overflow(gtk4::Overflow::Hidden)
            .build();

        let output_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(["md-code-output"])
            .visible(false)
            .build();

        if self.opts.code_toolbar {
            let toolbar = gtk4::Box::builder()
                .css_classes(["md-code-toolbar"])
                .spacing(6)
                .build();
            let lang_lbl = gtk4::Label::builder()
                .label(if lang.is_empty() { "text" } else { lang })
                .css_classes(["md-code-lang"])
                .hexpand(true)
                .xalign(0.0)
                .build();
            toolbar.append(&lang_lbl);

            let copy = gtk4::Button::builder()
                .label("Copy")
                .css_classes(["md-code-btn"])
                .focusable(false)
                .build();
            let raw_copy = raw.trim_end_matches('\n').to_string();
            let on_copy = self.hooks.on_copy_code.clone();
            copy.connect_clicked(move |btn| {
                if let Some(cb) = &on_copy {
                    cb(&raw_copy);
                } else {
                    btn.display().clipboard().set_text(&raw_copy);
                }
                btn.set_label("Copied ✓");
                let weak = btn.downgrade();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1400), move || {
                    if let Some(b) = weak.upgrade() {
                        b.set_label("Copy");
                    }
                });
            });
            toolbar.append(&copy);

            if self.opts.code_runnable
                && is_runnable_lang(lang)
                && let Some(on_run) = self.hooks.on_run_code.clone()
            {
                let run_btn = gtk4::Button::builder()
                    .label("▶ Run")
                    .css_classes(["md-code-btn", "md-code-btn-run"])
                    .focusable(false)
                    .build();
                let lang_owned = lang.to_string();
                let raw_owned = raw.trim_end_matches('\n').to_string();
                let out_ref = output_box.clone();
                run_btn.connect_clicked(move |_| {
                    on_run(code_index, &lang_owned, &raw_owned, &out_ref);
                });
                toolbar.append(&run_btn);
            }
            outer.append(&toolbar);
        }

        outer.append(&body);
        outer.append(&output_box);
        session.code_outputs.insert(code_index, output_box);

        let widget: gtk4::Widget = outer.upcast();
        for idx in found_here {
            session.find_matches.push(FindMatch {
                widget: widget.clone(),
                index: idx,
            });
        }
        widget
    }

    fn render_list(
        &self,
        start: Option<u64>,
        tight: bool,
        items: &[ListItem],
        depth: usize,
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        let classes: &[&str] = if depth == 0 {
            if tight {
                &["md-list", "md-list-tight"]
            } else {
                &["md-list"]
            }
        } else {
            &["md-list", "md-list-nested"]
        };
        let list = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(classes)
            .build();
        let active_headings = session.heading_titles();

        for (idx, item) in items.iter().enumerate() {
            let row = gtk4::Box::builder()
                .css_classes(["md-li"])
                .spacing(8)
                .build();
            let marker = gtk4::Label::builder()
                .valign(gtk4::Align::Start)
                .xalign(1.0)
                .build();
            match (item.checked, start) {
                (Some(done), _) => {
                    marker.set_text(if done { "󰄲" } else { "󰄱" });
                    marker.set_css_classes(if done {
                        &["md-task", "md-task-done"]
                    } else {
                        &["md-task"]
                    });
                    marker.set_width_request(20);
                }
                (None, Some(first)) => {
                    marker.set_text(&format!("{}.", first + idx as u64));
                    marker.set_css_classes(&["md-list-num"]);
                    marker.set_width_request(22);
                }
                (None, None) => {
                    let bullet = match depth {
                        0 => "•",
                        1 => "◦",
                        _ => "▪",
                    };
                    marker.set_text(bullet);
                    marker.set_css_classes(&["md-list-bullet"]);
                    marker.set_width_request(18);
                }
            }
            let content = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .css_classes(["md-li-body"])
                .hexpand(true)
                .build();
            for child in &item.blocks {
                if let Some(w) = self.render_block(child, false, false, depth + 1, session) {
                    content.append(&w);
                }
            }
            if let Some(link_action) = &self.hooks.on_link_action {
                let mut urls = Vec::new();
                collect_links_in_blocks(&item.blocks, &mut urls);
                if !urls.is_empty() {
                    let actions_bar = gtk4::Box::builder()
                        .css_classes(["md-li-actions"])
                        .spacing(6)
                        .build();
                    let mut added = false;
                    for url in urls {
                        if let Some(btn) = link_action(&url, &active_headings) {
                            actions_bar.append(&btn);
                            added = true;
                        }
                    }
                    if added {
                        content.append(&actions_bar);
                    }
                }
            }
            row.append(&marker);
            row.append(&content);
            list.append(&row);
        }
        list.upcast()
    }

    fn render_details(
        &self,
        details_index: usize,
        default_open: bool,
        summary: &[Inline],
        blocks: &[Block],
        depth: usize,
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        let open = self
            .hooks
            .details_state
            .borrow()
            .get(&details_index)
            .copied()
            .unwrap_or(default_open);

        let m = self.metrics();
        let card = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(["md-details"])
            .build();
        let arrow = gtk4::Label::builder()
            .label(if open { "▾" } else { "▸" })
            .css_classes(["md-details-arrow"])
            .valign(gtk4::Align::Start)
            .build();
        let mut b = InlineBuilder::new(self.opts, None, m.prose(), m.code());
        b.push_inlines(
            summary,
            InlineStyle {
                bold: true,
                ..InlineStyle::default()
            },
            session,
        );
        let summary_w = b.finish(
            &["md-details-summary-text"],
            false,
            gtk4::Justification::Left,
            0.0,
            self.hooks,
            session,
        );

        let head = gtk4::Box::builder()
            .css_classes(["md-details-summary"])
            .spacing(6)
            .build();
        head.append(&arrow);
        head.append(&summary_w);

        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(["md-details-body"])
            .visible(open)
            .build();
        for child in blocks {
            if let Some(w) = self.render_block(child, false, false, depth, session) {
                body.append(&w);
            }
        }

        let is_open = Rc::new(Cell::new(open));
        let state_map = self.hooks.details_state.clone();
        let click = gtk4::GestureClick::new();
        click.connect_released(glib::clone!(
            #[weak]
            body,
            #[weak]
            arrow,
            move |_, _, _, _| {
                let next = !is_open.get();
                is_open.set(next);
                state_map.borrow_mut().insert(details_index, next);
                body.set_visible(next);
                arrow.set_label(if next { "▾" } else { "▸" });
            }
        ));
        head.add_controller(click);
        head.set_cursor_from_name(Some("pointer"));

        card.append(&head);
        card.append(&body);
        card.upcast()
    }

    fn render_table(
        &self,
        alignments: &[Alignment],
        header: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        session: &mut RenderSession,
    ) -> gtk4::Widget {
        let m = self.metrics();
        let grid = gtk4::Grid::builder()
            .css_classes(["md-table"])
            .hexpand(true)
            .build();
        let cell_align = |col: usize| match alignments.get(col).copied().unwrap_or(Alignment::None)
        {
            Alignment::Center => (gtk4::Justification::Center, 0.5f32),
            Alignment::Right => (gtk4::Justification::Right, 1.0f32),
            _ => (gtk4::Justification::Left, 0.0f32),
        };
        for (x, cell) in header.iter().enumerate() {
            let (just, xa) = cell_align(x);
            let mut b = InlineBuilder::new(self.opts, None, m.rem * 0.82, m.code() * 0.82);
            b.push_inlines(cell, InlineStyle::default(), session);
            let w = b.finish_with(&["md-th"], false, just, xa, false, -1, self.hooks, session);
            if let Ok(lbl) = w.clone().downcast::<gtk4::Label>() {
                let upper = lbl.text().to_uppercase();
                if upper.len() == lbl.text().len() {
                    lbl.set_text(&upper);
                }
            }
            w.set_valign(gtk4::Align::Fill);
            grid.attach(&w, x as i32, 0, 1, 1);
        }
        let last_row = rows.len().saturating_sub(1);
        for (y, row) in rows.iter().enumerate() {
            let classes: &[&str] = if y == last_row {
                &["md-td", "md-td-last"]
            } else {
                &["md-td"]
            };
            for (x, cell) in row.iter().enumerate() {
                let (just, xa) = cell_align(x);
                let mut b = InlineBuilder::new(self.opts, None, m.table_cell(), m.code());
                b.push_inlines(cell, InlineStyle::default(), session);
                let w = b.finish_with(classes, false, just, xa, true, 36, self.hooks, session);
                w.set_valign(gtk4::Align::Fill);
                grid.attach(&w, x as i32, (y + 1) as i32, 1, 1);
            }
        }
        TableFrame::new(&grid).upcast()
    }
}

fn is_whitespace_only(inlines: &[Inline]) -> bool {
    inlines.iter().all(|i| match i {
        Inline::Text { text } => text.trim().is_empty(),
        Inline::SoftBreak | Inline::HardBreak => true,
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smartcase_find_matches_correctly() {
        assert_eq!(find_next_match("Hello World", "world"), Some((6, 11)));
        assert_eq!(find_next_match("Hello World", "World"), Some((6, 11)));
        assert_eq!(find_next_match("Hello world", "World"), None);
        assert_eq!(find_next_match("Überprüfung", "über"), Some((0, 5)));
    }

    #[test]
    fn language_detection_en_and_de() {
        assert_eq!(
            detect_lang("The ferry timetable had been printed in 1987 and was still true."),
            Lang::English
        );
        assert_eq!(
            detect_lang("Die Überprüfung der Batterie ergibt eine gute Laufzeit und keine Fehler."),
            Lang::German
        );
    }

    #[test]
    fn hyphenation_inserts_soft_hyphens_only_on_long_words() {
        let mut out = String::new();
        hyphenate_piece("The cartographer works", Lang::English, &mut out);
        assert!(out.contains('\u{00AD}'), "{out:?}");
        assert_eq!(out.replace('\u{00AD}', ""), "The cartographer works");
        let mut de = String::new();
        hyphenate_piece("Die Energieversorgung läuft", Lang::German, &mut de);
        assert!(de.contains('\u{00AD}'), "{de:?}");
        assert_eq!(de.replace('\u{00AD}', ""), "Die Energieversorgung läuft");
    }

    #[test]
    fn drop_cap_splits_leading_letter_cleanly() {
        let inlines = vec![Inline::Text {
            text: "Morning light".into(),
        }];
        let (ch, rest) = split_drop_cap(&inlines).expect("splits");
        assert_eq!(ch, 'M');
        assert_eq!(
            rest,
            vec![Inline::Text {
                text: "orning light".into()
            }]
        );
    }

    #[test]
    fn base_css_contains_editorial_and_drop_cap_rules() {
        let css = base_css();
        assert!(css.contains(".md-drop-cap-letter"));
        assert!(css.contains(".md-code-block"));
        assert!(css.contains(".md-math-display"));
    }

    /// Needs a display, so it is not part of the normal run. Broadway is one without a window:
    /// `gtk4-broadwayd :9 & GDK_BACKEND=broadway BROADWAY_DISPLAY=:9 cargo test -- --ignored`
    #[test]
    #[ignore = "needs gtk4-broadwayd"]
    fn a_table_is_as_tall_as_its_rows_at_the_width_it_gets() {
        assert_eq!(std::env::var("GDK_BACKEND").as_deref(), Ok("broadway"));
        gtk4::init().expect("a broadway display");
        fn find_grid(widget: &gtk4::Widget) -> Option<gtk4::Grid> {
            if let Some(grid) = widget.downcast_ref::<gtk4::Grid>() {
                return Some(grid.clone());
            }
            let mut child = widget.first_child();
            while let Some(c) = child {
                if let Some(grid) = find_grid(&c) {
                    return Some(grid);
                }
                child = c.next_sibling();
            }
            None
        }
        let md = "| | TCP + TLS 1.3 | QUIC |\n|---|---|---|\n| Runs on | the kernel, over IP | user space, over UDP |\n| Handshake | 2 round trips | 1, or 0 when resumed |\n| A lost packet blocks | every stream | only its own stream |\n| Changing networks | a new connection | the same connection |\n";
        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        render_markdown(
            &page,
            md,
            &RenderOptions::default(),
            &RenderHooks::default(),
        );
        let table = page.first_child().expect("the table");
        let grid = find_grid(&table).expect("the grid of the table");
        let height = |w: &gtk4::Widget| w.measure(gtk4::Orientation::Vertical, 700);
        let (min, natural, _, _) = height(&table);
        let rows = height(grid.upcast_ref()).1;
        assert_eq!((min, natural), (rows, rows));
    }
}
