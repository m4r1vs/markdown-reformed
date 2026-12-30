//! Pure-Rust Typst math compilation into inline baseline-aligned SVG.
//!
//! Uses an in-memory `typst::World` backed by `typst-assets` fonts (cached in a
//! `OnceLock`) with zero filesystem or network I/O, making it deterministic in
//! offline Nix builds and compatible with both native CLI and WASM targets.

use std::sync::OnceLock;

use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration, Label, Selector, Value};
use typst::introspection::Introspector;
use typst::syntax::{FileId, Source};
use typst::text::{Font, FontBook};
use typst::utils::{LazyHash, PicoStr};
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;
use typst_svg::SvgOptions;

/// Default Typst body text size in pt (used to scale SVG dimensions into `em`).
const DEFAULT_EM_PT: f64 = 11.0;

struct SharedEnv {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

fn shared_env() -> &'static SharedEnv {
    static ENV: OnceLock<SharedEnv> = OnceLock::new();
    ENV.get_or_init(|| {
        let mut book = FontBook::new();
        let mut fonts = Vec::new();
        for data in typst_assets::fonts() {
            let buffer = Bytes::new(data);
            for font in Font::iter(buffer) {
                book.push(font.info().clone());
                fonts.push(font);
            }
        }
        SharedEnv {
            library: LazyHash::new(Library::default()),
            book: LazyHash::new(book),
            fonts,
        }
    })
}

struct MathWorld {
    env: &'static SharedEnv,
    source: Source,
}

impl MathWorld {
    fn new(text: String) -> Self {
        Self {
            env: shared_env(),
            source: Source::detached(text),
        }
    }
}

impl World for MathWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.env.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.env.book
    }

    fn main(&self) -> FileId {
        self.source.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.source.id() {
            Ok(self.source.clone())
        } else {
            Err(FileError::NotFound(id.vpath().get_without_slash().into()))
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        Err(FileError::NotFound(id.vpath().get_without_slash().into()))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.env.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        // Fixed deterministic date so builds are reproducible.
        Datetime::from_ymd(2026, 1, 1)
    }
}

