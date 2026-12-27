//! `GET /api/v1/about`: the installation's version and its user guide, for
//! the help menu (L17-US06).

#![allow(clippy::unwrap_used)]

mod common;

use common::{json, multi};
use reqwest::Method;
use testkit::TestDb;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[tokio::test]
async fn the_guide_is_the_repository_at_the_installed_version_by_default() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;

    let res = api
        .anonymous(Method::GET, &db.tenant_a, "/api/v1/about")
        .send()
        .await
        .unwrap();
    let (status, body) = json(res).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["version"], VERSION);
    for lang in ["en", "fr"] {
        assert_eq!(
            body["userGuide"][lang],
            format!(
                "https://github.com/argoleon/MyLittleBigProjectPlanner/blob/v{VERSION}/docs/{lang}/user-guide/README.md"
            )
        );
    }
}

#[tokio::test]
async fn help_url_points_the_guide_elsewhere_in_each_language() {
    let db = TestDb::new().await;
    let api = common::start_with(&db, multi(), |state, settings| {
        api::app(
            state.with_help_url("https://intranet.example.org/guide/{version}/{lang}/"),
            settings,
        )
    })
    .await;

    let res = api
        .anonymous(Method::GET, &db.tenant_a, "/api/v1/about")
        .send()
        .await
        .unwrap();
    let (status, body) = json(res).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["userGuide"],
        serde_json::json!({
            "en": format!("https://intranet.example.org/guide/{VERSION}/en/"),
            "fr": format!("https://intranet.example.org/guide/{VERSION}/fr/"),
        })
    );
}

#[tokio::test]
async fn it_answers_without_an_account_nor_a_known_organization() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;

    // A host that names no organization: the sign-in page of a wrong
    // address still offers its help.
    let res = api
        .client
        .get(format!("{}/api/v1/about", api.base))
        .header("host", "nobody.example.test")
        .send()
        .await
        .unwrap();
    let (status, body) = json(res).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["version"], VERSION);
}
