-- Personal API tokens (specification §15, L15-US01): scripts call the API
-- with a member's token instead of a session.
--
-- * A token belongs to one member of one tenant, and goes with the
--   membership. It acts with its owner's permissions, narrowed to its
--   scopes (`domain::api_tokens::Scope`).
-- * Its value (`mlbpp_pat_<lookup><secret>`) is shown once. Only the
--   lookup id and a SHA-256 hash of the 256-bit secret are stored: the
--   value cannot be rebuilt from the database.
-- * It works until the end of `expires_on` in its owner's time zone
--   (`expires_at`), at most the tenant's `api_token_max_lifetime_days`
--   ahead, or until revoked. Revoked tokens stay, out of every list.
-- * The owner lists and revokes their tokens of every tenant from their
--   account: row-level security shows one tenant at a time, so this goes
--   through `app_my_api_tokens()` and `app_revoke_my_api_token()`, which
--   answer for the signed-in account only (`app_current_account()`).

CREATE TABLE api_token (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    account_id   uuid NOT NULL,
    name         text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    -- Public part of the value, to find the token before checking its secret.
    lookup       text NOT NULL CHECK (lookup ~ '^[A-Za-z0-9_-]{12}$'),
    secret_hash  bytea NOT NULL CHECK (length(secret_hash) = 32),
    scopes       text[] NOT NULL CHECK (
                     cardinality(scopes) > 0
                     AND scopes <@ ARRAY[
                         'tickets:read', 'tickets:write', 'projects:read', 'projects:write',
                         'workload:read', 'workload:write', 'time:read', 'time:write',
                         'dashboards:read', 'dashboards:write',
                         'notifications:read', 'notifications:write', 'admin'
                     ]::text[]),
    expires_on   date NOT NULL,
    expires_at   timestamptz NOT NULL,
    last_used_at timestamptz,
    revoked_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, lookup),
    FOREIGN KEY (tenant_id, account_id) REFERENCES membership (tenant_id, account_id) ON DELETE CASCADE
);
CREATE INDEX api_token_account_idx ON api_token (tenant_id, account_id) WHERE revoked_at IS NULL;
SELECT app_setup_business_table('api_token');
-- For the owner-defined functions below, across tenants.
CREATE POLICY api_token_owner ON api_token TO mlbpp_owner USING (true) WITH CHECK (true);

-- The longest lifetime a token of the tenant may have, set by its admin.
ALTER TABLE tenant_auth_policy
    ADD COLUMN api_token_max_lifetime_days integer NOT NULL DEFAULT 365
        CHECK (api_token_max_lifetime_days BETWEEN 1 AND 365);

-- The signed-in account's tokens, revoked ones left out, in every active
-- tenant it is a member of.
CREATE FUNCTION app_my_api_tokens()
    RETURNS TABLE (
        id uuid, tenant_id uuid, tenant_slug text, tenant_name text, name text,
        scopes text[], expires_on date, expires_at timestamptz,
        last_used_at timestamptz, created_at timestamptz
    )
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT k.id, t.id, t.slug, t.name, k.name, k.scopes, k.expires_on, k.expires_at,
           k.last_used_at, k.created_at
    FROM public.api_token k
    JOIN public.tenant t ON t.id = k.tenant_id
    WHERE k.account_id = app_current_account()
      AND k.revoked_at IS NULL
      AND t.status = 'active'
    ORDER BY k.created_at DESC, k.id DESC
$$;
REVOKE EXECUTE ON FUNCTION app_my_api_tokens() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_my_api_tokens() TO mlbpp_app;

-- Revokes one of the signed-in account's tokens, in any of its tenants.
-- False when it has no such token, or it is already revoked.
CREATE FUNCTION app_revoke_my_api_token(p_id uuid) RETURNS boolean
    LANGUAGE sql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    WITH revoked AS (
        UPDATE public.api_token SET revoked_at = now()
        WHERE id = p_id
          AND account_id = app_current_account()
          AND revoked_at IS NULL
        RETURNING 1
    )
    SELECT EXISTS (SELECT 1 FROM revoked)
$$;
REVOKE EXECUTE ON FUNCTION app_revoke_my_api_token(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_revoke_my_api_token(uuid) TO mlbpp_app;
