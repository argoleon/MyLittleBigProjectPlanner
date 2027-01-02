//! OpenAPI contract and interactive documentation (specification §15).
//!
//! The contract is generated from the code: each handler carries a
//! `#[utoipa::path]` annotation and is registered through
//! `utoipa_axum::routes!` (see `routes.rs`). It is served at
//! [`CONTRACT_PATH`], browsable at [`DOCS_PATH`], and exported to
//! `backend/openapi.json` by `just openapi`; the Angular client is generated
//! from that file.
//!
//! The documentation page is Swagger UI, embedded in the binary: it loads no
//! third-party resource, and its Content-Security-Policy forbids it.

use axum::Router;
use axum::http::{HeaderValue, header};
use tower_http::set_header::SetResponseHeaderLayer;
use utoipa::openapi::OpenApi as Contract;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_swagger_ui::{Config, SwaggerUi};

use crate::problem::{ErrorCode, ProblemBody};
use crate::tenant::AppState;
use crate::{auth, configs, me, members, mfa, nodes, platform, reference_items, sso};

/// URL of the contract.
pub const CONTRACT_PATH: &str = "/api/v1/openapi.json";

/// URL of the interactive documentation.
pub const DOCS_PATH: &str = "/api/v1/docs";

/// Only same-origin resources; inline styles are needed by Swagger UI.
const DOCS_CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
                        script-src 'self'; connect-src 'self'; font-src 'self'; object-src 'none'; \
                        base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Header and components shared by the whole contract. Paths are added by
/// the router.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "My Little Big Project Planner API",
        description = "REST API of My Little Big Project Planner. The web interface uses this same API.\n\n\
                       **Conventions**\n\n\
                       - Errors are RFC 9457 Problem Details (`application/problem+json`) with a stable \
                       `code`, listed in the `ErrorCode` schema.\n\
                       - Updates and deletions require `If-Match` with the resource's `ETag` \
                       (428 without it, 412 when the resource changed).\n\
                       - Creations accept an `Idempotency-Key` header: replaying the request does not \
                       create a duplicate.\n\
                       - Lists are paginated with an opaque cursor (`limit`, `cursor`, `nextCursor`).\n\
                       - `?fields=` selects the returned fields.\n\
                       - Translated labels follow `Accept-Language`, then the tenant's default language.\n\n\
                       **Authentication**\n\n\
                       Endpoints need a session or an API token unless stated otherwise.\n\n\
                       - **Session** (the web front end): sign in with `POST /api/v1/auth/sign-in`, \
                       which sets the `mlbpp_session` cookie. Every state-changing request (POST, PUT, \
                       PATCH, DELETE) must also send the session's CSRF token in the `X-CSRF-Token` \
                       header (403 `csrf.invalid` otherwise); it is in the `mlbpp_csrf` cookie and in \
                       `GET /api/v1/auth/session`. Scopes never restrict a session.\n\
                       - **Personal API token** (scripts, integrations): created in My account, sent as \
                       `Authorization: Bearer <value>`, on the host of its tenant only, without CSRF \
                       token. It acts with its owner's permissions, narrowed to its scopes: each \
                       operation lists the scopes it needs under `bearer` and at the end of its description \
                       (none listed: any token). A \
                       write scope also gives the read scope of its family. Invalid, expired or revoked: \
                       401 `token.invalid`; a scope missing: 403 `insufficient_scope`; an operation \
                       without `bearer` is for the web front end only: 403 `session_required`.\n\n\
                       **Rate limits**\n\n\
                       Requests are counted per minute (sliding window), on every instance together: \
                       each API token or OAuth application, and all the tokens of a tenant together \
                       (its quota); each person's web sessions; requests without a valid credential, \
                       per address. Counted answers carry `RateLimit-Limit`, `RateLimit-Remaining` \
                       and `RateLimit-Reset` (seconds); beyond a limit: 429 `too_many_requests` with \
                       `Retry-After`. `GET /api/v1/tenant/quotas` gives the limits in force.",
        license(name = "AGPL-3.0-only", identifier = "AGPL-3.0-only"),
    ),
    components(schemas(ErrorCode, ProblemBody)),
    modifiers(&SecuritySchemes),
    security(("session" = [])),
    tags(
        (name = "system", description = "Technical endpoints"),
        (name = auth::TAG, description = "Sign-in, sessions and password reset"),
        (name = me::TAG, description = "The signed-in account and its tenants"),
        (name = members::TAG, description = "Members, invitations and groups of the tenant, for its admins"),
        (name = mfa::TAG, description = "Two-step verification of the signed-in member"),
        (name = nodes::TAG, description = "Portfolios, programs and projects of the hierarchy"),
        (name = crate::issues::TAG, description = "Tickets: creation, reading, the tickets of the signed-in member"),
        (name = crate::search::TAG, description = "Search of tickets with the query language"),
        (name = crate::gantt::TAG, description = "The Gantt chart: tickets of a query by project, with their dependencies"),
        (name = crate::portals::TAG, description = "Request portals: their administration, and access for requesters"),
        (name = crate::bulk_actions::TAG, description = "Several tickets of a search result changed at once"),
        (name = crate::list_exports::TAG, description = "Exports of list views, as CSV or Excel files"),
        (name = crate::dashboards::TAG, description = "Dashboards of the signed-in member and their gadgets"),
        (name = crate::boards::TAG, description = "Kanban and Scrum boards: columns mapped to statuses, cards moved through the workflow"),
        (name = crate::sprints::TAG, description = "Sprints and the backlog of Scrum boards, and the manual rank of boards"),
        (name = crate::versions::TAG, description = "Versions and releases of projects, their release notes, and the versions tickets are delivered in"),
        (name = crate::recurring_series::TAG, description = "Recurring tasks: series of a project, their recurrence and occurrences"),
        (name = crate::resources::TAG, description = "Resources: persons, linked to a member or not, and generic roles that work is planned on; teams grouping them"),
        (name = configs::TAG, description = "Project configurations: types, fields, workflows, screens and notifications shared by projects"),
        (name = sso::TAG, description = "Authentication policy and OIDC providers of the tenant, for its admins"),
        (name = crate::oauth_consent::TAG, description = "OAuth 2.1: the consent page, the applications a member \
                                                          authorized, the clients registered by admins. The protocol \
                                                          endpoints are described by \
                                                          `/.well-known/oauth-authorization-server`"),
        (name = crate::api_quota::TAG, description = "Quotas of the tenant: rate limits of the API and storage, for its admins"),
        (name = crate::themes::TAG, description = "Themes of the application shared by the members of the tenant, and its default"),
        (name = crate::tenant_exports::TAG, description = "Exports of the whole tenant, for its admins"),
        (name = crate::external_sources::TAG, description = "Sources that feed list fields from another system"),
        (name = crate::imports::TAG, description = "Imports of projects from another tool, for the tenant admins"),
        (name = platform::TAG, description = "Platform administration, for the platform super admin"),
        (name = reference_items::TAG, description = "Reference resource showing every API convention; \
                                                     new endpoints copy it"),
    )
)]
struct ApiDoc;

