-- Versions and releases (specification §6, L09-US06).
--
-- * `version`: belongs to a project; its name is unique there whatever its
--   case. `unreleased` until released (`released_at` kept), then
--   `released`; either may be `archived` (hidden from the pickers), and
--   unarchiving brings back the status it had, told by `released_at`.
-- * `issue_fix_version`: the versions a ticket is to be delivered in, as in
--   Jira, several at once (a fix and its backport). Only versions of the
--   ticket's project: a ticket moved to another project loses the others.
-- * The new permission `manage_versions`, after the others in the catalog:
--   the roles that manage sprints (the default "Project manager" and "Node
--   admin") manage versions too.

ALTER TABLE role DROP CONSTRAINT role_permissions_check;
ALTER TABLE role ADD CONSTRAINT role_permissions_check
    CHECK (cardinality(permissions) > 0
           AND permissions <@ ARRAY['view', 'create_ticket', 'edit', 'comment', 'log_time',
                                    'assign_resources', 'force_overload', 'manage_sprints',
                                    'manage_boards', 'manage_versions', 'manage_members',
                                    'administer_node']::text[]);

-- Gives `manage_versions` to the roles of the current tenant that manage
-- sprints; returns how many. The tenant is filtered explicitly: the role
-- running migrations may bypass row-level security.
CREATE FUNCTION app_roles_manage_versions() RETURNS integer
    LANGUAGE sql
    SET search_path = pg_catalog, public
AS $$
    WITH changed AS (
        UPDATE public.role SET permissions = permissions || ARRAY['manage_versions'], version = version + 1
        WHERE tenant_id = public.app_current_tenant()
          AND 'manage_sprints' = ANY (permissions) AND NOT 'manage_versions' = ANY (permissions)
        RETURNING 1
    )
    SELECT count(*)::integer FROM changed
$$;
REVOKE EXECUTE ON FUNCTION app_roles_manage_versions() FROM PUBLIC;

-- Every tenant's roles, one tenant at a time under its own context (RLS).
DO $$
DECLARE
    t record;
BEGIN
    FOR t IN SELECT id FROM tenant LOOP
        PERFORM set_config('app.tenant_id', t.id::text, true);
        PERFORM app_roles_manage_versions();
    END LOOP;
    PERFORM set_config('app.tenant_id', '', true);
END
$$;

CREATE OR REPLACE FUNCTION app_seed_default_roles(p_tenant uuid) RETURNS void
    LANGUAGE sql SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    INSERT INTO public.role (id, tenant_id, label, permissions, created_at)
    SELECT uuidv7(), p_tenant, r.label, r.permissions, now() + r.rank * interval '1 millisecond'
    FROM (VALUES
        (0, '{"fr": "Lecteur", "en": "Reader"}'::jsonb, ARRAY['view']),
        (1, '{"fr": "Contributeur", "en": "Contributor"}'::jsonb,
            ARRAY['view', 'create_ticket', 'edit', 'comment', 'log_time']),
        (2, '{"fr": "Chef de projet", "en": "Project manager"}'::jsonb,
            ARRAY['view', 'create_ticket', 'edit', 'comment', 'log_time', 'assign_resources',
                  'force_overload', 'manage_sprints', 'manage_boards', 'manage_versions']),
        (3, '{"fr": "Administrateur de nœud", "en": "Node admin"}'::jsonb,
            ARRAY['view', 'create_ticket', 'edit', 'comment', 'log_time', 'assign_resources',
                  'force_overload', 'manage_sprints', 'manage_boards', 'manage_versions',
                  'manage_members', 'administer_node'])
    ) AS r (rank, label, permissions)
$$;
REVOKE EXECUTE ON FUNCTION app_seed_default_roles(uuid) FROM PUBLIC;

CREATE TABLE version (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    project_id   uuid NOT NULL,
    name         text NOT NULL CHECK (length(name) BETWEEN 1 AND 100 AND name = btrim(name)),
    description  text CHECK (length(description) <= 2000),
    -- Planned, then actual once released: a local date.
    release_date date,
    status       text NOT NULL DEFAULT 'unreleased' CHECK (status IN ('unreleased', 'released', 'archived')),
    released_at  timestamptz,
    created_by   uuid REFERENCES account (id) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CHECK (status <> 'released' OR (released_at IS NOT NULL AND release_date IS NOT NULL)),
    FOREIGN KEY (tenant_id, project_id) REFERENCES node (tenant_id, id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX version_project_name_idx ON version (tenant_id, project_id, lower(name));
SELECT app_setup_business_table('version');

CREATE TABLE issue_fix_version (
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    issue_id   uuid NOT NULL,
    version_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, issue_id, version_id),
    FOREIGN KEY (tenant_id, issue_id) REFERENCES issue (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, version_id) REFERENCES version (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX issue_fix_version_version_idx ON issue_fix_version (tenant_id, version_id);
SELECT app_setup_business_table('issue_fix_version');
