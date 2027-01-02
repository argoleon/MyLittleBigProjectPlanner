-- Lists fed by another system (specification §5, P02-US05): the sources of
-- an organization, and the values read from them. A list field names its
-- source in its options (`field_def.options.sourceId`).

CREATE TABLE external_source (
    id                uuid PRIMARY KEY,
    tenant_id         uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    name              text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    -- `csv`: a file an admin sends; `json`: an address the worker reads.
    kind              text NOT NULL CHECK (kind IN ('csv', 'json')),
    url               text CHECK (url ~ '^https?://[^/]' AND length(url) <= 2000),
    -- Where the list is in the answer (`data.items`); empty: the answer itself.
    items_path        text NOT NULL DEFAULT '' CHECK (length(items_path) <= 200),
    -- The column or property that identifies a value, and the one that names it.
    key_field         text NOT NULL CHECK (length(key_field) BETWEEN 1 AND 200),
    label_field       text NOT NULL CHECK (length(label_field) BETWEEN 1 AND 200),
    -- The `Authorization` header sent, encrypted (DATA_ENCRYPTION_KEY, the
    -- source id as associated data); never read back by the API.
    secret_ciphertext bytea,
    secret_nonce      bytea CHECK (length(secret_nonce) = 12),
    frequency         text CHECK (frequency IN ('hourly', 'daily', 'weekly')),
    -- When the worker reads it next; a worker at it holds it until `locked_until`.
    next_sync_at      timestamptz,
    locked_until      timestamptz,
    -- The last time its values were read, and why the last try failed.
    synced_at         timestamptz,
    tried_at          timestamptz,
    failure           text CHECK (failure ~ '^[a-z_]{1,40}$'),
    failing_since     timestamptz,
    skipped_count     integer NOT NULL DEFAULT 0,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    version           bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CONSTRAINT external_source_address_check CHECK (
        (kind = 'json') = (url IS NOT NULL) AND (kind = 'json') = (frequency IS NOT NULL)),
    CONSTRAINT external_source_secret_pair_check CHECK ((secret_ciphertext IS NULL) = (secret_nonce IS NULL)),
    CONSTRAINT external_source_failing_check CHECK ((failure IS NULL) = (failing_since IS NULL))
);
CREATE UNIQUE INDEX external_source_name_unique ON external_source (tenant_id, lower(name));
CREATE INDEX external_source_due_idx ON external_source (next_sync_at) WHERE next_sync_at IS NOT NULL;
SELECT app_setup_business_table('external_source');
CREATE POLICY external_source_queue ON external_source TO mlbpp_owner USING (true) WITH CHECK (true);

-- A value of a source. Tickets hold its id, which it keeps as long as the
-- source gives the same key. One gone from the source is obsolete: no longer
-- offered, still shown on the tickets that hold it.
CREATE TABLE external_value (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    source_id    uuid NOT NULL,
    external_key text NOT NULL CHECK (length(external_key) BETWEEN 1 AND 255),
    label        text NOT NULL CHECK (length(label) BETWEEN 1 AND 255),
    position     integer NOT NULL,
    obsolete_at  timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    FOREIGN KEY (tenant_id, source_id) REFERENCES external_source (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT external_value_key_unique UNIQUE (source_id, external_key)
);
CREATE INDEX external_value_source_idx ON external_value (source_id, position);
SELECT app_setup_business_table('external_value');

-- Claims the source due for the longest time, of any active organization,
-- for `p_lease` seconds.
CREATE FUNCTION app_claim_external_source(p_lease integer) RETURNS TABLE (id uuid, tenant_id uuid)
    LANGUAGE sql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    UPDATE public.external_source s SET locked_until = now() + make_interval(secs => p_lease)
    WHERE s.id = (
        SELECT d.id FROM public.external_source d
        JOIN public.tenant t ON t.id = d.tenant_id AND t.status = 'active'
        WHERE d.next_sync_at <= now() AND (d.locked_until IS NULL OR d.locked_until < now())
        ORDER BY d.next_sync_at
        LIMIT 1
        FOR UPDATE OF d SKIP LOCKED)
    RETURNING s.id, s.tenant_id
$$;
REVOKE EXECUTE ON FUNCTION app_claim_external_source(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_claim_external_source(integer) TO mlbpp_app;
