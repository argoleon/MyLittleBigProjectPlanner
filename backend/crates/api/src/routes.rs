//! Route table. Every public route lives under `/api/v1`.
//! JSON field names are camelCase.
//!
//! Routes are declared with `utoipa_axum::routes!`, which registers each
//! handler and its `#[utoipa::path]` documentation together: a route cannot
//! be served without appearing in the OpenAPI contract. The only exceptions
//! are the health probes, meant for the platform, not for API clients.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use infra::uuid::Uuid;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::absences;
use crate::account;
use crate::anonymous_requests;
use crate::api_quota;
use crate::api_tokens;
use crate::assignments;
use crate::auth;
use crate::automations;
use crate::boards;
use crate::bulk_actions;
use crate::calendars;
use crate::capacity;
use crate::config_fields;
use crate::configs;
use crate::dashboards;
use crate::day_capacity;
use crate::events;
use crate::external_sources;
use crate::forced_overloads;
use crate::formulas;
use crate::gantt;
use crate::gdpr;
use crate::grants;
use crate::groups;
use crate::hierarchy;
use crate::imports;
use crate::invitations;
use crate::issue_attachments;
use crate::issue_changes;
use crate::issue_comments;
use crate::issue_history;
use crate::issue_links;
use crate::issue_reschedule;
use crate::issue_transitions;
use crate::issue_types;
use crate::issues;
use crate::list_exports;
use crate::me;
use crate::members;
use crate::mfa;
use crate::migrations;
use crate::nodes;
use crate::notification_rules;
use crate::notifications;
use crate::openapi;
use crate::platform;
use crate::portal_auth;
use crate::portal_emails;
use crate::portal_invitations;
use crate::portal_logos;
use crate::portal_quota;
use crate::portal_requests;
use crate::portals;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::project_options;
use crate::query_assist;
use crate::recurring_series;
use crate::reference_items;
use crate::remaining_work;
use crate::request_types;
use crate::resource_replacement;
use crate::resources;
use crate::roles;
use crate::saved_filters;
use crate::screens;
use crate::search;
use crate::service_accounts;
use crate::sprints;
use crate::sso;
use crate::teams;
use crate::tenant::{AppState, PublicTenantTx};
use crate::tenant_exports;
use crate::themes;
use crate::time_entries;
use crate::transition_rules;
use crate::versions;
use crate::workflows;
use crate::workload_aggregates;
use crate::workload_availability;
use crate::workload_conflicts;
use crate::workload_heatmap;

/// OpenAPI tag of the technical endpoints.
const SYSTEM_TAG: &str = "system";

pub fn router(state: AppState) -> Router {
    let (api, mut contract) = documented_routes().split_for_parts();
    // As `openapi::contract()` gives it: the documentation of scopes and
    // field selection added.
    crate::scopes::document_access(&mut contract);
    let fields = crate::fields::document_selection(&mut contract);
    // API tokens are checked against the scopes the contract declares.
    let state = state
        .with_scopes(crate::scopes::ScopeTable::from_contract(&contract))
        .with_fields(fields);
    api.merge(openapi::docs(contract))
        // OAuth 2.1 endpoints: standard protocols, outside the REST contract.
        .merge(crate::oauth::routes())
        .route(infra::health::LIVE_PATH, get(live))
        .route(infra::health::READY_PATH, get(ready))
        .fallback(|| async { Problem::new(ErrorCode::NotFound) })
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::fields::select,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            portal_quota::limit,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            api_quota::limit,
        ))
        .with_state(state)
}

/// `GET /health/live`: the process answers. Touches no database.
async fn live() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/json")],
        infra::health::LIVE_BODY,
    )
}

/// `GET /health/ready`: 200 when PostgreSQL and the shared services answer,
/// 503 otherwise, with the state of each one.
async fn ready(State(state): State<AppState>) -> impl IntoResponse {
    let report = infra::health::readiness(&state.dependencies).await;
    let status = StatusCode::from_u16(report.status_code()).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        report.to_json(),
    )
}

