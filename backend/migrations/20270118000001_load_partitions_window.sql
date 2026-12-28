-- The monthly partitions of the daily load, within a window (specification
-- §8). `resource_day_load` is shared by every tenant, and a statement
-- without a day locks each of its partitions: they must stay few, whatever
-- the dates planned. Months from one year ago to six years ahead get a
-- partition of their own; the load of others goes to the default partition,
-- read like any other.
CREATE OR REPLACE FUNCTION app_ensure_load_partitions(first date, last date) RETURNS integer
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    this_month date := date_trunc('month', now() AT TIME ZONE 'UTC')::date;
    month      date;
    through    date;
    name       text;
    created    integer := 0;
    locked     boolean := false;
BEGIN
    IF first IS NULL OR last IS NULL OR last < first THEN
        RETURN 0;
    END IF;
    month := greatest(date_trunc('month', first)::date, (this_month - interval '12 months')::date);
    through := least(last, (this_month + interval '72 months')::date);
    WHILE month <= through LOOP
        name := format('resource_day_load_%s', to_char(month, 'YYYY_MM'));
        IF to_regclass('public.' || name) IS NULL THEN
            IF NOT locked THEN
                PERFORM pg_advisory_xact_lock(hashtext('public.resource_day_load partitions'));
                locked := true;
            END IF;
            -- Checked again under the lock: another transaction may have made it.
            IF to_regclass('public.' || name) IS NULL THEN
                BEGIN
                    EXECUTE format(
                        'CREATE TABLE public.%I PARTITION OF public.resource_day_load FOR VALUES FROM (%L) TO (%L)',
                        name, month, (month + interval '1 month')::date);
                    PERFORM public.app_secure_partition(('public.' || name)::regclass);
                    created := created + 1;
                EXCEPTION WHEN check_violation THEN
                    -- The default partition holds load of that month, written
                    -- while it was out of the window: the month stays there.
                    NULL;
                END;
            END IF;
        END IF;
        month := (month + interval '1 month')::date;
    END LOOP;
    RETURN created;
END
$$;
