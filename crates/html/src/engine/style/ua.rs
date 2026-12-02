//! Chrome/Blink-compatible User-Agent default stylesheet.

use std::sync::LazyLock;

use crate::engine::style::parser::{MediaContext, ParsedStylesheet, parse_stylesheet};

const UA_CSS: &str = r#"
head, title, meta, link, style, script, noscript, template, param, source { display: none; }
html, body, div, main, header, footer, nav, section, article, aside, figure, figcaption,
hgroup, address, details, summary, form, fieldset, legend, dl, dt, dd, center { display: block; }
dialog { display: none; }
dialog[open] { display: block; }
html { font-size: 16px; color: #000000; }
body { margin: 8px; }
center { text-align: -webkit-center; }
dd { margin-left: 40px; }
p { display: block; margin: 1em 0; }
h1 { display: block; font-size: 2em; font-weight: 700; margin: 0.67em 0; }
h2 { display: block; font-size: 1.5em; font-weight: 700; margin: 0.83em 0; }
h3 { display: block; font-size: 1.17em; font-weight: 700; margin: 1em 0; }
h4 { display: block; font-size: 1em; font-weight: 700; margin: 1.33em 0; }
h5 { display: block; font-size: 0.83em; font-weight: 700; margin: 1.67em 0; }
h6 { display: block; font-size: 0.67em; font-weight: 700; margin: 2.33em 0; }
ul, ol, menu, dir { display: block; margin: 1em 0; padding-left: 40px; }
ul ul, ol ul, ul ol, ol ol { margin-top: 0; margin-bottom: 0; }
li { display: list-item; }
blockquote { display: block; margin: 1em 40px; }
dl { margin: 1em 0; }
figure { margin: 1em 40px; }
pre { display: block; font-family: monospace; white-space: pre; margin: 1em 0; }
xmp, listing, plaintext { display: block; font-family: monospace; white-space: pre; margin: 1em 0; }
code, kbd, samp, tt { font-family: monospace; }
strong, b { font-weight: 700; }
em, i, cite, var, dfn { font-style: italic; }
small { font-size: smaller; }
big { font-size: larger; }
sub { vertical-align: sub; font-size: smaller; }
sup { vertical-align: super; font-size: smaller; }
u, ins { text-decoration: underline; }
s, strike, del { text-decoration: line-through; }
address { font-style: italic; }
mark { background-color: #ffff00; color: #000000; }
a[href] { color: #0000ee; text-decoration: underline; cursor: pointer; }
a[href]:visited { color: #551a8b; }
hr { display: block; border: 1px inset #808080; margin: 0.5em auto; }
table { display: table; border-collapse: separate; border-spacing: 2px; box-sizing: border-box; text-indent: initial; }
caption { display: table-caption; text-align: center; }
thead { display: table-header-group; }
tbody { display: table-row-group; }
tfoot { display: table-footer-group; }
tr { display: table-row; }
th, td { display: table-cell; padding: 1px; vertical-align: middle; }
th { font-weight: 700; text-align: center; }
img, svg, canvas { display: inline-block; }
button, input[type="button"], input[type="submit"], input[type="reset"] {
  display: inline-block;
  padding: 4px 10px;
  border: 1px solid #767676;
  border-radius: 3px;
  background-color: #efefef;
  color: #000000;
  font-size: 13.3px;
  text-align: center;
  cursor: pointer;
}
input, textarea, select {
  display: inline-block;
  padding: 4px 6px;
  border: 1px solid #767676;
  border-radius: 2px;
  background-color: #ffffff;
  color: #000000;
  font-size: 13.3px;
}
input[type="checkbox"], input[type="radio"] {
  width: 14px;
  height: 14px;
  padding: 0;
  cursor: pointer;
}
input[type="hidden"] { display: none; }
label { cursor: default; }
"#;

/// Blink's quirks-mode additions: tables do not inherit font and text settings.
pub const QUIRKS_CSS: &str = "table { font-weight: normal; font-style: normal; font-size: 16px; line-height: normal; white-space: normal; text-align: start; }";

static PARSED_UA: LazyLock<ParsedStylesheet> =
    LazyLock::new(|| parse_stylesheet(UA_CSS, &MediaContext::default()));

pub fn ua_stylesheet() -> &'static ParsedStylesheet {
    &PARSED_UA
}
