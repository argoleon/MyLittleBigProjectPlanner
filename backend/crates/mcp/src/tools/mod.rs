//! The tools (specification §16). Each one reads its arguments, calls the
//! public API as the [`Caller`] and answers compact JSON: the keys an
//! assistant can use again (ticket keys, stable keys of types and
//! statuses), without nulls, long texts cut and lists bounded ([`compact`]).
//!
//! What goes wrong is answered as a tool error (`isError`), which the
//! assistant reads and can correct: invalid arguments, and the problems of
//! the API with their code and detail (an invalid query with its position,
//! a missing scope, a ticket out of sight).

mod add_comment;
mod assign_resource;
mod browse_hierarchy;
pub mod compact;
mod create_ticket;
mod find_availability;
mod get_resource_load;
mod get_ticket;
mod list_options;
mod log_time;
mod lookup;
mod project_options;
mod search_tickets;
mod transition_ticket;
mod update_ticket;

use domain::dates::Date;
use reqwest::Method;
use reqwest::header::{IF_MATCH, RETRY_AFTER};
use rmcp::model::{CallToolResult, ContentBlock, JsonObject, Tool, ToolAnnotations};
use rmcp::schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::api::ApiClient;
use crate::auth::Caller;

/// The header of the key that makes a creation happen once.
const IDEMPOTENCY_KEY: &str = "Idempotency-Key";

/// How long before a creation is sent again.
const RETRY_AFTER_FAILURE: std::time::Duration = std::time::Duration::from_millis(500);

/// Most characters in the answer of a tool: about 10,000 tokens, so that a
/// few calls do not fill the context of a model.
pub const MAX_RESPONSE_CHARS: usize = 40_000;

/// Why a tool has no result, as the assistant reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolError(Value);

impl ToolError {
    fn new(code: &str, detail: impl Into<String>) -> Self {
        Self(json!({"code": code, "detail": detail.into()}))
    }

    fn arguments(detail: impl Into<String>) -> Self {
        Self::new("invalid_arguments", detail)
    }

    fn unavailable() -> Self {
        Self::new("unavailable", "the API is not available, try again later")
    }

    /// The error, the fields of its `errors` renamed by `name`.
    fn with_fields_named(mut self, name: impl Fn(&str) -> String) -> Self {
        if let Some(errors) = self.0.get_mut("errors").and_then(Value::as_array_mut) {
            for error in errors {
                if let Some(field) = error["field"].as_str().map(&name) {
                    error["field"] = json!(field);
                }
            }
        }
        self
    }

    /// The code of the problem.
    fn code(&self) -> &str {
        self.0["code"].as_str().unwrap_or_default()
    }

    /// A problem of the API (RFC 9457), without what only repeats the code.
    fn of_problem(problem: &Value, retry_after: Option<&str>) -> Self {
        let mut error = serde_json::Map::new();
        for (from, to) in [
            ("code", "code"),
            ("detail", "detail"),
            ("errors", "errors"),
            ("query", "query"),
            ("overload", "overload"),
            ("conditions", "conditions"),
        ] {
            if let Some(value) = problem.get(from) {
                error.insert(to.to_owned(), value.clone());
            }
        }
        if !error.contains_key("detail")
            && let Some(title) = problem.get("title")
        {
            error.insert("detail".to_owned(), title.clone());
        }
        if let Some(seconds) = retry_after.and_then(|v| v.parse::<u64>().ok()) {
            error.insert("retry_after_seconds".to_owned(), json!(seconds));
        }
        Self(Value::Object(error))
    }
}

type ToolResult = Result<Value, ToolError>;

/// The tools, as `tools/list` gives them.
pub fn all() -> Vec<Tool> {
    vec![
        search_tickets::tool(),
        get_ticket::tool(),
        list_options::tool(),
        browse_hierarchy::tool(),
        get_resource_load::tool(),
        find_availability::tool(),
        create_ticket::tool(),
        update_ticket::tool(),
        transition_ticket::tool(),
        add_comment::tool(),
        log_time::tool(),
        assign_resource::tool(),
    ]
}

