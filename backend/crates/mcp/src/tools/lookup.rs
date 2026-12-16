//! Finding what an assistant names the way people do: a node by its key, a
//! team or a resource by its name, each by its id too.

use infra::uuid::Uuid;
use serde_json::Value;

use super::compact::{cut, items};
use super::{CallerApi, ToolError, key_argument, query};

/// Names listed when the one asked is not found or is not unique.
const CANDIDATES: usize = 20;
/// Resources read to find one by its name.
const SEARCHED: usize = 200;
/// Longest name shown in an error.
const NAME_CHARS: usize = 80;

fn is_id(text: &str) -> bool {
    Uuid::parse_str(text).is_ok()
}

/// The portfolio, program or project `node`: a key or an id.
pub async fn node(api: CallerApi<'_>, node: &str) -> Result<Value, ToolError> {
    let node = key_argument("node", node)?;
    if is_id(node) {
        return api.get(&format!("/nodes/{node}")).await;
    }
    let found = api
        .get(&format!("/nodes{}", query(&[("key", &node.to_uppercase())])))
        .await?;
    items(&found["items"]).first().cloned().ok_or_else(|| {
        ToolError::new(
            "not_found",
            format!("no active portfolio, program or project `{node}` the user may see"),
        )
    })
}

/// The team `team`: its name, in any language, or its id.
pub async fn team(api: CallerApi<'_>, team: &str) -> Result<Value, ToolError> {
    let team = team.trim();
    if is_id(team) {
        return api.get(&format!("/teams/{team}")).await;
    }
    let teams = api.get("/teams").await?;
    team_named(items(&teams["items"]), team).cloned()
}

fn team_named<'a>(teams: &'a [Value], name: &str) -> Result<&'a Value, ToolError> {
    let found: Vec<&Value> = teams
        .iter()
        .filter(|team| {
            same(&team["name"], name)
                || team["nameTranslations"]
                    .as_object()
                    .is_some_and(|names| names.values().any(|n| same(n, name)))
        })
        .collect();
    match found.as_slice() {
        [team] => Ok(team),
        [] => Err(ToolError::new(
            "not_found",
            format!(
                "no team `{}`; there are: {}",
                cut(name, NAME_CHARS),
                listed(teams, "name")
            ),
        )),
        several => Err(ambiguous("teams", name, several, "name")),
    }
}

/// The resource `resource`: its name or part of it, its id, or `me`, the
/// user's own.
pub async fn resource(api: CallerApi<'_>, resource: &str) -> Result<Value, ToolError> {
    let resource = resource.trim();
    if resource.is_empty() {
        return Err(ToolError::arguments("`resource` is empty"));
    }
    if resource.eq_ignore_ascii_case("me") {
        return api.get("/resources/mine").await;
    }
    if is_id(resource) {
        return api.get(&format!("/resources/{resource}")).await;
    }
    let search = query(&[
        ("active", "true"),
        ("search", resource),
        ("limit", &SEARCHED.to_string()),
    ]);
    let found = api.get(&format!("/resources{search}")).await?;
    resource_named(items(&found["items"]), resource).cloned()
}

/// The resource called `name` among those a search found, else the only
/// one found.
fn resource_named<'a>(found: &'a [Value], name: &str) -> Result<&'a Value, ToolError> {
    let exact: Vec<&Value> = found.iter().filter(|r| same(&r["displayName"], name)).collect();
    match (exact.as_slice(), found) {
        ([resource], _) => Ok(resource),
        ([], [resource]) => Ok(resource),
        ([], []) => Err(ToolError::new(
            "not_found",
            format!("no active resource matches `{}`", cut(name, NAME_CHARS)),
        )),
        ([], several) => {
            let several: Vec<&Value> = several.iter().collect();
            Err(ambiguous("resources", name, &several, "displayName"))
        }
        (several, _) => Err(ambiguous("resources", name, several, "displayName")),
    }
}

/// `value` is the name `name`, whatever the case.
fn same(value: &Value, name: &str) -> bool {
    value
        .as_str()
        .is_some_and(|value| value.trim().to_lowercase() == name.to_lowercase())
}

/// Several things have the name asked: the assistant chooses by id.
fn ambiguous(what: &str, name: &str, found: &[&Value], field: &str) -> ToolError {
    let shown: Vec<String> = found
        .iter()
        .take(CANDIDATES)
        .map(|item| {
            format!(
                "{} ({})",
                label(item, field),
                item["id"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let more = if found.len() > shown.len() { ", …" } else { "" };
    ToolError::new(
        "ambiguous",
        format!(
            "several {what} match `{}`, ask for one by its id: {}{more}",
            cut(name, NAME_CHARS),
            shown.join(", ")
        ),
    )
}

fn listed(all: &[Value], field: &str) -> String {
    let shown: Vec<String> = all
        .iter()
        .take(CANDIDATES)
        .map(|item| label(item, field))
        .collect();
    let more = if all.len() > shown.len() { ", …" } else { "" };
    format!("{}{more}", shown.join(", "))
}

fn label(item: &Value, field: &str) -> String {
    cut(item[field].as_str().unwrap_or_default(), NAME_CHARS)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_team_is_found_by_its_name_in_any_language() {
        let teams = [
            json!({"id": "t1", "name": "Platform", "nameTranslations": {"en": "Platform", "fr": "Plateforme"}}),
            json!({"id": "t2", "name": "Data", "nameTranslations": {"en": "Data"}}),
            json!({"id": "t3", "name": "Support", "nameTranslations": {"en": "Support", "fr": "Data"}}),
        ];
        for name in ["Platform", "plateforme"] {
            assert_eq!(team_named(&teams, name).unwrap()["id"], "t1", "{name}");
        }
        let error = team_named(&teams, "Sales").unwrap_err();
        assert_eq!(error.code(), "not_found");
        assert_eq!(
            error.0["detail"],
            "no team `Sales`; there are: Platform, Data, Support"
        );
        let error = team_named(&teams, "data").unwrap_err();
        assert_eq!(error.code(), "ambiguous");
        assert_eq!(
            error.0["detail"],
            "several teams match `data`, ask for one by its id: Data (t2), Support (t3)"
        );
    }

    #[test]
    fn a_resource_is_the_one_so_called_or_the_only_one_found() {
        let camille = json!({"id": "r1", "displayName": "Camille Martin"});
        let martine = json!({"id": "r2", "displayName": "Camille Martinez"});
        let both = [camille.clone(), martine.clone()];
        // The exact name wins over the longer one.
        assert_eq!(resource_named(&both, "camille martin").unwrap()["id"], "r1");
        assert_eq!(resource_named(&[martine], "camille").unwrap()["id"], "r2");
        assert_eq!(resource_named(&both, "camille").unwrap_err().code(), "ambiguous");
        assert_eq!(resource_named(&[], "nobody").unwrap_err().code(), "not_found");
        // Namesakes.
        let namesakes = [camille.clone(), camille];
        assert_eq!(
            resource_named(&namesakes, "Camille Martin").unwrap_err().code(),
            "ambiguous"
        );
        // A long list of candidates is cut.
        let many: Vec<Value> = (0..200)
            .map(|i| json!({"id": format!("r{i}"), "displayName": "n".repeat(255)}))
            .collect();
        let error = resource_named(&many, "n").unwrap_err();
        let detail = error.0["detail"].as_str().unwrap();
        assert!(detail.ends_with("(r19), …"), "{detail}");
        assert!(detail.len() < 3_000, "{}", detail.len());
    }
}
