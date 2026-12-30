//! Shared GTK4 CSS for editorial Markdown blocks rendered by `markdown-reformed-gtk4`.
//!
//! Host applications customize colors by defining `--md-on-surface`,
//! `--md-on-surface-variant`, `--md-primary`, `--md-on-primary`, `--md-error`,
//! `--md-card`, `--md-surface-high`, and `--md-outline` on `:root` or an
//! ancestor container (e.g., mapping them directly to Material 3 Expressive
//! tonal roles).

/// Return the base GTK4 CSS stylesheet for `.md` containers.
pub fn base_css() -> &'static str {
    r#"
.md {
  font-family: "Reforma 1969", "Reforma 2018", "EB Garamond", Georgia, serif;
  color: var(--md-on-surface);
}
.md-p {
  font-size: 20px;
  line-height: 1.62;
  margin-bottom: 16px;
  font-weight: 400;
}
.md-narrow .md-p {
  font-size: 17px;
  line-height: 1.56;
  margin-bottom: 13px;
}
.md-p-callout {
  font-size: 18px;
  line-height: 1.54;
  margin-bottom: 9px;
}
.md-narrow .md-p-callout {
  font-size: 15.5px;
  line-height: 1.52;
  margin-bottom: 7px;
}
.md > *:last-child,
.md-quote > *:last-child,
.md-callout-body > *:last-child,
.md-details-body > *:last-child,
.md-li-body > *:last-child {
  margin-bottom: 0;
}

.md-drop-cap-row {
  margin-bottom: 16px;
}
.md-drop-cap-letter {
  font-family: "Reforma 1969", "Reforma 2018", "EB Garamond", Georgia, serif;
  font-size: 56px;
  font-weight: 700;
  line-height: 0.84;
  color: var(--md-primary);
  margin-right: 10px;
  margin-top: 2px;
}

.md-heading {
  font-weight: 700;
  line-height: 1.22;
  letter-spacing: -0.005em;
  margin-top: 26px;
  margin-bottom: 10px;
}
.md-narrow .md-heading {
  margin-top: 22px;
  margin-bottom: 8px;
}
.md > .md-heading:first-child {
  margin-top: 0;
}
.md-h1 { font-size: 32px; }
.md-h2 { font-size: 25px; }
.md-h3 { font-size: 21px; }
.md-h4 { font-size: 18.5px; }
.md-h5 { font-size: 17px; color: var(--md-on-surface-variant); }
.md-narrow .md-h1 { font-size: 27px; }
.md-narrow .md-h2 { font-size: 21px; }
.md-narrow .md-h3 { font-size: 18px; }
.md-narrow .md-h4 { font-size: 16px; }
.md-narrow .md-h5 { font-size: 14.5px; color: var(--md-on-surface-variant); }

.md-hr {
  margin-top: 28px;
  margin-bottom: 28px;
  background: var(--md-outline);
  border-radius: 1px;
}
.md-p-group {
  margin-bottom: 14px;
}

.md-list {
  margin-bottom: 14px;
  padding-left: 6px;
}
.md-list-nested {
  margin-top: 4px;
  margin-bottom: 2px;
  padding-left: 16px;
}
.md-li {
  margin-bottom: 6px;
}
.md-list-tight .md-li {
  margin-bottom: 3px;
}
.md-li:last-child {
  margin-bottom: 0;
}
.md-li-body .md-p {
  margin-bottom: 6px;
}
.md-list-bullet {
  font-size: 16px;
  font-weight: 700;
  color: var(--md-on-surface);
  margin-top: 3px;
}
.md-list-num {
  font-size: 15px;
  font-weight: 500;
  font-feature-settings: "tnum";
  color: var(--md-on-surface);
  margin-top: 3px;
}
.md-task {
  font-family: "Symbols Nerd Font", "JetBrainsMono Nerd Font", sans-serif;
  font-size: 18px;
  color: var(--md-on-surface-variant);
  margin-top: 2px;
}
.md-task-done {
  color: var(--md-primary);
}
.md-li-actions {
  margin-top: 4px;
}

.md-quote {
  margin: 14px 0;
  padding: 12px 18px;
  border-left: 3px solid var(--md-primary);
  border-top: 1px solid alpha(var(--md-primary), 0.16);
  border-right: 1px solid alpha(var(--md-primary), 0.16);
  border-bottom: 1px solid alpha(var(--md-primary), 0.16);
  border-radius: 0 12px 12px 0;
  background: var(--md-card);
  font-style: italic;
}

.md-callout {
  margin: 16px 0;
  padding: 14px 18px;
  border-radius: 16px;
  border: 1px solid alpha(var(--md-primary), 0.18);
  border-left: 3px solid var(--md-primary);
  background: var(--md-card);
}
.md-callout-caution {
  border-left-color: var(--md-error);
  border-color: alpha(var(--md-error), 0.25);
  border-left-width: 3px;
}
.md-callout-title {
  font-family: "JetBrains Mono", "JetBrainsMono Nerd Font", monospace;
  font-size: 11.5px;
  font-weight: 700;
  letter-spacing: 0.06em;
  color: var(--md-primary);
  margin-bottom: 6px;
}
.md-callout-caution .md-callout-title {
  color: var(--md-error);
}