/// Calls the tool `name`; `None`: there is no such tool.
pub async fn call(
    api: &ApiClient,
    caller: &Caller,
    name: &str,
    arguments: JsonObject,
) -> Option<CallToolResult> {
    let api = CallerApi { api, caller };
    let result = match name {
        search_tickets::NAME => run(arguments, |a| search_tickets::call(api, a)).await,
        get_ticket::NAME => run(arguments, |a| get_ticket::call(api, a)).await,
        list_options::NAME => run(arguments, |a| list_options::call(api, a)).await,
        browse_hierarchy::NAME => run(arguments, |a| browse_hierarchy::call(api, a)).await,
        get_resource_load::NAME => run(arguments, |a| get_resource_load::call(api, a)).await,
        find_availability::NAME => run(arguments, |a| find_availability::call(api, a)).await,
        create_ticket::NAME => run(arguments, |a| create_ticket::call(api, a)).await,
        update_ticket::NAME => run(arguments, |a| update_ticket::call(api, a)).await,
        transition_ticket::NAME => run(arguments, |a| transition_ticket::call(api, a)).await,
        add_comment::NAME => run(arguments, |a| add_comment::call(api, a)).await,
        log_time::NAME => run(arguments, |a| log_time::call(api, a)).await,
        assign_resource::NAME => run(arguments, |a| assign_resource::call(api, a)).await,
        _ => return None,
    };
    Some(answer(result))
}

/// Reads the arguments of a tool, then calls it.
async fn run<A, F>(arguments: JsonObject, tool: impl FnOnce(A) -> F) -> ToolResult
where
    A: DeserializeOwned,
    F: Future<Output = ToolResult>,
{
    let arguments = serde_json::from_value(Value::Object(arguments))
        .map_err(|err| ToolError::arguments(err.to_string()))?;
    tool(arguments).await
}

/// The answer of a tool: JSON, within [`MAX_RESPONSE_CHARS`].
fn answer(result: ToolResult) -> CallToolResult {
    let result = result.and_then(|value| {
        if compact::size(&value) > MAX_RESPONSE_CHARS {
            return Err(ToolError::new(
                "response_too_large",
                "the answer is too large: ask for less (a smaller limit, one type, one field)",
            ));
        }
        Ok(value)
    });
    match result {
        Ok(value) => CallToolResult::success(vec![ContentBlock::text(value.to_string())]),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.0.to_string())]),
    }
}

/// A tool that only reads: the assistant may call it without asking.
fn read_tool<A: JsonSchema + 'static>(
    name: &'static str,
    title: &'static str,
    description: &'static str,
) -> Tool {
    Tool::new(name, description, JsonObject::new())
        .with_title(title)
        .with_input_schema::<A>()
        .with_annotations(
            ToolAnnotations::with_title(title)
                .read_only(true)
                .open_world(false),
        )
}

/// A tool that changes something, never deleting: the assistant asks the
/// user before calling it.
fn write_tool<A: JsonSchema + 'static>(
    name: &'static str,
    title: &'static str,
    description: &'static str,
) -> Tool {
    Tool::new(name, description, JsonObject::new())
        .with_title(title)
        .with_input_schema::<A>()
        .with_annotations(
            ToolAnnotations::with_title(title)
                .read_only(false)
                .destructive(false)
                .idempotent(false)
                .open_world(false),
        )
}

/// The public API, called as the caller of the tool.
#[derive(Clone, Copy)]
struct CallerApi<'a> {
    api: &'a ApiClient,
    caller: &'a Caller,
}

