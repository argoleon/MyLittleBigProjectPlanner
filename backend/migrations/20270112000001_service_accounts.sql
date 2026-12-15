-- Service accounts (L15-US04). Specification §3, §14, §15.
--
-- A service account is a principal of one tenant, not a person: it has no
-- global account, no password, no email, and never signs in to the web
-- interface. Tenant admins create it, give it a tenant role and node roles,
-- and issue it API tokens; automations then act in its name.
--
-- Who did something (a ticket's reporter, a comment's author, a node's
-- creator…) may now be a member or a service account. Those columns refer to
-- `principal`, which registers every account and every service account under
-- their own id: integrity is kept, and an author shows under its name
-- whichever kind it is (`app_member_name`). What only a person has
-- (memberships, notifications, watching, time entries, dashboards, saved
-- filters, exports) keeps referring to `account`.

-- ---------------------------------------------------------------------------
-- Principals: accounts and service accounts, under their own id.
-- ---------------------------------------------------------------------------
CREATE TABLE principal (
    id   uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('account', 'service_account'))
);
-- The application only reads it; the triggers below keep it in step. A
-- tenant sees the principals it sees otherwise: its members' accounts and
-- its own service accounts (both under row-level security).
GRANT SELECT ON principal TO mlbpp_app;
ALTER TABLE principal ENABLE ROW LEVEL SECURITY;
CREATE POLICY principal_owner ON principal TO mlbpp_owner USING (true) WITH CHECK (true);

INSERT INTO principal (id, kind) SELECT id, 'account' FROM account;

CREATE FUNCTION app_register_principal() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO public.principal (id, kind) VALUES (NEW.id, TG_ARGV[0]);
        RETURN NEW;
    END IF;
    -- Columns referring to the principal follow their own ON DELETE rule
    -- (set to null, or refuse the deletion), as they did on `account`.
    DELETE FROM public.principal WHERE id = OLD.id;
    RETURN OLD;
END
$$;
REVOKE EXECUTE ON FUNCTION app_register_principal() FROM PUBLIC;

CREATE TRIGGER register_principal AFTER INSERT OR DELETE ON account
    FOR EACH ROW EXECUTE FUNCTION app_register_principal('account');

