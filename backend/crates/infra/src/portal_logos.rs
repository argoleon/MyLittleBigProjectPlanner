//! Logos of request portals (`portal_logo`, L13-US07). The browser uploads
//! a logo to the storage through a presigned URL, like an attachment
//! (`crate::attachments`); the worker scans it with the antivirus, then
//! re-encodes it into a PNG fitting the portal's header
//! ([`domain::portal_branding::fitted_size`]) and removes the upload: only
//! an image the server drew itself is ever served.

use domain::attachments::{ImageKind, Status};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::attachments::delete_objects_later;

/// Job scanning and re-encoding an uploaded logo.
pub const SCAN_JOB: &str = "portal_logo.scan";
/// Job removing a logo whose upload never came.
pub const EXPIRE_JOB: &str = "portal_logo.expire";

/// Payload of [`SCAN_JOB`] and [`EXPIRE_JOB`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogoJob {
    pub logo_id: Uuid,
}

/// The key of an uploaded logo of `tenant`.
pub fn upload_key(tenant: Uuid, logo: Uuid) -> String {
    format!("{tenant}/portal-logos/{logo}/upload")
}

/// The key of the re-encoded image of a logo of `tenant`.
pub fn image_key(tenant: Uuid, logo: Uuid) -> String {
    format!("{tenant}/portal-logos/{logo}.png")
}

/// A logo as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    pub id: Uuid,
    pub portal_id: Uuid,
    pub size: i64,
    pub status: Status,
    pub upload_key: String,
    pub image_key: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub signature: Option<String>,
    pub created_at: OffsetDateTime,
}

struct Row {
    id: Uuid,
    portal_id: Uuid,
    size: i64,
    status: String,
    upload_key: String,
    image_key: Option<String>,
    width: Option<i32>,
    height: Option<i32>,
    signature: Option<String>,
    created_at: OffsetDateTime,
}

impl From<Row> for Logo {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            portal_id: r.portal_id,
            size: r.size,
            // The column's constraint lists the statuses.
            status: Status::parse(&r.status).unwrap_or(Status::Rejected),
            upload_key: r.upload_key,
            image_key: r.image_key,
            width: r.width,
            height: r.height,
            signature: r.signature,
            created_at: r.created_at,
        }
    }
}

/// Records the logo `id` of `portal` in the current tenant, pending its
/// upload of `size` bytes to `upload_key`.
pub async fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    portal: Uuid,
    size: i64,
    upload_key: &str,
    uploaded_by: Uuid,
) -> Result<Logo, sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO portal_logo (id, tenant_id, portal_id, size, upload_key, uploaded_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5)
        "#,
        id,
        portal,
        size,
        upload_key,
        uploaded_by
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// The logo `id`.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<Logo>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT id, portal_id, size, status, upload_key, image_key, width, height, signature, created_at
        FROM portal_logo WHERE id = $1
        "#,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(Logo::from))
}

/// The logo `id`, locked until the end of the transaction.
pub async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Option<Logo>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT id, portal_id, size, status, upload_key, image_key, width, height, signature, created_at
        FROM portal_logo WHERE id = $1 FOR UPDATE
        "#,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(Logo::from))
}

/// Marks the logo `id` uploaded: to be scanned.
pub async fn mark_uploaded(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE portal_logo SET status = 'scanning', version = version + 1 WHERE id = $1 AND status = 'pending'",
        id
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Removes the logos of `portal` but `keep` that are no longer being
/// uploaded nor scanned; the keys of their images, to delete from the
/// storage (their uploads are gone already).
pub async fn remove_others(
    conn: &mut PgConnection,
    portal: Uuid,
    keep: Option<Uuid>,
) -> Result<Vec<String>, sqlx::Error> {
    let keys = sqlx::query_scalar!(
        r#"
        DELETE FROM portal_logo
        WHERE portal_id = $1 AND id IS DISTINCT FROM $2 AND status NOT IN ('pending', 'scanning')
        RETURNING image_key
        "#,
        portal,
        keep
    )
    .fetch_all(conn)
    .await?;
    Ok(keys.into_iter().flatten().collect())
}

/// Every key the logos of `portal` hold in the storage, uploads included:
/// to delete with the portal.
pub async fn keys_of_portal(conn: &mut PgConnection, portal: Uuid) -> Result<Vec<String>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT upload_key, image_key FROM portal_logo WHERE portal_id = $1",
        portal
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .flat_map(|r| std::iter::once(r.upload_key).chain(r.image_key))
        .collect())
}

