-- The project of each daily load row (L17-US01, load tests).
--
-- The heatmap leaves out, for each member, the load on projects they do not
-- see; the aggregates sum the load by project. Both found a row's project
-- through its ticket or its series: on 300,000 tickets, the heatmap of
-- every resource read and hashed the whole `issue` table for each request
-- (a quarter of a second). The row now carries it.
--
-- The database keeps it: filled from the ticket or the series when a row
-- is written, and changed with the ticket's project when a ticket moves
-- (`infra::issues::move_to`). A series never changes project.

ALTER TABLE resource_day_load ADD COLUMN project_id uuid;

CREATE FUNCTION app_day_load_project() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, public
AS $$
BEGIN
    NEW.project_id := coalesce(
        (SELECT project_id FROM public.issue WHERE id = NEW.issue_id),
        (SELECT project_id FROM public.recurring_series WHERE id = NEW.series_id));
    RETURN NEW;
END
$$;
CREATE TRIGGER day_load_project BEFORE INSERT ON resource_day_load
    FOR EACH ROW EXECUTE FUNCTION app_day_load_project();

CREATE FUNCTION app_day_load_follow_ticket() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, public
AS $$
BEGIN
    UPDATE public.resource_day_load SET project_id = NEW.project_id
    WHERE tenant_id = NEW.tenant_id
      AND assignment_id IN (
          SELECT id FROM public.assignment WHERE tenant_id = NEW.tenant_id AND issue_id = NEW.id);
    RETURN NULL;
END
$$;
CREATE TRIGGER day_load_follow_ticket AFTER UPDATE OF project_id ON issue
    FOR EACH ROW WHEN (OLD.project_id IS DISTINCT FROM NEW.project_id)
    EXECUTE FUNCTION app_day_load_follow_ticket();

-- The rows already written, one tenant at a time under its own context (RLS).
DO $$
DECLARE
    t record;
BEGIN
    FOR t IN SELECT id FROM tenant LOOP
        PERFORM set_config('app.tenant_id', t.id::text, true);
        UPDATE resource_day_load l SET project_id = i.project_id
        FROM issue i WHERE i.id = l.issue_id;
        UPDATE resource_day_load l SET project_id = s.project_id
        FROM recurring_series s WHERE s.id = l.series_id;
    END LOOP;
    PERFORM set_config('app.tenant_id', '', true);
END
$$;

ALTER TABLE resource_day_load ALTER COLUMN project_id SET NOT NULL;
