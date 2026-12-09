-- Appearance and quotas of request portals (specification §11, L13-US07).
--
-- * `brand_color`: the seed of the portal's Material 3 color scheme,
--   `#rrggbb` in lower case; none: the product's theme.
-- * `welcome`: the headline of the portal's home, `{"fr": …, "en": …}`;
--   none: the portal's name.
-- * `logo_id`: the logo shown in the portal's header, a clean
--   `portal_logo` of the portal.
-- * `rate_limit_per_minute`: requests a minute to the portal's routes
--   (`/api/v1/portal/<slug>/…`); none: `PORTAL_RATE_LIMIT_PER_MINUTE`.
--
-- A logo is uploaded by the browser to the storage (`upload_key`), scanned
-- by the antivirus, then re-encoded by the worker into a bounded PNG
-- (`image_key`) whose size it records; the upload is then removed.

ALTER TABLE portal
    ADD COLUMN brand_color text CHECK (brand_color ~ '^#[0-9a-f]{6}$'),
    ADD COLUMN welcome jsonb CHECK (jsonb_typeof(welcome) = 'object'),
    ADD COLUMN logo_id uuid,
    ADD COLUMN rate_limit_per_minute integer CHECK (rate_limit_per_minute BETWEEN 1 AND 100000);

CREATE TABLE portal_logo (
    id          uuid PRIMARY KEY,
    tenant_id   uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    portal_id   uuid NOT NULL,
    -- Announced at upload, checked once uploaded.
    size        bigint NOT NULL CHECK (size > 0),
    status      text NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'scanning', 'clean', 'infected', 'rejected')),
    upload_key  text NOT NULL,
    -- Once clean: the re-encoded image and its size in pixels.
    image_key   text,
    width       integer CHECK (width > 0),
    height      integer CHECK (height > 0),
    -- The signature the antivirus found.
    signature   text,
    uploaded_by uuid REFERENCES account (id) ON DELETE SET NULL,
    scanned_at  timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    CONSTRAINT portal_logo_clean_is_known CHECK (
        status <> 'clean' OR (image_key IS NOT NULL AND width IS NOT NULL AND height IS NOT NULL)
    ),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX portal_logo_portal_idx ON portal_logo (tenant_id, portal_id);
SELECT app_setup_business_table('portal_logo');

ALTER TABLE portal
    ADD CONSTRAINT portal_logo_fk FOREIGN KEY (tenant_id, logo_id)
        REFERENCES portal_logo (tenant_id, id) ON DELETE SET NULL (logo_id);
