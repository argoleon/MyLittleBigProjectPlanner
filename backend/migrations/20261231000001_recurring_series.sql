-- Recurring tasks (specification §9, L11-US01).
--
-- * `recurring_series`: the template of a project's occurrences, each a
--   real ticket: its summary, type (an `item_id` of the project's
--   configuration), priority and other field values, the duration of an
--   occurrence, and its recurrence: an RRULE (RFC 5545, the subset the form
--   writes, `domain::recurrence`) from a local start date, in the series'
--   time zone, with the dates removed one by one (`exception_dates`) and
--   what a non-working day does to an occurrence (moved to the next or the
--   previous working day, or dropped). The missed occurrence policy serves
--   L11-US05.
-- * `series_assignment`: the resources of a series, in order: the first
--   one's calendar decides the working days (the tenant's without any).
-- * `issue.series_id` and `issue.occurrence_date`: the series and the
--   rule's date a ticket is the occurrence of (L11-US02 creates them); one
--   ticket per series and date. A ticket detached from its series (L11-US04)
--   keeps its date.

CREATE TABLE recurring_series (
    id               uuid PRIMARY KEY,
    tenant_id        uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    project_id       uuid NOT NULL,
    summary          text NOT NULL CHECK (length(btrim(summary)) BETWEEN 1 AND 255),
    type_id          uuid NOT NULL,
    priority         text NOT NULL DEFAULT 'medium' CHECK (priority IN ('highest', 'high', 'medium', 'low', 'lowest')),
    -- Values of the occurrences' other fields, by field `item_id`.
    fields           jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(fields) = 'object'),
    rrule            text NOT NULL CHECK (rrule ~ '^FREQ=(DAILY|WEEKLY|MONTHLY|YEARLY)(;[A-Z]+=[-0-9A-Z,]+)*$'),
    starts_on        date NOT NULL,
    time_zone        text NOT NULL,
    exception_dates  date[] NOT NULL DEFAULT '{}' CHECK (cardinality(exception_dates) <= 500),
    duration_minutes integer NOT NULL CHECK (duration_minutes > 0 AND duration_minutes <= 1440),
    non_working_day  text NOT NULL CHECK (non_working_day IN ('next', 'previous', 'skip')),
    missed           text NOT NULL DEFAULT 'stay_open' CHECK (missed IN ('stay_open', 'close')),
    created_by       uuid REFERENCES account (id) ON DELETE SET NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, project_id) REFERENCES node (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX recurring_series_project_idx ON recurring_series (tenant_id, project_id, created_at, id);

SELECT app_setup_business_table('recurring_series');

-- The time zone must be one PostgreSQL knows, as for tenants and accounts.
CREATE FUNCTION app_check_series_time_zone() RETURNS trigger
    LANGUAGE plpgsql
AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_catalog.pg_timezone_names WHERE name = NEW.time_zone) THEN
        RAISE EXCEPTION 'unknown time zone %', NEW.time_zone USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER check_time_zone BEFORE INSERT OR UPDATE OF time_zone ON recurring_series
    FOR EACH ROW EXECUTE FUNCTION app_check_series_time_zone();

CREATE TABLE series_assignment (
    tenant_id   uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    series_id   uuid NOT NULL,
    resource_id uuid NOT NULL,
    -- 0 first: its calendar decides the working days.
    position    integer NOT NULL CHECK (position >= 0),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (series_id, resource_id),
    UNIQUE (series_id, position) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (tenant_id, series_id) REFERENCES recurring_series (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, resource_id) REFERENCES resource (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX series_assignment_resource_idx ON series_assignment (tenant_id, resource_id);

SELECT app_setup_business_table('series_assignment');

ALTER TABLE issue
    ADD COLUMN series_id uuid,
    ADD COLUMN occurrence_date date,
    ADD CONSTRAINT issue_series_fk FOREIGN KEY (tenant_id, series_id)
        REFERENCES recurring_series (tenant_id, id) ON DELETE SET NULL (series_id),
    -- An occurrence has its date; one detached from its series keeps it.
    ADD CONSTRAINT issue_occurrence_check CHECK (series_id IS NULL OR occurrence_date IS NOT NULL);

-- One ticket per series and date.
CREATE UNIQUE INDEX issue_series_occurrence_idx ON issue (tenant_id, series_id, occurrence_date)
    WHERE series_id IS NOT NULL;