impl CallerApi<'_> {
    /// `GET /api/v1{path}`.
    async fn get(self, path: &str) -> ToolResult {
        self.send(self.request(Method::GET, path)).await
    }

    /// `POST /api/v1{path}` with `body`.
    async fn post(self, path: &str, body: &Value) -> ToolResult {
        self.send(self.request(Method::POST, path).json(body)).await
    }

    /// A change of `/api/v1{path}` with `body`, made only if the ticket is
    /// still at `version` (`None`: whatever its version).
    async fn change(self, method: Method, path: &str, body: &Value, version: Option<i64>) -> ToolResult {
        let if_match = version.map_or_else(|| "*".to_owned(), |v| format!("\"{v}\""));
        self.send(self.request(method, path).header(IF_MATCH, if_match).json(body))
            .await
    }

    /// `POST /api/v1{path}` creating something from `body`, with a key of
    /// its own: when the API cannot be reached or fails, it is sent once
    /// more with the same key, and the API creates it only once.
    async fn create(self, path: &str, body: &Value) -> ToolResult {
        let key = infra::id::new_id().to_string();
        let attempt = || {
            self.request(Method::POST, path)
                .header(IDEMPOTENCY_KEY, &key)
                .json(body)
        };
        match self.send(attempt()).await {
            Err(error) if error.code() == "unavailable" => {
                tokio::time::sleep(RETRY_AFTER_FAILURE).await;
                self.send(attempt()).await
            }
            result => result,
        }
    }

    fn request(self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.api.request(
            method,
            &self.caller.host,
            &self.caller.token,
            &format!("/api/v1{path}"),
        )
    }

    async fn send(self, request: reqwest::RequestBuilder) -> ToolResult {
        let response = request.send().await.map_err(|err| {
            tracing::warn!(error = %err, "the API cannot be reached");
            ToolError::unavailable()
        })?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body: Value = response.json().await.map_err(|err| {
            tracing::warn!(error = %err, %status, "unreadable answer of the API");
            ToolError::unavailable()
        })?;
        if status.is_success() {
            Ok(body)
        } else if status.is_server_error() {
            tracing::warn!(%status, code = %body["code"], "the API failed");
            Err(ToolError::unavailable())
        } else {
            Err(ToolError::of_problem(&body, retry_after.as_deref()))
        }
    }
}

/// `key` if it can be a ticket or project key (or an id): it goes into the
/// path of a request. Keys are upper case, however the user wrote them.
fn key_argument(name: &str, key: &str) -> Result<String, ToolError> {
    let key = key.trim();
    let valid = !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        Err(ToolError::arguments(format!("`{name}` is not a key")))
    } else if lookup::is_id(key) {
        Ok(key.to_owned())
    } else {
        Ok(key.to_uppercase())
    }
}

/// `text` if it is a date, `YYYY-MM-DD`.
fn date_argument(name: &str, text: &str) -> Result<Date, ToolError> {
    Date::parse(text.trim())
        .ok_or_else(|| ToolError::arguments(format!("`{name}` is not a date such as 2027-01-11")))
}

/// The query string of `parameters`, `?` included.
fn query(parameters: &[(&str, &str)]) -> String {
    let encoded = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(parameters)
        .finish();
    format!("?{encoded}")
}

/// The page of `all` from `offset`, of `limit` at most, and the offset of
/// the next one if there is more: for the lists the API gives whole.
fn page_of(all: &[Value], offset: u32, limit: u32) -> (&[Value], Option<usize>) {
    let start = usize::try_from(offset).unwrap_or(usize::MAX).min(all.len());
    let end = start
        .saturating_add(usize::try_from(limit).unwrap_or(usize::MAX))
        .min(all.len());
    (&all[start..end], (end < all.len()).then_some(end))
}

