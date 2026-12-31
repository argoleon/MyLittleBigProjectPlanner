-- Exports of a whole organization (specification §3 and §14, L18-US01).
--
-- The table is also the queue: an export can last long, so the worker runs
-- it in a loop of its own, under a lease it renews, rather than among the
-- short jobs of `job`. The archive sits in the object storage at
-- `<tenant>/tenant-exports/<id>.zip`.
CREATE TABLE tenant_export (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id),
    -- A platform super admin may not belong to the organization.
    requested_by uuid REFERENCES account (id) ON DELETE SET NULL,
    by_platform  boolean NOT NULL,
    status       text NOT NULL DEFAULT 'queued'
        CONSTRAINT tenant_export_status_check CHECK (status IN ('queued', 'running', 'ready', 'failed')),
    attempts     integer NOT NULL DEFAULT 0,
    run_at       timestamptz NOT NULL DEFAULT now(),
    locked_by    text,
    locked_until timestamptz,
    -- The multipart upload under way, aborted when the export is run again.
    upload_id    text,
    size_bytes   bigint,
    row_count    bigint,
    file_count   bigint,
    completed_at timestamptz,
    -- Set once ready or failed: the archive and the row then go.
    expires_at   timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    CONSTRAINT tenant_export_over_check
        CHECK ((status IN ('ready', 'failed')) = (completed_at IS NOT NULL)
               AND (completed_at IS NULL) = (expires_at IS NULL)),
    CONSTRAINT tenant_export_ready_check CHECK ((status = 'ready') = (size_bytes IS NOT NULL))
);
CREATE INDEX tenant_export_tenant_idx ON tenant_export (tenant_id, created_at DESC);
-- One at a time for an organization.
CREATE UNIQUE INDEX tenant_export_active_key ON tenant_export (tenant_id) WHERE status IN ('queued', 'running');
SELECT app_setup_business_table('tenant_export');
CREATE POLICY tenant_export_platform ON tenant_export TO mlbpp_owner USING (true) WITH CHECK (true);

-- Asks for the export of an active organization on behalf of a platform
-- super admin. No row: unknown, or being deleted.
CREATE FUNCTION app_platform_request_tenant_export(p_actor uuid, p_tenant uuid, p_id uuid)
    RETURNS SETOF public.tenant_export
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    PERFORM app_require_platform_admin(p_actor);
    RETURN QUERY
        INSERT INTO public.tenant_export (id, tenant_id, requested_by, by_platform)
        SELECT p_id, t.id, p_actor, true FROM public.tenant t WHERE t.id = p_tenant AND t.status = 'active'
        RETURNING *;
END
$$;

-- The exports of an organization not expired, newest first, for a platform
-- super admin; only `p_id` when given.
CREATE FUNCTION app_platform_tenant_exports(p_actor uuid, p_tenant uuid, p_id uuid)
    RETURNS SETOF public.tenant_export
    LANGUAGE plpgsql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    PERFORM app_require_platform_admin(p_actor);
    RETURN QUERY
        SELECT * FROM public.tenant_export e
        WHERE e.tenant_id = p_tenant AND (p_id IS NULL OR e.id = p_id)
          AND (e.expires_at IS NULL OR e.expires_at > now())
        ORDER BY e.created_at DESC, e.id DESC
        LIMIT 50;
END
$$;

-- The next export to run, of any active organization, for `p_worker` during
-- `p_lease_secs`. One whose worker died on its last attempt fails first.
CREATE FUNCTION app_claim_tenant_export(p_worker text, p_lease_secs integer, p_max_attempts integer, p_kept_days integer)
    RETURNS TABLE (id uuid, tenant_id uuid, attempts integer, upload_id text)
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    UPDATE public.tenant_export AS e
    SET status = 'failed', locked_by = NULL, locked_until = NULL, completed_at = now(),
        expires_at = now() + make_interval(days => p_kept_days), version = e.version + 1
    WHERE e.status = 'running' AND e.locked_until < now() AND e.attempts >= p_max_attempts;

    RETURN QUERY
    UPDATE public.tenant_export AS e
    SET status = 'running', attempts = e.attempts + 1, locked_by = p_worker,
        locked_until = now() + make_interval(secs => p_lease_secs), version = e.version + 1
    WHERE e.id = (
        SELECT q.id
        FROM public.tenant_export AS q
        JOIN public.tenant AS t ON t.id = q.tenant_id AND t.status = 'active'
        WHERE (q.status = 'queued' AND q.run_at <= now())
           OR (q.status = 'running' AND q.locked_until < now())
        ORDER BY q.run_at
        FOR UPDATE OF q SKIP LOCKED
        LIMIT 1)
    RETURNING e.id, e.tenant_id, e.attempts, e.upload_id;
END
$$;

-- The exports of any organization whose retention is over.
CREATE FUNCTION app_expired_tenant_exports(p_limit integer)
    RETURNS TABLE (id uuid, tenant_id uuid, upload_id text)
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT e.id, e.tenant_id, e.upload_id
    FROM public.tenant_export e
    WHERE e.expires_at <= now()
    ORDER BY e.expires_at
    LIMIT p_limit
$$;

-- Whom to tell that an export of the current organization is ready: its
-- requester, member of it or not, in the organization's language if they
-- chose none.
CREATE FUNCTION app_tenant_export_requester(p_id uuid)
    RETURNS TABLE (email text, locale text)
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT a.email, COALESCE(a.locale, t.default_locale)
    FROM public.tenant_export e
    JOIN public.tenant t ON t.id = e.tenant_id
    JOIN public.account a ON a.id = e.requested_by
    WHERE e.id = p_id AND e.tenant_id = public.app_current_tenant() AND a.erased_at IS NULL
$$;

REVOKE EXECUTE ON FUNCTION app_platform_request_tenant_export(uuid, uuid, uuid) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_platform_tenant_exports(uuid, uuid, uuid) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_claim_tenant_export(text, integer, integer, integer) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_expired_tenant_exports(integer) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_tenant_export_requester(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_platform_request_tenant_export(uuid, uuid, uuid) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_platform_tenant_exports(uuid, uuid, uuid) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_claim_tenant_export(text, integer, integer, integer) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_expired_tenant_exports(integer) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_tenant_export_requester(uuid) TO mlbpp_app;