/// The `session` cookie scheme required by default, and the `bearer`
/// scheme of API tokens (`crate::scopes`).
struct SecuritySchemes;

impl Modify for SecuritySchemes {
    fn modify(&self, contract: &mut Contract) {
        let components = contract.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::with_description(
                auth::SESSION_COOKIE,
                "Session cookie set by `POST /api/v1/auth/sign-in`. State-changing requests also \
                 need the `X-CSRF-Token` header.",
            ))),
        );
        let mut bearer = Http::new(HttpAuthScheme::Bearer);
        bearer.description = Some(format!(
            "Personal API token (`mlbpp_pat_…`), created in My account. The scopes an operation \
             lists are those the token needs, and its description repeats them. A token acts with \
             its owner's permissions, narrowed to its scopes. Members with an external account \
             (the request portal only) get no scope.\n\n**Scopes**\n\n{}",
            crate::scopes::catalog()
        ));
        components.add_security_scheme(crate::scopes::BEARER_SCHEME, SecurityScheme::Http(bearer));
    }
}

/// The contract before paths are added.
pub(crate) fn base() -> Contract {
    ApiDoc::openapi()
}

/// The complete contract, as served and exported.
pub fn contract() -> Contract {
    let mut contract = crate::routes::documented_routes().split_for_parts().1;
    crate::scopes::document_access(&mut contract);
    crate::fields::document_selection(&mut contract);
    contract
}

/// The contract as pretty-printed JSON, ending with a newline (the format of
/// the exported file).
pub fn contract_json() -> Result<String, serde_json::Error> {
    let mut json = contract().to_pretty_json()?;
    json.push('\n');
    Ok(json)
}

