//! Markdown ⇄ ProseMirror JSON.
//!
//! * Import: GFM (tables, task lists, strikethrough, autolinks), GitHub alerts (`> [!NOTE]`),
//!   `$math$`, Obsidian `[[wikilinks]]` (as `wikilink:` hrefs for the importer to resolve),
//!   front matter (returned separately), `[TOC]`, and the inline HTML that Markdown has no
//!   syntax for (`<u>`, `<sup>`, `<kbd>`, `<img>`, …).
//! * Export: GFM; nodes without a Markdown equivalent degrade to readable text / HTML comments.

use comrak::nodes::{AlertType, ListType, NodeValue, TableAlignment};
use comrak::{Arena, Options, parse_document};

use crate::node::{MAX_DEPTH, Mark, Node, marks, nodes, normalize_text, sanitize_tree, wrap_inline_runs};

/// Result of importing a Markdown document.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownImport {
    pub doc: Node,
    /// Raw front matter (without delimiters), if present.
    pub front_matter: Option<String>,
    /// First level-1 heading text, useful as page title.
    pub title: Option<String>,
}

fn options() -> Options<'static> {
    let mut o = Options::default();
    o.extension.strikethrough = true;
    o.extension.table = true;
    o.extension.autolink = true;
    o.extension.tasklist = true;
    o.extension.superscript = false;
    o.extension.footnotes = false;
    o.extension.alerts = true;
    o.extension.math_dollars = true;
    o.extension.math_code = true;
    o.extension.wikilinks_title_after_pipe = true;
    o.extension.underline = false;
    o.extension.subscript = false;
    o.extension.highlight = true;
    o.extension.front_matter_delimiter = Some("---".to_string());
    o
}

/// Parses Markdown into a ProseMirror document.
pub fn markdown_to_pm(md: &str) -> MarkdownImport {
    let arena = Arena::new();
    let opts = options();
    let root = parse_document(&arena, md, &opts);
    let mut front_matter = None;
    for child in root.children() {
        if let NodeValue::FrontMatter(fm) = &child.data.borrow().value {
            let fm = fm.trim().trim_start_matches("---").trim_end_matches("---").trim().to_string();
            front_matter = Some(fm);
        }
    }
    let content = child_blocks(root, 0);
    let mut doc = Node::doc(wrap_inline_runs(content, true));
    sanitize_tree(&mut doc);
    let title = doc.content.iter().find(|n| n.kind == nodes::HEADING && n.attr_i64("level") == Some(1)).map(crate::text::inline_text);
    MarkdownImport { doc, front_matter, title }
}

type Ast<'a> = comrak::nodes::Node<'a>;

/// All text below `n`, collected iteratively (used when nesting is too deep).
fn flat_text<'a>(n: Ast<'a>) -> String {
    let mut s = String::new();
    for d in n.descendants() {
        match &d.data.borrow().value {
            NodeValue::Text(t) => s.push_str(t),
            NodeValue::Code(c) => s.push_str(&c.literal),
            NodeValue::CodeBlock(c) => s.push_str(&c.literal),
            NodeValue::SoftBreak | NodeValue::LineBreak | NodeValue::Paragraph => s.push(' '),
            _ => {}
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn block<'a>(n: Ast<'a>, depth: usize) -> Vec<Node> {
    if depth > MAX_DEPTH {
        let t = flat_text(n);
        return if t.is_empty() { vec![] } else { vec![Node::paragraph(vec![Node::text(t)])] };
    }
    let value = n.data.borrow().value.clone();
    match value {
        NodeValue::Paragraph if is_toc(n) => vec![Node::new(nodes::TOC)],
        NodeValue::Paragraph => {
            let inl = inlines(n, &[], 0);
            // `$$ … $$` on lines of their own: a math block, not display math inside a paragraph
            if let [m] = inl.as_slice()
                && m.kind == nodes::MATH_INLINE
                && m.attr_bool("display") == Some(true)
            {
                return vec![Node::new(nodes::MATH_BLOCK).attr("latex", m.attr_str("latex").unwrap_or("").trim())];
            }
            vec![Node::paragraph(inl)]
        }
        NodeValue::Heading(h) => vec![Node::heading(h.level.clamp(1, 6), inlines(n, &[], 0))],
        NodeValue::BlockQuote | NodeValue::MultilineBlockQuote(_) => {
            vec![Node::new(nodes::BLOCKQUOTE).with_content(blocks(n, depth))]
        }
        NodeValue::Alert(a) => {
            let kind = match a.alert_type {
                AlertType::Note => "info",
                AlertType::Tip => "success",
                AlertType::Important => "note",
                AlertType::Warning => "warning",
                AlertType::Caution => "error",
            };
            let mut c = Vec::new();
            if let Some(t) = a.title.filter(|t| !t.is_empty()) {
                c.push(Node::paragraph(vec![Node::text_marked(t, vec![Mark::new(marks::BOLD)])]));
            }
            c.extend(blocks(n, depth));
            vec![Node::new(nodes::CALLOUT).attr("type", kind).with_content(c)]
        }
        NodeValue::List(l) => {
            let items: Vec<Ast<'a>> = n.children().collect();
            let mut start = l.start as i64;
            // Markdown has items with and without a box in one list, the editor does not
            items
                .chunk_by(|a, b| task_state(a).is_some() == task_state(b).is_some())
                .map(|items| {
                    let first = start;
                    start += items.len() as i64;
                    if task_state(&items[0]).is_some() {
                        Node::new(nodes::TASK_LIST).with_content(items.iter().map(|i| task_item(i, depth)).collect())
                    } else {
                        let list =
                            if l.list_type == ListType::Ordered { Node::new(nodes::ORDERED_LIST).attr("start", first) } else { Node::new(nodes::BULLET_LIST) };
                        list.with_content(items.iter().map(|i| Node::new(nodes::LIST_ITEM).with_content(blocks(i, depth))).collect())
                    }
                })
                .collect()
        }
        NodeValue::CodeBlock(cb) => {
            // the names the editor has for them
            let mut words = cb.info.split_whitespace();
            let lang = words.next().unwrap_or("");
            let lang = match lang.to_lowercase().as_str() {
                "c++" => "cpp",
                "c#" => "csharp",
                "plain" if words.next().is_some_and(|w| w.eq_ignore_ascii_case("text")) => "plaintext",
                _ => lang,
            }
            .to_string();
            let mut lit = cb.literal.clone();
            if lit.ends_with('\n') {
                lit.pop();
            }
            if lang == "math" {
                return vec![Node::new(nodes::MATH_BLOCK).attr("latex", lit)];
            }
            if lang == "mermaid" {
                return vec![Node::new(nodes::CODE_BLOCK).attr("language", "mermaid").with_content(text_or_empty(lit))];
            }
            vec![
                Node::new(nodes::CODE_BLOCK)
                    .attr("language", if lang.is_empty() { serde_json::Value::Null } else { lang.into() })
                    .with_content(text_or_empty(lit)),
            ]
        }
        NodeValue::ThematicBreak => vec![Node::new(nodes::HORIZONTAL_RULE)],
        NodeValue::Table(t) => {
            let aligns = t.alignments.clone();
            let rows = n
                .children()
                .map(|row| {
                    let header = matches!(row.data.borrow().value, NodeValue::TableRow(true));
                    let cells = row
                        .children()
                        .enumerate()
                        .map(|(i, cell)| {
                            let mut para = Node::paragraph(inlines(cell, &[], 0));
                            match aligns.get(i) {
                                Some(TableAlignment::Center) => para = para.attr("textAlign", "center"),
                                Some(TableAlignment::Right) => para = para.attr("textAlign", "right"),
                                _ => {}
                            }
                            Node::new(if header { nodes::TABLE_HEADER } else { nodes::TABLE_CELL }).with_content(vec![para])
                        })
                        .collect();
                    Node::new(nodes::TABLE_ROW).with_content(cells)
                })
                .collect();
            vec![Node::new(nodes::TABLE).with_content(rows)]
        }
        NodeValue::HtmlBlock(h) => {
            // keep raw HTML visible as code so nothing is silently lost
            let lit = h.literal.trim_end().to_string();
            if lit.trim() == TOC_COMMENT {
                return vec![Node::new(nodes::TOC)];
            }
            if lit.starts_with("<!--") {
                return vec![];
            }
            if let Some(images) = html_images(&lit) {
                return vec![Node::paragraph(images)];
            }
            vec![Node::new(nodes::CODE_BLOCK).attr("language", "html").with_content(text_or_empty(lit))]
        }
        NodeValue::Math(m) => vec![Node::new(nodes::MATH_BLOCK).attr("latex", m.literal)],
        NodeValue::Item(_) | NodeValue::TaskItem(_) | NodeValue::Document => blocks(n, depth),
        NodeValue::FrontMatter(_) => vec![],
        // anything else that is block-level: try to keep its inline text
        _ => {
            let inl = inlines(n, &[], 0);
            if inl.is_empty() { blocks(n, depth) } else { vec![Node::paragraph(inl)] }
        }
    }
}

/// What the export writes for a table of contents.
const TOC_COMMENT: &str = "<!-- table of contents -->";

/// A line of its own with `[TOC]`, or `[[_TOC_]]` as GitLab has it.
fn is_toc<'a>(n: Ast<'a>) -> bool {
    // `\\[TOC\\]` has the same text, but is longer
    let place = n.data.borrow().sourcepos;
    let as_written = place.start.line == place.end.line && place.end.column + 1 - place.start.column.min(place.end.column) == "[toc]".len();
    let mut text = String::new();
    for c in n.children() {
        match &c.data.borrow().value {
            NodeValue::Text(t) if as_written && text.len() + t.len() <= 5 => text.push_str(t),
            NodeValue::WikiLink(w) if w.url == "_TOC_" && n.children().count() == 1 => return true,
            _ => return false,
        }
    }
    text.eq_ignore_ascii_case("[toc]")
}

/// Whether the box of a list item is checked; `None` for an item without one.
fn task_state<'a>(item: &Ast<'a>) -> Option<bool> {
    match &item.data.borrow().value {
        NodeValue::TaskItem(t) => Some(t.symbol.is_some()),
        _ => None,
    }
}

