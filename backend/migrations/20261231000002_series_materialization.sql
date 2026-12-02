-- Occurrences of recurring series as tickets (specification §9, L11-US02).
--
-- * `tenant.occurrence_window_days`: how far ahead a series' occurrences
--   are created as tickets, 7 days to a year, 90 by default. Beyond it the
--   load is computed from the series (L11-US03).
-- * `app_queue_series_materialization()`: the worker's daily round, owned
--   by mlbpp_owner to see every tenant: queues one `series.materialize` job
--   per tenant with series, unless one is already waiting.

ALTER TABLE tenant
    ADD COLUMN occurrence_window_days integer NOT NULL DEFAULT 90
        CHECK (occurrence_window_days BETWEEN 7 AND 365);

-- The occurrences of a series still attached to it, by date.
CREATE INDEX issue_series_idx ON issue (tenant_id, series_id, occurrence_date) WHERE series_id IS NOT NULL;

CREATE FUNCTION app_queue_series_materialization() RETURNS integer
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    queued integer;
BEGIN
    INSERT INTO public.job (id, tenant_id, kind, payload)
    SELECT uuidv7(), s.tenant_id, 'series.materialize', '{}'::jsonb
    FROM (SELECT DISTINCT tenant_id FROM public.recurring_series) AS s
    JOIN public.tenant t ON t.id = s.tenant_id AND t.status = 'active'
    WHERE NOT EXISTS (
        SELECT 1 FROM public.job j
        WHERE j.tenant_id = s.tenant_id AND j.kind = 'series.materialize' AND j.status = 'queued'
    );
    GET DIAGNOSTICS queued = ROW_COUNT;
    RETURN queued;
END
$$;
REVOKE EXECUTE ON FUNCTION app_queue_series_materialization() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_queue_series_materialization() TO mlbpp_app;

-- The owner's functions read every tenant's series.
CREATE POLICY recurring_series_platform ON recurring_series TO mlbpp_owner USING (true);
