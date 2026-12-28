//! What is particular to the pages of Notion's HTML export: the blocks that plain HTML has no
//! element for (callouts, toggles, to-do lists, equations, columns, bookmarks), the files of a database row and the page's
//! comments. The blocks are rewritten to the elements Confluence has for them, so that one
//! converter handles both.

use wikicraft_confluence::dom::{Dom, Element};
use wikicraft_doc_model::Node;

use crate::html_import::{convert_content, find, has_class, text_of};

/// A comment on a page. The export has only the name of its author, and the time as text in the
/// time zone of whoever exported.
pub struct Comment {
    pub author: String,
    pub time: String,
    pub doc: Node,
}

impl Comment {
    /// The text of the comment below a line with its author and time.
    pub fn signed(self) -> Vec<Node> {
        let who = [self.author, self.time].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        let line = (!who.is_empty()).then(|| Node::paragraph(vec![Node::text(who)]));
        line.into_iter().chain(self.doc.content).collect()
    }
}

/// The `<article>` of a page of Notion's export.
pub fn article(root: &Element) -> Option<&Element> {
    let has = |e: &Element, class: &str| find(e, &|b| has_class(b, class)).is_some();
    find(root, &|e| e.name.eq_ignore_ascii_case("article") && has_class(e, "page") && has(e, "page-title") && has(e, "page-body"))
}

/// Those of the elements in `el` that are not within another one of them.
fn outermost<'a>(el: &'a Element, pred: &dyn Fn(&Element) -> bool, out: &mut Vec<&'a Element>) {
    for c in el.elements() {
        if pred(c) { out.push(c) } else { outermost(c, pred, out) }
    }
}

/// The page's text: its description, its body and the files in its properties (the other
/// properties come from the CSV file of the database).
pub fn content(article: &Element) -> Element {
    let mut children = Vec::new();
    if let Some(d) = find(article, &|e| has_class(e, "page-description")).filter(|d| !text_of(d).is_empty()) {
        children.push(Dom::Element(rewritten(d)));
    }
    if let Some(body) = find(article, &|e| has_class(e, "page-body")) {
        children.extend(rewritten(body).children);
    }
    let mut files = Vec::new();
    outermost(article, &|e| has_class(e, "property-row-file"), &mut files);
    for row in files {
        children.extend(links_in_lines(row));
    }
    element("div", &[], children)
}

/// Whether the page is a database itself. (Those within a page have a `collection-content`
/// around their table and their name.)
pub fn is_database(article: &Element) -> bool {
    find(article, &|e| has_class(e, "page-body")).is_some_and(|b| b.elements().any(|e| has_class(e, "collection-content-wrapper")))
}

/// The properties of a database row as the lines Notion's Markdown export has for them:
/// `# Title`, then `Key: value` with several values separated by commas.
pub fn property_lines(page: &Element) -> String {
    let title = find(page, &|e| has_class(e, "page-title")).map(title).unwrap_or_default();
    let mut rows = Vec::new();
    outermost(page, &|e| has_class(e, "property-row"), &mut rows);
    let mut out = format!("# {title}\n\n");
    for row in rows {
        let relation = has_class(row, "property-row-relation");
        let mut row = rewritten(row);
        without_at_signs(&mut row);
        let (Some(key), Some(cell)) = (row.child("th"), row.child("td")) else { continue };
        let mut values = Vec::new();
        outermost(cell, &|e| has_class(e, "selected-value") || has_class(e, "user") || e.name == "a", &mut values);
        // a text can have links in it: it is no list of values then
        let letters = |s: String| s.chars().filter(|c| !c.is_whitespace() && *c != ',').collect::<String>();
        let is_list = relation || values.iter().map(|e| letters(text_of(e))).collect::<String>() == letters(text_of(cell));
        // the pages of a relation with their files, as in the CSV file
        let text = |e: &Element| match e.attr("href").filter(|_| relation) {
            Some(href) => format!("{} ({href})", text_of(e)),
            None => text_of(e),
        };
        let value = if let Some(checkbox) = find(cell, &|e| has_class(e, "checkbox")) {
            // as in the CSV file
            if has_class(checkbox, "checkbox-on") { "Yes".into() } else { "No".into() }
        } else if values.is_empty() || !is_list {
            text_of(cell)
        } else {
            values.into_iter().map(text).collect::<Vec<_>>().join(", ")
        };
        if !value.is_empty() {
            out.push_str(&format!("{}: {value}\n", text_of(key)));
        }
    }
    out
}

/// The cover picture: a file of the export or one from the web (Notion's gallery, Unsplash).
pub fn cover(article: &Element) -> Option<String> {
    find(article, &|e| has_class(e, "page-cover-image"))?.attr("src").map(String::from)
}

/// The discussions below the page: each its first comment and the replies to it.
pub fn discussions(root: &Element) -> Vec<Vec<Comment>> {
    // a toggle list in the page's text can look alike: only what is outside of it counts
    fn lists<'a>(el: &'a Element, page: &Element, out: &mut Vec<&'a Element>) {
        for c in el.elements().filter(|c| !std::ptr::eq(*c, page)) {
            if c.name == "ul" && has_class(c, "toggle") { out.push(c) } else { lists(c, page, out) }
        }
    }
    let Some(page) = article(root) else { return vec![] };
    let mut found = Vec::new();
    lists(root, page, &mut found);
    found.into_iter().map(|l| l.children_named("li").filter_map(comment).collect::<Vec<_>>()).filter(|d| !d.is_empty()).collect()
}