fn task_item<'a>(item: &Ast<'a>, depth: usize) -> Node {
    Node::new(nodes::TASK_ITEM).attr("checked", task_state(item).unwrap_or(false)).with_content(blocks(item, depth))
}

fn text_or_empty(s: String) -> Vec<Node> {
    if s.is_empty() { vec![] } else { vec![Node::text(s)] }
}

fn blocks<'a>(n: Ast<'a>, depth: usize) -> Vec<Node> {
    wrap_inline_runs(child_blocks(n, depth + 1), true)
}

/// The blocks of `n`'s children; `<details><summary>…</summary>` … `</details>` HTML (what our
/// export writes for expand blocks, and GitHub's way to fold content) becomes an expand block.
fn child_blocks<'a>(n: Ast<'a>, depth: usize) -> Vec<Node> {
    let children: Vec<Ast<'a>> = n.children().collect();
    slice_blocks(&children, depth)
}

fn slice_blocks<'a>(children: &[Ast<'a>], depth: usize) -> Vec<Node> {
    let html = |c: &Ast<'a>| match &c.data.borrow().value {
        NodeValue::HtmlBlock(h) => Some(h.literal.trim().to_string()),
        _ => None,
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < children.len() {
        let c = children[i];
        i += 1;
        if matches!(c.data.borrow().value, NodeValue::FrontMatter(_)) {
            continue;
        }
        let lit = html(&c);
        if let Some(rest) = lit.as_deref().and_then(|l| l.strip_prefix("<aside>"))
            && depth < MAX_DEPTH
        {
            let mut level = 1;
            if let Some((inner, after)) = aside_close(rest, &mut level) {
                // all in one HTML block (no blank lines inside)
                out.push(aside_node(inner, vec![], depth + 1));
                out.extend(filled_blocks(after, depth + 1));
                continue;
            }
            // the body is the following siblings, up to the matching `</aside>`
            let end = children.iter().enumerate().skip(i).find_map(|(j, s)| {
                let t = html(s)?;
                let (inner, after) = aside_close(&t, &mut level)?;
                Some((j, inner.to_string(), after.to_string()))
            });
            if let Some((end, inner, after)) = end {
                let mut body = slice_blocks(&children[i..end], depth + 1);
                body.extend(filled_blocks(&inner, depth + 1));
                out.push(aside_node(rest, body, depth + 1));
                out.extend(filled_blocks(&after, depth + 1));
                i = end + 1;
                continue;
            }
        }
        let Some((summary, open, rest)) = lit.as_deref().and_then(details_open) else {
            out.extend(block(c, depth));
            continue;
        };
        if let Some(inner) = rest.strip_suffix("</details>") {
            // all in one HTML block (no blank lines inside)
            if depth < MAX_DEPTH {
                out.push(details_node(summary, open, nested_markdown(inner, depth + 1)));
            } else {
                out.extend(block(c, depth));
            }
            continue;
        }
        // the body is the following siblings, up to the matching `</details>`
        let mut level = 1;
        let end = children.iter().enumerate().skip(i).find_map(|(j, s)| {
            let t = html(s)?;
            if details_open(&t).is_some_and(|(_, _, r)| !r.ends_with("</details>")) {
                level += 1;
            } else if t == "</details>" {
                level -= 1;
            }
            (level == 0).then_some(j)
        });
        match end {
            Some(end) if depth < MAX_DEPTH => {
                let body = wrap_inline_runs(slice_blocks(&children[i..end], depth + 1), true);
                out.push(details_node(summary, open, body));
                i = end + 1;
            }
            _ => out.extend(block(c, depth)),
        }
    }
    out
}

/// The blocks of Markdown inside an HTML block. Takes the depth along: starting again at 0 would
/// let nested tags overflow the stack.
fn nested_markdown(md: &str, depth: usize) -> Vec<Node> {
    let arena = Arena::new();
    let opts = options();
    wrap_inline_runs(child_blocks(parse_document(&arena, md, &opts), depth), true)
}

/// `<details>` / `<details open>`, optionally followed by `<summary>…</summary>`: the summary
/// text, whether it's open, and what follows.
fn details_open(html: &str) -> Option<(String, bool, &str)> {
    let rest = html.trim().strip_prefix("<details")?;
    let (open, rest) = match rest.trim_start().strip_prefix("open") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let rest = rest.trim_start().strip_prefix('>')?.trim_start();
    match rest.strip_prefix("<summary>") {
        Some(r) => {
            let close = r.find("</summary>")?;
            Some((html_unescape(&r[..close]), open, r[close + "</summary>".len()..].trim()))
        }
        None => Some((String::new(), open, rest.trim())),
    }
}

/// Splits `html` at the `</aside>` that closes the outermost of `level` open ones; without it,
/// `level` counts the ones still open at the end.
fn aside_close<'h>(html: &'h str, level: &mut usize) -> Option<(&'h str, &'h str)> {
    for (at, _) in html.match_indices('<') {
        let tag = &html[at..];
        if tag.starts_with("<aside>") {
            *level += 1;
        } else if let Some(after) = tag.strip_prefix("</aside>") {
            *level -= 1;
            if *level == 0 {
                return Some((&html[..at], after));
            }
        }
    }
    None
}

/// [`nested_markdown`] without empty paragraphs.
fn filled_blocks(md: &str, depth: usize) -> Vec<Node> {
    nested_markdown(md, depth).into_iter().filter(|n| n.kind != nodes::PARAGRAPH || !n.content.is_empty()).collect()
}

