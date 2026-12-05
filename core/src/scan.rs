//! Top-level block scanner.
//!
//! Finds the boundaries of top-level CommonMark + GFM blocks in one linear
//! pass over the bytes, without inline parsing. The scanner is *conservative*:
//! where it cannot be sure two constructs are separate top-level blocks it
//! merges them. A merged block renders correctly (it is parsed as a unit);
//! a wrong split would not. The parity suite checks the property that matters:
//! every boundary emitted here is a top-level boundary for pulldown-cmark.
//!
//! Every emitted block starts in a fresh parser state, so each block start is
//! a restart point for incremental scanning.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    FrontMatter = 0,
    Heading = 1,
    Paragraph = 2,
    Fence = 3,
    IndentedCode = 4,
    List = 5,
    Quote = 6,
    Table = 7,
    Break = 8,
    Html = 9,
    RefDef = 10,
    Footnote = 11,
}

impl Kind {
    pub fn from_u8(v: u8) -> Kind {
        match v {
            0 => Kind::FrontMatter,
            1 => Kind::Heading,
            2 => Kind::Paragraph,
            3 => Kind::Fence,
            4 => Kind::IndentedCode,
            5 => Kind::List,
            6 => Kind::Quote,
            7 => Kind::Table,
            8 => Kind::Break,
            9 => Kind::Html,
            10 => Kind::RefDef,
            _ => Kind::Footnote,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::FrontMatter => "front_matter",
            Kind::Heading => "heading",
            Kind::Paragraph => "paragraph",
            Kind::Fence => "fence",
            Kind::IndentedCode => "indented_code",
            Kind::List => "list",
            Kind::Quote => "quote",
            Kind::Table => "table",
            Kind::Break => "break",
            Kind::Html => "html",
            Kind::RefDef => "ref_def",
            Kind::Footnote => "footnote",
        }
    }
}

pub const F_HAS_TASKS: u8 = 1;
pub const F_HAS_REFS: u8 = 2;
pub const F_RESTART: u8 = 4;
pub const F_HAS_LINKS: u8 = 8;
pub const F_TASKS_OVERFLOW: u8 = 16;
pub const F_SETEXT: u8 = 32;
/// A continuation chunk of an oversized block (not a restart point).
pub const F_CONT: u8 = 128;

/// Blocks larger than this are split into chunks, so no window, render or
/// row ever has to take a whole multi-megabyte block (one 10 MB paragraph,
/// a million-item list, an unclosed fence). Tests lower it to exercise chunking.
pub static CHUNK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(32 * 1024);

/// Where to cut an oversized block, as offsets relative to `body`: lists at
/// top-level item starts, other kinds at line starts, a giant single line at
/// whitespace (or anywhere, on a UTF-8 boundary, if it has none).
fn chunk_cuts(body: &[u8], kind: Kind, chunk: usize) -> Vec<usize> {
    let mut cuts = Vec::new();
    let mut from = 0usize;
    while body.len() - from > chunk {
        let target = from + chunk;
        // Searches only near the cut: a single giant line must not be rescanned to its end for every chunk.
        let horizon = (target + chunk * 4).min(body.len());
        let line_cut = |start: usize, accept: &dyn Fn(usize) -> bool| -> Option<usize> {
            let mut p = start;
            while let Some(i) = memchr::memchr(b'\n', &body[p..horizon]) {
                let ls = p + i + 1;
                if ls >= body.len() {
                    return None;
                }
                if accept(ls) {
                    return Some(ls);
                }
                p = ls;
            }
            None
        };
        let at_item = |ls: usize| -> bool {
            let l = Line { start: ls, end: memchr::memchr(b'\n', &body[ls..]).map(|i| ls + i).unwrap_or(body.len()), next: 0 };
            list_marker(body, l).map(|m| m.indent <= 3).unwrap_or(false)
        };
        let any_line = |_: usize| true;
        let mut cut = if kind == Kind::List {
            line_cut(target, &at_item).or_else(|| line_cut(target, &any_line))
        } else {
            line_cut(target, &any_line)
        };
        if cut.map(|c| c - target > chunk * 4).unwrap_or(true) {
            // No line break near: cut at whitespace, else on a character boundary.
            let lim = (target + chunk).min(body.len());
            cut = body[target..lim].iter().position(|&b| b == b' ' || b == b'\t').map(|i| target + i + 1).or_else(|| {
                let mut c = target;
                while c < body.len() && (body[c] & 0xC0) == 0x80 {
                    c += 1;
                }
                Some(c)
            });
        }
        match cut {
            Some(c) if c > from && c < body.len() => {
                cuts.push(c);
                from = c;
            }
            _ => break,
        }
    }
    cuts
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scanned {
    pub offset: usize,
    pub len: usize,
    pub kind: Kind,
    pub level: u8,
    pub flags: u8,
    pub done: u32,
    pub total: u32,
}

#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,  // excluding '\n' (and a trailing '\r')
    next: usize, // start of the following line
}