/// `value` (else `default`) if it is in `range`.
fn limit_argument(
    name: &str,
    value: Option<u32>,
    default: u32,
    range: std::ops::RangeInclusive<u32>,
) -> Result<u32, ToolError> {
    let value = value.unwrap_or(default);
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(ToolError::arguments(format!(
            "`{name}` goes from {} to {}",
            range.start(),
            range.end()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_are_annotated_and_describe_their_arguments() {
        let tools = all();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
        assert_eq!(
            names,
            [
                "search_tickets",
                "get_ticket",
                "list_options",
                "browse_hierarchy",
                "get_resource_load",
                "find_availability",
                "create_ticket",
                "update_ticket",
                "transition_ticket",
                "add_comment",
                "log_time",
                "assign_resource",
            ]
        );
        for (index, tool) in tools.into_iter().enumerate() {
            let annotations = tool.annotations.clone().unwrap();
            let writes = index >= 6;
            assert_eq!(annotations.read_only_hint, Some(!writes), "{}", tool.name);
            if writes {
                assert_eq!(annotations.destructive_hint, Some(false), "{}", tool.name);
                assert_eq!(annotations.idempotent_hint, Some(false), "{}", tool.name);
            }
            assert_eq!(annotations.open_world_hint, Some(false), "{}", tool.name);
            assert!(tool.description.is_some_and(|d| !d.is_empty()), "{}", tool.name);
            let properties = tool.input_schema["properties"].as_object().unwrap();
            assert!(!properties.is_empty(), "{}", tool.name);
            for (name, property) in properties {
                assert!(
                    property["description"].as_str().is_some_and(|d| !d.is_empty()),
                    "{}.{name}",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn keys_that_would_change_the_path_are_refused() {
        assert_eq!(key_argument("key", " PLAT-12 "), Ok("PLAT-12".to_owned()));
        assert_eq!(key_argument("key", "plat-12"), Ok("PLAT-12".to_owned()));
        let id = "0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b01";
        assert_eq!(key_argument("key", id), Ok(id.to_owned()));
        for key in [
            "",
            "  ",
            "../me",
            "PLAT/1",
            "PLAT-1?expand=x",
            "É",
            &"A".repeat(65),
        ] {
            assert_eq!(
                key_argument("key", key).unwrap_err().code(),
                "invalid_arguments",
                "{key}"
            );
        }
    }

    #[test]
    fn dates_are_checked_before_they_go_into_a_request() {
        assert_eq!(date_argument("from", " 2027-01-11 "), Ok(date("2027-01-11")));
        for text in ["", "2027-02-30", "11/01/2027", "next week", "2027-01-11&teamId=x"] {
            let error = date_argument("from", text).unwrap_err();
            assert_eq!(
                error.0["detail"], "`from` is not a date such as 2027-01-11",
                "{text}"
            );
        }
    }

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    #[test]
    fn names_are_encoded_in_a_request() {
        assert_eq!(
            query(&[("search", "Zoé & co"), ("limit", "20")]),
            "?search=Zo%C3%A9+%26+co&limit=20"
        );
    }

    #[test]
    fn whole_lists_are_given_page_after_page() {
        let all: Vec<Value> = (0..5).map(|i| json!(i)).collect();
        assert_eq!(page_of(&all, 0, 2), (&all[0..2], Some(2)));
        assert_eq!(page_of(&all, 3, 2), (&all[3..5], None));
        assert_eq!(page_of(&all, 4, 2), (&all[4..5], None));
        // Beyond the end.
        assert_eq!(page_of(&all, u32::MAX, u32::MAX), (&all[5..5], None));
    }

    #[test]
    fn limits_stay_in_their_range() {
        assert_eq!(limit_argument("limit", None, 20, 1..=50), Ok(20));
        assert_eq!(limit_argument("limit", Some(50), 20, 1..=50), Ok(50));
        for limit in [0, 51] {
            let error = limit_argument("limit", Some(limit), 20, 1..=50).unwrap_err();
            assert_eq!(error.0["detail"], "`limit` goes from 1 to 50");
        }
    }

    #[test]
    fn a_problem_of_the_api_keeps_what_helps_to_correct_the_call() {
        let problem = json!({
            "type": "urn:mlbpp:problem:query.invalid",
            "title": "The query is invalid",
            "status": 400,
            "code": "query.invalid",
            "detail": "There is no field `stat`.",
            "query": {"reason": "unknown_field", "position": 0, "length": 4},
        });
        assert_eq!(
            ToolError::of_problem(&problem, None).0,
            json!({
                "code": "query.invalid",
                "detail": "There is no field `stat`.",
                "query": {"reason": "unknown_field", "position": 0, "length": 4},
            })
        );
        let problem = json!({"title": "Too many requests", "status": 429, "code": "too_many_requests"});
        assert_eq!(
            ToolError::of_problem(&problem, Some("12")).0,
            json!({"code": "too_many_requests", "detail": "Too many requests", "retry_after_seconds": 12})
        );
    }

    #[test]
    fn an_answer_over_the_budget_is_refused() {
        let fits = answer(Ok(json!({"text": "x".repeat(1000)})));
        assert_eq!(fits.is_error, Some(false));
        let over = answer(Ok(json!({"text": "x".repeat(MAX_RESPONSE_CHARS)})));
        assert_eq!(over.is_error, Some(true));
        let text = serde_json::to_value(&over.content).unwrap();
        assert!(
            text[0]["text"].as_str().unwrap().contains("response_too_large"),
            "{text}"
        );
    }

    /// A fake API on its own port: the creations of tickets fail once, then
    /// succeed; comments are always refused. The keys it got, by path.
    async fn flaky_api() -> (ApiClient, std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>) {
        use axum::http::{HeaderMap, StatusCode, Uri};
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let app = axum::Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
            let log = log.clone();
            async move {
                let key = headers
                    .get(IDEMPOTENCY_KEY)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                let tries = {
                    let mut log = log.lock().unwrap();
                    log.push((uri.path().to_owned(), key));
                    log.iter().filter(|(path, _)| path == uri.path()).count()
                };
                if uri.path().ends_with("/comments") {
                    (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        axum::Json(json!({"code": "idempotency_key.reused"})),
                    )
                } else if tries == 1 {
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        axum::Json(json!({"code": "unavailable"})),
                    )
                } else {
                    (StatusCode::CREATED, axum::Json(json!({"key": "PLAT-1"})))
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (ApiClient::new(&format!("http://{address}")).unwrap(), seen)
    }

    #[tokio::test]
    async fn a_creation_that_fails_is_sent_once_more_with_the_same_key() {
        let (client, seen) = flaky_api().await;
        let caller = Caller {
            token: "t".to_owned(),
            host: "acme.example".to_owned(),
            tenant_slug: "acme".to_owned(),
            principal_id: "p".to_owned(),
            principal_name: "Camille Martin".to_owned(),
            scopes: Vec::new(),
        };
        let api = CallerApi {
            api: &client,
            caller: &caller,
        };
        assert_eq!(
            api.create("/projects/PLAT/issues", &json!({})).await,
            Ok(json!({"key": "PLAT-1"}))
        );
        // A refusal is the answer: not sent again.
        let refused = api.create("/issues/PLAT-1/comments", &json!({})).await;
        assert_eq!(refused.unwrap_err().code(), "idempotency_key.reused");
        // Another creation has a key of its own.
        api.create("/projects/PLAT/issues", &json!({})).await.unwrap();

        let seen = seen.lock().unwrap().clone();
        let paths: Vec<&str> = seen.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/api/v1/projects/PLAT/issues",
                "/api/v1/projects/PLAT/issues",
                "/api/v1/issues/PLAT-1/comments",
                "/api/v1/projects/PLAT/issues"
            ]
        );
        assert!(
            seen.iter()
                .all(|(_, key)| infra::uuid::Uuid::parse_str(key).is_ok()),
            "{seen:?}"
        );
        assert_eq!(seen[0].1, seen[1].1, "the same creation, the same key");
        assert_ne!(seen[1].1, seen[3].1, "another creation, another key");
    }
}
