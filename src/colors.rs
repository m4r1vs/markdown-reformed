//! Single source of truth for syntax token colors (`assets/code.json`).
//!
//! Web consumers use [`style_sheet`] to emit `--tk-*` CSS rules; native
//! consumers read [`look`] or [`CODE_COLORS_JSON`] directly so every renderer
//! uses the exact same light and dark palette.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::highlight::Token;

/// Raw contents of `assets/code.json`.
pub const CODE_COLORS_JSON: &str = include_str!("../assets/code.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub light: String,
    pub dark: String,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub bold: bool,
}

impl Look {
    /// Hex color (`#rrggbb`) for the active color scheme.
    pub fn color(&self, dark: bool) -> &str {
        if dark { &self.dark } else { &self.light }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paper {
    /// Light, regardless of system color scheme.
    White,
    /// Dynamic `light-dark(...)` rules following CSS `color-scheme`.
    Themed,
}

pub fn looks() -> &'static BTreeMap<String, Look> {
    static LOOKS: OnceLock<BTreeMap<String, Look>> = OnceLock::new();
    LOOKS.get_or_init(|| {
        serde_json::from_str(CODE_COLORS_JSON).expect("assets/code.json has a look for each token")
    })
}

/// Visual style of `token` in both light and dark themes.
pub fn look(token: Token) -> &'static Look {
    let name = token.css_class().trim_start_matches("tk-");
    &looks()[name]
}

/// Emit `--tk-*` variables and `.tk-*` CSS rules for web consumers.
pub fn style_sheet(paper: Paper) -> String {
    let mut css = String::from(":root {\n");
    for token in Token::ALL {
        let Look { light, dark, .. } = look(token);
        let class = token.css_class();
        let _ = match paper {
            Paper::White => writeln!(css, "  --{class}: {light};"),
            Paper::Themed => writeln!(css, "  --{class}: light-dark({light}, {dark});"),
        };
    }
    css.push_str("}\n\n");
    for token in Token::ALL {
        let class = token.css_class();
        let look = look(token);
        let bold = if look.bold { " font-weight: 700;" } else { "" };
        let italic = if look.italic {
            " font-style: italic;"
        } else {
            ""
        };
        let _ = writeln!(css, ".{class} {{ color: var(--{class});{bold}{italic} }}");
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_has_one_valid_look_and_no_extra_keys() {
        let mut names: Vec<_> = Token::ALL
            .iter()
            .map(|token| {
                serde_json::to_value(token)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        names.sort();
        assert_eq!(names, looks().keys().cloned().collect::<Vec<_>>());
        for token in Token::ALL {
            let name = serde_json::to_value(token).unwrap();
            assert_eq!(token.css_class(), format!("tk-{}", name.as_str().unwrap()));
            for color in [&look(token).light, &look(token).dark] {
                let digits = color.strip_prefix('#').expect("hex color #rrggbb");
                assert!(
                    digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{color}"
                );
            }
        }
    }

    #[test]
    fn export_stylesheet_uses_light_colors_without_light_dark() {
        let css = style_sheet(Paper::White);
        assert!(css.contains("  --tk-kw: #ad8301;\n"), "{css}");
        assert!(css.contains(".tk-comment { color: var(--tk-comment); font-style: italic; }\n"));
        assert!(!css.contains("light-dark"));
    }
}
