-- Imports of projects from another tool (specification §21, P01-US01): Jira
-- Cloud first.

-- A connection to a source. The token is encrypted (DATA_ENCRYPTION_KEY, the
-- connection id as associated data) and never read back by the API.
CREATE TABLE import_connection (
    id                uuid PRIMARY KEY,
    tenant_id         uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    system            text NOT NULL CHECK (system IN ('jira')),
    name              text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    -- Address of the site, without a final slash.
    site              text NOT NULL CHECK (site ~ '^https?://[^/]' AND length(site) <= 500),
    login             text NOT NULL CHECK (length(login) BETWEEN 1 AND 320),
    secret_ciphertext bytea NOT NULL,
    secret_nonce      bytea NOT NULL CHECK (length(secret_nonce) = 12),
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    version           bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id)
);
CREATE INDEX import_connection_tenant_idx ON import_connection (tenant_id, created_at, id);
SELECT app_setup_business_table('import_connection');

-- An import. The table is also the queue: reading a source can last hours,
-- so the worker runs it in a loop of its own under a lease it renews, as it
-- does for the exports of organizations. It works in the states `reading`,
-- `checking` and `writing`; the others wait for the admin.
CREATE TABLE data_import (
    id            uuid PRIMARY KEY,
    tenant_id     uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    -- None once the connection is deleted: the history stays.
    connection_id uuid,
    system        text NOT NULL,
    site          text NOT NULL,
    requested_by  uuid REFERENCES account (id) ON DELETE SET NULL,
    config_id     uuid REFERENCES project_config (id) ON DELETE SET NULL,
    state         text NOT NULL DEFAULT 'reading'
        CHECK (state IN ('reading', 'mapping', 'checking', 'checked', 'writing', 'completed')),
    -- Why it stopped in its state, until resumed.
    failure       text CHECK (failure ~ '^[a-z_]{1,40}$'),
    -- What the tickets read use, and how the admin maps it.
    catalog       jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(catalog) = 'object'),
    mapping       jsonb CHECK (jsonb_typeof(mapping) = 'object'),
    report        jsonb CHECK (jsonb_typeof(report) = 'object'),
    -- The fields and the projects of the mapping exist: writing tickets.
    prepared      boolean NOT NULL DEFAULT false,
    done_count    integer NOT NULL DEFAULT 0,
    total_count   integer NOT NULL DEFAULT 0,
    attempts      integer NOT NULL DEFAULT 0,
    run_at        timestamptz NOT NULL DEFAULT now(),
    locked_by     text,
    locked_until  timestamptz,
    completed_at  timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, connection_id) REFERENCES import_connection (tenant_id, id)
        ON DELETE SET NULL (connection_id),
    CONSTRAINT data_import_over_check CHECK ((state = 'completed') = (completed_at IS NOT NULL))
);
CREATE INDEX data_import_tenant_idx ON data_import (tenant_id, created_at DESC, id DESC);
CREATE INDEX data_import_queue_idx ON data_import (run_at)
    WHERE state IN ('reading', 'checking', 'writing') AND failure IS NULL;
SELECT app_setup_business_table('data_import');
CREATE POLICY data_import_queue ON data_import TO mlbpp_owner USING (true) WITH CHECK (true);

-- A project of the source an import reads, and where its tickets go.
CREATE TABLE data_import_project (
    id              uuid PRIMARY KEY,
    tenant_id       uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    import_id       uuid NOT NULL,
    position        integer NOT NULL,
    external_id     text NOT NULL CHECK (length(external_id) BETWEEN 1 AND 255),
    external_key    text NOT NULL CHECK (length(external_key) BETWEEN 1 AND 255),
    name            text NOT NULL,
    -- Where the reading is: the next page, then done.
    cursor          text,
    read_done       boolean NOT NULL DEFAULT false,
    -- A new project of this key and name, or an existing one.
    target_key      text,
    target_name     text,
    project_id      uuid,
    creates_project boolean NOT NULL DEFAULT true,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, import_id, external_id),
    FOREIGN KEY (tenant_id, import_id) REFERENCES data_import (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, project_id) REFERENCES node (tenant_id, id) ON DELETE SET NULL (project_id)
);
SELECT app_setup_business_table('data_import_project');

