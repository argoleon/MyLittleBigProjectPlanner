-- Future load of recurring series (specification §9, L11-US03): the load
-- of the occurrences not yet tickets, beyond the materialization window
-- (or not created yet within it), is kept in `resource_day_load` next to
-- that of assignments, so that the heatmap, the aggregates, the
-- availability search and the overload check count it as they read the
-- table. A row is either an assignment's (assignment and ticket set) or a
-- series' (series set): one per series, resource and day.
ALTER TABLE resource_day_load DROP CONSTRAINT resource_day_load_pkey;
ALTER TABLE resource_day_load ALTER COLUMN assignment_id DROP NOT NULL;
ALTER TABLE resource_day_load ALTER COLUMN issue_id DROP NOT NULL;
ALTER TABLE resource_day_load ADD COLUMN series_id uuid;
ALTER TABLE resource_day_load ADD CONSTRAINT resource_day_load_source CHECK (
    (assignment_id IS NOT NULL AND issue_id IS NOT NULL AND series_id IS NULL)
    OR (assignment_id IS NULL AND issue_id IS NULL AND series_id IS NOT NULL)
);
-- Its rows go with the series.
ALTER TABLE resource_day_load ADD CONSTRAINT resource_day_load_series_fkey
    FOREIGN KEY (tenant_id, series_id) REFERENCES recurring_series (tenant_id, id) ON DELETE CASCADE;
-- One row per assignment and day (the former primary key), one per series,
-- resource and day.
CREATE UNIQUE INDEX resource_day_load_assignment_idx ON resource_day_load (tenant_id, assignment_id, day);
CREATE UNIQUE INDEX resource_day_load_series_idx ON resource_day_load (tenant_id, series_id, resource_id, day);
