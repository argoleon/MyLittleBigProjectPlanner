//! Integration tests against a real S3-compatible storage (SeaweedFS) and a
//! real ClamAV: presigned uploads and downloads on the application's
//! origin, the size the storage enforces, downloads served as attachments,
//! a tenant's files removed by prefix; the antivirus telling EICAR from a
//! clean file.

#![allow(clippy::unwrap_used)]

use infra::antivirus::{self, Verdict};
use infra::id::new_id;
use infra::storage::{content_disposition, upload_key};

/// The host the browser reached the application through: presigned URLs
/// are signed for it, and the reverse proxy keeps it when it forwards
/// `/<bucket>/` to the storage.
const HOST: &str = "planner.example.test:8443";

/// Sends a request for the relative presigned `url` to the storage itself,
/// with the Host the browser would send.
fn through_proxy(client: &reqwest::Client, method: reqwest::Method, url: &str) -> reqwest::RequestBuilder {
    let endpoint = std::env::var("TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:58333".to_owned());
    client
        .request(method, format!("{endpoint}{url}"))
        .header("host", HOST)
}

#[tokio::test]
async fn a_large_object_is_written_in_parts() {
    let storage = testkit::storage().await;
    storage.ensure_bucket().await.unwrap();
    let object = infra::storage::tenant_export_key(new_id(), new_id());
    let first = vec![b'a'; 5 * 1024 * 1024];
    let upload = storage.start_upload(&object).await.unwrap();
    let etags = [
        storage
            .upload_part(&object, &upload, 1, first.clone().into())
            .await
            .unwrap(),
        storage
            .upload_part(&object, &upload, 2, b"end".to_vec().into())
            .await
            .unwrap(),
    ];
    // Nothing to read until every part is there.
    assert_eq!(storage.size_of(&object).await.unwrap(), None);
    storage.finish_upload(&object, &upload, &etags).await.unwrap();
    assert_eq!(
        storage.size_of(&object).await.unwrap(),
        Some(first.len() as u64 + 3)
    );

    // Given up: nothing is left, and giving up twice is fine.
    let other = infra::storage::tenant_export_key(new_id(), new_id());
    let upload = storage.start_upload(&other).await.unwrap();
    storage
        .upload_part(&other, &upload, 1, b"part".to_vec().into())
        .await
        .unwrap();
    storage.abort_upload(&other, &upload).await.unwrap();
    storage.abort_upload(&other, &upload).await.unwrap();
    assert_eq!(storage.size_of(&other).await.unwrap(), None);
    assert!(
        storage
            .finish_upload(&other, &upload, &["\"etag\"".to_owned()])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn files_go_up_and_down_through_presigned_urls_of_the_browsers_origin() {
    let storage = testkit::storage().await;
    storage.ensure_bucket().await.unwrap();
    let client = reqwest::Client::new();
    let tenant = new_id();
    let key = upload_key(tenant, new_id());
    let content = b"Recette OIDC: OK".to_vec();

    let url = storage.upload_url(HOST, &key, content.len() as u64).unwrap();
    assert!(
        url.starts_with(&format!("/{}/{tenant}/uploads/", testkit::TEST_BUCKET)),
        "a path on the browser's origin: {url}"
    );
    // Another size than the one signed: refused.
    let refused = through_proxy(&client, reqwest::Method::PUT, &url)
        .body(b"more than announced".to_vec())
        .send()
        .await
        .unwrap();
    assert!(refused.status().is_client_error(), "{}", refused.status());
    assert_eq!(storage.size_of(&key).await.unwrap(), None);
    let uploaded = through_proxy(&client, reqwest::Method::PUT, &url)
        .body(content.clone())
        .send()
        .await
        .unwrap();
    assert!(
        uploaded.status().is_success(),
        "{}",
        uploaded.text().await.unwrap()
    );
    assert_eq!(storage.size_of(&key).await.unwrap(), Some(content.len() as u64));

    // Read back as a download, whatever was uploaded.
    let disposition = content_disposition("attachment", "Recette été.txt");
    let url = storage
        .download_url(HOST, &key, "application/octet-stream", &disposition)
        .unwrap();
    let read = through_proxy(&client, reqwest::Method::GET, &url)
        .send()
        .await
        .unwrap();
    assert!(read.status().is_success());
    assert_eq!(read.headers()["content-disposition"], disposition.as_str());
    assert_eq!(read.headers()["content-type"], "application/octet-stream");
    assert_eq!(read.bytes().await.unwrap().as_ref(), content.as_slice());
    // A tampered URL is refused.
    let tampered = url.replace("/uploads/", "/thumbnails/");
    let forbidden = through_proxy(&client, reqwest::Method::GET, &tampered)
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), 403);
    // Signed for another host than the one used: refused.
    let endpoint = std::env::var("TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:58333".to_owned());
    let elsewhere = client
        .get(format!("{endpoint}{url}"))
        .header("host", "other.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(elsewhere.status(), 403);

    // The services write and read directly; a tenant's files go by prefix.
    let other = format!("{tenant}/thumbnails/x.png");
    storage
        .write(&other, b"png".to_vec().into(), "image/png")
        .await
        .unwrap();
    let mut keys = storage.keys(&format!("{tenant}/")).await.unwrap();
    keys.sort();
    assert_eq!(keys, [other.clone(), key.clone()]);
    let another_tenant = upload_key(new_id(), new_id());
    storage
        .write(&another_tenant, b"kept".to_vec().into(), "text/plain")
        .await
        .unwrap();
    assert_eq!(storage.delete_prefix(&format!("{tenant}/")).await.unwrap(), 2);
    assert!(storage.keys(&format!("{tenant}/")).await.unwrap().is_empty());
    assert_eq!(
        storage.size_of(&another_tenant).await.unwrap(),
        Some(4),
        "other tenants untouched"
    );
    storage.delete(&another_tenant).await.unwrap();
    storage.delete(&another_tenant).await.unwrap();
}

#[tokio::test]
async fn the_antivirus_finds_the_test_virus_and_passes_a_clean_file() {
    let address = testkit::clamav_addr();
    assert_eq!(
        antivirus::scan(&address, &testkit::eicar()).await.unwrap(),
        Verdict::Infected("Eicar-Test-Signature.UNOFFICIAL".to_owned())
    );
    assert_eq!(antivirus::scan(&address, b"Hello").await.unwrap(), Verdict::Clean);
    // Sent in parts, as the scan job streams a file.
    let mut scan = antivirus::Scan::start(&address).await.unwrap();
    let eicar = testkit::eicar();
    scan.send(&eicar[..20]).await.unwrap();
    scan.send(&eicar[20..]).await.unwrap();
    assert!(matches!(scan.finish().await.unwrap(), Verdict::Infected(_)));
}

/// `content` compressed `depth` times over.
fn nested_archives(content: &[u8], depth: usize) -> Vec<u8> {
    (0..depth).fold(content.to_vec(), |inner, _| {
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gzip, &inner).unwrap();
        gzip.finish().unwrap()
    })
}

#[tokio::test]
async fn a_file_the_antivirus_does_not_look_into_to_the_end_is_not_clean() {
    let address = testkit::clamav_addr();
    assert!(matches!(
        antivirus::scan(&address, &nested_archives(&testkit::eicar(), 3))
            .await
            .unwrap(),
        Verdict::Infected(_)
    ));
    // Deeper than clamd goes: it cannot tell.
    assert_eq!(
        antivirus::scan(&address, &nested_archives(&testkit::eicar(), 40))
            .await
            .unwrap(),
        Verdict::Unscanned
    );
}
