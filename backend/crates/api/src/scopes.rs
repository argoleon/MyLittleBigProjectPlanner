//! What an API token needs to call each operation (specification §15,
//! L15-US01 and L15-US02).
//!
//! Every operation declares it in its `#[utoipa::path]`, as the `bearer`
//! alternative of its `security` (scopes in OpenAPI 3.1, any token when the
//! list is empty), next to the `session` cookie of the web front end:
//!
//! ```ignore
//! security(("session" = []), ("bearer" = ["tickets:write"])),
//! ```
//!
//! An operation without a `bearer` alternative is for the web front end only
//! (`security(("session" = []))`). The contract is therefore both the
//! documentation and the rule: [`ScopeTable`] is read from it at startup,
//! and [`crate::tenant::TenantTx`] checks a token's scopes against it. An
//! operation missing from the table refuses tokens. The integration test
//! `every_operation_declares_its_security` fails when an operation declares
//! nothing.

use std::collections::HashMap;

use axum::http::Method;
use domain::api_tokens::{Requirement, Scope};
use serde_json::Value;
use utoipa::openapi::OpenApi as Contract;

/// Name of the security scheme of API tokens in the contract.
pub const BEARER_SCHEME: &str = "bearer";

/// Name of the security scheme of the web front end's session.
pub const SESSION_SCHEME: &str = "session";

/// The requirement of every operation of the contract, by method and path
/// template (`/api/v1/issues/{idOrKey}`, as `MatchedPath` gives it).
#[derive(Debug, Default, Clone)]
pub struct ScopeTable {
    operations: HashMap<(Method, String), Requirement>,
}

impl ScopeTable {
    /// The requirements the contract declares.
    pub fn from_contract(contract: &Contract) -> Self {
        let Ok(json) = serde_json::to_value(contract) else {
            // Never expected: the contract is served as JSON. Refuse every token.
            return Self::default();
        };
        let mut operations = HashMap::new();
        if let Some(paths) = json.get("paths").and_then(Value::as_object) {
            for (path, item) in paths {
                let Some(item) = item.as_object() else { continue };
                for (method, operation) in item {
                    let Ok(method) = Method::from_bytes(method.to_ascii_uppercase().as_bytes()) else {
                        continue;
                    };
                    operations.insert((method, path.clone()), requirement_of(operation));
                }
            }
        }
        Self { operations }
    }

    /// The requirement of `method` on `path`; an unknown operation refuses
    /// tokens.
    pub fn requirement(&self, method: &Method, path: &str) -> Requirement {
        self.operations
            .get(&(method.clone(), path.to_owned()))
            .cloned()
            .unwrap_or(Requirement::SessionOnly)
    }

    /// Every operation and its requirement, sorted (documentation, tests).
    pub fn operations(&self) -> Vec<(Method, String, Requirement)> {
        let mut all: Vec<_> = self
            .operations
            .iter()
            .map(|((method, path), requirement)| (method.clone(), path.clone(), requirement.clone()))
            .collect();
        all.sort_by(|a, b| (&a.1, a.0.as_str()).cmp(&(&b.1, b.0.as_str())));
        all
    }
}

/// Adds to the description of every operation what an API token needs to
/// call it, read from its `security`: Swagger UI shows the scopes of OAuth2
/// schemes only, not those of the `bearer` scheme.
pub fn document_access(contract: &mut Contract) {
    for item in contract.paths.paths.values_mut() {
        let operations = [
            &mut item.get,
            &mut item.put,
            &mut item.post,
            &mut item.delete,
            &mut item.options,
            &mut item.head,
            &mut item.patch,
            &mut item.trace,
            &mut item.query,
        ];
        for operation in operations.into_iter().flatten() {
            let security = serde_json::to_value(&operation.security).unwrap_or(Value::Null);
            let Some(note) = access_note(&security) else {
                continue;
            };
            operation.description = Some(match operation.description.take() {
                Some(description) if !description.is_empty() => format!("{description}\n\n{note}"),
                _ => note,
            });
        }
    }
}

/// What the documentation of an operation with `security` says about API
/// tokens; nothing when it needs nobody signed in.
fn access_note(security: &Value) -> Option<String> {
    let alternatives = security.as_array()?;
    if alternatives
        .iter()
        .any(|alternative| alternative.as_object().is_some_and(serde_json::Map::is_empty))
    {
        return None;
    }
    Some(match requirement_of_security(security) {
        Requirement::SessionOnly => {
            "**API token:** refused, web front end only (403 `session_required`).".to_owned()
        }
        Requirement::Scopes(scopes) if scopes.is_empty() => "**API token:** any scope.".to_owned(),
        Requirement::Scopes(scopes) => {
            let codes: Vec<String> = scopes.iter().map(|s| format!("`{}`", s.as_str())).collect();
            let plural = if codes.len() > 1 { "s" } else { "" };
            format!("**API token:** scope{plural} {}.", codes.join(" and "))
        }
    })
}

/// The catalog of scopes, in Markdown, for the description of the `bearer`
/// scheme.
pub fn catalog() -> String {
    let lines: Vec<String> = Scope::ALL
        .into_iter()
        .map(|scope| format!("- `{}`: {}", scope.as_str(), covers(scope)))
        .collect();
    lines.join("\n")
}

