-- The tickets in the figures of the hierarchy. Specification §4.
--
-- `project_figure` had columns for the tickets of a project (to do, in
-- progress, done, late) that nothing filled: progress, open and late
-- tickets stayed at zero. The job that recomputes the aggregates now counts
-- them (infra::aggregates).
--
-- - `project_ticket_stale`: the projects whose tickets are to be counted.
--   A change to a ticket adds a row in its own transaction. Rows are only
--   ever added, without a unique key: two people changing tickets of the
--   same project never wait for each other.
-- - `late_ticket_round`: the last day each tenant's late tickets were
--   looked for. A ticket becomes late without being changed, when the day
--   does in the tenant's time zone.
-- - `app_queue_late_tickets()`: the worker's round.

CREATE TABLE project_ticket_stale (
    id         uuid PRIMARY KEY DEFAULT uuidv7(),
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    project_id uuid NOT NULL,
    FOREIGN KEY (tenant_id, project_id) REFERENCES node (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX project_ticket_stale_project_idx ON project_ticket_stale (tenant_id, project_id);
ALTER TABLE project_ticket_stale ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_ticket_stale FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON project_ticket_stale
    USING (tenant_id = app_current_tenant()) WITH CHECK (tenant_id = app_current_tenant());
CREATE POLICY project_ticket_stale_platform ON project_ticket_stale TO mlbpp_owner USING (true) WITH CHECK (true);
GRANT SELECT, INSERT, DELETE ON project_ticket_stale TO mlbpp_app;

-- Only the function below reads and writes it.
CREATE TABLE late_ticket_round (
    tenant_id uuid PRIMARY KEY REFERENCES tenant (id) ON DELETE CASCADE,
    day       date NOT NULL
);
ALTER TABLE late_ticket_round ENABLE ROW LEVEL SECURITY;
ALTER TABLE late_ticket_round FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON late_ticket_round
    USING (tenant_id = app_current_tenant()) WITH CHECK (tenant_id = app_current_tenant());
CREATE POLICY late_ticket_round_platform ON late_ticket_round TO mlbpp_owner USING (true) WITH CHECK (true);

-- The tickets due between two rounds.
CREATE INDEX issue_tenant_due_idx ON issue (tenant_id, due_date) WHERE due_date IS NOT NULL;

-- For each active tenant whose day has changed since its last round: the
-- projects with tickets due in between are to be counted again, by a job
-- queued unless one is waiting. How many tenants had some.
CREATE FUNCTION app_queue_late_tickets() RETURNS integer
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    t record;
    queued integer := 0;
BEGIN
    FOR t IN
        SELECT tenant.id, (now() AT TIME ZONE tenant.time_zone)::date AS today, r.day AS last_day
        FROM public.tenant
        LEFT JOIN public.late_ticket_round r ON r.tenant_id = tenant.id
        WHERE tenant.status = 'active'
          AND (r.day IS NULL OR r.day < (now() AT TIME ZONE tenant.time_zone)::date)
        ORDER BY tenant.id
    LOOP
        -- One worker does the round: another one, waiting here, finds it done.
        INSERT INTO public.late_ticket_round AS r (tenant_id, day) VALUES (t.id, t.today)
        ON CONFLICT (tenant_id) DO UPDATE SET day = EXCLUDED.day WHERE r.day < EXCLUDED.day;
        CONTINUE WHEN NOT FOUND;
        -- Row-level security applies to the owner too: work in the tenant.
        PERFORM set_config('app.tenant_id', t.id::text, true);
        INSERT INTO public.project_ticket_stale (tenant_id, project_id)
        SELECT DISTINCT t.id, i.project_id
        FROM public.issue i
        WHERE i.tenant_id = t.id AND i.due_date < t.today AND (t.last_day IS NULL OR i.due_date >= t.last_day);
        CONTINUE WHEN NOT FOUND;
        queued := queued + 1;
        -- Locked: no worker runs it before the rows above are there to read.
        PERFORM 1 FROM public.job j
        WHERE j.tenant_id = t.id AND j.kind = 'node.aggregates' AND j.status = 'queued'
        ORDER BY j.run_at LIMIT 1 FOR SHARE;
        IF NOT FOUND THEN
            INSERT INTO public.job (id, tenant_id, kind, payload)
            VALUES (uuidv7(), t.id, 'node.aggregates', '{}'::jsonb);
        END IF;
    END LOOP;
    PERFORM set_config('app.tenant_id', '', true);
    RETURN queued;
END
$$;
REVOKE EXECUTE ON FUNCTION app_queue_late_tickets() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_queue_late_tickets() TO mlbpp_app;

-- The tickets created before this migration: every project to count, one
-- job per tenant.
INSERT INTO project_ticket_stale (tenant_id, project_id)
SELECT tenant_id, id FROM node WHERE node_type = 'project';
INSERT INTO job (id, tenant_id, kind)
SELECT uuidv7(), tenant_id, 'node.aggregates'
FROM (SELECT DISTINCT tenant_id FROM node WHERE node_type = 'project') AS tenants;
