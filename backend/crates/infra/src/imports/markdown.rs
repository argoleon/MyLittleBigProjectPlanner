//! The rich text of OpenProject (Markdown, with the HTML its editor writes
//! for what Markdown lacks) as a document of the application. As for Jira,
//! what has no equivalent here keeps its words: a table its rows, a task
//! list a list. A document never fails to convert.

use domain::rich_text::{Block, Inline, Mark, is_allowed_href};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::adf::{Converted, fitted, item, text};

/// Deepest nesting read; what is deeper joins the level above. More than a
/// document here can hold, and little enough to go through by recursion.
const MAX_NESTING: usize = 32;

/// Converts `raw`; its links within `site` lead there.
pub fn convert(raw: &str, site: &str) -> Converted {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut depth = 0;
    let mut flattened = false;
    let events: Vec<Event<'_>> = Parser::new_ext(raw, options)
        .filter(|event| match event {
            Event::Start(_) => {
                depth += 1;
                flattened |= depth > MAX_NESTING;
                depth <= MAX_NESTING
            }
            Event::End(_) => {
                depth -= 1;
                depth < MAX_NESTING
            }
            _ => true,
        })
        .collect();
    let mut reader = Reader {
        events: events.into_iter(),
        site: url::Url::parse(&format!("{site}/")).ok(),
        simplified: false,
    };
    let blocks = reader.blocks(None);
    fitted(blocks, reader.simplified || flattened)
}

struct Reader<'a> {
    events: std::vec::IntoIter<Event<'a>>,
    site: Option<url::Url>,
    simplified: bool,
}

impl<'a> Reader<'a> {
    /// The blocks up to `end`, or to the end of the document.
    fn blocks(&mut self, end: Option<TagEnd>) -> Vec<Block> {
        let mut out = Vec::new();
        // Text right in a list item, without a paragraph.
        let mut line = Vec::new();
        while let Some(event) = self.events.next() {
            if matches!(&event, Event::End(tag) if Some(*tag) == end) {
                break;
            }
            let block = match event {
                Event::Start(Tag::Paragraph) => {
                    let content = self.inlines(TagEnd::Paragraph, &[]);
                    (!is_blank(&content)).then_some(Block::Paragraph(content))
                }
                Event::Start(Tag::Heading { level, .. }) => Some(Block::Heading {
                    level: (level as u8).clamp(1, 4),
                    content: self.inlines(TagEnd::Heading(level), &[]),
                }),
                Event::Start(Tag::BlockQuote(kind)) => {
                    let blocks = self.blocks(Some(TagEnd::BlockQuote(kind)));
                    (!blocks.is_empty()).then_some(Block::Blockquote(blocks))
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    let code = self.words(TagEnd::CodeBlock);
                    Some(Block::CodeBlock(code.trim_end_matches('\n').to_owned()))
                }
                Event::Start(Tag::List(start)) => self.list(start),
                Event::Start(Tag::Table(_)) => {
                    flush(&mut line, &mut out);
                    self.table(&mut out);
                    None
                }
                Event::Start(Tag::HtmlBlock) => {
                    self.simplified = true;
                    flush(&mut line, &mut out);
                    let html = self.words(TagEnd::HtmlBlock);
                    out.extend(html_lines(&html).into_iter().map(paragraph));
                    None
                }
                Event::Rule => Some(Block::HorizontalRule),
                other => {
                    self.inline(other, &[], &mut line);
                    continue;
                }
            };
            if let Some(block) = block {
                flush(&mut line, &mut out);
                out.push(block);
            }
        }
        flush(&mut line, &mut out);
        out
    }

