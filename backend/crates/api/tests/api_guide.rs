//! The examples of the public API guide (`docs/en/api-guide.md`, L15-US07)
//! run as they are written, with bash, curl and jq, against a running API on
//! real PostgreSQL and Valkey, with a real personal API token: a guide whose
//! examples stop working fails the build. The French guide must carry the
//! same examples.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use domain::tenancy::Tenancy;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::TestDb;

fn guide(language: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../../docs/{language}/api-guide.md"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The ` ```sh ` blocks of a Markdown document, in order.
fn shell_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in markdown.lines() {
        match &mut current {
            None if line.trim_end() == "```sh" => current = Some(String::new()),
            Some(block) if line.trim_end() == "```" => {
                blocks.push(std::mem::take(block));
                current = None;
            }
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
            None => {}
        }
    }
    assert!(current.is_none(), "a ```sh block is not closed");
    blocks
}

#[test]
fn both_guides_carry_the_same_examples() {
    let english = shell_blocks(&guide("en"));
    assert!(english.len() >= 10, "{} examples", english.len());
    assert_eq!(
        shell_blocks(&guide("fr")),
        english,
        "docs/fr/api-guide.md differs from docs/en"
    );
}

async fn ok(request: reqwest::RequestBuilder, expected: u16) -> Value {
    let (status, body) = common::json(request.send().await.unwrap()).await;
    assert_eq!(status, expected, "{body}");
    body
}

#[tokio::test]
async fn every_example_of_the_guide_runs() {
    let db = TestDb::new().await;
    let t = &db.tenant_a;
    let api = common::start(
        &db,
        Tenancy::Single {
            default_slug: t.slug.clone(),
        },
    )
    .await;

    // The project PLAT of the examples, with tickets of every priority.
    let admin = |method: Method, path: &str| api.request(method, t, path).header("accept-language", "en");
    ok(
        admin(Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": "Platform", "key": "PLAT"})),
        201,
    )
    .await;
    let form = ok(admin(Method::GET, "/api/v1/projects/PLAT/issue-form"), 200).await;
    let task = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "task")
        .unwrap()["id"]
        .clone();
    for (summary, priority) in [
        ("Sign-in audit", "highest"),
        ("Session expiry", "medium"),
        ("Rename the login page", "lowest"),
    ] {
        ok(
            admin(Method::POST, "/api/v1/projects/PLAT/issues")
                .json(&json!({"typeId": task, "summary": summary, "priority": priority})),
            201,
        )
        .await;
    }
    // A personal token, as My account creates one.
    let expires = (time::OffsetDateTime::now_utc() + time::Duration::days(30)).date();
    let created = ok(
        admin(Method::POST, "/api/v1/me/api-tokens").json(&json!({
            "name": "API guide",
            "scopes": ["tickets:write", "projects:read"],
            "expiresOn": expires.to_string(),
        })),
        201,
    )
    .await;
    let token = created["value"].as_str().unwrap().to_owned();

    // Every example, in order, in one script stopping at the first failure.
    let mut script = String::from("set -euo pipefail\n");
    for (i, block) in shell_blocks(&guide("en")).iter().enumerate() {
        script.push_str(&format!("echo '### example {}' >&2\n{block}", i + 1));
    }
    let dir: PathBuf = std::env::temp_dir().join(format!("api-guide-{}", infra::id::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = tokio::process::Command::new("bash")
        .arg("-c")
        .arg(&script)
        .current_dir(&dir)
        .env("MLBPP_URL", &api.base)
        .env("MLBPP_TOKEN", &token)
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "the guide's examples failed\n--- stdout\n{stdout}\n--- stderr\n{stderr}"
    );

    // What the examples show is what the API did.
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.contains(&"412"), "{stdout}");
    assert!(
        lines
            .iter()
            .any(|l| l.to_ascii_lowercase().starts_with("ratelimit-limit:")),
        "{stdout}"
    );
    assert!(stdout.contains("\"not_found\""), "{stdout}");
    let created_keys: Vec<&&str> = lines.iter().filter(|l| l.starts_with("PLAT-")).collect();
    assert!(created_keys.len() >= 2, "{stdout}");
    assert!(
        created_keys.windows(2).any(|w| w[0] == w[1]),
        "the replayed creation printed another key: {stdout}"
    );
    let csv = std::fs::read_to_string(dir.join("tickets.csv")).unwrap();
    assert_eq!(csv.lines().count(), 5, "a header and the 4 tickets:\n{csv}");
    assert!(csv.contains("\"PLAT-1\",\"Sign-in audit\""), "{csv}");
    std::fs::remove_dir_all(&dir).unwrap();
}