/// Routes serving the contract and the documentation page.
pub(crate) fn docs(contract: Contract) -> Router<AppState> {
    let config = Config::default()
        // The default validator is a third-party service.
        .validator_url("none")
        .try_it_out_enabled(true)
        .display_operation_id(true);
    let swagger: Router<AppState> = SwaggerUi::new(DOCS_PATH)
        .url(CONTRACT_PATH, contract)
        .config(config)
        .into();
    swagger.layer(SetResponseHeaderLayer::overriding(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(DOCS_CSP),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const OPENAPI_31_SCHEMA: &str = include_str!("../tests/fixtures/openapi-3.1-schema.json");
    const COMMITTED_CONTRACT: &str = include_str!("../../../openapi.json");

    fn contract_value() -> Value {
        serde_json::from_str(&contract_json().unwrap()).unwrap()
    }

    #[test]
    fn contract_is_a_valid_openapi_3_1_document() {
        let schema: Value = serde_json::from_str(OPENAPI_31_SCHEMA).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let contract = contract_value();
        let errors: Vec<String> = validator
            .iter_errors(&contract)
            .map(|e| format!("{} at {}", e, e.instance_path()))
            .collect();
        assert!(
            errors.is_empty(),
            "invalid OpenAPI document:\n{}",
            errors.join("\n")
        );
        assert_eq!(contract["openapi"], "3.1.0");
        // The validator does reject broken documents.
        assert!(!validator.is_valid(&serde_json::json!({"openapi": "3.1.0", "paths": {}})));
        assert!(!validator.is_valid(&serde_json::json!({
            "openapi": "3.1.0",
            "info": {"title": "t", "version": "1"},
            "paths": {"/x": {"get": {"responses": {"200": {}}}}}
        })));
    }

    #[test]
    fn every_component_schema_is_a_valid_json_schema() {
        let contract = contract_value();
        let schemas = contract["components"]["schemas"].as_object().unwrap();
        for (name, schema) in schemas {
            assert!(
                jsonschema::meta::is_valid(schema),
                "{name} is not a valid JSON Schema"
            );
        }
    }

    #[test]
    fn error_code_schema_lists_the_whole_catalog() {
        let contract = contract_value();
        let schema = &contract["components"]["schemas"]["ErrorCode"];
        let listed: Vec<&str> = schema["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let catalog: Vec<&str> = ErrorCode::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(listed, catalog);
        let description = schema["description"].as_str().unwrap();
        assert!(description.contains("| `reference_item.code_taken` | 409 |"));
    }

    #[test]
    fn every_error_response_is_a_problem() {
        let contract = contract_value();
        for (path, item) in contract["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                for (status, response) in operation["responses"].as_object().unwrap() {
                    if !status.starts_with('4') && !status.starts_with('5') {
                        continue;
                    }
                    assert_eq!(
                        response["content"]["application/problem+json"]["schema"]["$ref"],
                        "#/components/schemas/Problem",
                        "{method} {path} {status}"
                    );
                }
            }
        }
    }

    /// Every `$ref` under `value`.
    fn references(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    match (key.as_str(), child) {
                        ("$ref", serde_json::Value::String(target)) => found.push(target.clone()),
                        _ => references(child, found),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|item| references(item, found)),
            _ => {}
        }
    }

    #[test]
    fn every_reference_names_a_schema_of_the_contract() {
        // A schema only used by query parameters is not registered by
        // itself: the client generator then fails on the dangling reference.
        let contract = contract_value();
        let mut found = Vec::new();
        references(&contract, &mut found);
        assert!(!found.is_empty());
        for target in found {
            let name = target
                .strip_prefix("#/components/schemas/")
                .unwrap_or_else(|| panic!("unexpected reference {target}"));
            assert!(
                contract["components"]["schemas"][name].is_object(),
                "{target} is not in the contract"
            );
        }
    }

    /// L15-US01/US02: every operation says what calls it (a scope, any
    /// token, the web front end only, or nobody signed in), in its own
    /// `security`, never by falling back to the contract's default.
    #[test]
    fn every_operation_declares_its_security() {
        let contract = contract_value();
        let known: Vec<&str> = domain::api_tokens::Scope::ALL
            .iter()
            .map(|s| s.as_str())
            .collect();
        let mut undeclared = Vec::new();
        for (path, item) in contract["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                let Some(alternatives) = operation["security"].as_array() else {
                    undeclared.push(format!("{method} {path}"));
                    continue;
                };
                assert!(!alternatives.is_empty(), "{method} {path}: empty security");
                for alternative in alternatives {
                    for (scheme, scopes) in alternative.as_object().unwrap() {
                        assert!(
                            scheme == crate::scopes::SESSION_SCHEME || scheme == crate::scopes::BEARER_SCHEME,
                            "{method} {path}: unknown scheme {scheme}"
                        );
                        for scope in scopes.as_array().unwrap() {
                            let scope = scope.as_str().unwrap();
                            assert!(
                                scheme == crate::scopes::BEARER_SCHEME && known.contains(&scope),
                                "{method} {path}: unknown scope {scope} for {scheme}"
                            );
                        }
                    }
                }
                let has_bearer = alternatives
                    .iter()
                    .any(|a| a.get(crate::scopes::BEARER_SCHEME).is_some());
                let has_session = alternatives
                    .iter()
                    .any(|a| a.get(crate::scopes::SESSION_SCHEME).is_some());
                assert!(
                    !has_bearer || has_session,
                    "{method} {path}: a token operation is also open to the web front end"
                );
            }
        }
        assert!(
            undeclared.is_empty(),
            "operations without security:\n{}",
            undeclared.join("\n")
        );
        let schemes = &contract["components"]["securitySchemes"];
        assert_eq!(schemes["bearer"]["type"], "http");
        assert_eq!(schemes["bearer"]["scheme"], "bearer");
    }

    /// Account security and the tokens themselves are never open to a token.
    #[test]
    fn account_security_is_for_the_web_front_end_only() {
        let table = crate::scopes::ScopeTable::from_contract(&contract());
        for (method, path) in [
            ("POST", "/api/v1/me/password"),
            ("GET", "/api/v1/me/sessions"),
            ("POST", "/api/v1/me/erasure"),
            ("POST", "/api/v1/me/switch"),
            ("GET", "/api/v1/me/api-tokens"),
            ("POST", "/api/v1/me/api-tokens"),
            ("DELETE", "/api/v1/me/api-tokens/{id}"),
            ("POST", "/api/v1/account/mfa/disable"),
            ("POST", "/api/v1/auth/sign-out"),
            ("GET", "/api/v1/platform/tenants"),
            ("POST", "/api/v1/platform/tenants/{id}/exports"),
            ("POST", "/api/v1/platform/tenants/{id}/first-admin"),
            ("POST", "/api/v1/tenant/exports"),
            ("GET", "/api/v1/tenant/exports/{id}/file"),
            ("POST", "/api/v1/tenant/members/{accountId}/erasure"),
        ] {
            let method = axum::http::Method::from_bytes(method.as_bytes()).unwrap();
            assert_eq!(
                table.requirement(&method, path),
                domain::api_tokens::Requirement::SessionOnly,
                "{method} {path}"
            );
        }
    }

    #[test]
    fn every_operation_has_an_id_a_tag_and_a_summary() {
        let contract = contract_value();
        let mut ids = std::collections::HashSet::new();
        for (path, item) in contract["paths"].as_object().unwrap() {
            assert!(path.starts_with("/api/v1/"), "{path}");
            for (method, operation) in item.as_object().unwrap() {
                let id = operation["operationId"].as_str().unwrap_or_default();
                assert!(!id.is_empty(), "{method} {path} has no operationId");
                assert!(ids.insert(id.to_owned()), "duplicate operationId {id}");
                assert!(operation["tags"].as_array().is_some_and(|t| t.len() == 1), "{id}");
                assert!(operation["summary"].is_string(), "{id}");
            }
        }
    }

    #[test]
    fn writes_require_if_match_and_creations_accept_idempotency_keys() {
        let contract = contract_value();
        let header = |path: &str, method: &str, name: &str| -> Option<bool> {
            contract["paths"][path][method]["parameters"]
                .as_array()?
                .iter()
                .find(|p| p["in"] == "header" && p["name"] == name)
                .map(|p| p["required"] == true)
        };
        let item = "/api/v1/reference-items/{id}";
        assert_eq!(header(item, "put", "If-Match"), Some(true));
        assert_eq!(header(item, "delete", "If-Match"), Some(true));
        assert_eq!(
            header("/api/v1/reference-items", "post", "Idempotency-Key"),
            Some(false)
        );
    }

    // L15-US07: the conventions of specification §15, checked on every
    // operation of the contract. An operation outside one is listed below
    // with why; a new operation follows the conventions or joins a list
    // (reviewed with it).

    const PER_PARENT: &str = "the few of one parent (a ticket, a node, a board, a configuration, a portal)";
    const PER_USER: &str = "those of the signed-in member, bounded";
    const PER_TENANT: &str = "a small set of the tenant (settings, registered integrations)";
    const DATE_RANGE: &str = "bounded by its required `from` and `to`";
    const PICKER: &str = "a picker: the first `limit` matches of `search`";
    const COMPUTED: &str = "a computed view, not a collection";

    /// Lists without cursor pagination.
    const UNPAGINATED_LISTS: &[(&str, &str)] = &[
        ("/api/v1/auth/providers", PER_TENANT),
        ("/api/v1/boards", PER_PARENT),
        ("/api/v1/boards/statuses", PER_PARENT),
        ("/api/v1/boards/{id}/sprints", PER_PARENT),
        (
            "/api/v1/bulk-actions/{id}",
            "a bulk action, with the tickets it was given (`?outcome=` filters them)",
        ),
        ("/api/v1/calendars", PER_TENANT),
        ("/api/v1/dashboards", PER_USER),
        ("/api/v1/dashboards/share-candidates", PICKER),
        ("/api/v1/exports", PER_USER),
        ("/api/v1/external-sources", PER_TENANT),
        ("/api/v1/external-sources/{id}/values", PICKER),
        ("/api/v1/hierarchy", COMPUTED),
        ("/api/v1/import-connections", PER_TENANT),
        (
            "/api/v1/import-connections/{id}/projects",
            "what the source lists, asked live",
        ),
        ("/api/v1/imports", "the last 100 imports of the tenant"),
        ("/api/v1/issues", PICKER),
        ("/api/v1/issues/{idOrKey}/assignments", PER_PARENT),
        ("/api/v1/issues/{idOrKey}/attachments", PER_PARENT),
        ("/api/v1/issues/{idOrKey}/comments", PER_PARENT),
        ("/api/v1/issues/{idOrKey}/transitions", PER_PARENT),
        ("/api/v1/me/api-tokens", PER_USER),
        ("/api/v1/me/memberships", PER_USER),
        ("/api/v1/me/oauth-grants", PER_USER),
        ("/api/v1/me/sessions", PER_USER),
        ("/api/v1/me/themes", PER_USER),
        ("/api/v1/nodes/{id}/access", PER_PARENT),
        ("/api/v1/nodes/{id}/children", PER_PARENT),
        ("/api/v1/nodes/{id}/grant-candidates", PICKER),
        ("/api/v1/nodes/{id}/grantable-roles", PER_TENANT),
        ("/api/v1/nodes/{id}/my-permissions", COMPUTED),
        ("/api/v1/nodes/{id}/parent-candidates", PICKER),
        ("/api/v1/nodes/{id}/parents", PER_PARENT),
        ("/api/v1/nodes/{id}/recurring-series", PER_PARENT),
        ("/api/v1/nodes/{id}/versions", PER_PARENT),
        ("/api/v1/portal/{slug}/fields/{fieldId}/values", PICKER),
        ("/api/v1/portal/{slug}/request-types", PER_PARENT),
        ("/api/v1/portals", PER_TENANT),
        ("/api/v1/portals/{id}/email-templates", PER_PARENT),
        ("/api/v1/portals/{id}/request-types", PER_PARENT),
        ("/api/v1/portals/{id}/status-labels", PER_PARENT),
        ("/api/v1/project-configs/transition-candidates", PICKER),
        ("/api/v1/project-configs/transition-roles", PER_TENANT),
        ("/api/v1/project-configs/{id}/automations", PER_PARENT),
        ("/api/v1/project-configs/{id}/fields", PER_PARENT),
        ("/api/v1/project-configs/{id}/issue-types", PER_PARENT),
        ("/api/v1/project-configs/{id}/notification-rules", PER_PARENT),
        ("/api/v1/project-configs/{id}/projects", PER_PARENT),
        ("/api/v1/project-configs/{id}/screens", PER_PARENT),
        ("/api/v1/project-configs/{id}/workflows", PER_PARENT),
        ("/api/v1/projects/{key}/fields/{fieldId}/values", PICKER),
        ("/api/v1/projects/{key}/people", PICKER),
        (
            "/api/v1/recurring-series/{id}/occurrences",
            "the next or last `limit` occurrences of a series",
        ),
        ("/api/v1/resources/linkable-accounts", PICKER),
        ("/api/v1/resources/{id}/absences", DATE_RANGE),
        ("/api/v1/resources/{id}/capacity-patterns", PER_PARENT),
        ("/api/v1/resources/{id}/days", DATE_RANGE),
        ("/api/v1/resources/{id}/exceptions", DATE_RANGE),
        ("/api/v1/resources/{id}/recurring-series", PER_PARENT),
        ("/api/v1/saved-filters", PER_USER),
        ("/api/v1/saved-filters/share-groups", PICKER),
        ("/api/v1/sprints/{id}/scope", PER_PARENT),
        ("/api/v1/teams", PER_TENANT),
        ("/api/v1/themes", PER_TENANT),
        ("/api/v1/platform/tenants/{id}/exports", PER_TENANT),
        ("/api/v1/tenant/exports", PER_TENANT),
        ("/api/v1/tenant/oauth-clients", PER_TENANT),
        ("/api/v1/tenant/oidc-providers", PER_TENANT),
        ("/api/v1/tenant/service-accounts", PER_TENANT),
        ("/api/v1/tenant/service-accounts/{id}/tokens", PER_PARENT),
        ("/api/v1/workload/availability", COMPUTED),
        ("/api/v1/workload/cell", COMPUTED),
    ];

    const TOGGLE: &str = "a relation set or removed: idempotent, no version";
    const REVOCATION: &str = "a revocation: idempotent, nothing to lose";
    const WHOLE_VALUE: &str = "a setting or an order replaced as a whole, without a version of its own";
    const IMMUTABLE: &str = "a resource never edited, so without a version";

    /// Updates and deletions without `If-Match`.
    const UNVERSIONED_WRITES: &[(&str, &str)] = &[
        (
            "DELETE /api/v1/issues/{idOrKey}/attachments/{attachmentId}",
            IMMUTABLE,
        ),
        (
            "PATCH /api/v1/issues/{idOrKey}/attachments/{attachmentId}",
            "an attachment's visibility, its only changeable value, set as a whole",
        ),
        ("DELETE /api/v1/issues/{idOrKey}/links/{linkId}", IMMUTABLE),
        (
            "PATCH /api/v1/issues/{idOrKey}/links/{linkId}",
            "a link's lag, its only changeable value, set as a whole",
        ),
        (
            "PUT /api/v1/external-sources/{id}/file",
            "the values of a CSV source, replaced as a whole by its file",
        ),
        ("DELETE /api/v1/issues/{idOrKey}/watch", TOGGLE),
        ("PUT /api/v1/issues/{idOrKey}/watch", TOGGLE),
        ("PUT /api/v1/issues/{idOrKey}/fix-versions", WHOLE_VALUE),
        ("PUT /api/v1/issues/{idOrKey}/remaining", WHOLE_VALUE),
        ("DELETE /api/v1/me/api-tokens/{id}", REVOCATION),
        ("DELETE /api/v1/me/oauth-grants/{id}", REVOCATION),
        ("DELETE /api/v1/me/sessions/{id}", REVOCATION),
        ("DELETE /api/v1/tenant/oauth-clients/{id}", REVOCATION),
        (
            "DELETE /api/v1/tenant/service-accounts/{id}/tokens/{tokenId}",
            REVOCATION,
        ),
        ("DELETE /api/v1/nodes/{id}/grants/{grantId}", REVOCATION),
        ("DELETE /api/v1/nodes/{id}/parents/{parentId}", TOGGLE),
        ("PUT /api/v1/nodes/{id}/parents/{parentId}", TOGGLE),
        ("DELETE /api/v1/teams/{id}/members/{resourceId}", TOGGLE),
        ("PUT /api/v1/teams/{id}/members/{resourceId}", TOGGLE),
        ("DELETE /api/v1/tenant/groups/{id}/members/{accountId}", TOGGLE),
        ("PUT /api/v1/tenant/groups/{id}/members/{accountId}", TOGGLE),
        (
            "DELETE /api/v1/portals/{id}/email-templates/{notice}",
            WHOLE_VALUE,
        ),
        ("PUT /api/v1/portals/{id}/email-templates/{notice}", WHOLE_VALUE),
        ("PUT /api/v1/portals/{id}/request-types/order", WHOLE_VALUE),
        ("PUT /api/v1/portals/{id}/status-labels", WHOLE_VALUE),
        (
            "PUT /api/v1/project-configs/{id}/automations/{automationId}/switch",
            WHOLE_VALUE,
        ),
        ("PUT /api/v1/project-configs/{id}/issue-types/order", WHOLE_VALUE),
        ("PUT /api/v1/nodes/{id}/configuration", WHOLE_VALUE),
        ("PUT /api/v1/dashboards/last-viewed", WHOLE_VALUE),
        ("PUT /api/v1/dashboards/home", WHOLE_VALUE),
        ("PUT /api/v1/me/notification-preferences", WHOLE_VALUE),
        ("PUT /api/v1/me/preferences", WHOLE_VALUE),
        ("PUT /api/v1/me/theme-choice", WHOLE_VALUE),
        ("PUT /api/v1/theme-default", WHOLE_VALUE),
    ];

    const UNIQUE: &str = "unique by nature: a replay answers 409 and creates nothing";
    const SECRET: &str = "answers a secret shown once, never kept for a replay";
    const UPLOAD: &str = "an upload slot with a short-lived URL; unconfirmed uploads are discarded";
    const GUARDED: &str = "changes its parent, guarded by the parent's `If-Match`";

    /// Creations (`201`) without `Idempotency-Key`.
    const UNKEYED_CREATIONS: &[(&str, &str)] = &[
        ("/api/v1/dashboards/{id}/gadgets", GUARDED),
        ("/api/v1/dashboards/{id}/shares", GUARDED),
        (
            "/api/v1/exports",
            "writes a file of a query: a replay writes it again, nothing is duplicated",
        ),
        ("/api/v1/issues/{idOrKey}/attachments", UPLOAD),
        ("/api/v1/issues/{idOrKey}/links", UNIQUE),
        ("/api/v1/me/api-tokens", SECRET),
        ("/api/v1/nodes/{id}/grants", UNIQUE),
        ("/api/v1/nodes/{id}/versions", UNIQUE),
        ("/api/v1/portals/{id}/invitations", UNIQUE),
        ("/api/v1/portals/{id}/logos", UPLOAD),
        (
            "/api/v1/portal/{slug}/anonymous-requests",
            "anonymous: each needs a fresh captcha proof",
        ),
        ("/api/v1/portal/{slug}/requests/{key}/attachments", UPLOAD),
        (
            "/api/v1/portal/{slug}/tracking/comments",
            "anonymous: through a tracking link, limited per address",
        ),
        ("/api/v1/tenant/oauth-clients", SECRET),
        ("/api/v1/tenant/oidc-providers", UNIQUE),
        ("/api/v1/tenant/service-accounts/{id}/tokens", SECRET),
    ];

    /// The schema of `schema`, its `$ref` followed.
    fn resolved<'a>(contract: &'a Value, schema: &'a Value) -> &'a Value {
        match schema["$ref"]
            .as_str()
            .and_then(|r| r.strip_prefix("#/components/schemas/"))
        {
            Some(name) => &contract["components"]["schemas"][name],
            None => schema,
        }
    }

    fn has_parameter(operation: &Value, place: &str, name: &str, required: bool) -> bool {
        operation["parameters"].as_array().is_some_and(|ps| {
            ps.iter()
                .any(|p| p["in"] == place && p["name"] == name && (!required || p["required"] == true))
        })
    }

    /// The operations outside a convention, as `(rule, operation)`.
    fn outside_conventions(contract: &Value) -> Vec<(&'static str, String)> {
        let mut found = Vec::new();
        for (path, item) in contract["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                let upper = method.to_ascii_uppercase();
                match method.as_str() {
                    "get" => {
                        let Some(schema) = operation["responses"]["200"]["content"]["application/json"]
                            .get("schema")
                            .map(|s| resolved(contract, s))
                        else {
                            continue;
                        };
                        let items = resolved(contract, &schema["properties"]["items"]);
                        let is_list = schema["type"] == "array" || items["type"] == "array";
                        if is_list && !has_parameter(operation, "query", "cursor", false) {
                            found.push(("list", path.clone()));
                        }
                        let has_properties = |s: &Value| {
                            ["properties", "allOf", "oneOf"]
                                .iter()
                                .any(|k| s.get(k).is_some())
                        };
                        let selectable = if schema["type"] == "array" {
                            has_properties(resolved(contract, &schema["items"]))
                        } else {
                            has_properties(schema)
                        };
                        if selectable && !has_parameter(operation, "query", "fields", false) {
                            found.push(("fields", path.clone()));
                        }
                    }
                    "put" | "patch" | "delete" if !has_parameter(operation, "header", "If-Match", true) => {
                        found.push(("write", format!("{upper} {path}")));
                    }
                    "post"
                        if operation["responses"].get("201").is_some()
                            && !has_parameter(operation, "header", "Idempotency-Key", false) =>
                    {
                        found.push(("creation", path.clone()));
                    }
                    _ => {}
                }
            }
        }
        found
    }

    #[test]
    fn every_operation_follows_the_conventions_or_says_why_not() {
        let contract = contract_value();
        let found = outside_conventions(&contract);
        let exempt = |rule: &str, operation: &str| {
            let table = match rule {
                "list" => UNPAGINATED_LISTS,
                "write" => UNVERSIONED_WRITES,
                "creation" => UNKEYED_CREATIONS,
                _ => &[],
            };
            table.iter().any(|(listed, _)| *listed == operation)
        };
        let unexplained: Vec<String> = found
            .iter()
            .filter(|(rule, operation)| !exempt(rule, operation))
            .map(|(rule, operation)| format!("{rule}: {operation}"))
            .collect();
        assert!(
            unexplained.is_empty(),
            "operations outside the API conventions (follow them, or list them with why in openapi.rs):\n{}",
            unexplained.join("\n")
        );
        // The lists hold nothing stale: each entry is still outside its rule.
        for (rule, table) in [
            ("list", UNPAGINATED_LISTS),
            ("write", UNVERSIONED_WRITES),
            ("creation", UNKEYED_CREATIONS),
        ] {
            for (operation, reason) in table {
                assert!(!reason.is_empty());
                assert!(
                    found.iter().any(|(r, o)| *r == rule && o == operation),
                    "{operation} is listed as an exception to `{rule}` but follows it, or is gone"
                );
            }
        }
    }

    /// L15-US07: an integration finds an example of every body it may send.
    #[test]
    fn every_body_a_token_may_send_has_an_example() {
        let contract = contract_value();
        let mut missing = Vec::new();
        for (path, item) in contract["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                let for_tokens = operation["security"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|s| s.get(crate::scopes::BEARER_SCHEME).is_some()));
                let content = &operation["requestBody"]["content"]["application/json"];
                let Some(schema) = content.get("schema") else {
                    continue;
                };
                let schema = resolved(&contract, schema);
                let has_example = content.get("example").is_some()
                    || schema.get("example").is_some()
                    || schema.get("examples").is_some();
                if for_tokens && !has_example {
                    missing.push(format!("{} {path}", method.to_ascii_uppercase()));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "request bodies without an example:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn the_convention_check_sees_each_deviation() {
        let ok = |p: Value| serde_json::json!({"responses": {"200": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/Page"}}}}}, "parameters": p});
        let contract = serde_json::json!({
            "paths": {
                "/a": {
                    "get": ok(serde_json::json!([{"in": "query", "name": "cursor"}, {"in": "query", "name": "fields"}])),
                    "put": {"parameters": [{"in": "header", "name": "If-Match", "required": true}]},
                    "post": {"responses": {"201": {}}, "parameters": [{"in": "header", "name": "Idempotency-Key"}]},
                },
                "/b": {
                    "get": ok(serde_json::json!([])),
                    "delete": {"parameters": [{"in": "header", "name": "If-Match", "required": false}]},
                    "post": {"responses": {"201": {}}},
                },
                "/c": {"post": {"responses": {"200": {}}}},
            },
            "components": {"schemas": {"Page": {"type": "object", "properties": {"items": {"type": "array"}}}}},
        });
        let mut found = outside_conventions(&contract);
        found.sort();
        assert_eq!(
            found,
            vec![
                ("creation", "/b".to_owned()),
                ("fields", "/b".to_owned()),
                ("list", "/b".to_owned()),
                ("write", "DELETE /b".to_owned()),
            ]
        );
    }

    /// `backend/openapi.json` is the input of the Angular client generator:
    /// it must match the code.
    #[test]
    fn committed_contract_is_up_to_date() {
        assert!(
            COMMITTED_CONTRACT == contract_json().unwrap(),
            "backend/openapi.json is out of date: run `just generate-client` and commit the result"
        );
    }
}
