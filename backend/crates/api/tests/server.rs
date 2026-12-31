//! Integration tests: the API served on a real TCP socket.

// Test helpers sit outside `#[test]` functions; a panic there is a test failure.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use api::{AppState, HttpSettings};
use axum::Router;
use axum::routing::get;
use domain::tenancy::Tenancy;
use infra::sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot};

fn settings() -> HttpSettings {
    HttpSettings {
        request_timeout: Duration::from_secs(10),
        body_limit_bytes: 1024,
    }
}

/// State whose pool never connects: these tests do not touch the database.
fn offline_state() -> AppState {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://localhost/unused")
        .unwrap();
    let tenancy = Tenancy::Single {
        default_slug: "default".to_owned(),
    };
    AppState::new(pool, tenancy.clone(), common::offline_auth(&tenancy))
}

async fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (listener, base)
}

#[tokio::test]
async fn ping_answers_json_on_a_random_port() {
    let (listener, base) = listener().await;
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(api::serve(
        listener,
        api::app(offline_state(), &settings()),
        async move {
            let _ = stop_rx.await;
        },
        Duration::from_secs(5),
    ));

    let res = reqwest::get(format!("{base}/api/v1/ping")).await.unwrap();
    assert_eq!(res.status(), 200);
    assert!(res.headers().contains_key("x-request-id"));
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["status"], "ok");

    let missing = reqwest::get(format!("{base}/ping")).await.unwrap();
    assert_eq!(missing.status(), 404, "routes live under /api/v1");

    stop_tx.send(()).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn liveness_needs_no_tenant_nor_database() {
    let (listener, base) = listener().await;
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(api::serve(
        listener,
        api::app(offline_state(), &settings()),
        async move {
            let _ = stop_rx.await;
        },
        Duration::from_secs(5),
    ));

    let res = reqwest::get(format!("{base}/health/live")).await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["content-type"], "application/json");
    assert_eq!(res.text().await.unwrap(), r#"{"status":"ok"}"#);

    stop_tx.send(()).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn in_flight_request_completes_after_shutdown_signal() {
    let (listener, base) = listener().await;
    // The request is in flight once its handler runs, however slow the machine.
    let arrived = Arc::new(Notify::new());
    let handler_arrived = arrived.clone();
    let slow = Router::new().route(
        "/slow",
        get(move || async move {
            handler_arrived.notify_one();
            tokio::time::sleep(Duration::from_millis(500)).await;
            "done"
        }),
    );
    let app = api::with_middleware(slow, &settings());
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(api::serve(
        listener,
        app,
        async move {
            let _ = stop_rx.await;
        },
        Duration::from_secs(5),
    ));

    let request = tokio::spawn(reqwest::get(format!("{base}/slow")));
    arrived.notified().await;
    stop_tx.send(()).unwrap();

    let res = request.await.unwrap().unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.text().await.unwrap(), "done");
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn shutdown_does_not_wait_longer_than_the_grace_period() {
    let (listener, base) = listener().await;
    // The request is in flight once its handler runs, however slow the machine.
    let arrived = Arc::new(Notify::new());
    let handler_arrived = arrived.clone();
    let stuck = Router::new().route(
        "/stuck",
        get(move || async move {
            handler_arrived.notify_one();
            tokio::time::sleep(Duration::from_secs(60)).await;
            "never"
        }),
    );
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(api::serve(
        listener,
        stuck,
        async move {
            let _ = stop_rx.await;
        },
        Duration::from_millis(300),
    ));

    let _request = tokio::spawn(reqwest::get(format!("{base}/stuck")));
    arrived.notified().await;
    let started = Instant::now();
    stop_tx.send(()).unwrap();
    server.await.unwrap().unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "took {:?}",
        started.elapsed()
    );
}

/// Serves `app` on a random port; returns the base URL and the stop handle.
async fn serve_app(app: Router) -> (String, oneshot::Sender<()>) {
    let (listener, base) = listener().await;
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    tokio::spawn(api::serve(
        listener,
        app,
        async move {
            let _ = stop_rx.await;
        },
        Duration::from_secs(1),
    ));
    (base, stop_tx)
}

async fn problem(res: reqwest::Response) -> (u16, serde_json::Value) {
    let status = res.status().as_u16();
    assert_eq!(res.headers()["content-type"], "application/problem+json");
    assert!(res.headers().contains_key("x-request-id"));
    (status, res.json().await.unwrap())
}

