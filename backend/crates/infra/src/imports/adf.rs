//! The rich text of Jira Cloud (Atlassian Document Format) as a document of
//! the application. What has no equivalent here becomes the closest thing
//! that keeps its words: a panel a quote, a table its rows, a task list a
//! list. A document never fails to convert.

use domain::rich_text::{Block, Doc, Inline, MAX_TEXT_CHARS, Mark, is_allowed_href};
use serde_json::Value;

/// A document converted, and whether something of its form was lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub doc: Doc,
    pub simplified: bool,
}

/// Converts the document `adf`; a plain string is a document of its lines.
pub fn convert(adf: &Value) -> Converted {
    let mut reader = Reader { simplified: false };
    let blocks = match adf {
        Value::String(text) => paragraphs(text),
        other => reader.blocks(content(other)),
    };
    fitted(blocks, reader.simplified)
}

/// The document of `blocks`, or only their words when it would be refused.
pub(super) fn fitted(blocks: Vec<Block>, simplified: bool) -> Converted {
    let doc = Doc(blocks);
    if doc.validate().is_ok() {
        return Converted { doc, simplified };
    }
    // Too long or too deep: its words, as far as they fit.
    let text: String = doc.plain_text().chars().take(MAX_TEXT_CHARS).collect();
    Converted {
        doc: Doc(paragraphs(&text)),
        simplified: true,
    }
}

fn paragraphs(text: &str) -> Vec<Block> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            Block::Paragraph(vec![Inline::Text {
                text: line.to_owned(),
                marks: Vec::new(),
            }])
        })
        .collect()
}

fn kind(node: &Value) -> &str {
    node.get("type").and_then(Value::as_str).unwrap_or_default()
}

fn content(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn attr<'a>(node: &'a Value, name: &str) -> Option<&'a str> {
    node.get("attrs")?.get(name)?.as_str()
}

pub(super) fn text(text: impl Into<String>, marks: Vec<Mark>) -> Inline {
    Inline::Text {
        text: text.into(),
        marks,
    }
}

/// The blocks of `blocks` ready to sit in a list item, never empty.
pub(super) fn item(blocks: Vec<Block>) -> Vec<Block> {
    if blocks.is_empty() {
        vec![Block::Paragraph(Vec::new())]
    } else {
        blocks
    }
}

struct Reader {
    simplified: bool,
}

impl Reader {
    fn blocks(&mut self, nodes: &[Value]) -> Vec<Block> {
        let mut out = Vec::new();
        for node in nodes {
            self.block(node, &mut out);
        }
        out
    }

