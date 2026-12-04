-- Missed occurrences of recurring series (specification §9, §12,
-- L11-US05).
--
-- * `issue.late_since`: an open occurrence whose day has passed is late
--   from the day after (set by the worker, which notifies its assignee
--   once; cleared when it is done). The query language's `late`.
-- * `issue.not_done`: a missed occurrence of a series set to close them
--   (`recurring_series.missed = 'close'`) is closed automatically, as not
--   done, once the next occurrence's day has come; its history says so
--   (`closed_not_done`).
-- * A new notification event, `occurrence_late`, in the rules of every
--   configuration: by default the ticket's assignee.
ALTER TABLE issue ADD COLUMN late_since date;
ALTER TABLE issue ADD COLUMN not_done boolean NOT NULL DEFAULT false;
-- The late occurrences of a tenant: the query language, the worker.
CREATE INDEX issue_late_idx ON issue (tenant_id, late_since) WHERE late_since IS NOT NULL;

ALTER TABLE audit_log DROP CONSTRAINT audit_log_action_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_action_check CHECK (action IN (
    'created', 'updated', 'moved', 'link_added', 'link_removed',
    'comment_created', 'comment_updated', 'comment_deleted',
    'attachment_added', 'attachment_removed', 'overload_forced', 'resource_replaced',
    'time_logged', 'series_detached', 'closed_not_done'));

ALTER TABLE notification_rule DROP CONSTRAINT notification_rule_event_check;
ALTER TABLE notification_rule ADD CONSTRAINT notification_rule_event_check
    CHECK (event IN ('created', 'assigned', 'status_changed', 'commented', 'mentioned', 'absence_conflict',
                     'occurrence_late'));
ALTER TABLE notification DROP CONSTRAINT notification_event_check;
ALTER TABLE notification ADD CONSTRAINT notification_event_check
    CHECK (event IN ('created', 'assigned', 'status_changed', 'commented', 'mentioned', 'absence_conflict',
                     'occurrence_late', 'export_ready', 'bulk_done'));

-- The rule of `occurrence_late` of a version: the assignee.
CREATE FUNCTION app_seed_occurrence_late_rule(p_version uuid) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, public
AS $$
BEGIN
    INSERT INTO public.notification_rule (id, tenant_id, version_id, event, recipient_kinds)
    SELECT uuidv7(), v.tenant_id, v.id, 'occurrence_late', ARRAY['assignee']
    FROM public.project_config_version v
    WHERE v.id = p_version
    ON CONFLICT (version_id, event) DO NOTHING;
END
$$;

-- The default rules of a version (domain::notifications::DEFAULT_RULES; an
-- integration test keeps both in step), as Jira's default scheme.
CREATE OR REPLACE FUNCTION app_seed_default_notifications(p_version uuid) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, public
AS $$
DECLARE
    tenant uuid;
BEGIN
    SELECT tenant_id INTO tenant FROM public.project_config_version WHERE id = p_version;
    INSERT INTO public.notification_rule (id, tenant_id, version_id, event, recipient_kinds)
    VALUES
        (uuidv7(), tenant, p_version, 'created', ARRAY['reporter', 'assignee', 'watchers']),
        (uuidv7(), tenant, p_version, 'assigned', ARRAY['assignee']),
        (uuidv7(), tenant, p_version, 'status_changed', ARRAY['reporter', 'assignee', 'watchers']),
        (uuidv7(), tenant, p_version, 'commented', ARRAY['reporter', 'assignee', 'watchers']),
        (uuidv7(), tenant, p_version, 'mentioned', ARRAY['mentioned']);
    PERFORM public.app_seed_absence_conflict_rule(p_version);
    PERFORM public.app_seed_occurrence_late_rule(p_version);
END
$$;

-- The versions made before.
SELECT app_seed_occurrence_late_rule(v.id)
FROM project_config_version v
WHERE v.state IN ('published', 'draft');