/// Compile a Typst math expression (`$...$` or `$$...$$`) to an inline SVG
/// element with `em`-scaled dimensions and exact baseline `vertical-align`.
pub fn render_typst_math(code: &str, display: bool) -> Result<String, String> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return Err("empty math expression".into());
    }

    let source = if display {
        format!("#set page(height: auto, width: auto, margin: 0pt, fill: none)\n\n$ {trimmed} $\n")
    } else {
        format!(
            concat!(
                "#set page(height: auto, width: auto, margin: 0pt, fill: none)\n",
                "#let s = state(\"t\", (:))\n",
                "#let pin(t) = context {{\n",
                "  let width = measure(line(length: here().position().y)).width\n",
                "  s.update(it => it.insert(t, width) + it)\n",
                "}}\n",
                "#show math.equation: it => box(it, inset: (top: 0.5em, bottom: 0.5em))\n",
                "$pin(\"l1\"){code}$\n",
                "#context [#metadata(s.final().at(\"l1\")) <label>]\n",
            ),
            code = trimmed,
        )
    };

    let world = MathWorld::new(source);
    let warned = typst::compile::<PagedDocument>(&world);
    let doc = warned.output.map_err(|errors| {
        errors
            .into_iter()
            .map(|d| d.message.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;

    let page = doc
        .pages()
        .first()
        .ok_or_else(|| "typst produced no pages".to_string())?;
    let size = page.frame.size();
    let width_pt = size.x.to_pt();
    let height_pt = size.y.to_pt();
    let width_em = width_pt / DEFAULT_EM_PT;
    let height_em = height_pt / DEFAULT_EM_PT;

    let mut raw_svg = typst_svg::svg(page, &SvgOptions::default());
    // Let light/dark themes control math ink color via CSS `color`.
    raw_svg = raw_svg
        .replace("fill=\"#000000\"", "fill=\"currentColor\"")
        .replace("stroke=\"#000000\"", "stroke=\"currentColor\"");

    let style = if display {
        "display: block; margin: 0 auto;".to_string()
    } else {
        let baseline_pt = query_baseline_pt(&doc).unwrap_or(height_pt);
        let shift_em = (height_pt - baseline_pt) / DEFAULT_EM_PT;
        format!("vertical-align: -{shift_em:.5}em;")
    };

    let classes = if display {
        "typst-doc"
    } else {
        "typst-doc typst-inline"
    };

    Ok(patch_svg_root(
        &raw_svg, classes, width_em, height_em, &style,
    ))
}

fn query_baseline_pt(doc: &PagedDocument) -> Option<f64> {
    let label = Label::new(PicoStr::intern("label"))?;
    let selector = Selector::Label(label);
    let elem = doc.introspector().query(&selector).into_iter().next()?;
    let value = elem.get_by_name("value").ok()?;
    match value {
        Value::Length(len) => Some(len.abs.to_pt()),
        Value::Float(v) => Some(v),
        Value::Int(v) => Some(v as f64),
        _ => None,
    }
}

/// Replace `width`, `height`, `class`, and `style` on the root `<svg ...>` tag.
fn patch_svg_root(svg: &str, classes: &str, width_em: f64, height_em: f64, style: &str) -> String {
    let Some(open_end) = svg.find('>') else {
        return svg.to_string();
    };
    let open = &svg[..open_end];
    let rest = &svg[open_end..];

    let viewbox = extract_attr(open, "viewBox").unwrap_or_default();
    let xmlns = extract_attr(open, "xmlns").unwrap_or("http://www.w3.org/2000/svg");
    let xlink = extract_attr(open, "xmlns:xlink");

    let mut out = String::with_capacity(svg.len() + 96);
    out.push_str("<svg class=\"");
    out.push_str(classes);
    out.push_str("\" xmlns=\"");
    out.push_str(xmlns);
    out.push('"');
    if let Some(xl) = xlink {
        out.push_str(" xmlns:xlink=\"");
        out.push_str(xl);
        out.push('"');
    }
    if !viewbox.is_empty() {
        out.push_str(" viewBox=\"");
        out.push_str(viewbox);
        out.push('"');
    }
    out.push_str(&format!(
        " width=\"{width_em:.5}em\" height=\"{height_em:.5}em\" style=\"{style}\""
    ));
    out.push_str(rest);
    out
}

fn extract_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = start + tag[start..].find('"')?;
    Some(&tag[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HtmlOptions, MathEngine, render_markdown_with};

    #[test]
    fn inline_typst_math_produces_baseline_aligned_svg() {
        let svg = render_typst_math("\"LaTeX\"", false).expect("inline typst compiles");
        assert!(
            svg.starts_with("<svg class=\"typst-doc typst-inline\""),
            "{svg}"
        );
        assert!(svg.contains("vertical-align: -"), "{svg}");
        assert!(svg.contains("em\""), "{svg}");
        assert!(
            !svg.contains("fill=\"#000000\""),
            "should use currentColor: {svg}"
        );
    }

    #[test]
    fn display_typst_math_renders_pipeline_with_symbols() {
        let expr = r#"&"fetch Argo yaml"\ #sym.arrow &"convert to nix attrset"\ #sym.arrow &"convert to yaml"\ #sym.arrow &"kubectl apply""#;
        let svg = render_typst_math(expr, true).expect("display typst compiles");
        assert!(svg.starts_with("<svg class=\"typst-doc\""), "{svg}");
        assert!(svg.contains("display: block; margin: 0 auto;"), "{svg}");
    }

    #[test]
    fn web_markdown_with_typst_handles_inline_math_in_raw_html_and_smart_punct() {
        let md = concat!(
            "Using Typst instead of $\"LaTeX\"$ -- with footnote <a href=\"#1\">$^1$</a>...\n\n",
            "$$\n&\"a\"\\ #sym.arrow &\"b\"\n$$\n\n",
            "![Board](./terratracker/board.jpg)\n\n",
            "```nix\n{ a = 1; }\n````\n",
        );
        let opts = HtmlOptions {
            math_engine: MathEngine::TypstSvg,
            ..HtmlOptions::web()
        };
        let html = render_markdown_with(md, &opts);
        assert!(
            !html.starts_with("<div class=\"markdown-content\">"),
            "{html}"
        );
        assert!(html.contains("typst-doc typst-inline"), "{html}");
        assert!(
            html.contains("<a href=\"#1\"><svg class=\"typst-doc typst-inline\""),
            "{html}"
        );
        assert!(html.contains("display: block; margin: 0 auto;"), "{html}");
        assert!(html.contains("–"), "smart en-dash expected: {html}");
        assert!(html.contains("…"), "smart ellipsis expected: {html}");
        assert!(html.contains("src=\"./terratracker/board.jpg\""), "{html}");
        assert!(html.contains("class=\"code-gutter\""), "{html}");
        assert!(!html.contains("data-action=\"run-code\""), "{html}");
    }
}
