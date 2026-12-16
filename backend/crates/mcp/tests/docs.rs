//! The user guide of the tools (`docs/en/mcp.md`, `docs/fr/mcp.md`,
//! L16-US03) describes every tool with all its arguments, and its examples
//! are arguments the tools take.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use serde_json::{Map, Value};

/// The section of each tool in the guide in `language`, by its name.
fn sections(language: &str) -> Vec<(String, String)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../../docs/{language}/mcp.md"));
    let guide = std::fs::read_to_string(path).unwrap();
    guide
        .split("\n### `")
        .skip(1)
        .map(|section| {
            let (name, text) = section.split_once('`').unwrap();
            let text = text.split("\n## ").next().unwrap();
            (name.to_owned(), text.to_owned())
        })
        .collect()
}

/// The JSON lines of the code blocks of `section`.
fn examples(section: &str) -> Vec<Map<String, Value>> {
    section
        .lines()
        .filter(|line| line.starts_with('{'))
        .map(|line| serde_json::from_str(line).unwrap_or_else(|err| panic!("{line}: {err}")))
        .collect()
}

#[test]
fn the_guide_describes_every_tool_and_argument_in_both_languages() {
    let tools = mcp::tools::all();
    for language in ["en", "fr"] {
        let sections = sections(language);
        let described: Vec<&str> = sections.iter().map(|(name, _)| name.as_str()).collect();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
        assert_eq!(described, names, "{language}");
        for (tool, (name, section)) in tools.iter().zip(&sections) {
            let arguments = tool.input_schema["properties"].as_object().unwrap();
            for argument in arguments.keys() {
                assert!(
                    section
                        .lines()
                        .any(|line| line.starts_with("| `") && line.contains(&format!("`{argument}`"))),
                    "{language}: {name} does not describe `{argument}`"
                );
            }
            let examples = examples(section);
            assert!(!examples.is_empty(), "{language}: {name} has no example");
            for example in examples {
                for argument in example.keys() {
                    assert!(arguments.contains_key(argument), "{language}: {name}.{argument}");
                }
                let required = tool.input_schema.get("required").and_then(Value::as_array);
                for argument in required.into_iter().flatten() {
                    let argument = argument.as_str().unwrap();
                    assert!(
                        example.contains_key(argument),
                        "{language}: {name} needs `{argument}`"
                    );
                }
            }
        }
    }
}
