-- The OAuth 2.1 authorization server of each tenant (specification §15 and
-- §16, L15-US03): third-party applications, MCP clients among them, act
-- on behalf of a member who authorized them. Rules in `domain::oauth`.
--
-- * Each tenant is its own authorization server: clients, consents, codes
--   and tokens belong to one tenant, under row-level security.
-- * A client is registered by a tenant admin, or registers itself (public
--   clients only, `dynamic`) unless the admin turned that off.
-- * A grant is a member's consent to a client, with the scopes they chose.
--   One active grant per member and client; revoking it (My account) stops
--   every token issued under it at once.
-- * Codes, access tokens and refresh tokens are stored as SHA-256 hashes of
--   their 256-bit random values only. Every authorization starts a family
--   (`family_id`, the id of its code); a refresh token is replaced at each
--   use, and presenting a used one revokes its whole family.
-- * Deleting a client deletes its grants and tokens.

CREATE TABLE oauth_client (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    -- Public identifier the application sends.
    client_id    text NOT NULL CHECK (client_id ~ '^mlbpp_client_[A-Za-z0-9_-]{22}$'),
    name         text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    redirect_uris text[] NOT NULL CHECK (cardinality(redirect_uris) BETWEEN 1 AND 10),
    kind         text NOT NULL CHECK (kind IN ('public', 'confidential')),
    secret_hash  bytea CHECK (length(secret_hash) = 32),
    -- Registered by itself (RFC 7591) rather than by an admin.
    dynamic      boolean NOT NULL DEFAULT false,
    -- The admin who registered it; none for a dynamic client.
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, client_id),
    CHECK ((kind = 'confidential') = (secret_hash IS NOT NULL)),
    CHECK (NOT dynamic OR kind = 'public')
);
SELECT app_setup_business_table('oauth_client');
CREATE POLICY oauth_client_owner ON oauth_client TO mlbpp_owner USING (true) WITH CHECK (true);

CREATE TABLE oauth_grant (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    account_id   uuid NOT NULL,
    client_id    uuid NOT NULL REFERENCES oauth_client (id) ON DELETE CASCADE,
    scopes       text[] NOT NULL CHECK (
                     cardinality(scopes) > 0
                     AND scopes <@ ARRAY[
                         'tickets:read', 'tickets:write', 'projects:read', 'projects:write',
                         'workload:read', 'workload:write', 'time:read', 'time:write',
                         'dashboards:read', 'dashboards:write',
                         'notifications:read', 'notifications:write', 'admin'
                     ]::text[]),
    granted_at   timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    revoked_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, account_id) REFERENCES membership (tenant_id, account_id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX oauth_grant_active_idx ON oauth_grant (tenant_id, account_id, client_id)
    WHERE revoked_at IS NULL;
SELECT app_setup_business_table('oauth_grant');
CREATE POLICY oauth_grant_owner ON oauth_grant TO mlbpp_owner USING (true) WITH CHECK (true);

CREATE TABLE oauth_code (
    id             uuid PRIMARY KEY,
    tenant_id      uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    grant_id       uuid NOT NULL REFERENCES oauth_grant (id) ON DELETE CASCADE,
    code_hash      bytea NOT NULL CHECK (length(code_hash) = 32),
    redirect_uri   text NOT NULL,
    code_challenge text NOT NULL CHECK (code_challenge ~ '^[A-Za-z0-9_-]{43}$'),
    scopes         text[] NOT NULL CHECK (cardinality(scopes) > 0),
    expires_at     timestamptz NOT NULL,
    -- Single use: set once, when exchanged.
    used_at        timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, code_hash)
);
SELECT app_setup_business_table('oauth_code');

CREATE TABLE oauth_refresh_token (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    grant_id     uuid NOT NULL REFERENCES oauth_grant (id) ON DELETE CASCADE,
    family_id    uuid NOT NULL,
    token_hash   bytea NOT NULL CHECK (length(token_hash) = 32),
    scopes       text[] NOT NULL CHECK (cardinality(scopes) > 0),
    expires_at   timestamptz NOT NULL,
    -- Replaced by a new one: presenting it again revokes the family.
    used_at      timestamptz,
    revoked_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, token_hash)
);
CREATE INDEX oauth_refresh_token_family_idx ON oauth_refresh_token (tenant_id, family_id);
SELECT app_setup_business_table('oauth_refresh_token');

CREATE TABLE oauth_access_token (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    grant_id     uuid NOT NULL REFERENCES oauth_grant (id) ON DELETE CASCADE,
    family_id    uuid NOT NULL,
    token_hash   bytea NOT NULL CHECK (length(token_hash) = 32),
    scopes       text[] NOT NULL CHECK (cardinality(scopes) > 0),
    expires_at   timestamptz NOT NULL,
    revoked_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, token_hash)
);
CREATE INDEX oauth_access_token_family_idx ON oauth_access_token (tenant_id, family_id);
SELECT app_setup_business_table('oauth_access_token');

-- Whether applications may register themselves (RFC 7591), as MCP clients
-- do. On unless the tenant admin turns it off.
ALTER TABLE tenant_auth_policy
    ADD COLUMN oauth_dynamic_registration boolean NOT NULL DEFAULT true;

-- The applications the signed-in account authorized, revoked grants left
-- out, in every active tenant it is a member of.
CREATE FUNCTION app_my_oauth_grants()
    RETURNS TABLE (
        id uuid, tenant_id uuid, tenant_slug text, tenant_name text,
        client_name text, client_dynamic boolean, scopes text[],
        granted_at timestamptz, last_used_at timestamptz
    )
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT g.id, t.id, t.slug, t.name, c.name, c.dynamic, g.scopes, g.granted_at, g.last_used_at
    FROM public.oauth_grant g
    JOIN public.oauth_client c ON c.id = g.client_id
    JOIN public.tenant t ON t.id = g.tenant_id
    WHERE g.account_id = app_current_account()
      AND g.revoked_at IS NULL
      AND t.status = 'active'
    ORDER BY g.granted_at DESC, g.id DESC
$$;
REVOKE EXECUTE ON FUNCTION app_my_oauth_grants() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_my_oauth_grants() TO mlbpp_app;

-- Revokes one of the signed-in account's grants, in any of its tenants:
-- every token issued under it stops working. False when it has no such
-- grant, or it is already revoked.
CREATE FUNCTION app_revoke_my_oauth_grant(p_id uuid) RETURNS boolean
    LANGUAGE sql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    WITH revoked AS (
        UPDATE public.oauth_grant SET revoked_at = now()
        WHERE id = p_id
          AND account_id = app_current_account()
          AND revoked_at IS NULL
        RETURNING 1
    )
    SELECT EXISTS (SELECT 1 FROM revoked)
$$;
REVOKE EXECUTE ON FUNCTION app_revoke_my_oauth_grant(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_revoke_my_oauth_grant(uuid) TO mlbpp_app;