/// A Notion callout (`<aside>`): its first line is the icon, an emoji or an image on Notion's
/// servers. The emoji stays in front of the text, the image goes.
fn aside_node(head: &str, body: Vec<Node>, depth: usize) -> Node {
    let mut head = head.trim();
    if head.starts_with("<img ")
        && let Some((_, rest)) = head.split_once('>')
    {
        head = rest.trim();
    }
    let (first, rest) = head.split_once('\n').unwrap_or((head, ""));
    let (icon, text) = if !first.is_empty() && !first.contains(|c: char| c.is_alphanumeric() || c.is_ascii()) { (first.trim(), rest) } else { ("", head) };
    let mut content = filled_blocks(text, depth);
    content.extend(body);
    let mut content = wrap_inline_runs(content, true);
    if !icon.is_empty() {
        match content.first_mut().filter(|n| n.kind == nodes::PARAGRAPH) {
            Some(p) => p.content.insert(0, Node::text(format!("{icon} "))),
            None => content.insert(0, Node::paragraph(vec![Node::text(icon)])),
        }
    }
    if content.is_empty() {
        content.push(Node::paragraph(vec![]));
    }
    Node::new(nodes::CALLOUT).attr("type", "info").with_content(content)
}

fn details_node(summary: String, open: bool, body: Vec<Node>) -> Node {
    let summary = if summary.trim().is_empty() { "Details".to_string() } else { summary };
    let body = if body.is_empty() { vec![Node::paragraph(vec![])] } else { body };
    let mut d = Node::new(nodes::DETAILS)
        .with_content(vec![Node::new(nodes::DETAILS_SUMMARY).with_content(vec![Node::text(summary)]), Node::new(nodes::DETAILS_CONTENT).with_content(body)]);
    if open {
        d = d.attr("open", true);
    }
    d
}

fn html_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

fn inlines<'a>(n: Ast<'a>, active: &[Mark], depth: usize) -> Vec<Node> {
    let mut out = Vec::new();
    if depth > MAX_DEPTH {
        let t = flat_text(n);
        if !t.is_empty() {
            out.push(Node::text_marked(t, active.to_vec()));
        }
        return out;
    }
    let children: Vec<Ast<'a>> = n.children().collect();
    // the open tags by name, each with the mark for what is in it
    let mut open: Vec<(String, Vec<Option<Mark>>)> = Vec::new();
    for (c, tag) in children.iter().zip(paired_tags(&children)) {
        match tag {
            Some(Tag { name, closes: false, mark }) => match open.iter_mut().find(|(n, _)| *n == name) {
                Some((_, marks)) => marks.push(mark),
                None => open.push((name, vec![mark])),
            },
            Some(Tag { name, closes: true, .. }) => {
                if let Some((_, marks)) = open.iter_mut().find(|(n, _)| *n == name) {
                    marks.pop();
                }
                open.retain(|(_, marks)| !marks.is_empty());
            }
            None if open.is_empty() => inline(c, active, &mut out, depth + 1),
            None => {
                let marks = open.iter().filter_map(|(_, marks)| marks.last()?.clone());
                let active = marks.fold(active.to_vec(), |active, m| with_mark(&active, m));
                inline(c, &active, &mut out, depth + 1);
            }
        }
    }
    normalize_text(&mut out);
    out
}

/// An HTML tag for formatting. Those without a mark (`<span>`) only go.
struct Tag {
    name: String,
    closes: bool,
    mark: Option<Mark>,
}

fn formatting_tag(html: &str) -> Option<Tag> {
    let rest = html.strip_prefix('<')?;
    let (closes, rest) = rest.strip_prefix('/').map_or((false, rest), |r| (true, r));
    let (name, after) = rest.split_at(rest.find(|c: char| !c.is_ascii_alphanumeric())?);
    // not `<b-button>`, and no address so long that a copy of it for each word would fill the memory
    if !after.starts_with(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>')) || html.len() > 10_000 {
        return None;
    }
    let name = name.to_ascii_lowercase();
    let mark = match name.as_str() {
        "u" | "ins" => Some(marks::UNDERLINE),
        "sup" => Some(marks::SUPERSCRIPT),
        "sub" => Some(marks::SUBSCRIPT),
        "kbd" | "code" | "samp" => Some(marks::CODE),
        "mark" => Some(marks::HIGHLIGHT),
        "b" | "strong" => Some(marks::BOLD),
        "i" | "em" => Some(marks::ITALIC),
        "s" | "del" | "strike" => Some(marks::STRIKE),
        "a" | "span" | "small" | "font" => None,
        _ => return None,
    };
    if html.ends_with("/>") {
        return None;
    }
    let mark = if name == "a" && !closes { attribute(html, "href").map(Mark::link) } else { mark.map(Mark::new) };
    Some(Tag { name, closes, mark })
}

/// For each of `children` the formatting tag it is, if its other half is there as well.
fn paired_tags<'a>(children: &[Ast<'a>]) -> Vec<Option<Tag>> {
    let mut tags: Vec<Option<Tag>> = children
        .iter()
        .map(|c| match &c.data.borrow().value {
            NodeValue::HtmlInline(h) => formatting_tag(h),
            _ => None,
        })
        .collect();
    let mut open: std::collections::HashMap<String, Vec<usize>> = Default::default();
    let mut paired = vec![false; tags.len()];
    for (i, tag) in tags.iter().enumerate() {
        match tag {
            Some(t) if t.closes => {
                if let Some(start) = open.get_mut(&t.name).and_then(Vec::pop) {
                    (paired[start], paired[i]) = (true, true);
                }
            }
            Some(t) => open.entry(t.name.clone()).or_default().push(i),
            None => {}
        }
    }
    for (tag, paired) in tags.iter_mut().zip(paired) {
        tag.take_if(|_| !paired);
    }
    tags
}

/// The value of an attribute in an HTML tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag.trim_start_matches('<').trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        let end = rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '/' | '>')).unwrap_or(rest.len());
        let key = &rest[..end];
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            (value, rest) = match r.chars().next().filter(|q| matches!(q, '"' | '\'')) {
                Some(quote) => r[1..].split_once(quote)?,
                None => r.split_at(r.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(r.len())),
            };
        } else if key.is_empty() {
            return None;
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(html_unescape(value));
        }
    }
}

/// `<img src="…">` as a picture; `None` for another tag, or without a source.
fn html_image(tag: &str) -> Option<Node> {
    let rest = tag.get(..4).filter(|t| t.eq_ignore_ascii_case("<img")).map(|_| &tag[4..])?;
    rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '/').then_some(())?;
    let text = |name: &str| attribute(tag, name).filter(|v| !v.trim().is_empty());
    let or_null = |v: Option<String>| v.map_or(serde_json::Value::Null, Into::into);
    let src = text("src").filter(|src| crate::html::safe_url(src.trim()).is_some())?;
    let image = Node::new(nodes::IMAGE).attr("src", src.trim()).attr("alt", or_null(text("alt"))).attr("title", or_null(text("title")));
    Some(match text("width").and_then(|w| w.trim().trim_end_matches("px").parse::<u16>().ok()).filter(|w| *w > 0) {
        Some(width) => image.attr("width", width as i64),
        None => image,
    })
}

/// The pictures of an HTML block that has nothing else.
fn html_images(html: &str) -> Option<Vec<Node>> {
    let mut images = Vec::new();
    let mut rest = html.trim();
    while !rest.is_empty() {
        let mut quote = None;
        let end = rest.find(|c: char| {
            match quote {
                Some(q) if c == q => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(c),
                _ => {}
            }
            quote.is_none() && c == '>'
        })?;
        images.push(html_image(&rest[..=end])?);
        rest = rest[end + 1..].trim_start();
    }
    (!images.is_empty()).then_some(images)
}

fn with_mark(active: &[Mark], m: Mark) -> Vec<Mark> {
    let mut v = active.to_vec();
    if !v.iter().any(|x| x.kind == m.kind) {
        v.push(m);
    }
    v
}