/// Every documented route, with the contract they make up.
pub(crate) fn documented_routes() -> OpenApiRouter<AppState> {
    // One function per area: a debug build gives every temporary of a
    // chain its own stack slot, and a single chain of every route grew
    // past the stack of test threads.
    let v1 = OpenApiRouter::new();
    let v1 = account_routes(v1);
    let v1 = hierarchy_routes(v1);
    let v1 = ticket_routes(v1);
    let v1 = planning_routes(v1);
    let v1 = portal_routes(v1);
    let v1 = dashboard_routes(v1);
    let v1 = security_routes(v1);
    OpenApiRouter::with_openapi(openapi::base()).nest("/api/v1", v1)
}

/// Accounts, sessions, members, groups and roles.
fn account_routes(v1: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    v1.routes(routes!(ping))
        .routes(routes!(about))
        .routes(routes!(current_tenant))
        .routes(routes!(auth::sign_in))
        .routes(routes!(auth::sign_out))
        .routes(routes!(auth::current_session))
        .routes(routes!(auth::request_password_reset))
        .routes(routes!(auth::confirm_password_reset))
        .routes(routes!(auth::verify_sign_in))
        .routes(routes!(me::arrive))
        .routes(routes!(me::me))
        .routes(routes!(me::credential))
        .routes(routes!(me::memberships))
        .routes(routes!(me::switch))
        .routes(routes!(account::update_preferences))
        .routes(routes!(themes::list_mine, themes::create_mine))
        .routes(routes!(themes::update_mine, themes::delete_mine))
        .routes(routes!(themes::choose))
        .routes(routes!(account::change_password))
        .routes(routes!(account::sessions))
        .routes(routes!(account::revoke_session))
        .routes(routes!(api_tokens::list, api_tokens::create))
        .routes(routes!(api_tokens::options))
        .routes(routes!(api_tokens::revoke))
        .routes(routes!(gdpr::create_export))
        .routes(routes!(gdpr::get_export))
        .routes(routes!(gdpr::download_export))
        .routes(routes!(gdpr::erase_me))
        .routes(routes!(gdpr::erase_member))
        .routes(routes!(gdpr::erase_account))
        .routes(routes!(members::list))
        .routes(routes!(members::read, members::update, members::remove))
        .routes(routes!(invitations::list, invitations::create))
        .routes(routes!(invitations::revoke))
        .routes(routes!(invitations::resend))
        .routes(routes!(invitations::preview))
        .routes(routes!(invitations::accept))
        .routes(routes!(groups::list, groups::create))
        .routes(routes!(groups::read, groups::update, groups::delete))
        .routes(routes!(groups::add_member, groups::remove_member))
        .routes(routes!(service_accounts::list, service_accounts::create))
        .routes(routes!(service_accounts::read, service_accounts::update))
        .routes(routes!(
            service_accounts::tokens,
            service_accounts::create_service_token
        ))
        .routes(routes!(service_accounts::token_options))
        .routes(routes!(service_accounts::revoke_service_token))
        .routes(routes!(roles::list, roles::create))
}

/// Portfolios, programs and projects, access grants and configurations.
fn hierarchy_routes(v1: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    v1.routes(routes!(nodes::list, nodes::create))
        .routes(routes!(nodes::read, nodes::update))
        .routes(routes!(nodes::set_confidentiality))
        .routes(routes!(nodes::set_archiving))
        .routes(routes!(nodes::parents))
        .routes(routes!(nodes::children))
        .routes(routes!(nodes::link_parent, nodes::unlink_parent))
        .routes(routes!(nodes::parent_candidates))
        .routes(routes!(hierarchy::browse))
        .routes(routes!(hierarchy::aggregate))
        .routes(routes!(grants::access))
        .routes(routes!(grants::grant))
        .routes(routes!(grants::revoke))
        .routes(routes!(grants::candidates))
        .routes(routes!(grants::grantable_roles))
        .routes(routes!(grants::my_permissions))
        .routes(routes!(roles::read, roles::update, roles::delete))
        .routes(routes!(configs::list, configs::create))
        .routes(routes!(configs::read, configs::rename, configs::delete))
        .routes(routes!(configs::projects))
        .routes(routes!(configs::duplicate))
        .routes(routes!(configs::open_draft, configs::discard_draft))
        .routes(routes!(configs::impact))
        .routes(routes!(configs::publish))
        .routes(routes!(configs::node_config, configs::set_node_config))
        .routes(routes!(issue_types::list, issue_types::create))
        .routes(routes!(issue_types::reorder))
        .routes(routes!(
            issue_types::read,
            issue_types::update,
            issue_types::delete
        ))
        .routes(routes!(config_fields::list, config_fields::create))
        .routes(routes!(formulas::preview))
        .routes(routes!(
            config_fields::read,
            config_fields::update,
            config_fields::delete
        ))
}