/// `<li>`: who and when, then the text and the files. What isn't there stays empty.
fn comment(li: &Element) -> Option<Comment> {
    let head = li.elements().next().filter(|h| find(h, &|e| e.name == "time" || has_class(e, "user-icon") || has_class(e, "user")).is_some());
    let in_head = |name: &str| head.and_then(|h| find(h, &|e| e.name == name)).map(text_of).unwrap_or_default();
    let (author, time) = (in_head("b"), in_head("time"));
    let head = head.filter(|_| !(author.is_empty() && time.is_empty()));
    let mut children = Vec::new();
    for part in &li.children {
        match part {
            Dom::Element(e) if head.is_some_and(|h| std::ptr::eq(h, e)) => {}
            Dom::Element(e) => {
                let mut files = Vec::new();
                let text = without_files(&rewritten(e), &mut files);
                if !text_of(&text).is_empty() || find(&text, &|e| e.name == "img").is_some() {
                    children.push(Dom::Element(element("p", &[], text.children)));
                }
                children.extend(files);
            }
            text => children.push(text.clone()),
        }
    }
    let doc = convert_content(&element("div", &[], children));
    let empty = doc.content.iter().all(|n| n.content.is_empty() && n.kind == "paragraph");
    (!empty).then_some(Comment { author, time, doc })
}

/// A copy without the links to the files of a comment. They go to `files`, each in a paragraph of
/// its own.
fn without_files(el: &Element, files: &mut Vec<Dom>) -> Element {
    let mut children = Vec::new();
    for c in &el.children {
        match c {
            Dom::Element(e) if e.name == "a" && has_class(e, "url-value") => files.push(Dom::Element(element("p", &[], vec![c.clone()]))),
            Dom::Element(e) => children.push(Dom::Element(without_files(e, files))),
            text => children.push(text.clone()),
        }
    }
    Element { name: el.name.clone(), attrs: el.attrs.clone(), children }
}

/// Some exports have an `@` before their dates, which the CSV file does not: `<time>@May 13, 2026</time>`.
fn without_at_signs(el: &mut Element) {
    for c in &mut el.children {
        let Dom::Element(e) = c else { continue };
        if e.name == "time"
            && let Some(Dom::Text(t)) = e.children.first_mut()
            && let Some(date) = t.trim_start().strip_prefix('@')
        {
            *t = date.to_string();
        }
        without_at_signs(e);
    }
}

/// The links, pictures and toggles in `el`: links and pictures each in a paragraph of its own.
fn links_in_lines(el: &Element) -> Vec<Dom> {
    fn collect(el: &Element, out: &mut Vec<Dom>) {
        for e in el.elements() {
            if e.name == "img" || (e.name == "a" && !text_of(e).is_empty()) {
                out.push(Dom::Element(element("p", &[], vec![Dom::Element(e.clone())])));
            } else if e.name == "ac:adf-node" && e.attr("type") == Some("expand") {
                out.push(Dom::Element(e.clone()));
            } else {
                collect(e, out);
            }
        }
    }
    let mut out = Vec::new();
    collect(&rewritten(el), &mut out);
    out
}

fn element(name: &str, attrs: &[(&str, &str)], children: Vec<Dom>) -> Element {
    Element { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), children }
}

/// Pictures on Notion's servers in front of links, column names and callouts.
fn is_icon(el: &Element) -> bool {
    matches!(el.name.as_str(), "img" | "span") && has_class(el, "icon")
}

/// Uploads that were never made: `<a href="https://app.notion.comundefined"></a>`.
fn is_empty_link(el: &Element) -> bool {
    el.name == "a" && el.children.is_empty() && el.attr("href").is_some_and(|h| h.ends_with("undefined"))
}

/// A copy with Notion's blocks as the elements the converter knows.
fn rewritten(el: &Element) -> Element {
    Element { name: el.name.clone(), attrs: el.attrs.clone(), children: rewritten_children(el, None) }
}

/// The rewritten children of `el` but for the elements named `without`.
fn rewritten_children(el: &Element, without: Option<&str>) -> Vec<Dom> {
    let mut children: Vec<Dom> = Vec::new();
    for c in &el.children {
        let Dom::Element(c) = c else {
            children.push(c.clone());
            continue;
        };
        if is_icon(c) || is_empty_link(c) || without == Some(c.name.as_str()) {
            continue;
        }
        if let Some(block) = own_block(c) {
            children.extend(block.into_iter().map(Dom::Element));
        } else if c.name == "aside" && has_class(c, "callout") {
            children.push(Dom::Element(callout(c)));
        } else if c.name == "details" {
            children.push(Dom::Element(toggle(c)));
        } else if c.name == "ul" && has_class(c, "to-do-list") {
            let tasks = c.children_named("li").map(|li| Dom::Element(task(li))).collect();
            append_list(&mut children, element("ac:task-list", &[], tasks));
        } else if c.name == "ul" && has_class(c, "bulleted-list") {
            append_list(&mut children, rewritten(c));
        } else {
            children.push(Dom::Element(rewritten(c)));
        }
    }
    children
}