fn inline<'a>(n: Ast<'a>, active: &[Mark], out: &mut Vec<Node>, depth: usize) {
    let value = n.data.borrow().value.clone();
    match value {
        NodeValue::Text(t) => out.push(Node::text_marked(t.to_string(), active.to_vec())),
        NodeValue::SoftBreak => out.push(Node::text_marked(" ", active.to_vec())),
        NodeValue::LineBreak => out.push(Node::new(nodes::HARD_BREAK)),
        NodeValue::Code(c) => out.push(Node::text_marked(c.literal, with_mark(active, Mark::new(marks::CODE)))),
        NodeValue::Emph => out.extend(inlines(n, &with_mark(active, Mark::new(marks::ITALIC)), depth)),
        NodeValue::Strong => out.extend(inlines(n, &with_mark(active, Mark::new(marks::BOLD)), depth)),
        NodeValue::Strikethrough => out.extend(inlines(n, &with_mark(active, Mark::new(marks::STRIKE)), depth)),
        NodeValue::Underline => out.extend(inlines(n, &with_mark(active, Mark::new(marks::UNDERLINE)), depth)),
        NodeValue::Highlight => out.extend(inlines(n, &with_mark(active, Mark::new(marks::HIGHLIGHT)), depth)),
        NodeValue::Superscript => out.extend(inlines(n, &with_mark(active, Mark::new(marks::SUPERSCRIPT)), depth)),
        NodeValue::Subscript => out.extend(inlines(n, &with_mark(active, Mark::new(marks::SUBSCRIPT)), depth)),
        NodeValue::Link(l) => {
            let link = Mark::link(l.url.clone()).attr("title", if l.title.is_empty() { serde_json::Value::Null } else { l.title.clone().into() });
            out.extend(inlines(n, &with_mark(active, link), depth));
        }
        NodeValue::WikiLink(w) => {
            let link = Mark::link(format!("wikilink:{}", w.url));
            let inner = inlines(n, &with_mark(active, link.clone()), depth);
            if inner.is_empty() {
                out.push(Node::text_marked(w.url, with_mark(active, link)));
            } else {
                out.extend(inner);
            }
        }
        NodeValue::Image(l) => {
            let alt = crate::text::inline_text(&Node::paragraph(inlines(n, &[], depth)));
            out.push(
                Node::new(nodes::IMAGE)
                    .attr("src", l.url)
                    .attr("alt", if alt.is_empty() { serde_json::Value::Null } else { alt.into() })
                    .attr("title", if l.title.is_empty() { serde_json::Value::Null } else { l.title.into() }),
            );
        }
        NodeValue::Math(m) => {
            if m.display_math {
                out.push(Node::new(nodes::MATH_INLINE).attr("latex", m.literal).attr("display", true));
            } else {
                out.push(Node::new(nodes::MATH_INLINE).attr("latex", m.literal));
            }
        }
        NodeValue::HtmlInline(h) => {
            let lower = h.to_ascii_lowercase();
            if lower.starts_with("<br") {
                out.push(Node::new(nodes::HARD_BREAK));
            } else if let Some(image) = html_image(&h) {
                out.push(image);
            } else if !lower.starts_with("<!--") {
                out.push(Node::text_marked(h, with_mark(active, Mark::new(marks::CODE))));
            }
        }
        NodeValue::Escaped => out.extend(inlines(n, active, depth)),
        _ => out.extend(inlines(n, active, depth)),
    }
}

// --------------------------------------------------------------------------------------------
// Export

/// Renders a ProseMirror document as GitHub-flavoured Markdown.
pub fn pm_to_markdown(doc: &Node) -> String {
    let mut w = MdWriter::default();
    w.blocks(&doc.content, "");
    let mut s = w.out.trim_end().to_string();
    s.push('\n');
    s
}

#[derive(Default)]
struct MdWriter {
    out: String,
    /// Use the alternative list marker (`*` / `1)`) for the next list.
    alt_marker: bool,
}

/// Lists that Markdown would merge when they follow each other: bullet-style lists all use `-`,
/// ordered lists all use `.`.
fn list_family(kind: &str) -> Option<u8> {
    match kind {
        nodes::BULLET_LIST | nodes::TASK_LIST | nodes::DECISION_LIST => Some(0),
        nodes::ORDERED_LIST => Some(1),
        _ => None,
    }
}

impl MdWriter {
    fn blocks(&mut self, content: &[Node], prefix: &str) {
        let mut first = true;
        let mut prev: Option<(u8, bool)> = None;
        for n in content {
            if !first {
                self.out.push_str(prefix.trim_end());
                self.out.push('\n');
            }
            first = false;
            // adjacent lists of one family need different markers, or they'd become one list
            let family = list_family(&n.kind);
            self.alt_marker = matches!((family, prev), (Some(f), Some((pf, alt))) if f == pf && !alt);
            prev = family.map(|f| (f, self.alt_marker));
            self.block(n, prefix);
        }
    }

    fn line(&mut self, prefix: &str, s: &str) {
        for (i, l) in s.split('\n').enumerate() {
            let _ = i;
            self.out.push_str(prefix);
            self.out.push_str(l);
            self.out.push('\n');
        }
    }