/// Tickets and what hangs on them: links, comments, files, boards, sprints, versions.
fn ticket_routes(v1: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    v1.routes(routes!(issues::create))
        .routes(routes!(issues::read, issue_changes::update))
        .routes(routes!(issue_changes::edit_form))
        .routes(routes!(issue_links::search))
        .routes(routes!(issue_links::create))
        .routes(routes!(issue_links::delete, issue_links::update))
        .routes(routes!(issue_links::set_parent))
        .routes(routes!(issue_transitions::list, issue_transitions::run))
        .routes(routes!(issue_comments::list, issue_comments::create))
        .routes(routes!(issue_comments::update, issue_comments::delete))
        .routes(routes!(issue_history::activity))
        .routes(routes!(notifications::watchers))
        .routes(routes!(notifications::watch, notifications::unwatch))
        .routes(routes!(events::events))
        .routes(routes!(notifications::list))
        .routes(routes!(notifications::unread))
        .routes(routes!(notifications::mark_read))
        .routes(routes!(
            notifications::preferences,
            notifications::set_preferences
        ))
        .routes(routes!(issue_attachments::list, issue_attachments::create))
        .routes(routes!(issue_attachments::uploaded))
        .routes(routes!(issue_attachments::content))
        .routes(routes!(issue_attachments::thumbnail))
        .routes(routes!(issue_attachments::update, issue_attachments::delete))
        .routes(routes!(issue_changes::move_plan))
        .routes(routes!(issue_changes::move_issue))
        .routes(routes!(issue_reschedule::reschedule))
        .routes(routes!(issue_reschedule::preview))
        .routes(routes!(issues::form))
        .routes(routes!(project_options::read))
        .routes(routes!(issues::mine))
        .routes(routes!(search::search))
        .routes(routes!(search::aggregate))
        .routes(routes!(gantt::gantt))
        .routes(routes!(bulk_actions::create))
        .routes(routes!(bulk_actions::options))
        .routes(routes!(bulk_actions::move_plan))
        .routes(routes!(bulk_actions::read))
        .routes(routes!(list_exports::list, list_exports::create))
        .routes(routes!(list_exports::read))
        .routes(routes!(list_exports::download))
        .routes(routes!(boards::list, boards::create))
        .routes(routes!(boards::statuses))
        .routes(routes!(boards::read, boards::update, boards::delete))
        .routes(routes!(boards::cards))
        .routes(routes!(boards::move_card))
        .routes(routes!(sprints::backlog))
        .routes(routes!(sprints::list, sprints::create))
        .routes(routes!(sprints::read, sprints::update, sprints::delete))
        .routes(routes!(sprints::move_issue))
        .routes(routes!(sprints::rank_issue))
        .routes(routes!(sprints::start))
        .routes(routes!(sprints::close))
        .routes(routes!(sprints::scope))
        .routes(routes!(sprints::burndown))
        .routes(routes!(sprints::velocity))
        .routes(routes!(versions::list, versions::create))
        .routes(routes!(versions::read, versions::update, versions::delete))
        .routes(routes!(versions::release))
        .routes(routes!(versions::unrelease))
        .routes(routes!(versions::release_notes))
        .routes(routes!(versions::set_fix_versions))
}