/// The blocks that have a macro or a layout of Confluence to become: equations, columns, bookmarks,
/// code and the table of contents.
fn own_block(el: &Element) -> Option<Vec<Element>> {
    let has = |class: &str| has_class(el, class);
    match el.name.as_str() {
        "figure" if has("equation") => equation(el, "mathblock"),
        "span" if is_inline_equation(el) => equation(el, "mathinline"),
        "nav" if has("table_of_contents") => Some(vec![element("ac:structured-macro", &[("ac:name", "toc")], vec![])]),
        "div" if has("column-list") => columns(el),
        "a" if has("bookmark") => bookmark(el),
        // an equation can't be a link: its source is the text of the link
        "a" if el.attr("href").is_some() && find(el, &is_inline_equation).is_some() && find(el, &|e| e.name == "img").is_none() => {
            let text = el.text();
            let space = |there: bool| if there { " " } else { "" };
            let (before, after) = (space(text.starts_with(char::is_whitespace)), space(text.ends_with(char::is_whitespace)));
            let children = vec![Dom::Text(format!("{before}{}{after}", title(el)))];
            Some(vec![Element { name: el.name.clone(), attrs: el.attrs.clone(), children }])
        }
        "pre" => Some(vec![code(el)]),
        // Notion writes one for every bookmark and picture
        "figcaption" if is_blank(el) => Some(vec![]),
        _ => None,
    }
}

fn macro_of(name: &str, parameter: &str, value: &str) -> Element {
    let parameter = element("ac:parameter", &[("ac:name", parameter)], vec![Dom::Text(value.into())]);
    element("ac:structured-macro", &[("ac:name", name)], vec![Dom::Element(parameter)])
}

fn is_blank(el: &Element) -> bool {
    text_of(el).is_empty() && find(el, &|e| e.name == "img").is_none()
}

/// What `el` has besides the elements in it that became a block. With a missing end tag, that can be
/// the rest of the page.
fn besides(el: &Element, pred: &dyn Fn(&Element) -> bool) -> Option<Element> {
    fn copy(el: &Element, pred: &dyn Fn(&Element) -> bool) -> Element {
        let children = el.children.iter().filter_map(|c| match c {
            Dom::Element(e) if pred(e) => None,
            Dom::Element(e) => Some(Dom::Element(copy(e, pred))),
            text => Some(text.clone()),
        });
        Element { name: el.name.clone(), attrs: el.attrs.clone(), children: children.collect() }
    }
    let rest = copy(el, pred);
    (!is_blank(&rest)).then(|| element("div", &[], rewritten(&rest).children))
}

fn is_inline_equation(el: &Element) -> bool {
    has_class(el, "notion-text-equation-token") || has_class(el, "katex")
}

fn equation(el: &Element, name: &str) -> Option<Vec<Element>> {
    let mut blocks = vec![macro_of(name, "body", &tex(el)?)];
    if !has_class(el, "katex") {
        // only the one just read: with a missing end tag, there can be others
        let read = find(el, &|e| has_class(e, "katex") && tex(e).is_some());
        blocks.extend(besides(el, &|e| read.is_some_and(|read| std::ptr::eq(read, e))).map(|rest| Element { name: el.name.clone(), ..rest }));
    }
    Some(blocks)
}

/// The source of an equation. The markup around it repeats the equation as drawn text.
fn tex(el: &Element) -> Option<String> {
    let source = find(el, &|e| e.name == "annotation" && e.attr("encoding") == Some("application/x-tex"))?.text();
    Some(source.trim().to_string()).filter(|s| !s.is_empty())
}

/// Columns next to each other. Notion can wrap each of them in another `<div>`.
fn columns(el: &Element) -> Option<Vec<Element>> {
    let is_column = |e: &Element| has_class(e, "column");
    let mut found = Vec::new();
    outermost(el, &is_column, &mut found);
    if found.is_empty() {
        return None;
    }
    let cells = found.into_iter().map(|column| Dom::Element(element("ac:layout-cell", &[], rewritten(column).children)));
    let section = element("ac:layout-section", &[], cells.collect());
    let mut blocks = vec![element("ac:layout", &[], vec![Dom::Element(section)])];
    blocks.extend(besides(el, &is_column));
    Some(blocks)
}

/// The card of a web page: a link with its title, and its description below.
fn bookmark(a: &Element) -> Option<Vec<Element>> {
    let href = a.attr("href")?;
    let part = |class: &str| find(a, &|e| has_class(e, class)).map(text_of).filter(|t| !t.is_empty());
    let title = part("bookmark-title").or_else(|| {
        let text = text_of(a);
        (find(a, &|e| has_class(e, "bookmark-info")).is_none() && !text.is_empty()).then_some(text)
    });
    let title = title.unwrap_or_else(|| href.into());
    let link = element("a", &[("href", href)], vec![Dom::Text(title)]);
    let mut lines = vec![element("p", &[], vec![Dom::Element(link)])];
    lines.extend(part("bookmark-description").map(|d| element("p", &[], vec![Dom::Text(d)])));
    Some(lines)
}

/// Code with its language: `<pre><code class="language-Plain Text">`.
fn code(pre: &Element) -> Element {
    fn collect(el: &Element, out: &mut String) {
        for c in &el.children {
            match c {
                Dom::Text(t) => out.push_str(t),
                Dom::Element(e) if e.name == "br" => out.push('\n'),
                Dom::Element(e) => collect(e, out),
            }
        }
    }
    let mut text = String::new();
    collect(pre, &mut text);
    let language = pre.child("code").and_then(|c| c.attr("class")?.split_once("language-")).map(|(_, l)| l.trim().to_lowercase());
    // the names the editor has for them
    let language = match language.as_deref().unwrap_or("") {
        "c++" => "cpp",
        "c#" => "csharp",
        "plain text" => "plaintext",
        other => other,
    };
    let mut code = macro_of("code", "language", language);
    code.children.push(Dom::Element(element("ac:plain-text-body", &[], vec![Dom::Text(text)])));
    code
}

