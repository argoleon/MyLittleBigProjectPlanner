-- An occurrence moved to another project leaves its recurring series
-- (specification §9): those moved before do too, their date removed from the
-- series so that it is not created again.
DO $$
DECLARE
    t record;
BEGIN
    FOR t IN SELECT id FROM tenant LOOP
        PERFORM set_config('app.tenant_id', t.id::text, true);
        UPDATE recurring_series s
        SET exception_dates = (s.exception_dates || gone.dates)[1:500]
        FROM (
            SELECT i.series_id, array_agg(i.occurrence_date ORDER BY i.occurrence_date DESC) AS dates
            FROM issue i
            JOIN recurring_series o ON o.id = i.series_id AND o.project_id <> i.project_id
            WHERE i.occurrence_date <> ALL (o.exception_dates)
            GROUP BY i.series_id
        ) AS gone
        WHERE s.id = gone.series_id;
        UPDATE issue i
        SET series_id = NULL, occurrence_date = NULL, series_detached = false, late_since = NULL
        FROM recurring_series s
        WHERE s.id = i.series_id AND s.project_id <> i.project_id;
    END LOOP;
    PERFORM set_config('app.tenant_id', '', true);
END
$$;
