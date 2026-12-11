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

/// The requirement an operation of the contract declares: the scopes of its
/// `bearer` alternative; none (or a scope outside the catalog): session only.
fn requirement_of(operation: &Value) -> Requirement {
    let Some(alternatives) = operation.get("security").and_then(Value::as_array) else {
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