    fn block(&mut self, n: &Node, prefix: &str) {
        match n.kind.as_str() {
            nodes::PARAGRAPH => {
                let s = inline_md(&n.content);
                // leading blanks are insignificant in Markdown, and four of them would start a code block
                let s: Vec<String> = s.trim_start_matches([' ', '\t']).split('\n').map(escape_block_start).collect();
                self.line(prefix, &s.join("\n"));
            }
            nodes::HEADING => {
                let lvl = n.attr_i64("level").unwrap_or(1).clamp(1, 6) as usize;
                let s = format!("{} {}", "#".repeat(lvl), inline_md(&n.content));
                self.line(prefix, &s);
            }
            nodes::BLOCKQUOTE => self.blocks(&n.content, &format!("{prefix}> ")),
            nodes::CALLOUT => {
                let kind = match n.attr_str("type").unwrap_or("info") {
                    "warning" => "WARNING",
                    "error" => "CAUTION",
                    "success" => "TIP",
                    "note" => "IMPORTANT",
                    _ => "NOTE",
                };
                self.line(prefix, &format!("> [!{kind}]"));
                self.blocks(&n.content, &format!("{prefix}> "));
            }
            nodes::BULLET_LIST | nodes::ORDERED_LIST | nodes::TASK_LIST | nodes::DECISION_LIST => {
                let start = n.attr_i64("start").unwrap_or(1);
                let (bullet, delim) = if std::mem::take(&mut self.alt_marker) { ('*', ')') } else { ('-', '.') };
                for (i, item) in n.content.iter().enumerate() {
                    let marker = match n.kind.as_str() {
                        nodes::ORDERED_LIST => format!("{}{delim} ", start + i as i64),
                        nodes::TASK_LIST => {
                            if item.attr_bool("checked").unwrap_or(false) {
                                format!("{bullet} [x] ")
                            } else {
                                format!("{bullet} [ ] ")
                            }
                        }
                        nodes::DECISION_LIST => format!("{bullet} **Decision:** "),
                        _ => format!("{bullet} "),
                    };
                    // continuation lines align with the item's content column, which for task and
                    // decision items is right after the bullet (`[ ] `/`**Decision:**` are
                    // content); indenting further would turn the following blocks into code
                    let width = if n.kind == nodes::ORDERED_LIST { marker.chars().count() } else { 2 };
                    let indent = " ".repeat(width);
                    let mut sub = MdWriter::default();
                    sub.blocks(&item.content, "");
                    let body = sub.out.trim_end().to_string();
                    for (j, l) in body.split('\n').enumerate() {
                        self.out.push_str(prefix);
                        if j == 0 {
                            self.out.push_str(&marker);
                        } else if !l.is_empty() {
                            self.out.push_str(&indent);
                        }
                        self.out.push_str(l);
                        self.out.push('\n');
                    }
                }
            }
            nodes::CODE_BLOCK => {
                let lang = n.attr_str("language").unwrap_or("");
                let code = crate::text::inline_text(n);
                let fence = if code.contains("```") { "````" } else { "```" };
                self.line(prefix, &format!("{fence}{lang}"));
                if !code.is_empty() {
                    self.line(prefix, &code);
                }
                self.line(prefix, fence);
            }
            nodes::MATH_BLOCK => {
                self.line(prefix, "$$");
                self.line(prefix, n.attr_str("latex").unwrap_or(""));
                self.line(prefix, "$$");
            }
            nodes::HORIZONTAL_RULE => self.line(prefix, "---"),
            nodes::TABLE => self.table(n, prefix),
            nodes::DETAILS => {
                let summary = n.content.first().map(|s| inline_md(&s.content)).unwrap_or_default();
                let open = if n.attr_bool("open").unwrap_or(false) { " open" } else { "" };
                self.line(prefix, &format!("<details{open}><summary>{}</summary>", html_escape(&summary)));
                self.line(prefix, "");
                if let Some(body) = n.content.get(1) {
                    self.blocks(&body.content, prefix);
                }
                self.line(prefix, "");
                self.line(prefix, "</details>");
            }
            nodes::COLUMNS | nodes::COLUMN | nodes::DETAILS_CONTENT | nodes::DECISION_ITEM => self.blocks(&n.content, prefix),
            nodes::IMAGE => self.line(prefix, &inline_md(std::slice::from_ref(n))),
            nodes::DRAWING => {
                if let Some(src) = n.attr_str("preview") {
                    let alt = n.attr_str("title").unwrap_or("Drawing").replace(['[', ']'], "");
                    self.line(prefix, &format!("![{alt}]({})", md_url(src)));
                }
            }
            nodes::TOC => self.line(prefix, TOC_COMMENT),
            nodes::CHILD_PAGES => self.line(prefix, "<!-- child pages -->"),
            nodes::INCLUDE if !n.content.is_empty() => self.blocks(&n.content, prefix),
            nodes::INCLUDE => {
                let title = n.attr_str("title").unwrap_or("page").replace("--", "–");
                self.line(prefix, &format!("<!-- included page: {title} -->"));
            }
            nodes::EXCERPT if n.attr_bool("hidden") == Some(true) => {}
            nodes::EXCERPT => self.blocks(&n.content, prefix),
            nodes::ATTACHMENT => {
                let name = n.attr_str("name").unwrap_or("attachment");
                let href = n.attr_str("href").unwrap_or("");
                self.line(prefix, &format!("[{}]({})", md_escape(name), href));
            }
            nodes::EMBED => {
                let url = n.attr_str("url").unwrap_or("");
                self.line(prefix, &format!("<{url}>"));
            }
            nodes::MACRO => {
                let name = n.attr_str("name").unwrap_or("macro");
                self.line(prefix, &format!("<!-- macro: {name} -->"));
                if !n.content.is_empty() {
                    self.blocks(&n.content, prefix);
                }
            }
            _ => {
                if n.content.iter().all(|c| c.is_inline()) {
                    self.line(prefix, &inline_md(&n.content));
                } else {
                    self.blocks(&n.content, prefix);
                }
            }
        }
    }

    fn table(&mut self, n: &Node, prefix: &str) {
        let rows: Vec<Vec<String>> = n
            .content
            .iter()
            .map(|r| {
                r.content
                    .iter()
                    .map(|c| {
                        // Markdown cells hold one line: blocks and list items become <br>-separated lines
                        let mut parts = Vec::new();
                        cell_lines(&c.content, "", &mut parts);
                        escape_pipes(&parts.join("<br>")).replace('\n', " ")
                    })
                    .collect()
            })
            .collect();
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let header_first = n.content.first().is_some_and(|r| r.content.iter().all(|c| c.kind == nodes::TABLE_HEADER));
        let empty = vec![String::new(); cols];
        let (head, body) = if header_first { (&rows[0], &rows[1..]) } else { (&empty, &rows[..]) };
        let fmt = |r: &Vec<String>| {
            let mut cells = r.clone();
            cells.resize(cols, String::new());
            format!("| {} |", cells.join(" | "))
        };
        self.line(prefix, &fmt(head));
        self.line(prefix, &format!("|{}", " --- |".repeat(cols)));
        for r in body {
            self.line(prefix, &fmt(r));
        }
    }
}

/// The lines of a table cell's blocks; list items get a marker (`• `, `1. `, `[x] `).
fn cell_lines(blocks: &[Node], marker: &str, out: &mut Vec<String>) {
    for (i, b) in blocks.iter().enumerate() {
        // only the item's first block carries its marker
        let m = if i == 0 { marker } else { "" };
        match b.kind.as_str() {
            nodes::BULLET_LIST => b.content.iter().for_each(|item| cell_lines(&item.content, "• ", out)),
            nodes::ORDERED_LIST => {
                let start = b.attr_i64("start").unwrap_or(1);
                for (n, item) in b.content.iter().enumerate() {
                    cell_lines(&item.content, &format!("{}. ", start + n as i64), out);
                }
            }
            nodes::TASK_LIST => {
                for item in &b.content {
                    cell_lines(&item.content, if item.attr_bool("checked").unwrap_or(false) { "[x] " } else { "[ ] " }, out);
                }
            }
            nodes::PARAGRAPH | nodes::HEADING | nodes::CODE_BLOCK => {
                let text = inline_md(&b.content);
                if !text.trim().is_empty() || !m.is_empty() {
                    out.push(format!("{m}{text}"));
                }
            }
            _ => cell_lines(&b.content, m, out),
        }
    }
}

fn md_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        let next = chars.peek().copied();
        let escape = match ch {
            // `~` strikes through and `$` starts math (both enabled on import)
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '~' | '$' => true,
            // `==highlight==`
            '=' => next == Some('='),
            // entity and character references (`&amp;`, `&#60;`) would be decoded
            '&' => next.is_some_and(|c| c.is_ascii_alphanumeric() || c == '#'),
            _ => false,
        };
        if escape {
            o.push('\\');
        }
        o.push(ch);
    }
    o
}

/// Escapes the pipes of a table cell that aren't escaped yet (text was escaped by
/// [`md_escape`]; code spans and URLs were not).
fn escape_pipes(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut backslashes = 0;
    for ch in s.chars() {
        if ch == '|' && backslashes % 2 == 0 {
            o.push('\\');
        }
        backslashes = if ch == '\\' { backslashes + 1 } else { 0 };
        o.push(ch);
    }
    o
}

