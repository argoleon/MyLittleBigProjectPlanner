-- Fixed time slots (specification §9, L11-US06).
--
-- * `recurring_series.fixed_time`: the fixed time of a series, if any, as
--   `[{"weekday": "MO" | null, "start": 540, "end": 720}]` (minutes from
--   midnight, local to the series' time zone): weekly, one slot per day of
--   the week it repeats on; otherwise one slot for every occurrence. Its
--   occurrences then load each resource with the length of their slot.
-- * `time_slot`: the booking layer. A resource's slot is an interval of
--   instants; two that overlap for one resource are refused by the
--   database (exclusion constraint), even when two transactions write them
--   at once. In the MVP it books the occurrences of fixed-time series, one
--   slot per occurrence ticket and resource, going with the ticket's
--   assignment of that resource; rooms and equipment come after the MVP.
ALTER TABLE recurring_series ADD COLUMN fixed_time jsonb
    CHECK (fixed_time IS NULL OR (jsonb_typeof(fixed_time) = 'array' AND jsonb_array_length(fixed_time) BETWEEN 1 AND 7));

-- Equality on uuid in the exclusion constraint (created with the
-- assignments already).
CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE TABLE time_slot (
    id            uuid PRIMARY KEY,
    tenant_id     uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    resource_id   uuid NOT NULL,
    issue_id      uuid NOT NULL,
    -- The assignment the slot goes with: removed with it.
    assignment_id uuid NOT NULL,
    -- From its start to its end excluded.
    period        tstzrange NOT NULL CHECK (NOT isempty(period) AND lower_inc(period) AND NOT upper_inc(period)
                                            AND NOT lower_inf(period) AND NOT upper_inf(period)),
    -- What booked it: a fixed-time series in the MVP.
    source        text NOT NULL DEFAULT 'series' CHECK (source IN ('series')),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    -- One slot per ticket and resource.
    UNIQUE (tenant_id, issue_id, resource_id),
    FOREIGN KEY (tenant_id, issue_id) REFERENCES issue (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, assignment_id) REFERENCES assignment (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, resource_id) REFERENCES resource (tenant_id, id),
    -- A resource is never booked twice at once.
    CONSTRAINT time_slot_no_overlap EXCLUDE USING gist (
        tenant_id WITH =,
        resource_id WITH =,
        period WITH &&
    )
);
CREATE INDEX time_slot_assignment_idx ON time_slot (tenant_id, assignment_id);
SELECT app_setup_business_table('time_slot');