/// Time, resources, calendars, assignments, capacity and workload.
fn planning_routes(v1: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    v1.routes(routes!(time_entries::list, time_entries::create))
        .routes(routes!(time_entries::update, time_entries::delete))
        .routes(routes!(time_entries::mine))
        .routes(routes!(remaining_work::update))
        .routes(routes!(recurring_series::list, recurring_series::create))
        .routes(routes!(
            recurring_series::read,
            recurring_series::update,
            recurring_series::delete
        ))
        .routes(routes!(recurring_series::preview))
        .routes(routes!(recurring_series::occurrences_list))
        .routes(routes!(recurring_series::of_resource))
        .routes(routes!(resources::list, resources::create))
        .routes(routes!(resources::linkable_accounts))
        .routes(routes!(resources::read, resources::update))
        .routes(routes!(absences::list, absences::create))
        .routes(routes!(absences::update, absences::delete))
        .routes(routes!(resources::mine))
        .routes(routes!(resource_replacement::replace))
        .routes(routes!(resource_replacement::preview))
        .routes(routes!(calendars::list, calendars::create))
        .routes(routes!(calendars::read, calendars::update, calendars::delete))
        .routes(routes!(calendars::year))
        .routes(routes!(calendars::create_calendar_exception))
        .routes(routes!(
            calendars::update_calendar_exception,
            calendars::delete_calendar_exception
        ))
        .routes(routes!(
            calendars::resource_exceptions,
            calendars::create_resource_exception
        ))
        .routes(routes!(
            calendars::update_resource_exception,
            calendars::delete_resource_exception
        ))
        .routes(routes!(calendars::resource_days))
        .routes(routes!(day_capacity::list))
        .routes(routes!(assignments::list, assignments::create))
        .routes(routes!(assignments::preview))
        .routes(routes!(assignments::resource_list))
        .routes(routes!(assignments::confirm))
        .routes(routes!(
            assignments::read,
            assignments::update,
            assignments::delete
        ))
        .routes(routes!(capacity::list, capacity::create))
        .routes(routes!(capacity::update, capacity::delete))
        .routes(routes!(capacity::settings, capacity::update_settings))
        .routes(routes!(api_quota::tenant_quotas))
        .routes(routes!(forced_overloads::list))
        .routes(routes!(workload_conflicts::list))
        .routes(routes!(workload_heatmap::heatmap))
        .routes(routes!(workload_heatmap::cell))
        .routes(routes!(workload_availability::find))
        .routes(routes!(workload_aggregates::node))
        .routes(routes!(workload_aggregates::team))
        .routes(routes!(teams::list, teams::create))
        .routes(routes!(teams::read, teams::update, teams::delete))
        .routes(routes!(teams::add_member, teams::remove_member))
        .routes(routes!(themes::list, themes::create))
        .routes(routes!(themes::update, themes::delete))
        .routes(routes!(themes::set_default))
}