/// Escapes a paragraph line that Markdown would otherwise read as the start of another block:
/// a list item (`- x`, `+ x`, `1. x`, `1) x`) or a setext underline / thematic break (`---`, `=`).
fn escape_block_start(line: &str) -> String {
    let body = line.trim_start_matches([' ', '\t']);
    let lead = &line[..line.len() - body.len()];
    let rest = body.get(1..).unwrap_or("");
    let bullet = (body.starts_with('-') || body.starts_with('+')) && (rest.is_empty() || rest.starts_with([' ', '\t']));
    let trimmed = body.trim_end();
    let underline = !trimmed.is_empty() && (trimmed.chars().all(|c| c == '-') || trimmed.chars().all(|c| c == '='));
    if bullet || underline {
        return format!("{lead}\\{body}");
    }
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    let after = &body[digits..];
    if (1..=9).contains(&digits) && after.starts_with(['.', ')']) && (after.len() == 1 || after[1..].starts_with([' ', '\t'])) {
        return format!("{lead}{}\\{after}", &body[..digits]);
    }
    line.to_string()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A link destination: `\`, `(` and `)` escaped, in `<…>` if it contains spaces or brackets.
fn md_url(u: &str) -> String {
    let pointy = u.contains(|c: char| c.is_whitespace() || c == '<' || c == '>');
    let mut o = String::with_capacity(u.len() + 2);
    if pointy {
        o.push('<');
    }
    for ch in u.chars() {
        if matches!(ch, '\\' | '(' | ')' | '<' | '>') {
            o.push('\\');
        }
        o.push(ch);
    }
    if pointy {
        o.push('>');
    }
    o
}

/// Puts `text` between two of `marker`; blanks at its ends stay outside, where Markdown wants them.
fn around(text: &str, marker: &str) -> String {
    let inner = text.trim();
    if inner.is_empty() {
        return text.to_string();
    }
    let start = text.len() - text.trim_start().len();
    format!("{}{marker}{inner}{marker}{}", &text[..start], &text[start + inner.len()..])
}

fn inline_md(content: &[Node]) -> String {
    let mut s = String::new();
    // a hard break at the start or end of a paragraph has no Markdown form (`\` there is a
    // literal backslash)
    let blank = |n: &Node| n.kind == nodes::HARD_BREAK || (n.is_text() && n.marks.is_empty() && n.text.as_deref().is_none_or(|t| t.trim().is_empty()));
    let end = content.iter().rposition(|n| !blank(n)).map_or(0, |i| i + 1);
    for n in &content[..end] {
        match n.kind.as_str() {
            nodes::TEXT => {
                let t = n.text.as_deref().unwrap_or("");
                let is_code = n.marks.iter().any(|m| m.kind == marks::CODE);
                let mut body = if is_code {
                    let ticks = if t.contains('`') { "``" } else { "`" };
                    format!("{ticks}{t}{ticks}")
                } else {
                    md_escape(t)
                };
                for m in n.marks.iter().rev() {
                    body = match m.kind.as_str() {
                        marks::BOLD => around(&body, "**"),
                        marks::ITALIC => around(&body, "_"),
                        marks::STRIKE => around(&body, "~~"),
                        marks::HIGHLIGHT => around(&body, "=="),
                        marks::UNDERLINE => format!("<u>{body}</u>"),
                        marks::SUPERSCRIPT => format!("<sup>{body}</sup>"),
                        marks::SUBSCRIPT => format!("<sub>{body}</sub>"),
                        marks::LINK => format!("[{}]({})", body, md_url(m.attr_str("href").unwrap_or(""))),
                        _ => body,
                    };
                }
                s.push_str(&body);
            }
            nodes::HARD_BREAK if s.trim().is_empty() => {}
            nodes::HARD_BREAK => s.push_str("\\\n"),
            nodes::IMAGE => {
                // the caption (else the title) as the Markdown image title
                let title = n.attr_str("caption").or(n.attr_str("title")).filter(|t| !t.trim().is_empty());
                let title = title.map(|t| format!(" \"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " "))).unwrap_or_default();
                s.push_str(&format!("![{}]({}{title})", md_escape(n.attr_str("alt").unwrap_or("")), md_url(n.attr_str("src").unwrap_or(""))));
            }
            nodes::MENTION => s.push_str(&format!("@{}", n.attr_str("label").or(n.attr_str("id")).unwrap_or("user"))),
            nodes::STATUS => s.push_str(&format!("`{}`", n.attr_str("text").unwrap_or("").to_uppercase())),
            nodes::DATE => s.push_str(n.attr_str("date").unwrap_or("")),
            nodes::ISSUE => {
                let key = n.attr_str("key").unwrap_or("issue");
                match n.attr_str("url").filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
                    Some(u) => s.push_str(&format!("[{}]({u})", md_escape(key))),
                    None => s.push_str(&format!("`{key}`")),
                }
            }
            nodes::EMOTICON => s.push_str(crate::icons::emoticon_shortcut(n.attr_str("name").unwrap_or(""))),
            nodes::MATH_INLINE if n.attr_bool("display") == Some(true) => s.push_str(&format!("$${}$$", n.attr_str("latex").unwrap_or(""))),
            nodes::MATH_INLINE => s.push_str(&format!("${}$", n.attr_str("latex").unwrap_or(""))),
            nodes::ANCHOR => {}
            _ => s.push_str(&inline_md(&n.content)),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn imports_gfm() {
        let md = "---\ntitle: x\n---\n# Hello\n\nSome **bold** and _it_ [link](https://a.b).\n\n- [x] done\n- [ ] todo\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n\n> [!WARNING]\n> careful\n";
        let r = markdown_to_pm(md);
        assert_eq!(r.front_matter.as_deref(), Some("title: x"));
        assert_eq!(r.title.as_deref(), Some("Hello"));
        let kinds: Vec<&str> = r.doc.content.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, vec!["heading", "paragraph", "taskList", "table", "codeBlock", "callout"]);
        assert_eq!(r.doc.content[2].content[0].attr_bool("checked"), Some(true));
        assert_eq!(r.doc.content[4].attr_str("language"), Some("rust"));
        assert_eq!(r.doc.content[5].attr_str("type"), Some("warning"));
    }

    #[test]
    fn export_roundtrip_is_stable() {
        let md = "# Title\n\nText with **bold**, _italic_ and `code`.\n\n- a\n- b\n\n1. one\n2. two\n\n- [x] done\n\n```js\nlet x = 1;\n```\n\n| h1 | h2 |\n| --- | --- |\n| c1 | c2 |\n";
        let first = pm_to_markdown(&markdown_to_pm(md).doc);
        let second = pm_to_markdown(&markdown_to_pm(&first).doc);
        assert_eq!(first, second);
        assert!(first.contains("**bold**"));
        assert!(first.contains("- [x] done"));
        assert!(first.contains("| h1 | h2 |"));
    }

    #[test]
    fn adjacent_lists_stay_separate() {
        // found by proptest: `- a\n\n- [ ] b` is one (task) list in Markdown
        let item = |kind: &str, t: &str| Node::new(kind).with_content(vec![Node::paragraph(vec![Node::text(t)])]);
        let list = |kind: &str, item_kind: &str, t: &str| Node::new(kind).with_content(vec![item(item_kind, t)]);
        let doc = Node::doc(vec![
            list(nodes::BULLET_LIST, nodes::LIST_ITEM, "a"),
            list(nodes::TASK_LIST, nodes::TASK_ITEM, "b"),
            list(nodes::BULLET_LIST, nodes::LIST_ITEM, "c"),
            list(nodes::ORDERED_LIST, nodes::LIST_ITEM, "d"),
            list(nodes::ORDERED_LIST, nodes::LIST_ITEM, "e"),
        ]);
        let md = pm_to_markdown(&doc);
        assert_eq!(md, "- a\n\n* [ ] b\n\n- c\n\n1. d\n\n1) e\n");
        let back = markdown_to_pm(&md).doc;
        let kinds: Vec<&str> = back.content.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, vec!["bulletList", "taskList", "bulletList", "orderedList", "orderedList"]);
        assert_eq!(pm_to_markdown(&back), md);
    }

    #[test]
    fn task_item_blocks_are_not_code() {
        // found by proptest: a second block in a task item was indented 6 spaces (4 past the
        // item's content column), i.e. it became an indented code block
        let item = Node::new(nodes::TASK_ITEM).attr("checked", false).with_content(vec![
            Node::paragraph(vec![Node::text("a")]),
            Node::paragraph(vec![Node::text("b")]),
            Node::new(nodes::BULLET_LIST).with_content(vec![Node::new(nodes::LIST_ITEM).with_content(vec![Node::paragraph(vec![Node::text("c")])])]),
        ]);
        let doc = Node::doc(vec![Node::new(nodes::TASK_LIST).with_content(vec![item])]);
        let md = pm_to_markdown(&doc);
        assert_eq!(md, "- [ ] a\n\n  b\n\n  - c\n");
        assert_eq!(markdown_to_pm(&md).doc, doc);
    }

    #[test]
    fn text_that_looks_like_markup_stays_text() {
        // found by proptest: entities were decoded, `$x$` became math, `- x` a list, ...
        for t in ["&amp; &#60;", "$x$", "~~no~~", "==no==", "- no list", "+ no", "1. no", "2) no", "---", "a | b", "Tom & Jerry"] {
            let doc = Node::doc(vec![Node::paragraph(vec![Node::text(t)])]);
            let md = pm_to_markdown(&doc);
            assert_eq!(markdown_to_pm(&md).doc, doc, "{t:?} exported as {md:?}");
        }
        // after a hard break, too (`---` would turn the first line into a setext heading)
        let doc = Node::doc(vec![Node::paragraph(vec![Node::text("a"), Node::new(nodes::HARD_BREAK), Node::text("---")])]);
        assert_eq!(markdown_to_pm(&pm_to_markdown(&doc)).doc, doc);
        // a paragraph starting with a tab (or 4 spaces) is not an indented code block
        let doc = Node::doc(vec![Node::paragraph(vec![Node::text("\tx")])]);
        assert_eq!(markdown_to_pm(&pm_to_markdown(&doc)).doc.content[0].kind, nodes::PARAGRAPH);
        // pipes in a table cell are escaped once
        let cell = |t: &str| Node::new(nodes::TABLE_CELL).with_content(vec![Node::paragraph(vec![Node::text(t)])]);
        let table = Node::new(nodes::TABLE).with_content(vec![Node::new(nodes::TABLE_ROW).with_content(vec![cell("a|b"), cell("\\|")])]);
        let md = pm_to_markdown(&Node::doc(vec![table]));
        assert_eq!(pm_to_markdown(&markdown_to_pm(&md).doc), md);
        assert!(md.contains("| a\\|b | \\\\\\| |"), "{md}");
        // link targets with parentheses, backslashes or spaces; trailing hard breaks
        for href in ["https://example.com/a_(b)", "https://example.com/a\\b", "/pages/a b"] {
            let doc = Node::doc(vec![Node::paragraph(vec![Node::text_marked("x", vec![Mark::link(href)])])]);
            assert_eq!(markdown_to_pm(&pm_to_markdown(&doc)).doc, doc, "{href}");
        }
        let doc = Node::doc(vec![Node::paragraph(vec![Node::text("a"), Node::new(nodes::HARD_BREAK)])]);
        assert_eq!(pm_to_markdown(&doc), "a\n");
        let doc = Node::doc(vec![Node::paragraph(vec![Node::new(nodes::HARD_BREAK), Node::text(" a "), Node::new(nodes::HARD_BREAK), Node::text(" ")])]);
        assert_eq!(pm_to_markdown(&doc), "a\n");
    }

    #[test]
    fn inline_html_becomes_formatting() {
        let line = |md: &str| {
            let doc = markdown_to_pm(md).doc;
            assert_eq!(doc.content.len(), 1, "{md}: {}", doc.to_json());
            let node =
                |n: &Node| format!("{}[{}]", n.text.as_deref().unwrap_or(&n.kind), n.marks.iter().map(|m| m.kind.as_str()).collect::<Vec<_>>().join(" "));
            doc.content[0].content.iter().map(node).collect::<Vec<_>>().join("")
        };
        assert_eq!(line("a <u>b **c**</u> d"), "a []b [underline]c[bold underline] d[]");
        assert_eq!(line("x<sup>2</sup> H<SUB>2</SUB>O"), "x[]2[superscript] H[]2[subscript]O[]");
        assert_eq!(line("<kbd>Ctrl</kbd> <mark>m</mark> <del>d</del> <b>b</b> <em>e</em>"), "Ctrl[code] []m[highlight] []d[strike] []b[bold] []e[italic]");
        assert_eq!(line("<span style=\"color:red\">red</span> text"), "red text[]");
        assert_eq!(line("<u>a <u>b</u> c</u> d"), "a b c[underline] d[]");
        assert_eq!(line("<b>a <i>b</b> c</i>"), "a [bold]b[bold italic] c[italic]");
        // what has no other half, and what we don't know, stays visible
        assert_eq!(line("a <u>b"), "a []<u>[code]b[]");
        assert_eq!(line("a </u>b"), "a []</u>[code]b[]");
        assert_eq!(line("a <blink>b</blink>"), "a []<blink>[code]b[]</blink>[code]");
        // only within one element
        assert_eq!(line("a <u>b *c</u> d*"), "a []<u>[code]b []c[italic]</u>[italic code] d[italic]");
    }

    #[test]
    fn picture_addresses_survive_a_round_trip() {
        for src in ["a b.png", "a (1).png", "a) b.png", "a<b>.png", "/api/attachments/1/plain.png"] {
            let picture = Node::new(nodes::IMAGE).attr("src", src).attr("alt", "x").attr("caption", "Say \"hi\"");
            let drawing = Node::new(nodes::DRAWING).attr("preview", src).attr("title", "Plan");
            let md = pm_to_markdown(&Node::new(nodes::DOC).with_content(vec![picture, drawing]));
            let back = markdown_to_pm(&md).doc;
            let mut found = Vec::new();
            back.walk(&mut |n| {
                if n.kind == nodes::IMAGE {
                    found.push(n.attr_str("src"))
                }
            });
            assert_eq!(found, [Some(src), Some(src)], "{md}");
        }
    }

    #[test]
    fn html_links_and_pictures() {
        let doc =
            markdown_to_pm("See <a class=\"x\" href='b.md?a=1&amp;b=2'>this</a> <a name=\"top\"></a><img alt=\"A > B\" src=\"img/a.png\" width=\"100\"> end")
                .doc;
        let line = &doc.content[0].content;
        assert_eq!(line[1].marks[0].attr_str("href"), Some("b.md?a=1&b=2"), "{}", doc.to_json());
        let image = line.iter().find(|n| n.kind == nodes::IMAGE).unwrap();
        assert_eq!((image.attr_str("src"), image.attr_str("alt")), (Some("img/a.png"), Some("A > B")));
        assert!(!doc.to_json().to_string().contains("<a"), "{}", doc.to_json());
        // on lines of their own
        let doc = markdown_to_pm("Before\n\n<img src=\"a.png\">\n<IMG SRC=b.png />\n\nAfter").doc;
        let images: Vec<_> = doc.content[1].content.iter().filter_map(|n| n.attr_str("src")).collect();
        assert_eq!((doc.content.len(), images), (3, vec!["a.png", "b.png"]), "{}", doc.to_json());
        // without a source, or with something beside it: stays visible
        for md in ["<img alt=\"x\">", "<img src=\"a.png\">\n<video>"] {
            assert_eq!(markdown_to_pm(md).doc.content[0].kind, nodes::CODE_BLOCK, "{md}");
        }
        let doc = markdown_to_pm("<a href=\"javascript:alert(1)\">x</a>").doc;
        assert!(!doc.to_json().to_string().contains("javascript"), "{}", doc.to_json());
    }

    #[test]
    fn a_line_for_the_table_of_contents() {
        for md in ["[TOC]", "[toc]", "[[_TOC_]]"] {
            assert_eq!(markdown_to_pm(&format!("{md}\n\n# A")).doc.content[0].kind, nodes::TOC, "{md}");
        }
        for md in ["\\[TOC\\]", "See [TOC]", "[[toc]]", "`[TOC]`"] {
            assert_eq!(markdown_to_pm(md).doc.content[0].kind, nodes::PARAGRAPH, "{md}");
        }
    }

    #[test]
    fn lists_with_and_without_boxes() {
        let lists = |md: &str| -> Vec<(String, usize)> { markdown_to_pm(md).doc.content.iter().map(|n| (n.kind.clone(), n.content.len())).collect() };
        let is = |v: &[(&str, usize)]| v.iter().map(|(k, n)| (k.to_string(), *n)).collect::<Vec<_>>();
        assert_eq!(lists("- a\n- [ ] b\n- [x] c\n- d"), is(&[(nodes::BULLET_LIST, 1), (nodes::TASK_LIST, 2), (nodes::BULLET_LIST, 1)]));
        // a box without text is one, too
        let doc = markdown_to_pm("- [ ] a\n- [ ]\n- [x]\n- [ ] b").doc;
        assert_eq!((doc.content.len(), doc.content[0].content.len()), (1, 4), "{}", doc.to_json());
        assert_eq!(doc.content[0].content[2].attr_bool("checked"), Some(true));
        assert_eq!(crate::text::plain_text(&doc.content[0].content[1]).trim(), "");
        // numbers go on
        let doc = markdown_to_pm("1. a\n2. [ ] b\n3. c").doc;
        assert_eq!(doc.content[2].attr_i64("start"), Some(3), "{}", doc.to_json());
    }

    #[test]
    fn html_that_only_looks_like_formatting_stays() {
        for md in ["<b-button>Save</b-button>", "<img src=\"data:image/png;base64,AAAA\">", "- [ ] [x]", "- [x] [ ]"] {
            let doc = markdown_to_pm(md).doc;
            let text = crate::text::plain_text(&doc);
            let kept = md.trim_start_matches("- [ ] ").trim_start_matches("- [x] ");
            assert!(text.contains(kept), "{md}: {}", doc.to_json());
        }
    }

    #[test]
    fn inline_html_in_all_places() {
        let marked = |md: &str| {
            let mut found = Vec::new();
            markdown_to_pm(md).doc.walk(&mut |n| {
                if n.marks.iter().any(|m| m.kind == marks::UNDERLINE) {
                    found.push(n.text.clone().unwrap_or_default());
                }
            });
            found.join("|")
        };
        assert_eq!(marked("a <u>b\nc</u> d"), "b c");
        assert_eq!(marked("# A <u>b</u>"), "b");
        assert_eq!(marked("| a |\n|---|\n| <u>ığ 漢</u> |"), "ığ 漢");
        assert_eq!(marked("- [ ] x\n  - <u title='é>'>b</u>"), "b");
    }

    #[test]
    fn formatting_is_exported_and_read_again() {
        for md in ["10<sup>-3</sup> H<sub>2</sub>O <u>x **y**</u>\n", "<!-- table of contents -->\n", "**Note:** text\n"] {
            let doc = markdown_to_pm(md).doc;
            assert_eq!(markdown_to_pm(&pm_to_markdown(&doc)).doc, doc, "{md} {}", pm_to_markdown(&doc));
        }
        assert_eq!(markdown_to_pm("<!-- table of contents -->").doc.content[0].kind, nodes::TOC);
        // `**Note: **` would not be bold
        assert_eq!(pm_to_markdown(&markdown_to_pm("<b>Note: </b>text").doc), "**Note:** text\n");
    }

    #[test]
    fn nested_lists_with_tags_do_not_overflow_the_stack() {
        let lists: String = (0..300).map(|i| format!("{}- [ ] {}x{}\n", "  ".repeat(i), "<u>*".repeat(50), "*</u>".repeat(50))).collect();
        parse_on_small_stack(lists);
    }

    #[test]
    fn languages_have_the_names_of_the_editor() {
        for (info, language) in
            [("c++", "cpp"), ("C#", "csharp"), ("plain text", "plaintext"), ("js title=\"a\"", "js"), ("plain", "plain"), ("c++ title=\"a\"", "cpp")]
        {
            assert_eq!(markdown_to_pm(&format!("```{info}\nx\n```")).doc.content[0].attr_str("language"), Some(language), "{info}");
        }
    }

    #[test]
    fn many_tags_take_linear_time() {
        let n = 20_000;
        for md in
            ["<u>".repeat(n), "</u>".repeat(n), "<u><b>".repeat(n) + &"</u></b>".repeat(n), "<a href='x'>".repeat(n) + &"</a>".repeat(n), "<img src=".repeat(n)]
        {
            let start = std::time::Instant::now();
            markdown_to_pm(&md);
            assert!(start.elapsed().as_secs() < 5, "{}", &md[..20]);
        }
    }

    #[test]
    fn wikilinks_become_placeholder_links() {
        let r = markdown_to_pm("See [[Other Page]].");
        let p = &r.doc.content[0];
        let link = p.content.iter().find_map(|n| n.marks.iter().find(|m| m.kind == "link")).unwrap();
        assert_eq!(link.attr_str("href"), Some("wikilink:Other Page"));
    }

    #[test]
    fn notion_asides_become_callouts() {
        let md = "Before\n\n<aside>\n💡\n\nTip with **bold**\n\n- one\n\n</aside>\n\n<aside>\n<img src=\"https://app.notion.com/icons/x.svg\" alt=\"x\" width=\"40px\" />\n\nSecond\n\n</aside>\n\n<aside>\n⭐ In one block\n</aside>\n\nAfter";
        let doc = markdown_to_pm(md).doc;
        let kinds: Vec<&str> = doc.content.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, [nodes::PARAGRAPH, nodes::CALLOUT, nodes::CALLOUT, nodes::CALLOUT, nodes::PARAGRAPH]);
        let text = |i: usize| crate::text::plain_text(&doc.content[i]);
        assert!(text(1).starts_with("💡 Tip with bold") && text(1).contains("one"), "{}", text(1));
        assert_eq!(text(2).trim(), "Second");
        assert_eq!(text(3).trim(), "⭐ In one block");
        // never closed: stays visible as code
        assert_eq!(markdown_to_pm("<aside>\n💡\n\ntext").doc.content[0].kind, nodes::CODE_BLOCK);
    }

    /// Parses on a stack as small as a server thread's.
    fn parse_on_small_stack(md: String) -> Node {
        std::thread::Builder::new().stack_size(2 << 20).spawn(move || markdown_to_pm(&md).doc).unwrap().join().unwrap()
    }

    #[test]
    fn deeply_nested_details_do_not_overflow_the_stack() {
        let doc = parse_on_small_stack(format!("{}deep{}", "<details>".repeat(5_000), "</details>".repeat(5_000)));
        assert_eq!(doc.content[0].kind, nodes::DETAILS);
        assert!(crate::text::plain_text(&doc).contains("deep"));
        // each level inside a quote
        parse_on_small_stack((0..300).fold("x".to_string(), |md, _| format!("<details>\n> {}\n</details>", md.replace('\n', "\n> "))));
        let two = markdown_to_pm("<details><summary>A</summary><details><summary>B</summary>x</details></details>").doc;
        assert_eq!(two.content[0].content[1].content[0].kind, nodes::DETAILS);
    }

    #[test]
    fn nested_asides_and_their_content_are_kept() {
        let kinds = |n: &Node| n.content.iter().map(|c| c.kind.clone()).collect::<Vec<_>>();
        for md in [
            "<aside>\n💡\n\nouter\n\n<aside>\n⭐\n\ninner\n\n</aside>\n\ntail\n\n</aside>\n\nafter",
            "<aside>\nouter\n<aside>\ninner\n</aside>\n\ntail\n\n</aside>\n\nafter",
        ] {
            let doc = markdown_to_pm(md).doc;
            assert_eq!(kinds(&doc), [nodes::CALLOUT, nodes::PARAGRAPH], "{}", doc.to_json());
            assert_eq!(kinds(&doc.content[0]), [nodes::PARAGRAPH, nodes::CALLOUT, nodes::PARAGRAPH], "{}", doc.to_json());
        }
        // blocks without content of their own
        let doc = markdown_to_pm("<aside>\n$$\nx^2\n$$\n</aside>\n***\n").doc;
        assert_eq!(kinds(&doc), [nodes::CALLOUT, nodes::HORIZONTAL_RULE]);
        assert_eq!(kinds(&doc.content[0]), [nodes::MATH_BLOCK]);
    }

    #[test]
    fn many_asides_do_not_overflow_the_stack() {
        parse_on_small_stack("<aside></aside>".repeat(5_000));
        let doc = parse_on_small_stack(format!("{}deep{}", "<aside>".repeat(5_000), "</aside>".repeat(5_000)));
        assert!(crate::text::plain_text(&doc).contains("deep"));
        parse_on_small_stack(format!("{}deep\n\n{}", "<aside>\n\n".repeat(1_000), "</aside>\n\n".repeat(1_000)));
        parse_on_small_stack(format!("{}deep{}", "<aside><details>".repeat(2_000), "</details></aside>".repeat(2_000)));
    }
}