#[inline]
fn line_at(s: &[u8], pos: usize) -> Line {
    let nl = memchr::memchr(b'\n', &s[pos..]).map(|i| pos + i);
    let (mut end, next) = match nl {
        Some(i) => (i, i + 1),
        None => (s.len(), s.len()),
    };
    if end > pos && s[end - 1] == b'\r' {
        end -= 1;
    }
    Line { start: pos, end, next }
}

/// (indent in columns, index of first non-whitespace byte)
#[inline]
fn indent(s: &[u8], l: Line) -> (usize, usize) {
    let mut col = 0;
    let mut i = l.start;
    while i < l.end {
        match s[i] {
            b' ' => col += 1,
            b'\t' => col = (col / 4 + 1) * 4,
            _ => break,
        }
        i += 1;
    }
    (col, i)
}

#[inline]
fn is_blank(s: &[u8], l: Line) -> bool {
    indent(s, l).1 == l.end
}

fn atx(s: &[u8], l: Line) -> Option<u8> {
    let (col, p) = indent(s, l);
    if col > 3 {
        return None;
    }
    let mut n = 0;
    while p + n < l.end && s[p + n] == b'#' {
        n += 1;
    }
    if (1..=6).contains(&n) && (p + n == l.end || s[p + n] == b' ' || s[p + n] == b'\t') {
        Some(n as u8)
    } else {
        None
    }
}

/// (fence char, run length)
fn fence_open(s: &[u8], l: Line) -> Option<(u8, usize)> {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end {
        return None;
    }
    let c = s[p];
    if c != b'`' && c != b'~' {
        return None;
    }
    let mut n = 0;
    while p + n < l.end && s[p + n] == c {
        n += 1;
    }
    if n < 3 {
        return None;
    }
    if c == b'`' && memchr::memchr(b'`', &s[p + n..l.end]).is_some() {
        return None;
    }
    Some((c, n))
}

fn fence_close(s: &[u8], l: Line, c: u8, n: usize) -> bool {
    let (col, p) = indent(s, l);
    if col > 3 {
        return false;
    }
    let mut k = 0;
    while p + k < l.end && s[p + k] == c {
        k += 1;
    }
    k >= n && s[p + k..l.end].iter().all(|&b| b == b' ' || b == b'\t')
}

fn thematic(s: &[u8], l: Line) -> bool {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end {
        return false;
    }
    let c = s[p];
    if c != b'*' && c != b'-' && c != b'_' {
        return false;
    }
    let mut n = 0;
    for &b in &s[p..l.end] {
        if b == c {
            n += 1;
        } else if b != b' ' && b != b'\t' {
            return false;
        }
    }
    n >= 3
}

fn setext(s: &[u8], l: Line) -> Option<u8> {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end {
        return None;
    }
    let c = s[p];
    if c != b'=' && c != b'-' {
        return None;
    }
    let mut i = p;
    while i < l.end && s[i] == c {
        i += 1;
    }
    if s[i..l.end].iter().all(|&b| b == b' ' || b == b'\t') {
        Some(if c == b'=' { 1 } else { 2 })
    } else {
        None
    }
}

fn quote_start(s: &[u8], l: Line) -> bool {
    let (col, p) = indent(s, l);
    col <= 3 && p < l.end && s[p] == b'>'
}

#[derive(Clone, Copy, Debug)]
struct Marker {
    /// bullet char, or the ordered delimiter ('.' / ')')
    ch: u8,
    indent: usize,
    content_col: usize,
    ordered: bool,
    start_one: bool,
    empty: bool,
}

fn list_marker(s: &[u8], l: Line) -> Option<Marker> {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end {
        return None;
    }
    let c = s[p];
    let mut ch = c;
    let (mut q, ordered, start_one) = if c == b'-' || c == b'+' || c == b'*' {
        (p + 1, false, false)
    } else if c.is_ascii_digit() {
        let mut q = p;
        while q < l.end && s[q].is_ascii_digit() && q - p < 10 {
            q += 1;
        }
        if q - p > 9 || q >= l.end || (s[q] != b'.' && s[q] != b')') {
            return None;
        }
        let one = &s[p..q] == b"1";
        ch = s[q];
        (q + 1, true, one)
    } else {
        return None;
    };
    let marker_end_col = col + (q - p);
    if q < l.end && s[q] != b' ' && s[q] != b'\t' {
        return None;
    }
    // spaces after the marker
    let mut spaces = 0;
    let mut c2 = marker_end_col;
    while q < l.end && (s[q] == b' ' || s[q] == b'\t') {
        let nc = if s[q] == b'\t' { (c2 / 4 + 1) * 4 } else { c2 + 1 };
        spaces += nc - c2;
        c2 = nc;
        q += 1;
    }
    let empty = q >= l.end;
    let content_col = if empty || spaces > 4 { marker_end_col + 1 } else { marker_end_col + spaces };
    Some(Marker { ch, indent: col, content_col, ordered, start_one, empty })
}

