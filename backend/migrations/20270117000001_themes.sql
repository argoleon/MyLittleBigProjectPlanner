-- Custom themes of the internal application (rules: `domain::themes`).
--
-- * `theme`: those of an organization, made by its admins for its members.
-- * `account_theme`: those of an account, in every organization.
-- * `theme_default`: what an organization shows to those who chose nothing;
--   no row: the standard theme.
-- * `theme_choice`: what a member chose in an organization; no row: its
--   default. Deleting a theme deletes the rows naming it: back to the default.

CREATE TABLE theme (
    id            uuid PRIMARY KEY,
    tenant_id     uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    name          text NOT NULL CHECK (length(name) BETWEEN 1 AND 60 AND name = btrim(name)),
    mode          text NOT NULL CHECK (mode IN ('simple', 'advanced')),
    corners       text NOT NULL CHECK (corners IN ('round', 'sharp')),
    primary_color text NOT NULL CHECK (primary_color ~ '^#[0-9a-f]{6}$'),
    accent_color  text CHECK (accent_color ~ '^#[0-9a-f]{6}$'),
    -- {"light": {"background": "#rrggbb", …}, "dark": {…}}
    colors        jsonb CHECK (jsonb_typeof(colors) = 'object'),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK ((mode = 'advanced') = (colors IS NOT NULL))
);
CREATE UNIQUE INDEX theme_tenant_name_idx ON theme (tenant_id, lower(name));
SELECT app_setup_business_table('theme');

-- Not tenant data: row-level security keys it on the signed-in account.
CREATE TABLE account_theme (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    name          text NOT NULL CHECK (length(name) BETWEEN 1 AND 60 AND name = btrim(name)),
    mode          text NOT NULL CHECK (mode IN ('simple', 'advanced')),
    corners       text NOT NULL CHECK (corners IN ('round', 'sharp')),
    primary_color text NOT NULL CHECK (primary_color ~ '^#[0-9a-f]{6}$'),
    accent_color  text CHECK (accent_color ~ '^#[0-9a-f]{6}$'),
    colors        jsonb CHECK (jsonb_typeof(colors) = 'object'),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    -- Target of theme_choice's foreign key: one's own themes only.
    UNIQUE (account_id, id),
    CHECK ((mode = 'advanced') = (colors IS NOT NULL))
);
CREATE UNIQUE INDEX account_theme_name_idx ON account_theme (account_id, lower(name));
ALTER TABLE account_theme ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_theme FORCE ROW LEVEL SECURITY;
CREATE POLICY account_theme_own ON account_theme TO mlbpp_app
    USING (account_id = app_current_account()) WITH CHECK (account_id = app_current_account());
CREATE POLICY account_theme_platform ON account_theme TO mlbpp_owner USING (true) WITH CHECK (true);
GRANT SELECT, INSERT, UPDATE, DELETE ON account_theme TO mlbpp_app;
CREATE TRIGGER touch_updated_at BEFORE UPDATE ON account_theme
    FOR EACH ROW EXECUTE FUNCTION app_touch_updated_at();

CREATE TABLE theme_default (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    kind       text NOT NULL CHECK (kind IN ('standard', 'sharp', 'organization')),
    theme_id   uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    version    bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id),
    FOREIGN KEY (tenant_id, theme_id) REFERENCES theme (tenant_id, id) ON DELETE CASCADE,
    CHECK ((kind = 'organization') = (theme_id IS NOT NULL))
);
SELECT app_setup_business_table('theme_default');

CREATE TABLE theme_choice (
    id                uuid PRIMARY KEY,
    tenant_id         uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    account_id        uuid NOT NULL,
    kind              text NOT NULL CHECK (kind IN ('standard', 'sharp', 'organization', 'personal')),
    theme_id          uuid,
    personal_theme_id uuid,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    version           bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, account_id),
    -- Goes with the membership.
    FOREIGN KEY (tenant_id, account_id) REFERENCES membership (tenant_id, account_id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, theme_id) REFERENCES theme (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, personal_theme_id) REFERENCES account_theme (account_id, id) ON DELETE CASCADE,
    CHECK ((kind = 'organization') = (theme_id IS NOT NULL)),
    CHECK ((kind = 'personal') = (personal_theme_id IS NOT NULL))
);
CREATE INDEX theme_choice_theme_idx ON theme_choice (tenant_id, theme_id);
CREATE INDEX theme_choice_personal_theme_idx ON theme_choice (personal_theme_id);
SELECT app_setup_business_table('theme_choice');

-- An erased account keeps no theme: their names are free text.
CREATE FUNCTION app_forget_account_themes() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    DELETE FROM public.account_theme WHERE account_id = NEW.id;
    RETURN NULL;
END
$$;
REVOKE EXECUTE ON FUNCTION app_forget_account_themes() FROM PUBLIC;
CREATE TRIGGER forget_account_themes AFTER UPDATE OF erased_at ON account
    FOR EACH ROW WHEN (OLD.erased_at IS NULL AND NEW.erased_at IS NOT NULL)
    EXECUTE FUNCTION app_forget_account_themes();

-- The export of personal data adds the account's themes (the rest is
-- unchanged).
CREATE OR REPLACE FUNCTION app_my_personal_data() RETURNS jsonb
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT jsonb_build_object(
        'account', jsonb_build_object(
            'id', a.id,
            'email', a.email,
            'displayName', a.display_name,
            'createdAt', a.created_at,
            'passwordChangedAt', a.password_changed_at,
            'hasPassword', a.password_hash IS NOT NULL
        ),
        'preferences', jsonb_build_object('locale', a.locale, 'timeZone', a.time_zone),
        'twoStepVerification', jsonb_build_object(
            'enabled', EXISTS (SELECT 1 FROM public.account_mfa f WHERE f.account_id = a.id AND f.enabled_at IS NOT NULL),
            'backupCodesLeft', (SELECT count(*) FROM public.account_backup_code c
                                WHERE c.account_id = a.id AND c.used_at IS NULL)
        ),
        'memberships', COALESCE((
            SELECT jsonb_agg(jsonb_build_object(
                'tenant', jsonb_build_object('id', t.id, 'slug', t.slug, 'name', t.name),
                'accountType', m.account_type,
                'tenantRole', m.tenant_role,
                'status', m.status,
                'localAccount', m.local_account,
                'memberSince', m.created_at,
                'groups', COALESCE((
                    SELECT jsonb_agg(g.name ORDER BY g.name)
                    FROM public.group_member gm
                    JOIN public."group" g ON g.tenant_id = gm.tenant_id AND g.id = gm.group_id
                    WHERE gm.tenant_id = m.tenant_id AND gm.account_id = a.id
                ), '[]'::jsonb)
            ) ORDER BY t.name, t.id)
            FROM public.membership m
            JOIN public.tenant t ON t.id = m.tenant_id
            WHERE m.account_id = a.id
        ), '[]'::jsonb),
        'themes', COALESCE((
            SELECT jsonb_agg(jsonb_build_object(
                'name', p.name,
                'mode', p.mode,
                'corners', p.corners,
                'primaryColor', p.primary_color,
                'accentColor', p.accent_color,
                'colors', p.colors,
                'createdAt', p.created_at
            ) ORDER BY p.created_at, p.id)
            FROM public.account_theme p
            WHERE p.account_id = a.id
        ), '[]'::jsonb)
    )
    FROM public.account a
    WHERE a.id = app_current_account() AND a.erased_at IS NULL
$$;
