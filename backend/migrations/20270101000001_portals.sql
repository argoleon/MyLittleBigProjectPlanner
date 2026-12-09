-- Request portals (specification §11, L13-US01): a portal is attached to a
-- project and reached at `/portal/<slug>` on the tenant's host.
--
-- * The slug is unique in the tenant; the application lets it change only
--   while the portal is unpublished, so a published address never breaks.
-- * The visibility decides who gets in; anonymous access only makes sense
--   for a Public portal, self sign-up for a Public or Authenticated one:
--   the constraints refuse the other combinations.
-- * A portal is a draft until published (`published_at`); only unpublished
--   portals are deleted. Appearance (logo, colors, welcome text) comes with
--   L13-US07.

CREATE TABLE portal (
    id                  uuid PRIMARY KEY,
    tenant_id           uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    project_id          uuid NOT NULL,
    name                text NOT NULL CHECK (length(name) BETWEEN 1 AND 100 AND name = btrim(name)),
    slug                text NOT NULL CHECK (length(slug) BETWEEN 2 AND 40 AND slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    visibility          text NOT NULL DEFAULT 'internal'
                        CHECK (visibility IN ('public', 'authenticated', 'internal', 'invitation_only')),
    anonymous_enabled   boolean NOT NULL DEFAULT false,
    self_signup_enabled boolean NOT NULL DEFAULT false,
    published_at        timestamptz,
    created_by          uuid REFERENCES account (id) ON DELETE SET NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    version             bigint NOT NULL DEFAULT 1,
    CONSTRAINT portal_anonymous_public CHECK (NOT anonymous_enabled OR visibility = 'public'),
    CONSTRAINT portal_signup_visibility CHECK (NOT self_signup_enabled OR visibility IN ('public', 'authenticated')),
    -- Target of tenant-checked foreign keys (request types, L13-US02).
    UNIQUE (tenant_id, id),
    -- A project of the same tenant (the application checks the node type).
    FOREIGN KEY (tenant_id, project_id) REFERENCES node (tenant_id, id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX portal_tenant_slug_idx ON portal (tenant_id, slug);
CREATE INDEX portal_project_idx ON portal (tenant_id, project_id);
SELECT app_setup_business_table('portal');