/// Portals and requests, saved filters, notification rules, screens and workflows.
fn portal_routes(v1: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    v1.routes(routes!(portals::list, portals::create))
        .routes(routes!(portals::read, portals::update, portals::delete))
        .routes(routes!(portals::set_publication))
        .routes(routes!(portals::site))
        .routes(routes!(portals::set_appearance))
        .routes(routes!(portals::branding))
        .routes(routes!(portals::logo))
        .routes(routes!(portal_logos::create))
        .routes(routes!(portal_logos::uploaded))
        .routes(routes!(portal_logos::read))
        .routes(routes!(portal_logos::content))
        .routes(routes!(portal_emails::list))
        .routes(routes!(portal_emails::update, portal_emails::reset))
        .routes(routes!(portal_emails::preview))
        .routes(routes!(portal_invitations::list, portal_invitations::create))
        .routes(routes!(portal_invitations::resend))
        .routes(routes!(portal_invitations::revoke))
        .routes(routes!(portal_invitations::preview))
        .routes(routes!(portal_invitations::accept))
        .routes(routes!(portal_auth::entrance))
        .routes(routes!(portal_auth::sign_up))
        .routes(routes!(portal_auth::sign_up_preview))
        .routes(routes!(portal_auth::complete_sign_up))
        .routes(routes!(portal_auth::sign_in))
        .routes(routes!(portal_auth::request_magic_link))
        .routes(routes!(portal_auth::magic_link_sign_in))
        .routes(routes!(portal_auth::request_password_reset))
        .routes(routes!(portal_auth::sign_out))
        .routes(routes!(request_types::list, request_types::create))
        .routes(routes!(
            request_types::read,
            request_types::update,
            request_types::delete
        ))
        .routes(routes!(request_types::reorder))
        .routes(routes!(request_types::options))
        .routes(routes!(
            request_types::status_labels,
            request_types::set_status_labels
        ))
        .routes(routes!(request_types::portal_list))
        .routes(routes!(request_types::portal_field_values))
        .routes(routes!(portal_requests::list, portal_requests::submit))
        .routes(routes!(portal_requests::read))
        .routes(routes!(portal_requests::comment))
        .routes(routes!(portal_requests::attach))
        .routes(routes!(portal_requests::uploaded))
        .routes(routes!(portal_requests::download))
        .routes(routes!(anonymous_requests::captcha))
        .routes(routes!(anonymous_requests::submit))
        .routes(routes!(anonymous_requests::read))
        .routes(routes!(anonymous_requests::comment))
        .routes(routes!(anonymous_requests::download))
        .routes(routes!(anonymous_requests::erase))
        .routes(routes!(saved_filters::list, saved_filters::create))
        .routes(routes!(saved_filters::share_groups))
        .routes(routes!(
            saved_filters::read,
            saved_filters::update,
            saved_filters::delete
        ))
        .routes(routes!(query_assist::suggestions))
        .routes(routes!(query_assist::parse))
        .routes(routes!(issues::people))
        .routes(routes!(issues::field_source_values))
        .routes(routes!(migrations::plan_of))
        .routes(routes!(migrations::start))
        .routes(routes!(migrations::progress))
        .routes(routes!(automations::list, automations::create))
        .routes(routes!(automations::update, automations::delete))
        .routes(routes!(automations::switch))
        .routes(routes!(automations::test))
        .routes(routes!(automations::runs))
        .routes(routes!(notification_rules::list))
        .routes(routes!(notification_rules::update))
        .routes(routes!(screens::list, screens::create))
        .routes(routes!(screens::update, screens::delete))
        .routes(routes!(screens::resolved))
        .routes(routes!(transition_rules::roles))
        .routes(routes!(transition_rules::candidates))
        .routes(routes!(workflows::list, workflows::create))
        .routes(routes!(workflows::update, workflows::delete))
        .routes(routes!(workflows::update_layout))
        .routes(routes!(workflows::create_status))
        .routes(routes!(workflows::update_status, workflows::delete_status))
        .routes(routes!(workflows::create_transition))
        .routes(routes!(
            workflows::update_transition,
            workflows::delete_transition
        ))
}

/// Dashboards and their gadgets.
fn dashboard_routes(v1: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    v1.routes(routes!(dashboards::list, dashboards::create))
        .routes(routes!(dashboards::set_last_viewed))
        .routes(routes!(dashboards::set_home))
        .routes(routes!(dashboards::read, dashboards::update, dashboards::delete))
        .routes(routes!(dashboards::add_gadget))
        .routes(routes!(dashboards::update_gadget, dashboards::remove_gadget))
        .routes(routes!(dashboards::share_candidates))
        .routes(routes!(dashboards::add_share))
        .routes(routes!(dashboards::update_share, dashboards::remove_share))
}

/// Two-step verification, identity providers, the platform and reference items.
fn security_routes(v1: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    v1.routes(routes!(
        crate::oauth_consent::describe,
        crate::oauth_consent::decide
    ))
    .routes(routes!(crate::oauth_consent::list_grants))
    .routes(routes!(crate::oauth_consent::revoke_grant))
    .routes(routes!(
        crate::oauth_consent::list_clients,
        crate::oauth_consent::create_client
    ))
    .routes(routes!(crate::oauth_consent::delete_client))
    .routes(routes!(mfa::status))
    .routes(routes!(mfa::setup))
    .routes(routes!(mfa::confirm))
    .routes(routes!(mfa::disable))
    .routes(routes!(sso::get_policy, sso::update_policy))
    .routes(routes!(sso::list_providers, sso::create_provider))
    .routes(routes!(
        sso::read_provider,
        sso::update_provider,
        sso::delete_provider
    ))
    .routes(routes!(sso::test_provider))
    .routes(routes!(sso::sign_in_providers))
    .routes(routes!(sso::start))
    .routes(routes!(sso::callback))
    .routes(routes!(platform::list, platform::create))
    .routes(routes!(platform::read, platform::update, platform::delete))
    .routes(routes!(platform::read_first_admin, platform::invite_first_admin))
    .routes(routes!(platform::look_up_account))
    .routes(routes!(
        tenant_exports::platform_list,
        tenant_exports::platform_create
    ))
    .routes(routes!(tenant_exports::platform_read))
    .routes(routes!(tenant_exports::platform_download))
    .routes(routes!(tenant_exports::list, tenant_exports::create))
    .routes(routes!(tenant_exports::read))
    .routes(routes!(tenant_exports::download))
    .routes(routes!(external_sources::list, external_sources::create))
    .routes(routes!(external_sources::test))
    .routes(routes!(
        external_sources::read,
        external_sources::update,
        external_sources::delete
    ))
    .routes(routes!(external_sources::send_file))
    .routes(routes!(external_sources::sync))
    .routes(routes!(external_sources::values))
    .routes(routes!(imports::list_connections, imports::create_connection))
    .routes(routes!(
        imports::read_connection,
        imports::update_connection,
        imports::delete_connection
    ))
    .routes(routes!(imports::source_projects))
    .routes(routes!(imports::list, imports::create))
    .routes(routes!(imports::read, imports::delete))
    .routes(routes!(imports::propose))
    .routes(routes!(imports::save_mapping))
    .routes(routes!(imports::check))
    .routes(routes!(imports::start))
    .routes(routes!(imports::resume))
    .routes(routes!(imports::again))
    .routes(routes!(reference_items::list, reference_items::create))
    .routes(routes!(
        reference_items::read,
        reference_items::update,
        reference_items::delete
    ))
}