    fn list(&mut self, start: Option<u64>) -> Option<Block> {
        let end = TagEnd::List(start.is_some());
        let mut items = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::Item) => items.push(item(self.blocks(Some(TagEnd::Item)))),
                Event::End(tag) if tag == end => break,
                // Its items were too deep: one of their words.
                other => {
                    let mut line = Vec::new();
                    self.inline(other, &[], &mut line);
                    if !is_blank(&line) {
                        items.push(vec![Block::Paragraph(line)]);
                    }
                }
            }
        }
        if items.is_empty() {
            return None;
        }
        Some(match start {
            Some(start) => Block::OrderedList {
                start: u32::try_from(start).unwrap_or(1),
                items,
            },
            None => Block::BulletList(items),
        })
    }

    /// A table as one paragraph per row.
    fn table(&mut self, out: &mut Vec<Block>) {
        self.simplified = true;
        let mut cells: Vec<String> = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::TableCell) => {
                    let content = self.inlines(TagEnd::TableCell, &[]);
                    cells.push(plain(&content));
                }
                Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                    out.push(paragraph(std::mem::take(&mut cells).join(" | ")));
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
    }

    /// The raw text up to `end`.
    fn words(&mut self, end: TagEnd) -> String {
        let mut out = String::new();
        for event in self.events.by_ref() {
            match event {
                Event::End(tag) if tag == end => break,
                Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) | Event::Code(t) => {
                    out.push_str(&t);
                }
                _ => {}
            }
        }
        out
    }

    fn inlines(&mut self, end: TagEnd, marks: &[Mark]) -> Vec<Inline> {
        let mut out = Vec::new();
        while let Some(event) = self.events.next() {
            if matches!(&event, Event::End(tag) if *tag == end) {
                break;
            }
            self.inline(event, marks, &mut out);
        }
        out
    }

    fn inline(&mut self, event: Event<'a>, marks: &[Mark], out: &mut Vec<Inline>) {
        match event {
            Event::Text(t) if !t.is_empty() => out.push(text(t.into_string(), marks.to_vec())),
            Event::Code(t) => out.push(text(t.into_string(), with(marks, Mark::Code))),
            Event::SoftBreak => out.push(text(" ", marks.to_vec())),
            Event::HardBreak => out.push(Inline::HardBreak),
            Event::TaskListMarker(done) => out.push(text(if done { "☑ " } else { "☐ " }, Vec::new())),
            Event::Start(Tag::Emphasis) => {
                out.extend(self.inlines(TagEnd::Emphasis, &with(marks, Mark::Italic)));
            }
            Event::Start(Tag::Strong) => {
                out.extend(self.inlines(TagEnd::Strong, &with(marks, Mark::Bold)));
            }
            Event::Start(Tag::Strikethrough) => {
                out.extend(self.inlines(TagEnd::Strikethrough, &with(marks, Mark::Strike)));
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let marks = match self.href(&dest_url) {
                    Some(href) => with(marks, Mark::Link(href)),
                    None => marks.to_vec(),
                };
                out.extend(self.inlines(TagEnd::Link, &marks));
            }
            // Its file comes apart, as an attachment.
            Event::Start(Tag::Image { .. }) => {
                self.simplified = true;
                self.words(TagEnd::Image);
            }
            // The words of a mention come as text, between its tags.
            Event::InlineHtml(tag) => match tag_name(&tag).as_str() {
                "br" => out.push(Inline::HardBreak),
                "img" | "macro" => self.simplified = true,
                _ => {}
            },
            _ => {}
        }
    }

    fn href(&self, target: &str) -> Option<String> {
        if is_allowed_href(target) {
            return Some(target.to_owned());
        }
        let href = self.site.as_ref()?.join(target).ok()?.to_string();
        is_allowed_href(&href).then_some(href)
    }
}

fn with(marks: &[Mark], mark: Mark) -> Vec<Mark> {
    let mut marks = marks.to_vec();
    if !marks.contains(&mark) {
        marks.push(mark);
    }
    marks
}

fn paragraph(line: String) -> Block {
    Block::Paragraph(vec![text(line, Vec::new())])
}

fn is_blank(content: &[Inline]) -> bool {
    content
        .iter()
        .all(|inline| matches!(inline, Inline::Text { text, .. } if text.trim().is_empty()))
}

fn flush(line: &mut Vec<Inline>, out: &mut Vec<Block>) {
    let content = std::mem::take(line);
    if !is_blank(&content) {
        out.push(Block::Paragraph(content));
    }
}

