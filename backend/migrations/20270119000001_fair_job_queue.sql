-- The job queue is shared between tenants in turn (specification §17): the
-- oldest due job of the tenant served longest ago comes first, so the jobs
-- of one tenant, however many, never hold back those of the others.

-- When a job of each tenant was last claimed.
CREATE TABLE job_turn (
    tenant_id  uuid PRIMARY KEY REFERENCES tenant (id) ON DELETE CASCADE,
    claimed_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
SELECT app_setup_business_table('job_turn');
CREATE POLICY job_turn_platform ON job_turn TO mlbpp_owner USING (true) WITH CHECK (true);
-- Written by the function below only.
REVOKE INSERT, UPDATE, DELETE ON job_turn FROM mlbpp_app;

CREATE INDEX job_tenant_due_idx ON job (tenant_id, run_at) WHERE status IN ('queued', 'running');

-- Claims up to `p_limit` due jobs for `p_worker`, for `p_lease_secs` seconds,
-- each tenant in its turn. A job whose lease expired after its last attempt
-- is marked failed first.
CREATE OR REPLACE FUNCTION app_claim_jobs(p_worker text, p_limit integer, p_lease_secs integer)
    RETURNS TABLE (id uuid, tenant_id uuid, kind text, payload jsonb, attempts integer, max_attempts integer)
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    v_job     uuid;
    v_tenant  uuid;
    v_served  uuid[] := '{}';
    v_claimed integer := 0;
    v_round   integer;
BEGIN
    UPDATE public.job AS j
    SET status = 'failed', locked_by = NULL, locked_until = NULL,
        last_error = coalesce(j.last_error, '') || ' [lease expired after the last attempt]'
    WHERE j.status = 'running' AND j.locked_until < now() AND j.attempts >= j.max_attempts;

    -- One job of each tenant per round, until there are enough or none left.
    LOOP
        v_round := 0;
        FOR v_tenant IN
            SELECT t.id
            FROM public.tenant AS t
            LEFT JOIN public.job_turn AS o ON o.tenant_id = t.id
            WHERE EXISTS (
                SELECT 1 FROM public.job AS q
                WHERE q.tenant_id = t.id
                  AND ((q.status = 'queued' AND q.run_at <= now())
                       OR (q.status = 'running' AND q.locked_until < now())))
            ORDER BY o.claimed_at NULLS FIRST, t.id
        LOOP
            EXIT WHEN v_claimed >= p_limit;
            SELECT q.id INTO v_job
            FROM public.job AS q
            WHERE q.tenant_id = v_tenant
              AND ((q.status = 'queued' AND q.run_at <= now())
                   OR (q.status = 'running' AND q.locked_until < now()))
            ORDER BY q.run_at
            FOR UPDATE SKIP LOCKED
            LIMIT 1;
            CONTINUE WHEN NOT FOUND;
            RETURN QUERY
            UPDATE public.job AS j
            SET status = 'running',
                attempts = j.attempts + 1,
                locked_by = p_worker,
                locked_until = now() + make_interval(secs => p_lease_secs)
            WHERE j.id = v_job
            RETURNING j.id, j.tenant_id, j.kind, j.payload, j.attempts, j.max_attempts;
            v_claimed := v_claimed + 1;
            v_round := v_round + 1;
            v_served := v_served || v_tenant;
        END LOOP;
        EXIT WHEN v_round = 0 OR v_claimed >= p_limit;
    END LOOP;

    -- In one order, so that two workers never wait for each other.
    INSERT INTO public.job_turn AS o (tenant_id, claimed_at)
    SELECT served.id, clock_timestamp()
    FROM (SELECT DISTINCT s.id FROM unnest(v_served) AS s (id) ORDER BY s.id) AS served
    ON CONFLICT ON CONSTRAINT job_turn_pkey DO UPDATE SET claimed_at = EXCLUDED.claimed_at;
END
$$;