/// Notion writes every item as a list of its own: they join the list right before them.
fn append_list(before: &mut Vec<Dom>, list: Element) {
    let blanks = before.iter().rev().take_while(|d| matches!(d, Dom::Text(t) if t.trim().is_empty())).count();
    let at = before.len() - blanks;
    if let Some(Dom::Element(previous)) = at.checked_sub(1).and_then(|i| before.get_mut(i))
        && previous.name == list.name
        && previous.attr("class") == list.attr("class")
    {
        previous.children.extend(list.children);
        before.truncate(at);
    } else {
        before.push(Dom::Element(list));
    }
}

/// `ac:adf-node`: a panel or an expand of Confluence's editor.
fn adf(kind: &str, attribute: (&str, &str), content: Vec<Dom>) -> Element {
    let attribute = element("ac:adf-attribute", &[("key", attribute.0)], vec![Dom::Text(attribute.1.into())]);
    element("ac:adf-node", &[("type", kind)], vec![Dom::Element(attribute), Dom::Element(element("ac:adf-content", &[], content))])
}

/// A callout: its colour becomes the panel's type. An emoji stays in front of the text, as in
/// the Markdown import.
fn callout(el: &Element) -> Element {
    let class = el.attr("class").unwrap_or("");
    let colour = el
        .attr("data-notion-callout-background")
        .or_else(|| class.split_ascii_whitespace().find_map(|c| c.strip_prefix("block-color-")))
        .unwrap_or("")
        .trim_end_matches("_background");
    let kind = match colour {
        "green" | "teal" => "success",
        "yellow" | "orange" | "brown" => "warning",
        "red" | "pink" => "error",
        "purple" => "note",
        _ => "info",
    };
    // the first of the two <div> holds the icon
    let mut divs = el.elements().filter(|e| e.name == "div");
    let (icon, body) = (divs.next(), divs.next());
    let mut content = match body {
        Some(body) => rewritten(body).children,
        None => rewritten(el).children,
    };
    let icon = icon.filter(|_| body.is_some());
    let emoji = el
        .attr("data-notion-callout-icon")
        .or_else(|| find(icon?, &|e| e.attr("data-emoji").is_some())?.attr("data-emoji"))
        .map(String::from)
        .or_else(|| icon.map(text_of))
        // an icon of Notion's own has a path or a name
        .filter(|i| !i.is_empty() && !i.contains(|c: char| c.is_ascii_alphabetic() || c == '/'));
    if let Some(emoji) = emoji {
        let first = content.iter_mut().find(|d| !matches!(d, Dom::Text(t) if t.trim().is_empty()));
        match first {
            Some(Dom::Element(p)) if p.name == "p" => p.children.insert(0, Dom::Text(format!("{emoji} "))),
            _ => content.insert(0, Dom::Element(element("p", &[], vec![Dom::Text(emoji)]))),
        }
    }
    adf("panel", ("panel-type", kind), content)
}