/// Forgets the logo `id` if its upload never came; whether it did.
pub async fn expire(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let Some(logo) = lock(conn, id).await? else {
        return Ok(false);
    };
    if logo.status != Status::Pending {
        return Ok(false);
    }
    sqlx::query!("DELETE FROM portal_logo WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    delete_objects_later(conn, &[logo.upload_key]).await?;
    Ok(true)
}

// --- Scanning ----------------------------------------------------------------

/// What came of scanning a logo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scanned {
    /// Clean, re-encoded to this size.
    Clean { width: u32, height: u32 },
    /// The signature the antivirus found.
    Infected(String),
    /// Missing, not the size announced, or not a PNG, JPEG or WebP image
    /// within the limits.
    Rejected,
    /// Not waiting for a scan (scanned already, removed): nothing done.
    Skipped,
}

/// The logo `bytes` of `kind` re-encoded as a PNG fitting the header, and
/// its size; none if it is not an image within the limits.
pub fn reencode(bytes: &[u8], kind: ImageKind) -> Option<(Vec<u8>, u32, u32)> {
    use domain::portal_branding::{LOGO_SOURCE_MAX_PIXELS, fitted_size};
    use image::imageops::FilterType;
    use image::{ImageFormat, ImageReader, Limits};
    let format = match kind {
        ImageKind::Png => ImageFormat::Png,
        ImageKind::Jpeg => ImageFormat::Jpeg,
        ImageKind::WebP => ImageFormat::WebP,
        ImageKind::Gif => return None,
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(LOGO_SOURCE_MAX_PIXELS);
    limits.max_image_height = Some(LOGO_SOURCE_MAX_PIXELS);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), format);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let (width, height) = fitted_size(image.width(), image.height());
    let image = if (width, height) == (image.width(), image.height()) {
        image
    } else {
        image.resize_exact(width, height, FilterType::Lanczos3)
    };
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some((png, width, height))
}

/// Records the logo `id` infected (`signature`) or rejected, and queues
/// the removal of its upload.
async fn refuse(
    conn: &mut PgConnection,
    logo: &Logo,
    signature: Option<String>,
) -> Result<Scanned, crate::attachments::ScanError> {
    let status = if signature.is_some() {
        Status::Infected
    } else {
        Status::Rejected
    };
    sqlx::query!(
        r#"
        UPDATE portal_logo SET status = $2, signature = $3, scanned_at = now(), version = version + 1
        WHERE id = $1
        "#,
        logo.id,
        status.as_str(),
        signature
    )
    .execute(&mut *conn)
    .await?;
    delete_objects_later(conn, std::slice::from_ref(&logo.upload_key)).await?;
    Ok(signature.map_or(Scanned::Rejected, Scanned::Infected))
}

