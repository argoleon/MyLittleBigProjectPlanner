-- The estimation a sprint started with (specification §6, L09-US05).
--
-- A sprint's committed and completed estimates (L09-US02) are in its
-- board's estimation, points or hours, which the board may change later.
-- The sprint now keeps the one it started with: its close sums the same
-- unit, and the velocity leaves out of its average the sprints estimated
-- otherwise than the board now is.
--
-- The sprints started before get their board's estimation, the one their
-- snapshots were taken in unless it changed since: there was no record.

ALTER TABLE sprint
    ADD COLUMN estimation text CHECK (estimation IN ('points', 'hours'));

DO $$
DECLARE
    t record;
BEGIN
    FOR t IN SELECT id FROM tenant LOOP
        PERFORM set_config('app.tenant_id', t.id::text, true);
        UPDATE sprint s SET estimation = b.estimation
        FROM board b
        WHERE b.id = s.board_id AND b.tenant_id = s.tenant_id AND s.state <> 'future';
    END LOOP;
    PERFORM set_config('app.tenant_id', '', true);
END
$$;

ALTER TABLE sprint
    ADD CONSTRAINT sprint_started_estimation_check CHECK (state = 'future' OR estimation IS NOT NULL);
