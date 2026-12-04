//! Rendering of windowed blocks: render ops for native frontends, task
//! markers for writes, and image references. Uses pulldown-cmark on one block
//! at a time; nothing outside the window is parsed.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde_json::{json, Value};
use std::path::Path;

pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
}
// YAML metadata is deliberately off: front matter is recognised by the
// scanner at the start of the file only. pulldown-cmark's option would also
// swallow any `---` … `---` pair later in a document, hiding its text.

/// Byte offset (relative to the block) of the mark inside each task's
/// brackets, in document order, with whether it is checked.
pub fn task_marks(block: &[u8]) -> Vec<(usize, bool)> {
    let text = String::from_utf8_lossy(block);
    let mut out = Vec::new();
    for (ev, range) in Parser::new_ext(&text, options()).into_offset_iter() {
        if let Event::TaskListMarker(done) = ev {
            let b = text.as_bytes();
            if let Some(i) = memchr::memchr(b'[', &b[range.start..range.end.min(b.len())]) {
                let at = range.start + i + 1;
                if at < b.len() && matches!(b[at], b' ' | b'x' | b'X') {
                    out.push((at, done));
                }
            }
        }
    }
    out
}

fn tag_name(t: &Tag) -> (&'static str, Option<Value>) {
    match t {
        Tag::Paragraph => ("p", None),
        Tag::Heading { level, .. } => (
            match *level as u8 {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            },
            None,
        ),
        Tag::BlockQuote(_) => ("quote", None),
        Tag::CodeBlock(k) => (
            "code",
            match k {
                CodeBlockKind::Fenced(lang) if !lang.is_empty() => Some(json!({ "lang": lang.split_whitespace().next().unwrap_or("") })),
                _ => None,
            },
        ),
        Tag::HtmlBlock => ("html", None),
        Tag::List(start) => ("list", start.map(|s| json!({ "start": s }))),
        Tag::Item => ("item", None),
        Tag::FootnoteDefinition(l) => ("fndef", Some(json!({ "label": l.as_ref() }))),
        Tag::Table(al) => (
            "table",
            Some(json!({ "align": al.iter().map(|a| format!("{a:?}").to_lowercase()).collect::<Vec<_>>() })),
        ),
        Tag::TableHead => ("thead", None),
        Tag::TableRow => ("tr", None),
        Tag::TableCell => ("td", None),
        Tag::Emphasis => ("em", None),
        Tag::Strong => ("strong", None),
        Tag::Strikethrough => ("del", None),
        Tag::Superscript => ("sup", None),
        Tag::Subscript => ("sub", None),
        Tag::Link { dest_url, title, .. } => ("link", Some(json!({ "href": dest_url.as_ref(), "title": title.as_ref() }))),
        Tag::Image { dest_url, title, .. } => ("img", Some(json!({ "src": dest_url.as_ref(), "title": title.as_ref() }))),
        Tag::MetadataBlock(_) => ("meta", None),
        Tag::DefinitionList => ("dl", None),
        Tag::DefinitionListTitle => ("dt", None),
        Tag::DefinitionListDefinition => ("dd", None),
    }
}

fn end_name(t: &TagEnd) -> &'static str {
    match t {
        TagEnd::Paragraph => "p",
        TagEnd::Heading(level) => match *level as u8 {
            1 => "h1",
            2 => "h2",
            3 => "h3",
            4 => "h4",
            5 => "h5",
            _ => "h6",
        },
        TagEnd::BlockQuote(_) => "quote",
        TagEnd::CodeBlock => "code",
        TagEnd::HtmlBlock => "html",
        TagEnd::List(_) => "list",
        TagEnd::Item => "item",
        TagEnd::FootnoteDefinition => "fndef",
        TagEnd::Table => "table",
        TagEnd::TableHead => "thead",
        TagEnd::TableRow => "tr",
        TagEnd::TableCell => "td",
        TagEnd::Emphasis => "em",
        TagEnd::Strong => "strong",
        TagEnd::Strikethrough => "del",
        TagEnd::Superscript => "sup",
        TagEnd::Subscript => "sub",
        TagEnd::Link => "link",
        TagEnd::Image => "img",
        TagEnd::MetadataBlock(_) => "meta",
        TagEnd::DefinitionList => "dl",
        TagEnd::DefinitionListTitle => "dt",
        TagEnd::DefinitionListDefinition => "dd",
    }
}

#[derive(Debug, Clone)]
pub struct ImageRef {
    pub src: String,
    pub alt: String,
    pub title: String,
}

