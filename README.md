# markdown-reformed

Shared editorial Markdown parser, syntax highlighter, token color table (`assets/code.json`), and math glyph layout (`assets/fonts/Euler-Math.otf`).

Three outputs from one shared parse:
- **HTML** (`render_markdown`, `render_answer`) for web views and exports
- **Typed AST** (`parse`, `parse_with` → `Document` of `Block` and `Inline`) for native renderers (GTK 4, Android)
- **Plain text** (`plain_text`, `markdown_to_plain_text`) for notifications and summaries

## Features

- `math` *(default)*: enables `layout_math` and embeds `EULER_MATH_FONT` (`Euler-Math.otf`).
- `ParseOptions`: opt-in note extensions (`local_images`, `highlights` for `==mark==`, `wikilinks` for `[[link]]`/`![[embed]]`, and `tags` for `#tag`). Default `parse()` keeps all extensions off for strict CommonMark/GFM compatibility.
- `colors`: embedded token palette (`CODE_COLORS_JSON`, `colors::look`, `colors::style_sheet`) shared across web and native consumers.
