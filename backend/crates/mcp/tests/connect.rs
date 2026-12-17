//! Integration tests (L16-US01): an AI client connects to the MCP server of
//! a tenant with an OAuth token issued for it, through a real API on
//! PostgreSQL and Valkey; any instance serves any request.

#![allow(clippy::unwrap_used)]

mod support;

use reqwest::Method;
use serde_json::{Value, json};
use support::{common, mcp_token, multi, rpc, start, start_mcp};
use testkit::TestDb;

#[tokio::test]
async fn a_client_without_a_token_is_sent_to_the_authorization_server() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let address = format!("https://{}.example.test", t.slug);

    let answer = mcp.post(t, None, &rpc("tools/list", json!({}))).await;
    assert_eq!(answer.status, 401, "{answer:?}");
    let challenge = answer.headers["www-authenticate"].to_str().unwrap();
    assert_eq!(
        challenge,
        format!("Bearer resource_metadata=\"{address}/.well-known/oauth-protected-resource/mcp\"")
    );
    // What the client finds there: the MCP server, and the tenant's own
    // authorization server.
    let (status, metadata) = common::json(
        api.anonymous(Method::GET, t, "/.well-known/oauth-protected-resource/mcp")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(metadata["resource"], format!("{address}/mcp"));
    assert_eq!(metadata["authorization_servers"], json!([address]));

    // No tenant at this address.
    let answer = mcp
        .post_on("nobody.example.test", None, &rpc("tools/list", json!({})))
        .await;
    assert_eq!(answer.status, 404, "{answer:?}");
}

#[tokio::test]
async fn an_authorized_client_initializes_and_lists_the_tools_as_its_member() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let tokens = mcp_token(&api, t, "tickets:read tickets:write").await;

    let server = mcp.initialize(t, &tokens.access).await;
    assert_eq!(server["serverInfo"]["name"], "my-little-big-project-planner");
    assert_eq!(server["protocolVersion"], support::PROTOCOL);
    assert!(server["capabilities"]["tools"].is_object(), "{server}");
    assert!(server["instructions"].as_str().unwrap().contains("permissions"));

    // The tools themselves: `read_tools.rs`.
    let listed = mcp.call(t, &tokens.access, "tools/list", json!({})).await;
    assert!(!listed["tools"].as_array().unwrap().is_empty(), "{listed}");
    let answer = mcp
        .post(
            t,
            Some(&tokens.access),
            &rpc(
                "tools/call",
                json!({"name": "delete_everything", "arguments": {}}),
            ),
        )
        .await;
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body["error"]["code"], -32602, "{}", answer.body);
}

#[tokio::test]
async fn expired_revoked_foreign_and_other_tokens_are_refused() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let (t, other) = (&db.tenant_a, &db.tenant_b);
    let list = rpc("tools/list", json!({}));
    let refused = |answer: &support::Answer, why: &str| {
        assert_eq!(answer.status, 401, "{why}: {answer:?}");
        let challenge = answer.headers["www-authenticate"].to_str().unwrap();
        assert!(
            challenge.starts_with("Bearer error=\"invalid_token\""),
            "{why}: {challenge}"
        );
        assert!(challenge.contains("resource_metadata="), "{why}: {challenge}");
    };

    refused(&mcp.post(t, Some("mlbpp_oat_made-up"), &list).await, "made up");

    // Issued for the organization or its API, not for the MCP server.
    let tenant_wide = support::authorize(&api, t, "tickets:read", "").await;
    let answer = mcp.post(t, Some(&tenant_wide.access), &list).await;
    refused(&answer, "for the tenant");
    assert!(
        answer.headers["www-authenticate"]
            .to_str()
            .unwrap()
            .contains("not issued for this MCP server")
    );
    let for_the_api = support::authorize(&api, t, "tickets:read", "/api/v1").await;
    refused(
        &mcp.post(t, Some(&for_the_api.access), &list).await,
        "for the API",
    );

    // A token of tenant A at tenant B's address.
    let tokens = mcp_token(&api, t, "tickets:read").await;
    refused(
        &mcp.post(other, Some(&tokens.access), &list).await,
        "another tenant",
    );
    assert_eq!(mcp.post(t, Some(&tokens.access), &list).await.status, 200);

    // Revoked by the client (RFC 7009): refused at once.
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("token", tokens.access.as_str()),
            ("client_id", &tokens.client_id),
        ])
        .finish();
    let response = api
        .anonymous(Method::POST, t, "/api/oauth/revoke")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    refused(&mcp.post(t, Some(&tokens.access), &list).await, "revoked");

    // Expired: refused too.
    let tokens = mcp_token(&api, t, "tickets:read").await;
    assert_eq!(mcp.post(t, Some(&tokens.access), &list).await.status, 200);
    // Row-level security applies to the owner too: in the tenant's context.
    db.exec_as_owner(&format!(
        "SELECT set_config('app.tenant_id', '{}', true); \
         UPDATE oauth_access_token SET expires_at = now() - interval '1 second'",
        t.id
    ))
    .await;
    refused(&mcp.post(t, Some(&tokens.access), &list).await, "expired");

    // A refresh gives a new token for the MCP server.
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("grant_type", "refresh_token"),
            ("client_id", tokens.client_id.as_str()),
            ("refresh_token", tokens.refresh.as_str()),
        ])
        .finish();
    let (status, refreshed) = common::json(
        api.anonymous(Method::POST, t, "/api/oauth/token")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200, "{refreshed}");
    let access = refreshed["access_token"].as_str().unwrap();
    assert_eq!(mcp.post(t, Some(access), &list).await.status, 200);
}

#[tokio::test]
async fn any_instance_serves_any_request() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let (first, second) = (start_mcp(&api).await, start_mcp(&api).await);
    let t = &db.tenant_a;
    let tokens = mcp_token(&api, t, "tickets:read").await;

    // Initialized on one instance, used on the other: no session to find.
    first.initialize(t, &tokens.access).await;
    let answer = second
        .post(t, Some(&tokens.access), &rpc("tools/list", json!({})))
        .await;
    assert_eq!(answer.status, 200, "{answer:?}");
    assert!(answer.headers.get("mcp-session-id").is_none());
    assert!(!answer.body["result"]["tools"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn the_health_endpoints_tell_whether_the_api_answers() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    assert_eq!(mcp.get("/health/live").await.0, 200);
    let (status, body) = mcp.get("/health/ready").await;
    assert_eq!(status, 200, "{body}");
    let report: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(report["status"], "ready", "{report}");

    drop(api);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let (status, body) = mcp.get("/health/ready").await;
    assert_eq!(status, 503, "{body}");
}
