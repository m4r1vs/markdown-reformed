//! Build-time CLI for `markdown-reformed`.
//!
//! Subcommands:
//! - `render [FLAGS]` — reads Markdown from stdin and writes HTML to stdout.
//! - `batch` — reads JSON `{"options": {...}, "inputs": [...]}` from stdin and
//!   writes JSON `{"outputs": [...]}` to stdout (single process for a whole site).
//! - `css [--paper=themed|white]` — writes Flexoki `--tk-*` / `.tk-*` CSS to stdout.

use std::io::{self, Read, Write};
use std::process::ExitCode;

use markdown_reformed::colors::{Paper, style_sheet};
use markdown_reformed::{
    CodeButtons, CodeHighlightCache, HtmlOptions, ImageMode, MathEngine,
    render_markdown_with_cached,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct JsonOptions {
    raw_html: Option<bool>,
    smart_punctuation: Option<bool>,
    math: Option<String>,
    images: Option<String>,
    code_buttons: Option<String>,
    code_gutter: Option<bool>,
    interactive: Option<bool>,
    wrapper: Option<bool>,
    preset: Option<String>,
}

impl JsonOptions {
    fn into_html_options(self) -> Result<HtmlOptions, String> {
        let mut opts = match self.preset.as_deref() {
            Some("web") => HtmlOptions::web(),
            Some("export") => HtmlOptions::export(),
            Some("viewer") | None => HtmlOptions::viewer(),
            Some(other) => return Err(format!("unknown preset: {other}")),
        };
        if let Some(v) = self.raw_html {
            opts.allow_raw_html = v;
        }
        if let Some(v) = self.smart_punctuation {
            opts.smart_punctuation = v;
        }
        if let Some(m) = self.math {
            opts.math_engine = parse_math(&m)?;
        }
        if let Some(i) = self.images {
            opts.image_mode = parse_images(&i)?;
        }
        if let Some(b) = self.code_buttons {
            opts.code_buttons = parse_buttons(&b)?;
        }
        if let Some(v) = self.code_gutter {
            opts.code_gutter = v;
        }
        if let Some(v) = self.interactive {
            opts.interactive = v;
        }
        if let Some(v) = self.wrapper {
            opts.wrapper = v;
        }
        Ok(opts)
    }
}

#[derive(Debug, Deserialize)]
struct BatchRequest {
    #[serde(default)]
    options: JsonOptions,
    inputs: Vec<String>,
}

#[derive(Debug, Serialize)]
struct BatchResponse {
    outputs: Vec<String>,
}

fn parse_math(s: &str) -> Result<MathEngine, String> {
    match s {
        "mathml" => Ok(MathEngine::MathMl),
        "typst" | "typst-svg" => Ok(MathEngine::TypstSvg),
        other => Err(format!("unknown math engine: {other}")),
    }
}

fn parse_images(s: &str) -> Result<ImageMode, String> {
    match s {
        "viewer" => Ok(ImageMode::ViewerScheme),
        "passthrough" => Ok(ImageMode::Passthrough),
        other => Err(format!("unknown image mode: {other}")),
    }
}

fn parse_buttons(s: &str) -> Result<CodeButtons, String> {
    match s {
        "viewer" => Ok(CodeButtons::Viewer),
        "copy" | "copy-only" => Ok(CodeButtons::CopyOnly),
        "none" => Ok(CodeButtons::None),
        other => Err(format!("unknown code-buttons mode: {other}")),
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("usage: markdown-reformed <render|batch|css> [options]".into());
    };
    match cmd {
        "render" => {
            let mut opts = HtmlOptions::web();
            for arg in &args[1..] {
                match arg.as_str() {
                    "--preset=viewer" => opts = HtmlOptions::viewer(),
                    "--preset=export" => opts = HtmlOptions::export(),
                    "--preset=web" => opts = HtmlOptions::web(),
                    "--raw-html" => opts.allow_raw_html = true,
                    "--no-raw-html" => opts.allow_raw_html = false,
                    "--smart-punctuation" => opts.smart_punctuation = true,
                    "--no-smart-punctuation" => opts.smart_punctuation = false,
                    "--no-gutter" => opts.code_gutter = false,
                    "--gutter" => opts.code_gutter = true,
                    "--wrapper" => opts.wrapper = true,
                    "--no-wrapper" => opts.wrapper = false,
                    "--interactive" => opts.interactive = true,
                    s if s.starts_with("--math=") => {
                        opts.math_engine = parse_math(&s["--math=".len()..])?;
                    }
                    s if s.starts_with("--images=") => {
                        opts.image_mode = parse_images(&s["--images=".len()..])?;
                    }
                    s if s.starts_with("--code-buttons=") => {
                        opts.code_buttons = parse_buttons(&s["--code-buttons=".len()..])?;
                    }
                    other => return Err(format!("unknown flag: {other}")),
                }
            }
            let mut input = String::new();
            io::stdin()
                .read_to_string(&mut input)
                .map_err(|e| format!("failed reading stdin: {e}"))?;
            let html = render_markdown_with_cached(&input, &opts, None);
            io::stdout()
                .write_all(html.as_bytes())
                .map_err(|e| format!("failed writing stdout: {e}"))?;
            Ok(())
        }
        "batch" => {
            let mut input = String::new();
            io::stdin()
                .read_to_string(&mut input)
                .map_err(|e| format!("failed reading stdin: {e}"))?;
            let req: BatchRequest =
                serde_json::from_str(&input).map_err(|e| format!("invalid batch JSON: {e}"))?;
            let opts = req.options.into_html_options()?;
            let mut cache = CodeHighlightCache::new();
            let outputs: Vec<String> = req
                .inputs
                .iter()
                .map(|md| render_markdown_with_cached(md, &opts, Some(&mut cache)))
                .collect();
            let resp = BatchResponse { outputs };
            serde_json::to_writer(io::stdout(), &resp)
                .map_err(|e| format!("failed writing batch JSON: {e}"))?;
            Ok(())
        }
        "css" => {
            let mut paper = Paper::Themed;
            for arg in &args[1..] {
                match arg.as_str() {
                    "--paper=themed" => paper = Paper::Themed,
                    "--paper=white" => paper = Paper::White,
                    other => return Err(format!("unknown flag: {other}")),
                }
            }
            let css = style_sheet(paper);
            io::stdout()
                .write_all(css.as_bytes())
                .map_err(|e| format!("failed writing stdout: {e}"))?;
            Ok(())
        }
        other => Err(format!("unknown command: {other}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("markdown-reformed: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_options_web_with_typst_renders_cleanly() {
        let opts = JsonOptions {
            preset: Some("web".into()),
            math: Some("typst".into()),
            ..Default::default()
        }
        .into_html_options()
        .unwrap();
        let html = render_markdown_with_cached("Hello $\"LaTeX\"$ -- world", &opts, None);
        assert!(html.contains("typst-doc typst-inline"), "{html}");
        assert!(html.contains("–"), "{html}");
    }
}