/// Render ops for one block. `refs` are link reference definitions appended
/// so that reference links resolve; they produce no ops themselves.
///
/// Ops are compact arrays: `["s", tag, attrs?]`, `["e", tag]`, `["t", text]`,
/// `["c", code]`, `["sb"]` soft break, `["hb"]` hard break, `["hr"]`,
/// `["task", checked, item]`, `["fn", label]`, `["h", raw html shown as text]`.
pub fn block_ops(block: &str, refs: &str) -> (Vec<Value>, Vec<ImageRef>) {
    let text;
    let input: &str = if refs.is_empty() {
        block
    } else {
        text = format!("{block}\n\n{refs}");
        &text
    };
    let mut ops = Vec::new();
    let mut images = Vec::new();
    let mut task = 0usize;
    let mut in_img: Option<ImageRef> = None;
    // Definitions appended after the block resolve its references; anything
    // they produce themselves (a footnote stub) lies past the block and is dropped.
    let limit = block.len();
    for (ev, range) in Parser::new_ext(input, options()).into_offset_iter() {
        if range.start >= limit && !refs.is_empty() {
            continue;
        }
        match ev {
            Event::Start(t) => {
                if let Tag::Image { dest_url, title, .. } = &t {
                    in_img = Some(ImageRef { src: dest_url.to_string(), alt: String::new(), title: title.to_string() });
                }
                let (name, attrs) = tag_name(&t);
                ops.push(match attrs {
                    Some(a) => json!(["s", name, a]),
                    None => json!(["s", name]),
                });
            }
            Event::End(t) => {
                if matches!(t, TagEnd::Image) {
                    if let Some(img) = in_img.take() {
                        images.push(img);
                    }
                }
                ops.push(json!(["e", end_name(&t)]));
            }
            Event::Text(s) => {
                if let Some(img) = in_img.as_mut() {
                    img.alt.push_str(&s);
                }
                ops.push(json!(["t", s.as_ref()]));
            }
            Event::Code(s) => ops.push(json!(["c", s.as_ref()])),
            Event::InlineMath(s) | Event::DisplayMath(s) => ops.push(json!(["c", s.as_ref()])),
            Event::Html(s) | Event::InlineHtml(s) => ops.push(json!(["h", s.as_ref()])),
            Event::FootnoteReference(l) => ops.push(json!(["fn", l.as_ref()])),
            Event::SoftBreak => ops.push(json!(["sb"])),
            Event::HardBreak => ops.push(json!(["hb"])),
            Event::Rule => ops.push(json!(["hr"])),
            Event::TaskListMarker(done) => {
                ops.push(json!(["task", done, task]));
                task += 1;
            }
        }
    }
    (ops, images)
}

/// Link and image targets in `text`, as written, deduplicated.
pub fn link_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for ev in Parser::new_ext(text, options()) {
        if let Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) = ev {
            let s = dest_url.to_string();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    // longest first, so `a/b.md` is replaced before `a`
    out.sort_by_key(|s| std::cmp::Reverse(s.len()));
    out
}

/// Images referenced by a block, without building ops.
pub fn block_images(block: &str, refs: &str) -> Vec<ImageRef> {
    if !block.contains("![") {
        return Vec::new();
    }
    block_ops(block, refs).1
}

#[derive(Debug, Clone)]
pub struct ResolvedImage {
    pub src: String,
    pub alt: String,
    pub remote: bool,
    pub path: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub format: Option<&'static str>,
}

/// Resolves an image source against the document's folder and reads its
/// pixel size from the header (no decoding). Remote images are never touched.
pub fn resolve_image(doc_dir: &Path, img: &ImageRef) -> ResolvedImage {
    let src = img.src.trim();
    let lower = src.to_ascii_lowercase();
    let remote = lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//");
    let mut r = ResolvedImage { src: src.to_string(), alt: img.alt.clone(), remote, path: None, width: None, height: None, format: None };
    if remote || lower.starts_with("data:") {
        return r;
    }
    let raw = src.strip_prefix("file://").unwrap_or(src);
    let decoded = percent_decode(raw);
    let p = if Path::new(&decoded).is_absolute() { Path::new(&decoded).to_path_buf() } else { doc_dir.join(&decoded) };
    if p.is_file() {
        if let Some((w, h, f)) = crate::image::size_of(&p) {
            r.width = Some(w);
            r.height = Some(h);
            r.format = Some(f);
        }
        r.path = Some(p.to_string_lossy().into_owned());
    }
    r
}

/// Decodes `%XX` escapes on bytes (never slicing the string, which panics
/// inside a multi-byte character); invalid escapes are kept as written.
pub fn percent_decode(s: &str) -> String {
    fn hex(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_never_splits_characters() {
        assert_eq!(percent_decode("informe-100%añ.md"), "informe-100%añ.md");
        assert_eq!(percent_decode("a%20b%2"), "a b%2");
        assert_eq!(percent_decode("%e2%9c%93"), "✓");
        assert_eq!(percent_decode("%"), "%");
    }

    #[test]
    fn marks_found() {
        let b = b"- [ ] one\n- [x] two\n";
        let m = task_marks(b);
        assert_eq!(m, vec![(3, false), (13, true)]);
    }

    #[test]
    fn ops_shape() {
        let (ops, imgs) = block_ops("Hello *there* ![a chart](c.png)", "");
        assert!(ops.iter().any(|o| o == &json!(["s", "em"])));
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].alt, "a chart");
    }

    #[test]
    fn footnote_stub_resolves_without_leaking() {
        let (ops, _) = block_ops("See this[^1].", "[^1]: .\n");
        assert!(ops.iter().any(|o| o[0] == "fn" && o[1] == "1"), "{ops:?}");
        assert!(!ops.iter().any(|o| o[0] == "s" && o[1] == "fndef"), "{ops:?}");
    }

    #[test]
    fn refs_resolve() {
        let (ops, _) = block_ops("see [spec]", "[spec]: ./SPEC.md");
        assert!(ops.iter().any(|o| o[0] == "s" && o[1] == "link"));
    }
}