    fn block(&mut self, node: &Value, out: &mut Vec<Block>) {
        match kind(node) {
            "paragraph" => out.push(Block::Paragraph(self.inlines(content(node)))),
            "heading" => {
                let level = node
                    .get("attrs")
                    .and_then(|a| a.get("level"))
                    .and_then(Value::as_u64)
                    .unwrap_or(1);
                out.push(Block::Heading {
                    level: u8::try_from(level.clamp(1, 4)).unwrap_or(4),
                    content: self.inlines(content(node)),
                });
            }
            "bulletList" => {
                let items = self.items(node);
                if !items.is_empty() {
                    out.push(Block::BulletList(items));
                }
            }
            "orderedList" => {
                let start = node
                    .get("attrs")
                    .and_then(|a| a.get("order"))
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(1);
                let items = self.items(node);
                if !items.is_empty() {
                    out.push(Block::OrderedList { start, items });
                }
            }
            "taskList" | "decisionList" => {
                let items = content(node).iter().map(|n| self.task(n)).collect::<Vec<_>>();
                if !items.is_empty() {
                    out.push(Block::BulletList(items));
                }
            }
            "blockquote" | "panel" => {
                let blocks = self.blocks(content(node));
                if !blocks.is_empty() {
                    out.push(Block::Blockquote(blocks));
                }
            }
            "codeBlock" => out.push(Block::CodeBlock(
                content(node)
                    .iter()
                    .filter_map(|n| n.get("text").and_then(Value::as_str))
                    .collect(),
            )),
            "rule" => out.push(Block::HorizontalRule),
            "expand" | "nestedExpand" => {
                if let Some(title) = attr(node, "title").filter(|t| !t.is_empty()) {
                    out.push(Block::Paragraph(vec![text(title, vec![Mark::Bold])]));
                }
                out.extend(self.blocks(content(node)));
            }
            "table" => {
                self.simplified = true;
                for row in content(node) {
                    let cells: Vec<String> = content(row)
                        .iter()
                        .map(|cell| {
                            Doc(self.blocks(content(cell)))
                                .plain_text()
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .collect();
                    out.push(Block::Paragraph(vec![text(cells.join(" | "), Vec::new())]));
                }
            }
            // Its files come apart, as attachments.
            "mediaSingle" | "mediaGroup" | "media" => self.simplified = true,
            _ => {
                self.simplified = true;
                let children = content(node);
                // Something holding text directly, or other blocks.
                if children.iter().any(|n| kind(n) == "text") {
                    out.push(Block::Paragraph(self.inlines(children)));
                } else {
                    out.extend(self.blocks(children));
                }
            }
        }
    }

    fn items(&mut self, node: &Value) -> Vec<Vec<Block>> {
        content(node)
            .iter()
            .map(|n| item(self.blocks(content(n))))
            .collect()
    }

    /// A task or a decision: its text after its box; a nested list of them.
    fn task(&mut self, node: &Value) -> Vec<Block> {
        if matches!(kind(node), "taskList" | "decisionList") {
            let mut nested = Vec::new();
            self.block(node, &mut nested);
            return item(nested);
        }
        let mut inlines = match kind(node) {
            "taskItem" | "blockTaskItem" if attr(node, "state") == Some("DONE") => {
                vec![text("☑ ", Vec::new())]
            }
            "taskItem" | "blockTaskItem" => vec![text("☐ ", Vec::new())],
            _ => Vec::new(),
        };
        if kind(node) == "blockTaskItem" {
            let mut blocks = vec![Block::Paragraph(inlines)];
            blocks.extend(self.blocks(content(node)));
            return blocks;
        }
        inlines.extend(self.inlines(content(node)));
        vec![Block::Paragraph(inlines)]
    }

    fn inlines(&mut self, nodes: &[Value]) -> Vec<Inline> {
        nodes.iter().filter_map(|node| self.inline(node)).collect()
    }

    fn inline(&mut self, node: &Value) -> Option<Inline> {
        Some(match kind(node) {
            "text" => {
                let value = node.get("text").and_then(Value::as_str)?;
                if value.is_empty() {
                    return None;
                }
                let marks = node.get("marks").and_then(Value::as_array);
                text(value, marks.into_iter().flatten().filter_map(mark).collect())
            }
            "hardBreak" => Inline::HardBreak,
            // The people of the source are not accounts: their name.
            "mention" => {
                let name = attr(node, "text").unwrap_or_default().trim_start_matches('@');
                text(format!("@{name}"), Vec::new())
            }
            "emoji" => text(
                attr(node, "text").or_else(|| attr(node, "shortName"))?,
                Vec::new(),
            ),
            "date" => text(day(attr(node, "timestamp")?)?, Vec::new()),
            "status" => text(format!("[{}]", attr(node, "text")?), Vec::new()),
            "inlineCard" => {
                let url = attr(node, "url")?;
                let marks = if is_allowed_href(url) {
                    vec![Mark::Link(url.to_owned())]
                } else {
                    Vec::new()
                };
                text(url, marks)
            }
            _ => {
                self.simplified = true;
                text(attr(node, "text")?, Vec::new())
            }
        })
    }
}

/// A mark with an equivalent; colors and the like are decoration.
fn mark(node: &Value) -> Option<Mark> {
    Some(match kind(node) {
        "strong" => Mark::Bold,
        "em" => Mark::Italic,
        "strike" => Mark::Strike,
        "code" => Mark::Code,
        "link" => Mark::Link(
            attr(node, "href")
                .filter(|href| is_allowed_href(href))?
                .to_owned(),
        ),
        _ => return None,
    })
}

/// The day of a timestamp in milliseconds.
fn day(timestamp: &str) -> Option<String> {
    let millis: i64 = timestamp.parse().ok()?;
    let at = time::OffsetDateTime::from_unix_timestamp(millis / 1000).ok()?;
    Some(at.date().to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn doc(content: Value) -> Converted {
        let mut doc = json!({"type": "doc", "version": 1});
        doc["content"] = content;
        convert(&doc)
    }

    fn words(text: &str) -> Value {
        json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
    }

    #[test]
    fn formatted_text_keeps_its_form() {
        let converted = doc(json!([
            {"type": "heading", "attrs": {"level": 6}, "content": [{"type": "text", "text": "Goal"}]},
            {"type": "paragraph", "content": [
                {"type": "text", "text": "bold", "marks": [{"type": "strong"}, {"type": "textColor", "attrs": {"color": "#f00"}}]},
                {"type": "hardBreak"},
                {"type": "text", "text": "site", "marks": [{"type": "link", "attrs": {"href": "https://example.test"}}]},
                {"type": "text", "text": "bad", "marks": [{"type": "link", "attrs": {"href": "javascript:alert(1)"}}]},
            ]},
            {"type": "orderedList", "attrs": {"order": 3}, "content": [{"type": "listItem", "content": [words("one")]}]},
            {"type": "codeBlock", "attrs": {"language": "rust"}, "content": [{"type": "text", "text": "a < b"}]},
            {"type": "rule"},
        ]));
        assert!(!converted.simplified);
        assert_eq!(
            converted.doc.to_html(),
            "<h4>Goal</h4><p><strong>bold</strong><br>\
             <a href=\"https://example.test\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">site</a>bad</p>\
             <ol start=\"3\"><li><p>one</p></li></ol><pre><code>a &lt; b</code></pre><hr>"
        );
    }

    #[test]
    fn what_has_no_equivalent_keeps_its_words() {
        let converted = doc(json!([
            {"type": "panel", "attrs": {"panelType": "info"}, "content": [words("note")]},
            {"type": "expand", "attrs": {"title": "More"}, "content": [words("inside")]},
            {"type": "taskList", "content": [
                {"type": "taskItem", "attrs": {"state": "DONE"}, "content": [{"type": "text", "text": "done"}]},
                {"type": "taskItem", "attrs": {"state": "TODO"}, "content": [{"type": "text", "text": "left"}]},
            ]},
            {"type": "paragraph", "content": [
                {"type": "mention", "attrs": {"id": "x", "text": "@Ana"}},
                {"type": "text", "text": " "},
                {"type": "date", "attrs": {"timestamp": "1767225600000"}},
                {"type": "status", "attrs": {"text": "OK"}},
                {"type": "emoji", "attrs": {"shortName": ":smile:", "text": "😄"}},
                {"type": "inlineCard", "attrs": {"url": "https://example.test/x"}},
            ]},
        ]));
        assert!(!converted.simplified);
        assert_eq!(
            converted.doc.plain_text(),
            "note\nMore\ninside\n☑ done\n☐ left\n@Ana 2026-01-01[OK]😄https://example.test/x"
        );
    }

    #[test]
    fn a_lost_form_is_reported() {
        let table = doc(json!([{"type": "table", "content": [
            {"type": "tableRow", "content": [
                {"type": "tableHeader", "content": [words("a")]},
                {"type": "tableCell", "content": [words("b"), words("c")]},
            ]},
        ]}]));
        assert!(table.simplified);
        assert_eq!(table.doc.plain_text(), "a | b c");
        assert!(doc(json!([{"type": "mediaSingle", "content": [{"type": "media"}]}])).simplified);
        let unknown = doc(json!([{"type": "futureBlock", "content": [words("kept")]}]));
        assert!(unknown.simplified);
        assert_eq!(unknown.doc.plain_text(), "kept");
    }

    #[test]
    fn a_document_out_of_limits_becomes_text() {
        let mut nested = words("deep");
        for _ in 0..20 {
            nested = json!({"type": "blockquote", "content": [nested]});
        }
        let converted = doc(json!([nested]));
        assert!(converted.simplified);
        assert_eq!(converted.doc.plain_text(), "deep");
        let long = convert(&json!("x".repeat(MAX_TEXT_CHARS + 5)));
        assert_eq!(long.doc.plain_text().len(), MAX_TEXT_CHARS);
        assert!(convert(&Value::Null).doc.is_empty());
    }

    #[test]
    fn what_is_converted_reads_back_as_the_editor_sends_it() {
        let converted = doc(json!([
            {"type": "bulletList", "content": [{"type": "listItem", "content": []}]},
            words("x"),
        ]));
        let json = crate::rich_text::to_json(&converted.doc);
        assert_eq!(crate::rich_text::parse(&json).unwrap(), converted.doc);
    }
}