fn plain(content: &[Inline]) -> String {
    let words: String = content
        .iter()
        .map(|inline| match inline {
            Inline::Text { text, .. } => text.as_str(),
            _ => " ",
        })
        .collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of `<tag …>` or `</tag>`, in lowercase, with the slash of the
/// second.
fn tag_name(tag: &str) -> String {
    let inner = tag.trim_start_matches('<');
    let (slash, inner) = match inner.strip_prefix('/') {
        Some(rest) => ("/", rest),
        None => ("", inner),
    };
    let name: String = inner
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    format!("{slash}{name}")
}

/// The words of `html`, a line for each of its blocks or table rows.
fn html_lines(html: &str) -> Vec<String> {
    let mut words = String::new();
    let mut rest = html;
    let mut in_cell = false;
    while let Some(at) = rest.find('<') {
        words.push_str(&rest[..at].replace('\n', " "));
        rest = &rest[at..];
        let end = if rest.starts_with("<!--") { "-->" } else { ">" };
        let Some(length) = rest.find(end) else {
            break;
        };
        let (tag, after) = rest.split_at(length + end.len());
        rest = after;
        match tag_name(tag).as_str() {
            "td" | "th" => in_cell = true,
            "/td" | "/th" => {
                in_cell = false;
                words.push_str(" | ");
            }
            "br" | "/p" | "/div" | "/li" | "/figcaption" | "/h1" | "/h2" | "/h3" | "/h4" if in_cell => {
                words.push(' ');
            }
            "br" | "/p" | "/div" | "/li" | "/figcaption" | "/h1" | "/h2" | "/h3" | "/h4" | "/tr" => {
                words.push('\n');
            }
            _ => {}
        }
    }
    words.push_str(&rest.replace('\n', " "));
    words
        .lines()
        .map(|line| {
            let line = decoded(line);
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            line.trim_end_matches(" |").to_owned()
        })
        .filter(|line| !line.is_empty() && line != "|")
        .collect()
}

/// The entities an editor writes; `&amp;` last, not to decode twice.
fn decoded(line: &str) -> String {
    line.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://op.example.test";

    fn html(raw: &str) -> (String, bool) {
        let converted = convert(raw, SITE);
        (converted.doc.to_html(), converted.simplified)
    }

    #[test]
    fn formatted_text_keeps_its_form() {
        let (written, simplified) = html(
            "###### Goal\n\nA **bold** and *soft* ~~old~~ `code`\nnext  \nline\n\n3. one\n4. two\n   - under\n\n\
             > said\n\n```rust\na < b\n```\n\n---\n",
        );
        assert!(!simplified);
        assert_eq!(
            written,
            "<h4>Goal</h4><p>A <strong>bold</strong> and <em>soft</em> <s>old</s> <code>code</code> \
             next<br>line</p><ol start=\"3\"><li><p>one</p></li><li><p>two</p><ul><li><p>under</p></li></ul></li></ol>\
             <blockquote><p>said</p></blockquote><pre><code>a &lt; b</code></pre><hr>"
        );
    }

    #[test]
    fn links_within_the_site_lead_to_it_and_scripts_nowhere() {
        let (written, _) = html("[in](/projects/a) [out](https://x.test) [bad](javascript:alert(1))");
        assert!(
            written.contains("href=\"https://op.example.test/projects/a\""),
            "{written}"
        );
        assert!(written.contains("href=\"https://x.test\""), "{written}");
        assert!(!written.contains("javascript"), "{written}");
        assert!(written.contains("bad"), "{written}");
    }

    #[test]
    fn what_has_no_equivalent_keeps_its_words() {
        assert_eq!(
            html("| A | B |\n| --- | --- |\n| 1 | **2** |\n"),
            ("<p>A | B</p><p>1 | 2</p>".to_owned(), true)
        );
        assert_eq!(
            html(
                "<figure class=\"table\"><table><tbody>\n<tr><td><p>x &amp;lt; y</p></td><td>z</td></tr>\n\
                 <tr><td>1</td><td></td></tr>\n</tbody></table></figure>"
            ),
            ("<p>x &amp;lt; y | z</p><p>1</p>".to_owned(), true)
        );
        assert_eq!(
            html("- [x] done\n- [ ] left\n"),
            (
                "<ul><li><p>☑ done</p></li><li><p>☐ left</p></li></ul>".to_owned(),
                false
            )
        );
        // An image comes as a file; a mention is a name.
        assert_eq!(
            html("See <img class=\"op-uc-image\" src=\"/api/v3/attachments/4/content\">"),
            ("<p>See </p>".to_owned(), true)
        );
        assert_eq!(
            html("Hi <mention class=\"mention\" data-id=\"5\" data-type=\"user\">@Ana</mention>!"),
            ("<p>Hi @Ana!</p>".to_owned(), false)
        );
    }

    #[test]
    fn hostile_text_neither_runs_nor_exhausts() {
        let (written, _) =
            html("<script>alert(1)</script>\n\n<div onclick=\"x()\">a</div>\n\nb <b onclick=x>c</b>");
        assert!(
            !written.contains("<script") && !written.contains("onclick"),
            "{written}"
        );
        for raw in [
            format!("{}deep", "> ".repeat(20_000)),
            format!("{}deep", "- ".repeat(20_000)),
            format!("{}deep{}", "*a **b ".repeat(5_000), "** *".repeat(5_000)),
        ] {
            let converted = convert(&raw, SITE);
            assert!(converted.doc.validate().is_ok());
            assert!(converted.doc.plain_text().contains("deep"));
        }
        assert!(convert("", SITE).doc.is_empty());
        assert!(convert(" \n<!-- nothing -->\n", SITE).doc.is_empty());
    }
}
