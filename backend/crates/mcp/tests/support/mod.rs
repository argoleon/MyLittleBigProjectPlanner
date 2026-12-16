//! The MCP server's integration tests: a real API (PostgreSQL with RLS,
//! Valkey) started by the API's own harness, MCP servers in front of it, and
//! the OAuth flow an AI client goes through to get its token.

#![allow(dead_code)]

#[path = "../../../api/tests/common/mod.rs"]
pub mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Method;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use testkit::SeedTenant;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

pub use common::{TestApi, multi, start};

pub const REDIRECT: &str = "http://127.0.0.1:33418/callback";
const VERIFIER: &str = "the-pkce-verifier-of-the-mcp-test-client-long-enough-0123456789";

/// The MCP protocol version the tests speak.
pub const PROTOCOL: &str = "2025-06-18";

/// A running MCP server on a random port, in front of an API; stops when
/// dropped.
pub struct TestMcp {
    pub base: String,
    client: reqwest::Client,
    stop: Option<oneshot::Sender<()>>,
}

impl Drop for TestMcp {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// An MCP server calling `api`.
pub async fn start_mcp(api: &TestApi) -> TestMcp {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = mcp::app(mcp::ApiClient::new(&api.base).unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    TestMcp {
        base,
        client: reqwest::Client::new(),
        stop: Some(stop),
    }
}

/// An answer of the MCP endpoint.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Value,
}

impl TestMcp {
    /// `POST /mcp` of the JSON-RPC message `message`, on `tenant`'s host,
    /// with `token`.
    pub async fn post(&self, tenant: &SeedTenant, token: Option<&str>, message: &Value) -> Answer {
        self.post_on(&format!("{}.example.test", tenant.slug), token, message)
            .await
    }

    /// [`Self::post`] on the host `host`.
    pub async fn post_on(&self, host: &str, token: Option<&str>, message: &Value) -> Answer {
        let mut request = self
            .client
            .post(format!("{}/mcp", self.base))
            .header("host", host)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL)
            .json(message);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let text = response.text().await.unwrap();
        let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
        Answer {
            status,
            headers,
            body,
        }
    }

    /// The JSON-RPC request `method` with `params`: its result, or a panic
    /// with what came back.
    pub async fn call(&self, tenant: &SeedTenant, token: &str, method: &str, params: Value) -> Value {
        let answer = self.post(tenant, Some(token), &rpc(method, params)).await;
        assert_eq!(answer.status, 200, "{method}: {answer:?}");
        assert!(answer.body.get("error").is_none(), "{method}: {}", answer.body);
        answer.body["result"].clone()
    }

    /// The handshake of a client: `initialize`, then `initialized`. The
    /// server's answer to `initialize`.
    pub async fn initialize(&self, tenant: &SeedTenant, token: &str) -> Value {
        let result = self
            .call(
                tenant,
                token,
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {},
                    "clientInfo": {"name": "test-assistant", "version": "1.0.0"},
                }),
            )
            .await;
        let answer = self
            .post(
                tenant,
                Some(token),
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            )
            .await;
        assert_eq!(answer.status, 202, "{answer:?}");
        result
    }

    pub async fn get(&self, path: &str) -> (u16, String) {
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }
}

/// A JSON-RPC request.
pub fn rpc(method: &str, params: Value) -> Value {
    let mut request = json!({"jsonrpc": "2.0", "id": 1, "method": method});
    request["params"] = params;
    request
}

/// Tokens an AI client got.
#[derive(Debug, Clone)]
pub struct Tokens {
    pub client_id: String,
    pub access: String,
    pub refresh: String,
}

/// What `tenant`'s admin grants an AI client: `scope`, for the resource
/// `resource` (its path under the tenant's address: `/mcp`, `""`…), as an MCP
/// client does it: it registers itself, the admin consents, the client
/// exchanges the code.
pub async fn authorize(api: &TestApi, tenant: &SeedTenant, scope: &str, resource: &str) -> Tokens {
    let host = format!("{}.example.test", tenant.slug);
    let (status, client) = common::json(
        api.anonymous(Method::POST, tenant, "/api/oauth/register")
            .json(&json!({"client_name": "Test assistant", "redirect_uris": [REDIRECT]}))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 201, "{client}");
    let client_id = client["client_id"].as_str().unwrap().to_owned();
    let request = json!({
        "client_id": client_id,
        "redirect_uri": REDIRECT,
        "response_type": "code",
        "scope": scope,
        "state": "s",
        "code_challenge": URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes())),
        "code_challenge_method": "S256",
        "resource": format!("https://{host}{resource}"),
    });
    let (status, answer) = common::json(
        api.request(Method::POST, tenant, "/api/v1/oauth/authorization")
            .json(&json!({"request": request, "approve": true}))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200, "{answer}");
    let to = url::Url::parse(answer["redirectTo"].as_str().unwrap()).unwrap();
    let code = to
        .query_pairs()
        .find(|(name, _)| name == "code")
        .unwrap()
        .1
        .into_owned();
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
        ])
        .finish();
    let (status, tokens) = common::json(
        api.anonymous(Method::POST, tenant, "/api/oauth/token")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200, "{tokens}");
    Tokens {
        client_id,
        access: tokens["access_token"].as_str().unwrap().to_owned(),
        refresh: tokens["refresh_token"].as_str().unwrap().to_owned(),
    }
}

/// [`authorize`], for the MCP server.
pub async fn mcp_token(api: &TestApi, tenant: &SeedTenant, scope: &str) -> Tokens {
    authorize(api, tenant, scope, "/mcp").await
}