.md-details {
  margin: 16px 0;
  padding: 0 16px;
  border-radius: 16px;
  border: 1px solid alpha(var(--md-primary), 0.18);
  background: var(--md-card);
}
.md-details-summary {
  padding: 10px 0;
}
.md-details-arrow {
  color: var(--md-on-surface-variant);
  font-size: 15px;
  margin-top: 3px;
}
.md-details-summary-text {
  font-size: 20px;
}
.md-narrow .md-details-summary-text {
  font-size: 17px;
}
.md-details-body {
  padding-bottom: 12px;
}

.md-code-block {
  margin: 16px 0;
  border-radius: 16px;
  border: 1px solid alpha(var(--md-primary), 0.18);
  background: var(--md-card);
}
.md-code-toolbar {
  padding: 6px 12px;
  border-bottom: 1px solid alpha(var(--md-on-surface), 0.08);
  background: alpha(var(--md-surface-high), 0.45);
}
.md-code-lang {
  font-family: "JetBrains Mono", "JetBrainsMono Nerd Font", monospace;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.05em;
  color: var(--md-on-surface-variant);
}
.md-code-body {
  padding: 14px 16px 14px 10px;
}
.md-code-gutter,
.md-code-text {
  font-family: "JetBrains Mono", "JetBrainsMono Nerd Font", monospace;
  font-size: 14.5px;
  line-height: 1.65;
  font-weight: 400;
}
.md-narrow .md-code-gutter,
.md-narrow .md-code-text {
  font-size: 13.5px;
}
.md-code-gutter {
  color: alpha(var(--md-on-surface-variant), 0.62);
  font-feature-settings: "tnum";
  padding-right: 16px;
  min-width: 24px;
}
.md-code-btn {
  padding: 3px 10px;
  min-height: 0;
  min-width: 0;
  border-radius: 999px;
  border: 1px solid alpha(var(--md-primary), 0.28);
  background: alpha(var(--md-surface-high), 0.72);
  color: var(--md-on-surface-variant);
  font-family: "JetBrains Mono", "JetBrainsMono Nerd Font", monospace;
  font-size: 11px;
  font-weight: 600;
  box-shadow: none;
  transition: background-color 120ms, color 120ms, border-color 120ms;
}
.md-code-btn:hover {
  background: var(--md-surface-high);
  color: var(--md-on-surface);
  border-color: var(--md-primary);
}
.md-code-btn-run {
  color: var(--md-primary);
}
.md-code-output {
  border-top: 1px solid alpha(var(--md-on-surface), 0.1);
  padding: 10px 14px;
  background: alpha(var(--md-surface-high), 0.35);
}

.md-table-scroll {
  margin: 16px 0;
  border-radius: 16px;
  border: 1px solid alpha(var(--md-primary), 0.18);
  background: var(--md-card);
}
.md-th {
  font-family: "JetBrains Mono", "JetBrainsMono Nerd Font", monospace;
  font-size: 11.5px;
  font-weight: 600;
  letter-spacing: 0.04em;
  padding: 9px 12px;
  background: alpha(var(--md-surface-high), 0.58);
  border-bottom: 1px solid alpha(var(--md-on-surface), 0.1);
}
.md-td {
  padding: 8px 12px;
  font-size: 16.5px;
  line-height: 1.5;
  border-bottom: 1px solid alpha(var(--md-on-surface), 0.08);
}
.md-narrow .md-td {
  font-size: 14.5px;
}
.md-td-last {
  border-bottom: none;
}

.md-math-display {
  margin: 16px 0;
  padding: 14px 18px;
  border-radius: 16px;
  border: 1px solid alpha(var(--md-primary), 0.18);
  background: var(--md-card);
}
.md-math-display mathview {
  color: var(--md-on-surface);
}
.md-math-fallback {
  font-family: "JetBrains Mono", "JetBrainsMono Nerd Font", monospace;
  font-size: 14px;
  color: var(--md-on-surface-variant);
}

.md-footnote {
  margin-top: 12px;
  padding-top: 10px;
  border-top: 1px solid alpha(var(--md-on-surface), 0.1);
}
.md-footnote-num {
  font-size: 13px;
  font-weight: 700;
  color: var(--md-primary);
  margin-top: 2px;
}

.md-image {
  margin: 14px 0;
}
.md-image-frame {
  border-radius: 12px;
  border: 1px solid alpha(var(--md-on-surface), 0.1);
}
.md-disarmed-image {
  margin: 6px 0 12px;
  padding: 5px 12px;
  border-radius: 999px;
  border: 1px dashed alpha(var(--md-primary), 0.45);
  background: var(--md-card);
  color: var(--md-primary);
  font-family: "JetBrains Mono", "JetBrainsMono Nerd Font", monospace;
  font-size: 12px;
}
.md-disarmed-icon {
  font-family: "Symbols Nerd Font", "JetBrainsMono Nerd Font", sans-serif;
  font-size: 13px;
  color: var(--md-primary);
}
"#
}