#[derive(Debug, Serialize, ToSchema)]
struct Ping {
    #[schema(example = "ok")]
    status: &'static str,
    /// Version of the API binary.
    #[schema(example = "0.1.0")]
    version: &'static str,
}

/// Liveness of the HTTP stack; touches no database and needs no tenant.
#[utoipa::path(
    get,
    path = "/ping",
    tag = SYSTEM_TAG,
    operation_id = "ping",
    summary = "Check that the API answers",
    security(()),
    responses((status = 200, description = "The API is up", body = Ping))
)]
async fn ping() -> Json<Ping> {
    Json(Ping {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct About {
    /// Version of the installation.
    #[schema(example = "0.17.0")]
    version: &'static str,
    /// The user guide in each language of the product (`HELP_URL`), opened
    /// by the help menu.
    #[schema(example = json!({
        "en": "https://github.com/argoleon/MyLittleBigProjectPlanner/blob/v0.17.0/docs/en/user-guide/README.md",
        "fr": "https://github.com/argoleon/MyLittleBigProjectPlanner/blob/v0.17.0/docs/fr/user-guide/README.md"
    }))]
    user_guide: BTreeMap<&'static str, String>,
}

/// The installation's version and where its help is; needs no tenant nor
/// account (L17-US06).
#[utoipa::path(
    get,
    path = "/about",
    tag = SYSTEM_TAG,
    operation_id = "about",
    summary = "Version of the installation and address of its user guide",
    security(()),
    responses((status = 200, description = "The version and the user guide", body = About))
)]
async fn about(State(state): State<AppState>) -> Json<About> {
    let version = env!("CARGO_PKG_VERSION");
    Json(About {
        version,
        user_guide: domain::help::user_guide(&state.help_url, version),
    })
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Tenant)]
struct TenantView {
    id: Uuid,
    #[schema(example = "acme")]
    slug: String,
    #[schema(example = "Acme")]
    name: String,
    /// Language used when the request names no supported language.
    #[schema(example = "fr")]
    default_locale: String,
    #[schema(example = "Europe/Paris")]
    time_zone: String,
}

/// The tenant addressed by the request. The query has no tenant filter on
/// purpose: row-level security alone restricts it to the current tenant.
#[utoipa::path(
    get,
    path = "/tenant",
    tag = SYSTEM_TAG,
    operation_id = "getCurrentTenant",
    summary = "The tenant addressed by the request",
    description = "Resolved from the request's host name in multi-tenant mode. Needs no session: \
                   the sign-in page shows the tenant's name.",
    security(()),
    responses(
        (status = 200, description = "The current tenant", body = TenantView),
        (status = 404, description = "`tenant.not_found`: no tenant for this host", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
async fn current_tenant(mut tx: PublicTenantTx) -> Result<Json<TenantView>, Problem> {
    let tenant = sqlx::query_as!(
        TenantView,
        "SELECT id, slug, name, default_locale, time_zone FROM tenant"
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(tenant))
}