/// The text of a toggle's title without the toggles in it, which have titles of their own.
fn title(summary: &Element) -> String {
    fn collect(el: &Element, out: &mut String) {
        for c in &el.children {
            match c {
                Dom::Text(t) => out.push_str(t),
                Dom::Element(e) if e.name == "details" => out.push(' '),
                Dom::Element(e) if is_inline_equation(e) => out.push_str(&tex(e).unwrap_or_else(|| text_of(e))),
                Dom::Element(e) => collect(e, out),
            }
        }
    }
    let mut out = String::new();
    collect(summary, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A toggle, or a heading that folds. Its title is text only: links and toggles in it go below.
fn toggle(el: &Element) -> Element {
    let summary = el.child("summary");
    let mut content = summary.map(links_in_lines).unwrap_or_default();
    // without the title, which is rewritten above: twice at every level would take exponential time
    content.extend(rewritten_children(el, Some("summary")));
    adf("expand", ("title", &summary.map(title).unwrap_or_default()), content)
}

/// An item of a to-do list, with what is indented below it.
fn task(li: &Element) -> Element {
    let done = find(li, &|e| e.name == "input").is_some_and(|i| has_class(i, "checkbox-on") || i.attr("checked").is_some());
    let mut body = rewritten(li);
    body.children.retain(|c| !matches!(c, Dom::Element(e) if e.name == "input"));
    let status = Dom::Text(if done { "complete" } else { "incomplete" }.into());
    element("ac:task", &[], vec![Dom::Element(element("ac:task-status", &[], vec![status])), Dom::Element(element("ac:task-body", &[], body.children))])
}

#[cfg(test)]
mod tests {
    use super::{Dom, append_list, element};
    use crate::html_import::{HtmlPage, convert};

    fn page(body: &str) -> HtmlPage {
        convert(&format!(
            "<html><head><title>Sample</title></head><body><article id=\"0\" class=\"page sans\"><header><h1 class=\"page-title\">Sample</h1>\
             <p class=\"page-description\" dir=\"auto\"></p><table class=\"properties\"><tbody><tr class=\"property-row property-row-select\"><th>State</th><td>Open</td></tr></tbody></table>\
             </header><div class=\"page-body\">{body}</div></article><span class=\"sans\"></span></body></html>"
        ))
    }

    fn callout(colour: &str, icon: &str) -> String {
        format!(
            "<aside class=\"block-color-{colour} callout\" data-notion-callout=\"\" data-notion-callout-icon=\"{icon}\" data-notion-callout-background=\"{colour}\">\
             <div style=\"font-size:1.5em\"><span class=\"icon\"><img src=\"https://app.notion.com/icons/x.svg\"/></span></div><div style=\"width:100%\"><p>Read <strong>this</strong></p></div></aside>"
        )
    }

    #[test]
    fn callouts_keep_their_text_colour_and_emoji() {
        for (colour, kind) in [
            ("blue_background", "info"),
            ("gray_background", "info"),
            ("default", "info"),
            ("teal_background", "success"),
            ("yellow_background", "warning"),
            ("red_background", "error"),
            ("purple_background", "note"),
        ] {
            let p = page(&callout(colour, "💡"));
            assert_eq!(p.doc.content.len(), 1, "{:?}", p.doc);
            let c = &p.doc.content[0];
            assert_eq!((c.kind.as_str(), c.attr_str("type")), ("callout", Some(kind)), "{colour}");
            assert_eq!(wikicraft_doc_model::text::plain_text(c).trim(), "💡 Read this");
        }
        // an icon of Notion's own is a picture on its servers: it goes
        let s = page(&callout("blue_background", "/icons/light-bulb_gray.svg")).doc.to_json().to_string();
        assert!(s.contains("Read ") && !s.contains("icons") && !s.contains("\"image\""), "{s}");
    }

    #[test]
    fn toggles_fold() {
        let p =
            page("<details open=\"\" class=\"toggle\"><summary>More <b>here</b></summary><div class=\"indented\"><p>Hidden</p></div></details><p>After</p>");
        let kinds: Vec<&str> = p.doc.content.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, ["details", "paragraph"]);
        let d = &p.doc.content[0];
        assert_eq!(wikicraft_doc_model::text::plain_text(&d.content[0]).trim(), "More here");
        assert_eq!(wikicraft_doc_model::text::plain_text(&d.content[1]).trim(), "Hidden");
    }

    #[test]
    fn links_in_the_title_of_a_toggle_stay() {
        let p =
            page("<details class=\"toggle\"><summary>See <a href=\"T/plan.docx\">the plan</a></summary><div class=\"indented\"><p>Hidden</p></div></details>");
        let d = &p.doc.content[0];
        assert_eq!(wikicraft_doc_model::text::plain_text(&d.content[0]).trim(), "See the plan");
        let s = d.content[1].to_json().to_string();
        assert!(s.contains("T/plan.docx") && s.contains("Hidden"), "{s}");
    }

    const KATEX: &str = "<span class=\"katex\"><span class=\"katex-mathml\"><math><semantics><mrow><mi>a</mi><mo>+</mo><msup><mi>b</mi><mn>2</mn></msup></mrow>\
         <annotation encoding=\"application/x-tex\">a+b^2</annotation></semantics></math></span><span class=\"katex-html\" aria-hidden=\"true\">a+b2</span></span>";

    fn inline_equation() -> String {
        format!(
            "<style>@import url('katex.css')</style><span class=\"notion-text-equation-token\" contenteditable=\"false\"><span></span><span>{KATEX}</span></span>"
        )
    }

    #[test]
    fn equations_keep_their_source() {
        let p = page(&format!(
            "<figure class=\"equation\"><style>@import url('katex.css')</style><div class=\"equation-container\">{KATEX}</div></figure><p>So {} holds</p>",
            inline_equation()
        ));
        assert_eq!((p.doc.content[0].kind.as_str(), p.doc.content[0].attr_str("latex")), ("blockMath", Some("a+b^2")), "{:?}", p.doc);
        let line = &p.doc.content[1].content;
        assert_eq!(line.iter().map(|n| n.kind.as_str()).collect::<Vec<_>>(), ["text", "inlineMath", "text"], "{line:?}");
        assert_eq!(line[1].attr_str("latex"), Some("a+b^2"));
        // a title is text only
        let p = page(&format!("<details><summary>With {}</summary><p>Hidden</p></details>", inline_equation()));
        assert_eq!(wikicraft_doc_model::text::plain_text(&p.doc.content[0].content[0]).trim(), "With a+b^2");
    }

    #[test]
    fn equations_in_other_places() {
        let math = inline_equation();
        // the wiki has no links on equations: the source is the link's text
        let s = page(&format!("<p><a href=\"T/plan.html\">See {math}</a></p>")).doc.to_json().to_string();
        assert!(s.contains("T/plan.html") && s.contains("See a+b^2"), "{s}");
        let doc = page(&format!("<p><a href=\"T/plan.html\">See {math} </a>now, <a>{math}</a></p>")).doc;
        let s = doc.to_json().to_string();
        assert!(wikicraft_doc_model::text::plain_text(&doc).contains("a+b^2 now") && s.contains("inlineMath"), "{s}");
        for block in [format!("<ul class=\"bulleted-list\"><li>In {math}</li></ul>"), format!("<table><tbody><tr><td>In {math}</td></tr></tbody></table>")] {
            let s = page(&block).doc.to_json().to_string();
            assert_eq!((s.matches("inlineMath").count(), s.matches("a+b2").count()), (1, 0), "{s}");
        }
        for equation in [math.as_str(), KATEX] {
            let html = format!(
                "<html><body><article class=\"page sans\"><h1 class=\"page-title\">Row</h1><table><tbody><tr class=\"property-row property-row-text\"><th>Rule</th>\
                 <td>With {equation}</td></tr></tbody></table><div class=\"page-body\"></div></article></body></html>"
            );
            assert_eq!(convert(&html).properties, "# Row\n\nRule: With a+b^2\n");
        }
    }

    #[test]
    fn blocks_without_their_end_keep_what_follows() {
        for block in [
            "<div class=\"column-list\"><div class=\"column\"><p>A</p></div><div class=\"column\"><p>B</p></div>".to_string(),
            format!("<figure class=\"equation\"><div class=\"equation-container\">{KATEX}</div>"),
            format!("<p>So <span class=\"notion-text-equation-token\"><span>{KATEX}</span> it is</p>"),
        ] {
            let other = KATEX.replace("a+b^2", "c^3");
            let doc = page(&format!("{block}<p>After {other}</p><img src=\"T/a.png\"/>")).doc;
            let s = doc.to_json().to_string();
            assert!(s.contains("After") && s.contains("c^3") && s.contains("T/a.png") && !s.contains("a+b2"), "{s}");
            assert!(s.contains("\"columns\"") || s.contains("Math\""), "{s}");
        }
    }

    #[test]
    fn columns_stay_side_by_side() {
        let column = |text: &str| format!("<div style=\"display:contents\"><div style=\"width:50%\" class=\"column\">{text}</div></div>");
        let inner = format!("<div class=\"column-list\">{}{}</div>", column("<p>B</p>"), column("<p>C</p>"));
        let p = page(&format!("<div class=\"column-list\">{}{}{}</div><p>After</p>", column("<p>A</p>"), column(&inner), column("")));
        assert_eq!(p.doc.content.iter().map(|n| n.kind.as_str()).collect::<Vec<_>>(), ["columns", "paragraph"], "{:?}", p.doc);
        let columns = &p.doc.content[0].content;
        assert_eq!(
            columns.iter().map(|c| (c.kind.as_str(), c.content[0].kind.as_str())).collect::<Vec<_>>(),
            [("column", "paragraph"), ("column", "columns"), ("column", "paragraph")]
        );
        assert_eq!(columns[1].content[0].content.len(), 2);
    }

    #[test]
    fn bookmarks_are_a_link_and_its_description() {
        let bookmark = |title: &str, description: &str| {
            format!(
                "<figure><a href=\"https://example.com/\" class=\"bookmark source\"><div class=\"bookmark-info\"><div class=\"bookmark-text\">\
                 <div class=\"bookmark-title\">{title}</div><div class=\"bookmark-description\">{description}</div></div><div class=\"bookmark-href\">\
                 <img src=\"https://example.com/f.ico\" class=\"icon bookmark-icon\"/>https://example.com/</div></div>\
                 <img src=\"https://example.com/i.png\" class=\"bookmark-image\"/></a><figcaption></figcaption></figure>"
            )
        };
        let texts = |p: &HtmlPage| p.doc.content.iter().map(|n| wikicraft_doc_model::text::plain_text(n).trim().to_string()).collect::<Vec<_>>();
        let p = page(&bookmark("Example", "About it"));
        assert_eq!(texts(&p), ["Example", "About it"], "{:?}", p.doc);
        let s = p.doc.to_json().to_string();
        assert!(s.contains("\"href\":\"https://example.com/\"") && !s.contains("i.png"), "{s}");
        assert_eq!(texts(&page(&bookmark("", ""))), ["https://example.com/"]);
        assert_eq!(texts(&page("<a href=\"https://example.com/\" class=\"bookmark source\">My page</a>")), ["My page"]);
        let s = page("<figure><figcaption><img src=\"T/a.png\"/></figcaption></figure>").doc.to_json().to_string();
        assert!(s.contains("T/a.png"), "{s}");
    }

    #[test]
    fn code_keeps_its_language() {
        for (class, language) in [
            ("language-JavaScript", Some("javascript")),
            ("language-C++", Some("cpp")),
            ("language-C#", Some("csharp")),
            ("language-Plain Text", Some("plaintext")),
            ("", None),
        ] {
            let p = page(&format!("<pre class=\"code code-wrap\"><code class=\"{class}\">a &lt; <span>b</span>;\n  c<br/>d</code></pre>"));
            let c = &p.doc.content[0];
            assert_eq!((c.kind.as_str(), c.attr_str("language")), ("codeBlock", language), "{class}");
            assert_eq!(c.content[0].text.as_deref(), Some("a < b;\n  c\nd"), "{class}");
        }
    }

    #[test]
    fn a_table_of_contents_is_ours() {
        let p = page(
            "<nav class=\"block-color-gray table_of_contents\"><div class=\"table_of_contents-item\"><a class=\"table_of_contents-link\" href=\"#h\">One</a></div></nav><h1 id=\"h\">One</h1>",
        );
        assert_eq!(p.doc.content.iter().map(|n| n.kind.as_str()).collect::<Vec<_>>(), ["toc", "heading"], "{:?}", p.doc);
    }

    #[test]
    fn deeply_nested_blocks() {
        for (open, close) in [
            ("<details class=\"toggle\"><summary>More</summary><div class=\"indented\">", "</div></details>"),
            ("<aside class=\"callout\"><div></div><div>", "</div></aside>"),
            ("<ul class=\"to-do-list\"><li>", "</li></ul>"),
            ("<div class=\"column-list\"><div class=\"column\">", "</div></div>"),
        ] {
            let p = page(&format!("{}<p>Innermost</p>{}<p>After</p>", open.repeat(300), close.repeat(300)));
            let s = wikicraft_doc_model::text::plain_text(&p.doc);
            assert!(s.contains("Innermost") && s.contains("After"), "{open} {s}");
        }
    }

    #[test]
    fn toggles_nested_in_their_titles() {
        // each level is rewritten once: twice would be 2^90 times the innermost one
        for levels in [2, 10, 90] {
            let (open, close) = ("<details><summary>a".repeat(levels), "</summary></details>".repeat(levels));
            let p = page(&format!("{open}<a href=\"T/plan.docx\">Innermost</a>{close}<p>After</p>"));
            let s = wikicraft_doc_model::text::plain_text(&p.doc);
            assert!(s.contains("Innermost") && s.contains("After"), "{levels} {s}");
            // the converter keeps only the text of what is nested deeper
            let links = p.doc.to_json().to_string().matches("T/plan.docx").count();
            assert_eq!(links, usize::from(levels < 90), "{levels}");
        }
    }

    #[test]
    fn nested_titles_and_file_rows_come_once() {
        let p = page("<details><summary>Outer <details><summary>Inner</summary><p>Hidden</p></details></summary><p>Below</p></details>");
        let texts: Vec<String> =
            p.doc.content[0].content.iter().map(|n| wikicraft_doc_model::text::plain_text(n).split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        assert_eq!(texts, ["Outer", "Inner Hidden Below"]);
        let row = "<table><tbody><tr class=\"property-row property-row-file\"><td>";
        let rows = format!("{}<a href=\"T/plan.docx\">Plan</a>{}", row.repeat(20), "</td></tr></tbody></table>".repeat(20));
        let p = convert(&format!(
            "<html><body><article class=\"page sans\"><header><h1 class=\"page-title\">Row</h1>{rows}</header><div class=\"page-body\"></div></article></body></html>"
        ));
        let s = p.doc.to_json().to_string();
        assert_eq!(s.matches("T/plan.docx").count(), 1, "{s}");
    }

    #[test]
    fn callouts_in_titles_and_values_in_values_come_once() {
        let p = page(&format!("<details><summary>See {}</summary><p>Below</p></details>", callout("blue_background", "💡")));
        let s = p.doc.to_json().to_string();
        assert_eq!(s.matches("Read").count(), 1, "{s}");
        let value = format!("{}Red{}", "<span class=\"selected-value\">".repeat(3), "</span>".repeat(3));
        let html = format!(
            "<html><body><article class=\"page sans\"><h1 class=\"page-title\">Row</h1><table><tbody><tr class=\"property-row property-row-relation\"><th>Tags</th>\
             <td>{value}</td></tr></tbody></table><div class=\"page-body\"></div></article></body></html>"
        );
        assert_eq!(convert(&html).properties, "# Row\n\nTags: Red\n");
    }

    #[test]
    fn blanks_between_lists_are_read_once() {
        let mut before = vec![Dom::Element(element("ul", &[], vec![])), Dom::Text(" ".into())];
        append_list(&mut before, element("ul", &[], vec![Dom::Text("a".into())]));
        assert!(matches!(&before[..], [Dom::Element(l)] if l.children.len() == 1), "{before:?}");
    }

    #[test]
    fn dates_in_properties_have_no_at_sign() {
        let row = |time: &str| {
            let html = format!(
                "<html><body><article class=\"page sans\"><header><h1 class=\"page-title\">Row</h1><table class=\"properties\"><tbody>\
                 <tr class=\"property-row property-row-date\"><th>Due</th><td>{time}</td></tr></tbody></table></header><div class=\"page-body\"></div></article></body></html>"
            );
            convert(&html).properties
        };
        for (time, value) in [
            ("<time>@May 13, 2026</time>", "May 13, 2026"),
            ("<time>May 13, 2026</time>", "May 13, 2026"),
            ("<time>@May 13, 2026 → May 15, 2026</time>", "May 13, 2026 → May 15, 2026"),
            ("@office <time>@May 13, 2026</time>", "@office May 13, 2026"),
        ] {
            assert_eq!(row(time), format!("# Row\n\nDue: {value}\n"), "{time}");
        }
    }

    #[test]
    fn checkbox_properties_have_a_value() {
        let row = |state: &str| {
            format!(
                "<tr class=\"property-row property-row-checkbox\"><th>Paid</th><td><input type=\"checkbox\" class=\"checkbox checkbox-{state}\"/></td></tr>"
            )
        };
        let lines = |state: &str| {
            convert(&format!(
                "<article class=\"page\"><h1 class=\"page-title\">Water</h1><table class=\"properties\"><tbody>{}</tbody></table><div class=\"page-body\"></div></article>",
                row(state)
            ))
            .properties
        };
        assert_eq!((lines("on").as_str(), lines("off").as_str()), ("# Water\n\nPaid: Yes\n", "# Water\n\nPaid: No\n"));
    }

    #[test]
    fn callouts_keep_every_emoji() {
        let text = |callout: &str| wikicraft_doc_model::text::plain_text(&page(callout).doc).trim().to_string();
        for emoji in ["ℹ️", "1️⃣", "™️", "🇨🇭"] {
            assert_eq!(text(&callout("blue_background", emoji)), format!("{emoji} Read this"));
        }
        for name in ["light-bulb", "https://notion.example/x.png"] {
            assert_eq!(text(&callout("blue_background", name)), "Read this");
        }
        // without the attribute of the callout, the icon itself has the emoji
        for icon in ["<span class=\"icon\" data-emoji=\"ℹ️\"></span>", "<span class=\"icon\">ℹ️</span>"] {
            let callout = format!("<aside class=\"callout\"><div>{icon}</div><div><p>Read this</p></div></aside>");
            assert_eq!(text(&callout), "ℹ️ Read this");
        }
    }

    #[test]
    fn links_in_lines_of_their_own_come_once_and_without_icons() {
        let toggle = |link: &str| {
            let p = page(&format!("<details class=\"toggle\"><summary>See {link}</summary><div class=\"indented\"><p>Hidden</p></div></details>"));
            p.doc.content[0].content[1].to_json().to_string()
        };
        let s = toggle("<a href=\"T/plan.docx\"><span class=\"icon\"><img class=\"icon\" src=\"https://notion.example/icons/x.svg\"/></span>the plan</a>");
        assert!(s.contains("T/plan.docx") && !s.contains("icons/x.svg"), "{s}");
        let s = toggle("<a href=\"T/plan.docx\"><img src=\"T/plan.png\"/>the plan</a>");
        assert_eq!((s.matches("T/plan.png").count(), s.matches("the plan").count()), (1, 1), "{s}");
    }

    #[test]
    fn comments_keep_the_text_beside_a_file() {
        let html = "<html><body><article class=\"page\"><h1 class=\"page-title\">Sample</h1><div class=\"page-body\"><p>Text</p></div></article>\
             <ul class=\"toggle\"><li><div><span class=\"user\"><b>Ada Example</b> <time>Oct 13, 2026, 11:30 AM</time></span></div>\
             <div>Read <a href=\"https://example.com/\">this</a> first <a class=\"url-value\" href=\"S/plan.pdf\"><img class=\"icon\" src=\"https://notion.example/icons/x.svg\"/>plan.pdf</a></div></li></ul></body></html>";
        let p = convert(html);
        let doc = &p.discussions[0][0].doc;
        let s = doc.to_json().to_string();
        assert_eq!(doc.content.len(), 2, "the text, then the file: {s}");
        assert_eq!(wikicraft_doc_model::text::plain_text(&doc.content[0]).split_whitespace().collect::<Vec<_>>().join(" "), "Read this first");
        assert_eq!((s.matches("plan.pdf").count(), s.matches("https://example.com/").count(), s.matches("icons").count()), (2, 1, 0), "{s}");
    }

    #[test]
    fn articles_of_other_sites_are_not_from_notion() {
        let p = convert(
            "<html><body><article class=\"post page\"><p>Introduction</p><div class=\"page-body\"><p>Text</p></div><p>Closing words</p></article></body></html>",
        );
        let s = wikicraft_doc_model::text::plain_text(&p.doc);
        assert!(s.contains("Introduction") && s.contains("Text") && s.contains("Closing words"), "{s}");
    }

    #[test]
    fn to_do_items_make_one_list_with_their_state() {
        let item = |text: &str, on: bool, below: &str| {
            let (state, checked) = if on { ("on", " checked=\"\"") } else { ("off", "") };
            format!(
                "<ul class=\"to-do-list\" dir=\"auto\"><li><input type=\"checkbox\" class=\"checkbox checkbox-{state}\" disabled=\"\"{checked}/> \
                 <span class=\"to-do-children-unchecked\">{text}</span><div class=\"indented\">{below}</div></li></ul>"
            )
        };
        let p = page(&format!("{}{}<p>Between</p>{}", item("One", true, ""), item("Two", false, &item("Below", true, "")), item("Three", false, "")));
        let kinds: Vec<&str> = p.doc.content.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, ["taskList", "paragraph", "taskList"]);
        let items = &p.doc.content[0].content;
        assert_eq!(items.iter().map(|i| i.attr_bool("checked")).collect::<Vec<_>>(), [Some(true), Some(false)]);
        let below = items[1].content.iter().find(|n| n.kind == "taskList").expect("the indented item");
        assert_eq!(below.content[0].attr_bool("checked"), Some(true));
        let p = page("<ul class=\"bulleted-list\"><li>a</li></ul><ul class=\"bulleted-list\"><li>b</li></ul>");
        assert_eq!((p.doc.content.len(), p.doc.content[0].content.len()), (1, 2));
    }

    #[test]
    fn leftovers_of_notion_are_no_content() {
        let p = page(
            "<p><a href=\"Row.html\"><img class=\"icon notion-static-icon\" src=\"https://app.notion.com/icons/clipping_lightgray.svg\"/>Row</a></p>\
             <figure><div class=\"source\"><a href=\"https://app.notion.comundefined\"></a></div></figure>",
        );
        let s = p.doc.to_json().to_string();
        assert!(s.contains("Row.html") && !s.contains("app.notion.com"), "{s}");
        assert!(!s.contains("Open"), "properties are not text: {s}");
    }

    #[test]
    fn toggle_lists_in_the_text_are_no_comments() {
        let p = page("<ul class=\"toggle\"><li><div><b>Ada Example</b> <time>Oct 1, 2026, 1:00 PM</time></div><div>Text</div></li></ul>");
        assert!(p.discussions.is_empty());
        assert!(p.doc.to_json().to_string().contains("Ada Example"));
    }
}
