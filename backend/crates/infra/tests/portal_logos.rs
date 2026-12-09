//! Integration tests on a real PostgreSQL, S3 storage (SeaweedFS) and
//! ClamAV: the appearance of request portals (L13-US07). A clean logo is
//! drawn again to fit the header and only then shown, the portal's other
//! logos removed; the test virus, a file of another size, anything but a
//! PNG, JPEG or WebP image are refused; a logo still being scanned or of
//! another portal is not shown; uploads that never came are forgotten. The
//! color, headline and rate limit are kept; logos stay in their tenant.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use domain::attachments::Status;
use domain::hierarchy::NodeType;
use domain::portals::{PortalInput, Visibility};
use infra::accounts::TenantRole;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::portal_logos::{self, Logo, Scanned};
use infra::portals::{self, Appearance, Portal, WriteConflict};
use infra::sqlx::PgConnection;
use infra::storage::Storage;
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba([11, 110, 79, 255]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

/// A tenant admin and a portal of `tenant` at `slug`.
async fn portal(db: &TestDb, tenant: &SeedTenant, slug: &str) -> (Uuid, Portal) {
    let admin = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let key = slug.to_ascii_uppercase().replace('-', "");
    let project = nodes::insert(
        &mut tx,
        &NewNode {
            id: new_id(),
            node_type: NodeType::Project,
            key: &key,
            fields: NodeFields {
                key: None,
                name: &key,
                description: "",
                objectives: "",
                start_date: None,
                end_date: None,
                health: domain::hierarchy::Health::OnTrack,
                owners: &[],
            },
            parent: None,
            created_by: admin,
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id;
    let input = PortalInput {
        name: "IT support".to_owned(),
        slug: slug.to_owned(),
        visibility: Visibility::Public,
        anonymous_enabled: false,
        self_signup_enabled: false,
    };
    let portal = portals::insert(&mut tx, new_id(), project, &input, admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    (admin, portal)
}

/// A logo of `portal` announced with `size` bytes, `content` uploaded to
/// the storage (unless none) and confirmed.
async fn upload(
    conn: &mut PgConnection,
    storage: &Storage,
    (tenant, portal, admin): (Uuid, Uuid, Uuid),
    content: Option<&[u8]>,
    size: i64,
) -> Logo {
    let id = new_id();
    let key = portal_logos::upload_key(tenant, id);
    let logo = portal_logos::insert(conn, id, portal, size, &key, admin)
        .await
        .unwrap();
    assert_eq!(logo.status, Status::Pending);
    if let Some(content) = content {
        storage
            .write(&key, content.to_vec().into(), "application/octet-stream")
            .await
            .unwrap();
        portal_logos::mark_uploaded(conn, id).await.unwrap();
    }
    portal_logos::find(conn, id).await.unwrap().unwrap()
}

fn appearance(logo_id: Option<Uuid>) -> Appearance {
    Appearance {
        brand_color: Some("#0b6e4f".to_owned()),
        welcome: BTreeMap::from([
            ("en".to_owned(), "How can we help?".to_owned()),
            ("fr".to_owned(), "Comment pouvons-nous vous aider ?".to_owned()),
        ]),
        logo_id,
    }
}

async fn read_object(storage: &Storage, key: &str) -> Option<Vec<u8>> {
    let mut body = storage.read(key).await.unwrap()?;
    let mut bytes = Vec::new();
    while let Some(frame) = http_body_util::BodyExt::frame(&mut body).await {
        bytes.extend_from_slice(&frame.unwrap().into_data().unwrap());
    }
    Some(bytes)
}

#[tokio::test]
async fn a_clean_logo_is_redrawn_shown_and_replaces_the_previous_one() {
    let db = TestDb::new().await;
    let storage = testkit::storage().await;
    let clamav = testkit::clamav_addr();
    let tenant = db.tenant_a.id;
    let (admin, portal) = portal(&db, &db.tenant_a, "it-support").await;
    let owner = (tenant, portal.id, admin);
    let mut tx = begin_tenant_tx(&db.app_pool, tenant).await.unwrap();

    let large = png(960, 256);
    let first = upload(&mut tx, &storage, owner, Some(&large), large.len() as i64).await;
    assert_eq!(first.status, Status::Scanning);
    let scanned = portal_logos::scan(&mut tx, &storage, &clamav, first.id)
        .await
        .unwrap();
    assert_eq!(
        scanned,
        Scanned::Clean {
            width: 480,
            height: 128
        },
        "fits 480 × 128"
    );
    assert_eq!(
        portal_logos::scan(&mut tx, &storage, &clamav, first.id)
            .await
            .unwrap(),
        Scanned::Skipped,
        "scanned once"
    );
    let first = portal_logos::find(&mut tx, first.id).await.unwrap().unwrap();
    assert_eq!(first.status, Status::Clean);
    assert_eq!((first.width, first.height), (Some(480), Some(128)));
    let drawn = read_object(&storage, first.image_key.as_deref().unwrap())
        .await
        .unwrap();
    let drawn = image::load_from_memory_with_format(&drawn, image::ImageFormat::Png).unwrap();
    assert_eq!((drawn.width(), drawn.height()), (480, 128));

    // Shown with the color and the headline; the version moves.
    let (shown, removed) = portals::set_appearance(
        &mut tx,
        portal.id,
        Some(&[portal.version]),
        &appearance(Some(first.id)),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(removed.is_empty());
    assert_eq!(shown.version, portal.version + 1);
    assert_eq!(shown.brand_color.as_deref(), Some("#0b6e4f"));
    assert_eq!(
        shown.welcome.get("en").map(String::as_str),
        Some("How can we help?")
    );
    let logo = shown.logo.clone().unwrap();
    assert_eq!((logo.id, logo.width, logo.height), (first.id, 480, 128));
    assert_eq!(logo.image_key, first.image_key.clone().unwrap());
    let by_slug = portals::find_by_slug(&mut tx, "it-support")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_slug.logo, shown.logo);
    assert_eq!(
        portals::set_appearance(&mut tx, portal.id, Some(&[portal.version]), &appearance(None))
            .await
            .unwrap()
            .unwrap_err(),
        WriteConflict::VersionMismatch
    );

    // A small logo keeps its size and replaces the first, which goes.
    let small = png(120, 40);
    let second = upload(&mut tx, &storage, owner, Some(&small), small.len() as i64).await;
    assert_eq!(
        portal_logos::scan(&mut tx, &storage, &clamav, second.id)
            .await
            .unwrap(),
        Scanned::Clean {
            width: 120,
            height: 40
        }
    );
    let (shown, removed) = portals::set_appearance(&mut tx, portal.id, None, &appearance(Some(second.id)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(shown.logo.unwrap().id, second.id);
    assert_eq!(
        removed,
        vec![first.image_key.clone().unwrap()],
        "its image, to delete"
    );
    assert!(portal_logos::find(&mut tx, first.id).await.unwrap().is_none());

    // No logo, no color, no headline.
    let none = Appearance {
        brand_color: None,
        welcome: BTreeMap::new(),
        logo_id: None,
    };
    let (shown, removed) = portals::set_appearance(&mut tx, portal.id, None, &none)
        .await
        .unwrap()
        .unwrap();
    assert!(shown.logo.is_none() && shown.brand_color.is_none() && shown.welcome.is_empty());
    assert_eq!(removed.len(), 1);
    assert!(
        portal_logos::keys_of_portal(&mut tx, portal.id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn refused_logos_and_logos_not_ready_are_never_shown() {
    let db = TestDb::new().await;
    let storage = testkit::storage().await;
    let clamav = testkit::clamav_addr();
    let tenant = db.tenant_a.id;
    let (admin, portal) = portal(&db, &db.tenant_a, "help").await;
    let (_, other) = portal_of_same_tenant(&db, "other").await;
    let owner = (tenant, portal.id, admin);
    let mut tx = begin_tenant_tx(&db.app_pool, tenant).await.unwrap();
    let show = |logo: Uuid| appearance(Some(logo));

    let virus = testkit::eicar();
    let infected = upload(&mut tx, &storage, owner, Some(&virus), virus.len() as i64).await;
    let scanned = portal_logos::scan(&mut tx, &storage, &clamav, infected.id)
        .await
        .unwrap();
    assert!(
        matches!(scanned, Scanned::Infected(ref s) if s.contains("Eicar")),
        "{scanned:?}"
    );
    assert_eq!(
        portal_logos::find(&mut tx, infected.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        Status::Infected
    );

    let image = png(64, 64);
    let larger = upload(&mut tx, &storage, owner, Some(&image), image.len() as i64 - 1).await;
    let smaller = upload(&mut tx, &storage, owner, Some(&image), image.len() as i64 + 1).await;
    let text = b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>".to_vec();
    let svg = upload(&mut tx, &storage, owner, Some(&text), text.len() as i64).await;
    let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;".to_vec();
    let gif = upload(&mut tx, &storage, owner, Some(&gif), gif.len() as i64).await;
    for refused in [&larger, &smaller, &svg, &gif] {
        assert_eq!(
            portal_logos::scan(&mut tx, &storage, &clamav, refused.id)
                .await
                .unwrap(),
            Scanned::Rejected,
        );
    }
    let missing = upload(&mut tx, &storage, owner, None, 10).await;
    portal_logos::mark_uploaded(&mut tx, missing.id).await.unwrap();
    assert_eq!(
        portal_logos::scan(&mut tx, &storage, &clamav, missing.id)
            .await
            .unwrap(),
        Scanned::Rejected,
        "never uploaded"
    );
    for refused in [&infected, &larger, &smaller, &svg, &gif, &missing] {
        assert_eq!(
            portals::set_appearance(&mut tx, portal.id, None, &show(refused.id))
                .await
                .unwrap()
                .unwrap_err(),
            WriteConflict::LogoNotFound,
        );
    }

    // Still being uploaded, or scanned: not yet.
    let pending = upload(&mut tx, &storage, owner, None, 10).await;
    let scanning = upload(&mut tx, &storage, owner, Some(&image), image.len() as i64).await;
    for not_yet in [&pending, &scanning] {
        assert_eq!(
            portals::set_appearance(&mut tx, portal.id, None, &show(not_yet.id))
                .await
                .unwrap()
                .unwrap_err(),
            WriteConflict::LogoNotScanned,
        );
    }
    // A clean logo of another portal, or no logo at all.
    let foreign = upload(
        &mut tx,
        &storage,
        (tenant, other.id, admin),
        Some(&image),
        image.len() as i64,
    )
    .await;
    portal_logos::scan(&mut tx, &storage, &clamav, foreign.id)
        .await
        .unwrap();
    for wrong in [foreign.id, new_id()] {
        assert_eq!(
            portals::set_appearance(&mut tx, portal.id, None, &show(wrong))
                .await
                .unwrap()
                .unwrap_err(),
            WriteConflict::LogoNotFound,
        );
    }
    assert!(
        portals::find(&mut tx, portal.id)
            .await
            .unwrap()
            .unwrap()
            .logo
            .is_none()
    );

    // An upload that never came is forgotten; one being scanned stays.
    assert!(portal_logos::expire(&mut tx, pending.id).await.unwrap());
    assert!(portal_logos::find(&mut tx, pending.id).await.unwrap().is_none());
    assert!(!portal_logos::expire(&mut tx, scanning.id).await.unwrap());
    // Saving keeps the logo being scanned, removes the refused ones.
    let none = Appearance {
        brand_color: None,
        welcome: BTreeMap::new(),
        logo_id: None,
    };
    portals::set_appearance(&mut tx, portal.id, None, &none)
        .await
        .unwrap()
        .unwrap();
    let left: Vec<Uuid> = sqlx_ids(&mut tx, portal.id).await;
    assert_eq!(left, vec![scanning.id]);
}

/// Another portal of tenant A, with its own admin.
async fn portal_of_same_tenant(db: &TestDb, slug: &str) -> (Uuid, Portal) {
    portal(db, &db.tenant_a, slug).await
}

async fn sqlx_ids(conn: &mut PgConnection, portal: Uuid) -> Vec<Uuid> {
    infra::sqlx::query_scalar("SELECT id FROM portal_logo WHERE portal_id = $1 ORDER BY id")
        .bind(portal)
        .fetch_all(conn)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_rate_limit_of_a_portal_is_kept_without_a_new_version_and_logos_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let storage = testkit::storage().await;
    let (admin, portal) = portal(&db, &db.tenant_a, "desk").await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    assert_eq!(portals::rate_limit_of(&mut tx, "desk").await.unwrap(), Some(None));
    portals::set_rate_limit(&mut tx, portal.id, Some(42))
        .await
        .unwrap();
    assert_eq!(
        portals::rate_limit_of(&mut tx, "desk").await.unwrap(),
        Some(Some(42))
    );
    assert_eq!(portals::rate_limit_of(&mut tx, "nowhere").await.unwrap(), None);
    let found = portals::find(&mut tx, portal.id).await.unwrap().unwrap();
    assert_eq!(found.rate_limit_per_minute, Some(42));
    assert_eq!(
        found.version, portal.version,
        "set within the write of the settings"
    );
    let image = png(10, 10);
    let logo = upload(
        &mut tx,
        &storage,
        (db.tenant_a.id, portal.id, admin),
        Some(&image),
        image.len() as i64,
    )
    .await;
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert!(portal_logos::find(&mut tx, logo.id).await.unwrap().is_none());
    assert_eq!(portals::rate_limit_of(&mut tx, "desk").await.unwrap(), None);
    assert!(
        portal_logos::keys_of_portal(&mut tx, portal.id)
            .await
            .unwrap()
            .is_empty()
    );
}