#[tokio::test]
async fn framework_errors_are_problem_details() {
    let (base, _stop) = serve_app(api::app(offline_state(), &settings())).await;
    let client = reqwest::Client::new();

    let (status, body) = problem(client.get(format!("{base}/api/v1/nowhere")).send().await.unwrap()).await;
    assert_eq!((status, body["code"].as_str().unwrap()), (404, "not_found"));

    let res = client.delete(format!("{base}/api/v1/ping")).send().await.unwrap();
    assert!(res.headers().contains_key("allow"), "Allow header kept");
    let (status, body) = problem(res).await;
    assert_eq!(
        (status, body["code"].as_str().unwrap()),
        (405, "method_not_allowed")
    );

    let res = client
        .post(format!("{base}/api/v1/reference-items"))
        .header("content-type", "application/json")
        .body(vec![b' '; 2048])
        .send()
        .await
        .unwrap();
    let (status, body) = problem(res).await;
    assert_eq!(
        (status, body["code"].as_str().unwrap()),
        (413, "payload_too_large")
    );
}

#[tokio::test]
async fn a_panicking_handler_is_a_generic_500() {
    let routes = Router::new().route(
        "/boom",
        get(|| async {
            if std::hint::black_box(true) {
                panic!("secret internal state");
            }
            "unreachable"
        }),
    );
    let (base, _stop) = serve_app(api::with_middleware(routes, &settings())).await;
    let res = reqwest::get(format!("{base}/boom")).await.unwrap();
    let (status, body) = problem(res).await;
    assert_eq!(status, 500);
    assert_eq!(body["code"], "internal");
    assert!(!body.to_string().contains("secret"), "{body}");
}

/// Reads one HTTP/1.1 response of `stream`: its status line, or `None` when
/// the server closed the connection instead of answering.
async fn read_response(stream: &mut tokio::net::TcpStream) -> Option<String> {
    use tokio::io::AsyncReadExt;
    let mut received = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        if let Some(end) = received.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&received[..end]).to_lowercase();
            let length: usize = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .map_or(0, |value| value.trim().parse().unwrap());
            if received.len() >= end + 4 + length {
                return head.lines().next().map(str::to_owned);
            }
        }
        match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk)).await {
            Ok(Ok(0) | Err(_)) => return None,
            Ok(Ok(read)) => received.extend_from_slice(&chunk[..read]),
            Err(_) => panic!("no answer within 5 s"),
        }
    }
}

// A request answered before its body was read (an unknown route, a refused
// session, a quota) left the body unread, and the server then dropped the
// connection: the reverse proxy, which keeps connections open and reuses
// them, failed the next write sent on it with a 502 or a 500 (seen in the
// security scan, L17-US03). The connection stays usable.
#[tokio::test]
async fn a_request_answered_before_its_body_is_read_keeps_the_connection() {
    use tokio::io::AsyncWriteExt;
    let (base, _stop) = serve_app(api::app(offline_state(), &settings())).await;
    let address = base.trim_start_matches("http://");
    let body = "{\"name\": \"x\"}";
    let refused = format!(
        "POST /api/v1/nowhere HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    let ping = "GET /api/v1/ping HTTP/1.1\r\nhost: localhost\r\n\r\n";

    // The body in the same packet as the headers, then after the answer
    // (a proxy may write the headers first).
    for body_after_answer in [false, true] {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        for round in 0..3 {
            if body_after_answer {
                stream.write_all(refused.as_bytes()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(50)).await;
                stream.write_all(body.as_bytes()).await.unwrap();
            } else {
                stream
                    .write_all(format!("{refused}{body}").as_bytes())
                    .await
                    .unwrap();
            }
            let answer = read_response(&mut stream).await;
            assert_eq!(answer.as_deref(), Some("http/1.1 404 not found"), "round {round}");
            let answer = match stream.write_all(ping.as_bytes()).await {
                Ok(()) => read_response(&mut stream).await,
                Err(_) => None,
            };
            assert_eq!(
                answer.as_deref(),
                Some("http/1.1 200 ok"),
                "round {round}, body after the answer: {body_after_answer}: the connection was dropped"
            );
        }
    }
}