/// Scans the logo `id` of the current tenant: reads its upload from
/// `storage` while the antivirus at `clamav` checks it, re-encodes a clean
/// image and stores it, then removes the upload; or records the logo
/// infected or rejected. Runs in the job's transaction; idempotent.
pub async fn scan(
    conn: &mut PgConnection,
    storage: &crate::storage::Storage,
    clamav: &str,
    id: Uuid,
) -> Result<Scanned, crate::attachments::ScanError> {
    use crate::attachments::ScanError;
    use http_body_util::BodyExt;

    let Some(logo) = lock(conn, id).await? else {
        return Ok(Scanned::Skipped);
    };
    if logo.status != Status::Scanning {
        return Ok(Scanned::Skipped);
    }
    let declared = usize::try_from(logo.size).unwrap_or(0);
    let Some(mut body) = storage.read(&logo.upload_key).await? else {
        return refuse(conn, &logo, None).await;
    };
    let mut antivirus = crate::antivirus::Scan::start(clamav).await?;
    let mut bytes: Vec<u8> = Vec::with_capacity(declared);
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| ScanError::Read(e.to_string()))?;
        let Ok(chunk) = frame.into_data() else {
            continue;
        };
        if bytes.len() + chunk.len() > declared {
            // Larger than announced: not read further.
            return refuse(conn, &logo, None).await;
        }
        antivirus.send(&chunk).await?;
        bytes.extend_from_slice(&chunk);
    }
    let verdict = antivirus.finish().await?;
    if bytes.len() != declared {
        return refuse(conn, &logo, None).await;
    }
    match verdict {
        crate::antivirus::Verdict::Clean => {}
        crate::antivirus::Verdict::Infected(signature) => return refuse(conn, &logo, Some(signature)).await,
        crate::antivirus::Verdict::Unscanned => return refuse(conn, &logo, None).await,
    }
    let Some(kind) = ImageKind::sniff(&bytes).filter(|k| domain::portal_branding::logo_kind_accepted(*k))
    else {
        return refuse(conn, &logo, None).await;
    };
    let made = tokio::task::spawn_blocking(move || reencode(&bytes, kind))
        .await
        .ok()
        .flatten();
    let Some((png, width, height)) = made else {
        return refuse(conn, &logo, None).await;
    };
    let tenant: Uuid = sqlx::query_scalar!(r#"SELECT app_current_tenant() AS "tenant!""#)
        .fetch_one(&mut *conn)
        .await?;
    let key = image_key(tenant, id);
    storage.write(&key, png.into(), "image/png").await?;
    let (w, h) = (
        i32::try_from(width).unwrap_or(i32::MAX),
        i32::try_from(height).unwrap_or(i32::MAX),
    );
    sqlx::query!(
        r#"
        UPDATE portal_logo
        SET status = 'clean', image_key = $2, width = $3, height = $4, scanned_at = now(), version = version + 1
        WHERE id = $1
        "#,
        id,
        key,
        w,
        h
    )
    .execute(&mut *conn)
    .await?;
    delete_objects_later(conn, std::slice::from_ref(&logo.upload_key)).await?;
    Ok(Scanned::Clean { width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba([11, 110, 79, 255]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encodes");
        bytes
    }

    #[test]
    fn keys_stay_under_the_tenant_and_the_logo() {
        let (tenant, logo) = (Uuid::nil(), Uuid::max());
        assert_eq!(
            upload_key(tenant, logo),
            format!("{tenant}/portal-logos/{logo}/upload")
        );
        assert_eq!(
            image_key(tenant, logo),
            format!("{tenant}/portal-logos/{logo}.png")
        );
    }

    #[test]
    fn a_large_logo_is_redrawn_to_fit_the_header() {
        let (bytes, width, height) = reencode(&png(960, 256), ImageKind::Png).expect("re-encoded");
        assert_eq!((width, height), (480, 128));
        let back = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).expect("a PNG");
        assert_eq!((back.width(), back.height()), (480, 128));
    }

    #[test]
    fn a_small_logo_keeps_its_size() {
        let (_, width, height) = reencode(&png(120, 40), ImageKind::Png).expect("re-encoded");
        assert_eq!((width, height), (120, 40));
    }

    #[test]
    fn anything_but_a_readable_image_is_refused() {
        assert_eq!(
            reencode(b"<svg xmlns='http://www.w3.org/2000/svg'/>", ImageKind::Png),
            None
        );
        assert_eq!(reencode(&png(10, 10), ImageKind::Gif), None);
        let mut truncated = png(50, 50);
        truncated.truncate(30);
        assert_eq!(reencode(&truncated, ImageKind::Png), None);
    }
}
