//! Making the API's answers small enough for the context of a model: no
//! nulls, long texts cut, lists bounded.

use serde_json::{Map, Value, json};

/// How many times the bounds of an answer are halved, at most, for it to
/// fit.
const HALVINGS: u32 = 6;

/// The characters of `value` as JSON.
pub fn size(value: &Value) -> usize {
    value.to_string().chars().count()
}

/// `text` cut after `max` characters, with `…` when something is missing.
pub fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_owned(),
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
    }
}

/// [`cut`] on a text the API gave; null when it is missing.
pub fn text(value: &Value, max: usize) -> Value {
    value.as_str().map_or(Value::Null, |text| json!(cut(text, max)))
}

/// `minutes` in hours, to the hundredth.
#[allow(clippy::cast_precision_loss)] // Far fewer minutes than an f64 holds exactly.
pub fn hours_of(minutes: u64) -> Value {
    json!((minutes as f64 / 60.0 * 100.0).round() / 100.0)
}

/// [`hours_of`] minutes the API gave; null when they are missing.
pub fn hours(minutes: &Value) -> Value {
    minutes.as_u64().map_or(Value::Null, hours_of)
}

/// The text of a rich text document (Tiptap JSON), without its formatting;
/// `None` when it is empty or unreadable.
pub fn rich_text(document: &Value) -> Option<String> {
    let text = infra::rich_text::parse(document).ok()?.plain_text();
    (!text.trim().is_empty()).then_some(text)
}

/// A rich text document (Tiptap JSON) of plain `text`: a paragraph for
/// each block separated by a blank line, a line break for each other one.
pub fn document(text: &str) -> Value {
    let text = text.replace("\r\n", "\n");
    let paragraphs: Vec<Value> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|block| !block.is_empty())
        .map(|block| {
            let mut inlines = Vec::new();
            for (index, line) in block.split('\n').enumerate() {
                if index > 0 {
                    inlines.push(json!({"type": "hardBreak"}));
                }
                if !line.is_empty() {
                    inlines.push(json!({"type": "text", "text": line}));
                }
            }
            json!({"type": "paragraph", "content": inlines})
        })
        .collect();
    json!({"type": "doc", "content": paragraphs})
}

/// An object of the `entries` that hold something: nulls, empty texts,
/// lists and objects are left out.
pub fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    let kept: Map<String, Value> = entries
        .into_iter()
        .filter(|(_, value)| match value {
            Value::Null => false,
            Value::String(text) => !text.is_empty(),
            Value::Array(items) => !items.is_empty(),
            Value::Object(entries) => !entries.is_empty(),
            Value::Bool(_) | Value::Number(_) => true,
        })
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    Value::Object(kept)
}

/// `true`, or nothing: a flag worth telling only when it is set.
pub fn flag(set: bool) -> Value {
    if set { json!(true) } else { Value::Null }
}

/// The items of a list the API gave; none when it is missing.
pub fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The largest answer of `build` within `budget` characters: `build` takes
/// what to divide its bounds (lengths of texts and lists) by, 1 first. The
/// smallest one if none fits.
pub fn fit(budget: usize, build: impl Fn(usize) -> Value) -> Value {
    let mut divisor = 1;
    let mut value = build(divisor);
    for _ in 0..HALVINGS {
        if size(&value) <= budget {
            break;
        }
        divisor *= 2;
        value = build(divisor);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_cut_on_a_character() {
        assert_eq!(cut("été", 3), "été");
        assert_eq!(cut("été indien", 3), "été…");
        assert_eq!(cut("un été", 3), "un…");
        assert_eq!(cut("", 3), "");
    }

    #[test]
    fn minutes_are_read_as_hours() {
        assert_eq!(hours(&json!(450)), json!(7.5));
        assert_eq!(hours(&json!(50)), json!(0.83));
        assert_eq!(hours(&json!(0)), json!(0.0));
        assert_eq!(hours(&Value::Null), Value::Null);
    }

    #[test]
    fn empty_entries_are_left_out_but_not_zero_nor_false() {
        let value = object([
            ("null", Value::Null),
            ("text", json!("")),
            ("list", json!([])),
            ("object", json!({})),
            ("zero", json!(0)),
            ("false", json!(false)),
            ("set", flag(true)),
            ("unset", flag(false)),
        ]);
        assert_eq!(value, json!({"zero": 0, "false": false, "set": true}));
    }

    #[test]
    fn rich_text_is_read_as_text() {
        let document = json!({"type": "doc", "content": [
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Context"}]},
            {"type": "paragraph", "content": [{"type": "text", "text": "Replace LDAP", "marks": [{"type": "bold"}]}]},
        ]});
        assert_eq!(rich_text(&document).as_deref(), Some("Context\nReplace LDAP"));
        assert_eq!(rich_text(&json!({"type": "doc", "content": []})), None);
        assert_eq!(rich_text(&Value::Null), None);
    }

    #[test]
    fn bounds_are_halved_until_the_answer_fits() {
        let build = |divisor: usize| json!("x".repeat(1000 / divisor));
        assert_eq!(size(&fit(2000, build)), 1002);
        assert_eq!(size(&fit(300, build)), 252);
        // Nothing fits: the smallest.
        assert_eq!(size(&fit(1, build)), 1000 / 64 + 2);
    }

    #[test]
    fn plain_text_becomes_paragraphs_and_line_breaks() {
        let doc = document("Deployed.\r\nChecked on staging.\n\n\nNext: production.");
        assert_eq!(
            doc,
            json!({"type": "doc", "content": [
                {"type": "paragraph", "content": [
                    {"type": "text", "text": "Deployed."}, {"type": "hardBreak"},
                    {"type": "text", "text": "Checked on staging."}]},
                {"type": "paragraph", "content": [{"type": "text", "text": "Next: production."}]},
            ]})
        );
        assert_eq!(
            rich_text(&doc).unwrap().trim(),
            "Deployed.\nChecked on staging.\nNext: production."
        );
        assert_eq!(document("  "), json!({"type": "doc", "content": []}));
    }
}