fn ieq_prefix(hay: &[u8], needle: &[u8]) -> bool {
    hay.len() >= needle.len() && hay[..needle.len()].eq_ignore_ascii_case(needle)
}

fn contains_ci(hay: &[u8], needle: &[u8]) -> bool {
    if needle.len() > hay.len() {
        return false;
    }
    hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

const HTML6: &[&str] = &[
    "address", "article", "aside", "base", "basefont", "blockquote", "body", "caption", "center",
    "col", "colgroup", "dd", "details", "dialog", "dir", "div", "dl", "dt", "fieldset",
    "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5",
    "h6", "head", "header", "hr", "html", "iframe", "legend", "li", "link", "main", "menu",
    "menuitem", "nav", "noframes", "ol", "optgroup", "option", "p", "param", "search", "section",
    "summary", "table", "tbody", "td", "tfoot", "th", "thead", "title", "tr", "track", "ul",
];

/// HTML block start condition 1..=7 (CommonMark §4.6).
fn html_start(s: &[u8], l: Line) -> Option<u8> {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end || s[p] != b'<' {
        return None;
    }
    let r = &s[p + 1..l.end];
    for t in ["pre", "script", "style", "textarea"] {
        if ieq_prefix(r, t.as_bytes()) {
            let after = r.get(t.len()).copied();
            if after.is_none() || matches!(after, Some(b' ' | b'\t' | b'>')) {
                return Some(1);
            }
        }
    }
    if r.starts_with(b"!--") {
        return Some(2);
    }
    if r.starts_with(b"?") {
        return Some(3);
    }
    if r.len() >= 2 && r[0] == b'!' && r[1].is_ascii_alphabetic() {
        return Some(4);
    }
    if r.starts_with(b"![CDATA[") {
        return Some(5);
    }
    let r2 = if r.first() == Some(&b'/') { &r[1..] } else { r };
    let mut n = 0;
    while n < r2.len() && (r2[n].is_ascii_alphanumeric() || r2[n] == b'-') {
        n += 1;
    }
    if n > 0 {
        let name = &r2[..n];
        let after = r2.get(n).copied();
        let ends_ok = after.is_none()
            || matches!(after, Some(b' ' | b'\t' | b'>'))
            || (after == Some(b'/') && r2.get(n + 1) == Some(&b'>'));
        if ends_ok && HTML6.iter().any(|t| name.eq_ignore_ascii_case(t.as_bytes())) {
            return Some(6);
        }
        // Condition 7, simplified: a tag name followed by the rest of a tag,
        // and the line ends with '>' (whitespace aside). Over-approximation is
        // safe only where it does not split; type 7 never interrupts a paragraph.
        if r2[0].is_ascii_alphabetic() {
            let t = trim_end(&s[p..l.end]);
            if t.last() == Some(&b'>') && !t[1..].contains(&b'<') {
                return Some(7);
            }
        }
    }
    None
}

fn html_end(kind: u8, line: &[u8]) -> bool {
    match kind {
        1 => {
            contains_ci(line, b"</script>")
                || contains_ci(line, b"</pre>")
                || contains_ci(line, b"</style>")
                || contains_ci(line, b"</textarea>")
        }
        2 => memchr::memmem::find(line, b"-->").is_some(),
        3 => memchr::memmem::find(line, b"?>").is_some(),
        4 => memchr::memchr(b'>', line).is_some(),
        5 => memchr::memmem::find(line, b"]]>").is_some(),
        _ => false,
    }
}

fn trim_end(b: &[u8]) -> &[u8] {
    let mut e = b.len();
    while e > 0 && matches!(b[e - 1], b' ' | b'\t' | b'\r') {
        e -= 1;
    }
    &b[..e]
}

/// `[label]: destination` on one line: a link reference definition start
/// (a `[^x]:` that is not a valid footnote counts as one too).
fn refdef_start(s: &[u8], l: Line) -> bool {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end || s[p] != b'[' {
        return false;
    }
    if s.get(p + 1) == Some(&b'^') && footnote_start(s, l) {
        return false;
    }
    let mut i = p + 1;
    while i < l.end && s[i] != b']' {
        if s[i] == b'\\' {
            i += 1;
        }
        i += 1;
    }
    if i <= p + 1 || i + 1 >= l.end || s[i + 1] != b':' {
        return false;
    }
    // a destination on the same line
    s[i + 2..l.end].iter().any(|&b| b != b' ' && b != b'\t')
}

/// What follows `]:` on a definition line.
fn def_tail(s: &[u8], l: Line) -> &[u8] {
    let (_, p) = indent(s, l);
    match memchr::memmem::find(&s[p..l.end], b"]:") {
        Some(i) => &s[p + i + 2..l.end],
        None => &[],
    }
}

/// If `tail` (destination and title, or a title alone) opens a title it does
/// not close, the closing character.
fn open_title(tail: &[u8]) -> Option<u8> {
    let mut i = 0;
    while i < tail.len() && (tail[i] == b' ' || tail[i] == b'\t') {
        i += 1;
    }
    // skip a destination unless the tail starts with the title itself
    if i < tail.len() && !matches!(tail[i], b'"' | b'\'' | b'(') {
        if tail[i] == b'<' {
            while i < tail.len() && tail[i] != b'>' {
                i += 1;
            }
            i += 1;
        } else {
            while i < tail.len() && tail[i] != b' ' && tail[i] != b'\t' {
                i += 1;
            }
        }
        while i < tail.len() && (tail[i] == b' ' || tail[i] == b'\t') {
            i += 1;
        }
    }
    if i >= tail.len() {
        return None;
    }
    let close = match tail[i] {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    if memchr::memchr(close, &tail[i + 1..]).is_some() {
        None
    } else {
        Some(close)
    }
}

/// A paragraph that opens with something shaped like a definition, whose
/// label may run over several lines (`[foo\nbar]:`). Such blocks produce no
/// parser events at their start; they are still valid restart points.
fn refdef_like(s: &[u8], l: Line) -> bool {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end || s[p] != b'[' {
        return false;
    }
    let mut i = p + 1;
    let lim = (p + 1000).min(s.len());
    while i < lim {
        match s[i] {
            b'\\' => i += 1,
            b']' => return s.get(i + 1) == Some(&b':'),
            b'[' => return false,
            b'\n' if is_blank(s, line_at(s, i + 1)) => return false,
            _ => {}
        }
        i += 1;
    }
    false
}

fn footnote_start(s: &[u8], l: Line) -> bool {
    let (col, p) = indent(s, l);
    if col > 3 || p + 2 >= l.end || s[p] != b'[' || s[p + 1] != b'^' {
        return false;
    }
    match memchr::memchr(b']', &s[p..l.end]) {
        Some(i) => i > 2 && s.get(p + i + 1) == Some(&b':'),
        None => false,
    }
}

/// GFM table delimiter row (at least one pipe, one dash per cell).
fn table_delim(s: &[u8], l: Line) -> bool {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end {
        return false;
    }
    let row = trim_end(&s[p..l.end]);
    if !row.contains(&b'|') || !row.contains(&b'-') {
        return false;
    }
    row.iter().all(|&b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

/// Would this line end a paragraph (as a new block) rather than continue it?
fn interrupts_paragraph(s: &[u8], l: Line) -> bool {
    let (col, p) = indent(s, l);
    if col > 3 || p >= l.end {
        return false;
    }
    if atx(s, l).is_some() || fence_open(s, l).is_some() || thematic(s, l) || quote_start(s, l) {
        return true;
    }
    if let Some(k) = html_start(s, l) {
        if k <= 6 {
            return true;
        }
    }
    if footnote_start(s, l) {
        return true;
    }
    if let Some(m) = list_marker(s, l) {
        if !m.empty && (!m.ordered || m.start_one) {
            return true;
        }
    }
    false
}

/// Counts GFM task items (`- [ ]`, `1. [x]`) in a block's lines, looking
/// through any `>` prefixes.
pub fn count_tasks(s: &[u8], start: usize, end: usize) -> (u32, u32) {
    let mut done = 0;
    let mut total = 0;
    let mut pos = start;
    while pos < end {
        let l = line_at(s, pos);
        let l = Line { end: l.end.min(end), ..l };
        if let Some((d, _)) = task_on_line(s, l.start, l.end) {
            total += 1;
            if d {
                done += 1;
            }
        }
        if l.next <= pos {
            break;
        }
        pos = l.next;
    }
    (done, total)
}

/// If the line holds a task item, (is done, byte offset of the char in the brackets).
pub fn task_on_line(s: &[u8], start: usize, end: usize) -> Option<(bool, usize)> {
    let mut i = start;
    loop {
        while i < end && (s[i] == b' ' || s[i] == b'\t') {
            i += 1;
        }
        if i < end && s[i] == b'>' {
            i += 1;
            continue;
        }
        break;
    }
    if i >= end {
        return None;
    }
    let c = s[i];
    if c == b'-' || c == b'+' || c == b'*' {
        i += 1;
    } else if c.is_ascii_digit() {
        let st = i;
        while i < end && s[i].is_ascii_digit() && i - st < 9 {
            i += 1;
        }
        if i >= end || (s[i] != b'.' && s[i] != b')') {
            return None;
        }
        i += 1;
    } else {
        return None;
    }
    let sp = i;
    while i < end && (s[i] == b' ' || s[i] == b'\t') {
        i += 1;
    }
    if i == sp || i + 3 > end || s[i] != b'[' || s[i + 2] != b']' {
        return None;
    }
    let m = s[i + 1];
    if m != b' ' && m != b'x' && m != b'X' {
        return None;
    }
    if i + 3 < end && s[i + 3] != b' ' && s[i + 3] != b'\t' {
        return None;
    }
    Some((m != b' ', i + 1))
}

fn has_link_syntax(b: &[u8]) -> bool {
    memchr::memchr(b'[', b).is_some() || memchr::memchr(b'<', b).is_some()
}

/// Front matter must close within this many bytes of the start of the file.
pub const FRONT_MATTER_REACH: usize = 64 * 1024;

/// Whether a line may sit inside YAML front matter: Some(true) for a
/// `key: value` line, Some(false) for a blank, comment, list or indented
/// line, None for anything else (prose).
fn yaml_line(t: &[u8]) -> Option<bool> {
    match t.first() {
        None => return Some(false),
        Some(b' ' | b'\t' | b'#') => return Some(false),
        Some(b'-') if t.len() == 1 || t[1] == b' ' => return Some(false),
        _ => {}
    }
    let mut i = 0;
    while i < t.len() && (t[i].is_ascii_alphanumeric() || matches!(t[i], b'_' | b'-' | b'.' | b' ')) {
        i += 1;
    }
    if i > 0 && i < t.len() && t[i] == b':' && (i + 1 == t.len() || t[i + 1] == b' ') {
        Some(true)
    } else {
        None
    }
}

/// Scans top-level blocks starting at `start`, which must be a fresh state
/// (the start of the file or a block start this scanner emitted). `emit`
/// returns false to stop early.
pub fn scan(s: &[u8], start: usize, mut emit: impl FnMut(Scanned) -> bool) {
    let mut pos = start;
    let n = s.len();
    while pos < n {
        let l = line_at(s, pos);
        if is_blank(s, l) {
            pos = l.next;
            continue;
        }
        let (blk, next) = block_at(s, l);
        let mut blk = blk;
        blk.flags |= F_RESTART;
        let body = &s[blk.offset..blk.offset + blk.len];
        if matches!(blk.kind, Kind::List | Kind::Quote | Kind::Footnote) {
            let (d, t) = count_tasks(s, blk.offset, blk.offset + blk.len);
            if t > 0 {
                blk.flags |= F_HAS_TASKS;
                blk.done = d;
                blk.total = t;
            }
        }
        if !matches!(blk.kind, Kind::Fence | Kind::IndentedCode | Kind::FrontMatter)
            && has_link_syntax(body)
        {
            blk.flags |= F_HAS_LINKS;
        }
        // Lists chunk 4× finer: a list row (one checkbox per item) costs far
        // more to lay out per byte than prose or code.
        let chunk = CHUNK.load(std::sync::atomic::Ordering::Relaxed) / if blk.kind == Kind::List { 4 } else { 1 };
        if blk.len > chunk && !matches!(blk.kind, Kind::FrontMatter | Kind::Heading | Kind::Break) {
            let cuts = chunk_cuts(body, blk.kind, chunk);
            let mut start = 0usize;
            let base = blk.offset;
            for (i, &end) in cuts.iter().chain(std::iter::once(&blk.len)).enumerate() {
                // Trim the blank tail a cut at a line start leaves behind.
                let mut e = end;
                while e > start && matches!(s[base + e - 1], b'\n' | b'\r') {
                    e -= 1;
                }
                let mut c = Scanned { offset: base + start, len: e - start, ..blk };
                c.flags = (blk.flags & !(F_HAS_TASKS | F_HAS_LINKS)) | if i > 0 { F_CONT } else { 0 };
                c.done = 0;
                c.total = 0;
                if matches!(blk.kind, Kind::List | Kind::Quote | Kind::Footnote) {
                    let (d, t) = count_tasks(s, c.offset, c.offset + c.len);
                    if t > 0 {
                        c.flags |= F_HAS_TASKS;
                        c.done = d;
                        c.total = t;
                    }
                }
                if !matches!(blk.kind, Kind::Fence | Kind::IndentedCode) && has_link_syntax(&s[c.offset..c.offset + c.len]) {
                    c.flags |= F_HAS_LINKS;
                }
                if c.len > 0 && !emit(c) {
                    return;
                }
                start = end;
            }
        } else if !emit(blk) {
            return;
        }
        if next <= pos {
            return; // defensive: never loop
        }
        pos = next;
    }
}

fn mk(offset: usize, end: usize, kind: Kind, level: u8) -> Scanned {
    Scanned { offset, len: end - offset, kind, level, flags: 0, done: 0, total: 0 }
}

/// One block starting at non-blank line `l`. Returns the block and the
/// position after its last line.
fn block_at(s: &[u8], l: Line) -> (Scanned, usize) {
    let start = l.start;

    // Front matter: only at the very start of the file.
    if start == 0 && trim_end(&s[l.start..l.end]) == b"---" {
        let mut p = l.next;
        if p < s.len() && !is_blank(s, line_at(s, p)) {
            let mut keyed = false;
            while p < s.len() && p < FRONT_MATTER_REACH {
                let m = line_at(s, p);
                let t = trim_end(&s[m.start..m.end]);
                if t == b"---" || t == b"..." {
                    if keyed {
                        return (mk(start, m.end, Kind::FrontMatter, 0), m.next);
                    }
                    break;
                }
                match yaml_line(t) {
                    Some(true) => keyed = true,
                    Some(false) => {}
                    None => break, // not YAML: an ordinary `---` rule
                }
                p = m.next;
            }
        }
    }

    let (col, _) = indent(s, l);
    if col >= 4 {
        let mut last = l;
        let mut p = l.next;
        while p < s.len() {
            let m = line_at(s, p);
            if is_blank(s, m) {
                p = m.next;
                continue;
            }
            if indent(s, m).0 >= 4 {
                last = m;
                p = m.next;
            } else {
                break;
            }
        }
        return (mk(start, last.end, Kind::IndentedCode, 0), last.next);
    }

    if let Some((c, k)) = fence_open(s, l) {
        let mut p = l.next;
        let mut last = l;
        while p < s.len() {
            let m = line_at(s, p);
            last = m;
            p = m.next;
            if fence_close(s, m, c, k) {
                return (mk(start, m.end, Kind::Fence, 0), m.next);
            }
        }
        // Unclosed: runs to the end of the document.
        let end = trim_trailing_blank(s, start, last.end);
        return (mk(start, end, Kind::Fence, 0), s.len());
    }

    if let Some(level) = atx(s, l) {
        return (mk(start, l.end, Kind::Heading, level), l.next);
    }

    if thematic(s, l) {
        return (mk(start, l.end, Kind::Break, 0), l.next);
    }

    if quote_start(s, l) {
        let mut last = l;
        let mut p = l.next;
        while p < s.len() {
            let m = line_at(s, p);
            if is_blank(s, m) {
                break;
            }
            if quote_start(s, m) || !interrupts_paragraph(s, m) {
                last = m;
                p = m.next;
            } else {
                break;
            }
        }
        return (mk(start, last.end, Kind::Quote, 0), last.next);
    }

    if let Some(kind) = html_start(s, l) {
        let mut last = l;
        if kind <= 5 {
            if html_end(kind, &s[l.start..l.end]) {
                return (mk(start, l.end, Kind::Html, 0), l.next);
            }
            let mut p = l.next;
            while p < s.len() {
                let m = line_at(s, p);
                last = m;
                p = m.next;
                if html_end(kind, &s[m.start..m.end]) {
                    return (mk(start, m.end, Kind::Html, 0), m.next);
                }
            }
            let end = trim_trailing_blank(s, start, last.end);
            return (mk(start, end, Kind::Html, 0), s.len());
        }
        let mut p = l.next;
        while p < s.len() {
            let m = line_at(s, p);
            if is_blank(s, m) {
                break;
            }
            last = m;
            p = m.next;
        }
        return (mk(start, last.end, Kind::Html, 0), last.next);
    }

    if footnote_start(s, l) {
        let (end, next) = continuation_block(s, l, 4);
        return (mk(start, end, Kind::Footnote, 0), next);
    }

    if let Some(m) = list_marker(s, l) {
        let (end, next) = list_block(s, l, m);
        return (mk(start, end, Kind::List, 0), next);
    }

    paragraph(s, l)
}

fn trim_trailing_blank(s: &[u8], start: usize, end: usize) -> usize {
    let mut e = end;
    while e > start && matches!(s[e - 1], b'\n' | b'\r' | b' ' | b'\t') {
        e -= 1;
    }
    // keep whole last line: extend to its end (excluding newline)
    let l = line_at(s, line_start(s, e.saturating_sub(1).max(start)));
    l.end.max(e)
}

fn line_start(s: &[u8], pos: usize) -> usize {
    match memchr::memrchr(b'\n', &s[..pos]) {
        Some(i) => i + 1,
        None => 0,
    }
}

/// Peek the next non-blank line at or after `p`.
fn next_nonblank(s: &[u8], mut p: usize) -> Option<Line> {
    while p < s.len() {
        let m = line_at(s, p);
        if !is_blank(s, m) {
            return Some(m);
        }
        p = m.next;
    }
    None
}

fn list_block(s: &[u8], l: Line, m: Marker) -> (usize, usize) {
    let mut w = m.content_col;
    let mut last = l;
    let mut lazy_ok = !m.empty;
    let mut p = l.next;
    while p < s.len() {
        let line = line_at(s, p);
        if is_blank(s, line) {
            let Some(nb) = next_nonblank(s, line.next) else { break };
            let (c, _) = indent(s, nb);
            if c >= w {
                last = nb;
                p = nb.next;
                lazy_ok = true;
                continue;
            }
            if !thematic(s, nb) {
                if let Some(m2) = list_marker(s, nb) {
                    if m2.indent < w && m2.ch == m.ch {
                        w = m2.content_col;
                        last = nb;
                        p = nb.next;
                        lazy_ok = !m2.empty;
                        continue;
                    }
                }
            }
            break;
        }
        let (c, _) = indent(s, line);
        if c >= w {
            last = line;
            p = line.next;
            lazy_ok = true;
            continue;
        }
        if thematic(s, line) {
            break;
        }
        if let Some(m2) = list_marker(s, line) {
            if m2.ch != m.ch {
                break; // another bullet or delimiter starts a new list
            }
            w = m2.content_col;
            last = line;
            p = line.next;
            lazy_ok = !m2.empty;
            continue;
        }
        if lazy_ok && !interrupts_paragraph(s, line) {
            last = line;
            p = line.next;
            continue;
        }
        break;
    }
    (last.end, last.next)
}

/// A block whose continuation lines are indented by `w` (footnotes), with
/// lazy paragraph continuation.
fn continuation_block(s: &[u8], l: Line, w: usize) -> (usize, usize) {
    let mut last = l;
    let mut p = l.next;
    while p < s.len() {
        let line = line_at(s, p);
        if is_blank(s, line) {
            match next_nonblank(s, line.next) {
                Some(nb) if indent(s, nb).0 >= w => {
                    last = nb;
                    p = nb.next;
                    continue;
                }
                _ => break,
            }
        }
        if indent(s, line).0 >= w || !interrupts_paragraph(s, line) {
            last = line;
            p = line.next;
            continue;
        }
        break;
    }
    (last.end, last.next)
}

fn paragraph(s: &[u8], l: Line) -> (Scanned, usize) {
    let start = l.start;
    let mut flags = 0;
    if refdef_like(s, l) {
        flags |= F_HAS_REFS;
    }
    // Leading definitions are split off: what follows them starts a fresh
    // paragraph (which may be a setext heading or a table).
    if refdef_start(s, l) {
        let mut last = l;
        let mut open = open_title(def_tail(s, l));
        let mut p = l.next;
        while p < s.len() {
            let m = line_at(s, p);
            if is_blank(s, m) {
                break;
            }
            let body = &s[indent(s, m).1..m.end];
            if let Some(c) = open {
                // inside a title that spans lines
                if memchr::memchr(c, body).is_some() {
                    open = None;
                }
                last = m;
                p = m.next;
                continue;
            }
            if interrupts_paragraph(s, m) {
                break;
            }
            if refdef_start(s, m) {
                open = open_title(def_tail(s, m));
            } else if matches!(body.first(), Some(b'"' | b'\'' | b'(')) {
                open = open_title(body);
            } else if body.first() != Some(&b'<') {
                break;
            }
            last = m;
            p = m.next;
        }
        if open.is_some() {
            // An unterminated title: not a clean split point; keep it whole.
            let (b, next) = plain_paragraph(s, l, F_HAS_REFS);
            return (b, next);
        }
        let mut b = mk(start, last.end, Kind::RefDef, 0);
        b.flags = F_HAS_REFS;
        return (b, last.next);
    }
    plain_paragraph(s, l, flags)
}

fn plain_paragraph(s: &[u8], l: Line, flags: u8) -> (Scanned, usize) {
    let start = l.start;
    let mut table = false;
    let mut lines = 1usize;
    let mut last = l;
    let mut p = l.next;
    while p < s.len() {
        let m = line_at(s, p);
        if is_blank(s, m) {
            break;
        }
        if !table {
            if let Some(level) = setext(s, m) {
                let mut b = mk(start, m.end, Kind::Heading, level);
                b.flags = flags | F_SETEXT;
                return (b, m.next);
            }
            if table_delim(s, m) && lines >= 1 {
                table = true;
                last = m;
                p = m.next;
                lines += 1;
                continue;
            }
        }
        if interrupts_paragraph(s, m) {
            break;
        }
        last = m;
        p = m.next;
        lines += 1;
    }
    let kind = if table { Kind::Table } else { Kind::Paragraph };
    let mut b = mk(start, last.end, kind, 0);
    b.flags = flags;
    (b, last.next)
}

/// The plain text of a heading block (ATX markers or setext underline removed).
/// Inline Markdown as plain text: the text and code of the inline events,
/// with soft and hard breaks as spaces and inline HTML left out.
pub fn inline_plain(src: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser};
    let mut out = String::with_capacity(src.len());
    for ev in Parser::new_ext(src, Options::ENABLE_STRIKETHROUGH) {
        match ev {
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    let plain = out.trim();
    if plain.is_empty() { src.trim().to_string() } else { plain.to_string() }
}

pub fn heading_text(block: &[u8], setext_flag: bool) -> String {
    let text = if setext_flag {
        let mut t = block;
        if let Some(i) = memchr::memrchr(b'\n', trim_end(t)) {
            t = &t[..i];
        }
        String::from_utf8_lossy(t)
            .lines()
            .map(|x| x.trim())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        let s = String::from_utf8_lossy(block);
        let s = s.trim().trim_start_matches('#').trim();
        // closing sequence: spaces then #'s at the end
        let t = s.trim_end_matches('#');
        let t = if t.len() < s.len() && (t.is_empty() || t.ends_with(' ') || t.ends_with('\t')) {
            t.trim_end()
        } else {
            s
        };
        t.to_string()
    };
    text
}

/// Every label defined by `[label]:` lines in a ref-def block, normalized.
pub fn ref_labels(block: &[u8]) -> Vec<(String, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < block.len() {
        let l = line_at(block, pos);
        if refdef_start(block, l) {
            let (_, p) = indent(block, l);
            if let Some(i) = memchr::memchr(b']', &block[p..l.end]) {
                let label = normalize_label(&block[p + 1..p + i]);
                // The definition runs to the next refdef line or the end.
                let mut e = l.end;
                let mut q = l.next;
                while q < block.len() {
                    let m = line_at(block, q);
                    if refdef_start(block, m) {
                        break;
                    }
                    e = m.end;
                    q = m.next;
                }
                out.push((label, l.start..e));
            }
        }
        pos = l.next;
    }
    out
}

pub fn normalize_label(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<(Kind, String)> {
        let mut v = Vec::new();
        scan(src.as_bytes(), 0, |b| {
            v.push((b.kind, src[b.offset..b.offset + b.len].to_string()));
            true
        });
        v
    }

    #[test]
    fn basic_blocks() {
        let k = kinds("# Title\n\nPara one\nline two\n\n- a\n- b\n\n```rs\ncode\n\n```\n\n> q\nlazy\n\n---\n");
        let names: Vec<_> = k.iter().map(|x| x.0).collect();
        assert_eq!(
            names,
            vec![Kind::Heading, Kind::Paragraph, Kind::List, Kind::Fence, Kind::Quote, Kind::Break]
        );
        assert_eq!(k[3].1, "```rs\ncode\n\n```");
    }

    #[test]
    fn setext_and_table() {
        let k = kinds("Title\n=====\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\npara\n---\n");
        assert_eq!(k[0].0, Kind::Heading);
        assert_eq!(k[1].0, Kind::Table);
        assert_eq!(k[2].0, Kind::Heading);
    }

    #[test]
    fn list_continuation_across_blank() {
        let k = kinds("- a\n\n  more\n- b\n\nafter\n");
        assert_eq!(k.len(), 2);
        assert_eq!(k[0].0, Kind::List);
        assert_eq!(k[1].1, "after");
    }

    #[test]
    fn tasks_counted() {
        let mut got = None;
        scan(b"- [ ] one\n- [x] two\n  - [X] three\n- plain\n", 0, |b| {
            got = Some((b.done, b.total));
            true
        });
        assert_eq!(got, Some((2, 3)));
    }

    #[test]
    fn front_matter() {
        let k = kinds("---\ntitle: x\nstatus: draft\n---\n\n# H\n");
        assert_eq!(k[0].0, Kind::FrontMatter);
        assert_eq!(k[1].0, Kind::Heading);
    }

    #[test]
    fn heading_texts() {
        assert_eq!(heading_text(b"## Hello ##", false), "Hello");
        assert_eq!(heading_text(b"# C#", false), "C#");
        assert_eq!(heading_text(b"Two\nlines\n===", true), "Two lines");
        assert_eq!(inline_plain("4.1 `gloss web`: the *bridge* &amp; [link](x.md) \\*not em\\*"), "4.1 gloss web: the bridge & link *not em*");
        assert_eq!(inline_plain("C#"), "C#");
    }
}