-- ---------------------------------------------------------------------------
-- Service accounts.
-- ---------------------------------------------------------------------------
CREATE TABLE service_account (
    id          uuid PRIMARY KEY,
    tenant_id   uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    name        text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    description text CHECK (length(description) <= 500),
    -- Like a member's (§3): its tokens stay limited by their scopes.
    tenant_role text NOT NULL DEFAULT 'member'
                CHECK (tenant_role IN ('member', 'configuration_admin', 'resource_manager', 'tenant_admin')),
    -- Disabled: its tokens are refused; it stays the author of what it did.
    disabled_at timestamptz,
    created_by  uuid REFERENCES principal (id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
SELECT app_setup_business_table('service_account');
-- Names are unique in a tenant, case ignored.
CREATE UNIQUE INDEX service_account_name_idx ON service_account (tenant_id, lower(name));

CREATE TRIGGER register_principal AFTER INSERT OR DELETE ON service_account
    FOR EACH ROW EXECUTE FUNCTION app_register_principal('service_account');

CREATE POLICY principal_visible ON principal FOR SELECT TO mlbpp_app USING (
    EXISTS (SELECT 1 FROM account a WHERE a.id = principal.id)
    OR EXISTS (SELECT 1 FROM service_account s WHERE s.id = principal.id));

-- ---------------------------------------------------------------------------
-- Who did it: a member or a service account. Each foreign key to `account`
-- moves to `principal`, with its ON DELETE rule unchanged.
-- ---------------------------------------------------------------------------
DO $$
DECLARE
    target record;
    found  record;
BEGIN
    FOR target IN
        SELECT * FROM (VALUES
            ('node', 'created_by'),
            ('node_role_grant', 'created_by'),
            ('project_config_version', 'created_by'),
            ('issue', 'reporter_id'),
            ('issue', 'created_by'),
            ('issue_link', 'created_by'),
            ('comment', 'author_id'),
            ('comment', 'deleted_by'),
            ('attachment', 'uploaded_by'),
            ('notification', 'actor_id'),
            ('board', 'created_by'),
            ('bulk_action', 'account_id'),
            ('absence', 'declared_by'),
            ('assignment', 'created_by'),
            ('sprint', 'created_by'),
            ('sprint_issue', 'added_by'),
            ('sprint_issue', 'removed_by'),
            ('version', 'created_by'),
            ('recurring_series', 'created_by'),
            ('portal', 'created_by'),
            ('request_type', 'created_by'),
            ('portal_email_template', 'updated_by'),
            ('portal_logo', 'uploaded_by'),
            ('invitation', 'invited_by'),
            ('portal_invitation', 'invited_by')
        ) AS t (tbl, col)
    LOOP
        SELECT c.conname, c.confdeltype INTO found
        FROM pg_constraint c
        JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
        WHERE c.contype = 'f'
          AND c.conrelid = ('public.' || target.tbl)::regclass
          AND c.confrelid = 'public.account'::regclass
          AND cardinality(c.conkey) = 1
          AND a.attname = target.col;
        IF found.conname IS NULL THEN
            RAISE EXCEPTION 'no foreign key from %.% to account', target.tbl, target.col;
        END IF;
        EXECUTE format('ALTER TABLE public.%I DROP CONSTRAINT %I', target.tbl, found.conname);
        EXECUTE format(
            'ALTER TABLE public.%I ADD CONSTRAINT %I FOREIGN KEY (%I) REFERENCES public.principal (id) ON DELETE %s',
            target.tbl, found.conname, target.col,
            CASE found.confdeltype
                WHEN 'n' THEN 'SET NULL'
                WHEN 'c' THEN 'CASCADE'
                WHEN 'r' THEN 'RESTRICT'
                WHEN 'd' THEN 'SET DEFAULT'
                ELSE 'NO ACTION'
            END);
    END LOOP;
END
$$;

-- ---------------------------------------------------------------------------
-- Node roles: granted to a member, a group or a service account.
-- ---------------------------------------------------------------------------
ALTER TABLE node_role_grant ADD COLUMN service_account_id uuid;
ALTER TABLE node_role_grant DROP CONSTRAINT node_role_grant_one_principal;
ALTER TABLE node_role_grant ADD CONSTRAINT node_role_grant_one_principal CHECK (
    num_nonnulls(account_id, group_id, service_account_id) = 1);
ALTER TABLE node_role_grant ADD CONSTRAINT node_role_grant_service_account_fkey
    FOREIGN KEY (tenant_id, service_account_id) REFERENCES service_account (tenant_id, id) ON DELETE CASCADE;
CREATE UNIQUE INDEX node_role_grant_service_account_idx
    ON node_role_grant (tenant_id, node_id, role_id, service_account_id) WHERE service_account_id IS NOT NULL;
CREATE INDEX node_role_grant_tenant_service_account_idx
    ON node_role_grant (tenant_id, service_account_id) WHERE service_account_id IS NOT NULL;

-- ---------------------------------------------------------------------------
-- API tokens: of a member (their personal tokens), or of a service account
-- (managed by the tenant admins).
-- ---------------------------------------------------------------------------
ALTER TABLE api_token ALTER COLUMN account_id DROP NOT NULL;
ALTER TABLE api_token ADD COLUMN service_account_id uuid;
ALTER TABLE api_token ADD CONSTRAINT api_token_one_owner CHECK (
    num_nonnulls(account_id, service_account_id) = 1);
ALTER TABLE api_token ADD CONSTRAINT api_token_service_account_fkey
    FOREIGN KEY (tenant_id, service_account_id) REFERENCES service_account (tenant_id, id) ON DELETE CASCADE;
CREATE INDEX api_token_service_account_idx
    ON api_token (tenant_id, service_account_id) WHERE revoked_at IS NULL AND service_account_id IS NOT NULL;

-- ---------------------------------------------------------------------------
-- Names: an author shows under the service account's name too.
-- ---------------------------------------------------------------------------
CREATE OR REPLACE FUNCTION app_member_name(p_account uuid) RETURNS text
    LANGUAGE sql STABLE
    SET search_path = pg_catalog, public
AS $$
    SELECT coalesce(
        (SELECT 'Deleted user #' || pseudonym_number FROM public.erased_member WHERE account_id = p_account),
        (SELECT display_name FROM public.account WHERE id = p_account),
        (SELECT name FROM public.service_account WHERE id = p_account))
$$;

CREATE OR REPLACE FUNCTION app_member_name_in(p_tenant uuid, p_account uuid) RETURNS text
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT coalesce(
        (SELECT 'Deleted user #' || pseudonym_number FROM public.erased_member
         WHERE tenant_id = p_tenant AND account_id = p_account),
        (SELECT display_name FROM public.account WHERE id = p_account),
        (SELECT name FROM public.service_account WHERE tenant_id = p_tenant AND id = p_account))
$$;