-- A ticket read from the source, until the import ends: the dry run and the
-- writing work on it, not on the source.
CREATE TABLE data_import_item (
    id                 uuid PRIMARY KEY,
    tenant_id          uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    import_id          uuid NOT NULL,
    project_external_id text NOT NULL,
    external_id        text NOT NULL CHECK (length(external_id) BETWEEN 1 AND 255),
    external_key       text NOT NULL CHECK (length(external_key) BETWEEN 1 AND 255),
    parent_external_id text,
    type_external_id   text NOT NULL,
    -- Number of its key at the source, and its place under its parents:
    -- parents are written first.
    number             integer NOT NULL CHECK (number >= 0),
    depth              integer NOT NULL DEFAULT 0,
    payload            jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    -- Handled by the writing, then its links.
    written            boolean NOT NULL DEFAULT false,
    linked             boolean NOT NULL DEFAULT false,
    issue_id           uuid,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, import_id, external_id),
    FOREIGN KEY (tenant_id, import_id) REFERENCES data_import (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, issue_id) REFERENCES issue (tenant_id, id) ON DELETE SET NULL (issue_id)
);
CREATE INDEX data_import_item_write_idx ON data_import_item (tenant_id, import_id, depth, number, id)
    WHERE NOT written;
CREATE INDEX data_import_item_link_idx ON data_import_item (tenant_id, import_id, id) WHERE NOT linked;
CREATE INDEX data_import_item_issue_idx ON data_import_item (tenant_id, issue_id) WHERE issue_id IS NOT NULL;
SELECT app_setup_business_table('data_import_item');

-- The same identifier exists on two sites of a tool: a reference names its
-- site, and keeps the key people know the ticket by.
ALTER TABLE external_ref
    ADD COLUMN site         text NOT NULL DEFAULT '' CHECK (length(site) <= 500),
    ADD COLUMN external_key text CHECK (length(external_key) BETWEEN 1 AND 255);
ALTER TABLE external_ref DROP CONSTRAINT external_ref_unique;
ALTER TABLE external_ref
    ADD CONSTRAINT external_ref_unique UNIQUE (tenant_id, system, site, external_id);
CREATE INDEX external_ref_issue_idx ON external_ref (tenant_id, issue_id);

-- The next import to run, of any active organization, for `p_worker` during
-- `p_lease_secs`. One whose worker died on its last attempt stops first.
CREATE FUNCTION app_claim_data_import(p_worker text, p_lease_secs integer, p_max_attempts integer)
    RETURNS TABLE (id uuid, tenant_id uuid, attempts integer)
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    UPDATE public.data_import AS i
    SET failure = 'interrupted', locked_by = NULL, locked_until = NULL, version = i.version + 1
    WHERE i.state IN ('reading', 'checking', 'writing') AND i.failure IS NULL
      AND i.locked_until < now() AND i.attempts >= p_max_attempts;

    RETURN QUERY
    UPDATE public.data_import AS i
    SET attempts = i.attempts + 1, locked_by = p_worker,
        locked_until = now() + make_interval(secs => p_lease_secs)
    WHERE i.id = (
        SELECT q.id
        FROM public.data_import AS q
        JOIN public.tenant AS t ON t.id = q.tenant_id AND t.status = 'active'
        WHERE q.state IN ('reading', 'checking', 'writing') AND q.failure IS NULL
          AND q.run_at <= now() AND (q.locked_until IS NULL OR q.locked_until < now())
        ORDER BY q.run_at
        FOR UPDATE OF q SKIP LOCKED
        LIMIT 1)
    RETURNING i.id, i.tenant_id, i.attempts;
END
$$;

-- Forgets the imports left unfinished for `p_days`, with the tickets read:
-- personal data of the source is not kept for nothing. How many.
CREATE FUNCTION app_forget_stale_data_imports(p_days integer) RETURNS integer
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    forgotten integer;
BEGIN
    DELETE FROM public.data_import AS i
    WHERE i.state <> 'completed' AND i.updated_at < now() - make_interval(days => p_days)
      AND (i.locked_until IS NULL OR i.locked_until < now());
    GET DIAGNOSTICS forgotten = ROW_COUNT;
    RETURN forgotten;
END
$$;

REVOKE EXECUTE ON FUNCTION app_claim_data_import(text, integer, integer) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_forget_stale_data_imports(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_claim_data_import(text, integer, integer) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_forget_stale_data_imports(integer) TO mlbpp_app;