/// What `scope` opens to a token, in the documentation.
fn covers(scope: Scope) -> String {
    let reads = match scope {
        Scope::TicketsRead | Scope::TicketsWrite => {
            "tickets, comments, attachments, links, history, search, saved filters, boards, sprints, \
             versions, exports"
        }
        Scope::ProjectsRead | Scope::ProjectsWrite => "portfolios, programs, projects and their aggregates",
        Scope::WorkloadRead | Scope::WorkloadWrite => {
            "resources, teams, calendars, capacities, absences, assignments, load, recurring series, \
             the Gantt chart"
        }
        Scope::TimeRead | Scope::TimeWrite => "time entries",
        Scope::DashboardsRead | Scope::DashboardsWrite => "dashboards and their gadgets",
        Scope::NotificationsRead | Scope::NotificationsWrite => {
            "notifications, their preferences, watched tickets"
        }
        Scope::Admin => {
            return "administers the tenant: members, groups, roles, access grants, project \
                    configurations, portals, authentication policy. Tenant and configuration admins \
                    only."
                .to_owned();
        }
    };
    match scope.implied() {
        Some(read) => format!("reads and changes {reads}; gives `{}`.", read.as_str()),
        None => format!("reads {reads}."),
    }
}

/// The requirement an operation of the contract declares: the scopes of its
/// `bearer` alternative; none (or a scope outside the catalog): session only.
fn requirement_of(operation: &Value) -> Requirement {
    requirement_of_security(operation.get("security").unwrap_or(&Value::Null))
}

/// The requirement of an operation's `security`.
fn requirement_of_security(security: &Value) -> Requirement {
    let Some(alternatives) = security.as_array() else {
        return Requirement::SessionOnly;
    };
    let Some(codes) = alternatives
        .iter()
        .find_map(|alternative| alternative.get(BEARER_SCHEME))
        .and_then(Value::as_array)
    else {
        return Requirement::SessionOnly;
    };
    let scopes: Option<Vec<Scope>> = codes
        .iter()
        .map(|code| code.as_str().and_then(Scope::parse))
        .collect();
    scopes.map_or(Requirement::SessionOnly, Requirement::Scopes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_bearer_alternative_gives_the_scopes() {
        let op = json!({"security": [{"session": []}, {"bearer": ["tickets:write"]}]});
        assert_eq!(
            requirement_of(&op),
            Requirement::Scopes(vec![Scope::TicketsWrite])
        );
        let any = json!({"security": [{"session": []}, {"bearer": []}]});
        assert_eq!(requirement_of(&any), Requirement::Scopes(vec![]));
    }

    #[test]
    fn without_a_bearer_alternative_tokens_are_refused() {
        for op in [
            json!({}),
            json!({"security": [{"session": []}]}),
            json!({"security": [{}]}),
            json!({"security": [{"session": []}, {"bearer": ["tickets:delete"]}]}),
        ] {
            assert_eq!(requirement_of(&op), Requirement::SessionOnly, "{op}");
        }
    }

    #[test]
    fn the_documentation_says_what_a_token_needs() {
        let note = |security: Value| access_note(&security);
        assert_eq!(
            note(json!([{"session": []}, {"bearer": ["tickets:write"]}])).as_deref(),
            Some("**API token:** scope `tickets:write`.")
        );
        assert_eq!(
            note(json!([{"session": []}, {"bearer": ["tickets:read", "workload:read"]}])).as_deref(),
            Some("**API token:** scopes `tickets:read` and `workload:read`.")
        );
        assert_eq!(
            note(json!([{"session": []}, {"bearer": []}])).as_deref(),
            Some("**API token:** any scope.")
        );
        assert_eq!(
            note(json!([{"session": []}])).as_deref(),
            Some("**API token:** refused, web front end only (403 `session_required`).")
        );
        // Nobody signed in (sign-in, the portal's anonymous requests).
        assert_eq!(note(json!([{}])), None);
        assert_eq!(note(json!([{}, {"session": []}])), None);
    }

    #[test]
    fn every_documented_operation_carries_its_note() {
        let contract = serde_json::to_value(crate::openapi::contract()).unwrap();
        let op = |path: &str, method: &str| {
            contract["paths"][path][method]["description"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        assert!(
            op("/api/v1/projects/{key}/issues", "post").ends_with("**API token:** scope `tickets:write`.")
        );
        assert!(op("/api/v1/me/password", "post").ends_with("(403 `session_required`)."));
        assert!(op("/api/v1/me", "get").ends_with("**API token:** any scope."));
        assert!(!op("/api/v1/auth/sign-in", "post").contains("**API token:**"));
    }

    #[test]
    fn the_catalog_lists_every_scope_and_what_it_gives() {
        let catalog = catalog();
        for scope in Scope::ALL {
            assert!(
                catalog.contains(&format!("- `{}`: ", scope.as_str())),
                "{scope:?}"
            );
        }
        assert!(catalog.contains("- `time:write`: reads and changes time entries; gives `time:read`."));
        assert!(catalog.contains("- `time:read`: reads time entries."));
    }

    #[test]
    fn the_table_covers_the_whole_contract_and_refuses_the_unknown() {
        let table = ScopeTable::from_contract(&crate::openapi::contract());
        assert!(table.operations().len() > 300);
        assert_eq!(
            table.requirement(&Method::POST, "/api/v1/projects/{key}/issues"),
            Requirement::Scopes(vec![Scope::TicketsWrite])
        );
        assert_eq!(
            table.requirement(&Method::GET, "/api/v1/issues/{idOrKey}"),
            Requirement::Scopes(vec![Scope::TicketsRead])
        );
        assert_eq!(
            table.requirement(&Method::POST, "/api/v1/me/password"),
            Requirement::SessionOnly
        );
        assert_eq!(
            table.requirement(&Method::GET, "/api/v1/nowhere"),
            Requirement::SessionOnly
        );
    }
}
