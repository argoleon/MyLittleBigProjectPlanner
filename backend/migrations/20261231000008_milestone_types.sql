-- Milestone types (specification §7, L12-US02).
--
-- * `issue_type.is_milestone`: the tickets of such a type are milestones,
--   shown as a diamond on their day in the Gantt; one day, so a start and
--   a due date, when both are set, are the same day. A sub-task type is
--   never a milestone.
-- * The default types gain a "Milestone" type (under an epic, like a
--   task), last; configurations made before keep theirs: their admins add
--   a milestone type if they want one.
ALTER TABLE issue_type ADD COLUMN is_milestone boolean NOT NULL DEFAULT false;
ALTER TABLE issue_type ADD CONSTRAINT issue_type_milestone_not_subtask CHECK (NOT (is_milestone AND is_subtask));

CREATE OR REPLACE FUNCTION app_seed_default_issue_types(p_version uuid) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, public
AS $$
DECLARE
    tenant   uuid;
    workflow uuid;
    epic     uuid := uuidv7();
    story    uuid := uuidv7();
    task     uuid := uuidv7();
    bug      uuid := uuidv7();
BEGIN
    SELECT tenant_id INTO tenant FROM public.project_config_version WHERE id = p_version;
    SELECT item_id INTO workflow FROM public.workflow WHERE version_id = p_version ORDER BY position, key LIMIT 1;
    INSERT INTO public.issue_type
        (id, tenant_id, version_id, item_id, key, label, icon, color, is_subtask, is_milestone, position, parent_ids,
         workflow_id)
    VALUES
        (uuidv7(), tenant, p_version, epic, 'epic', '{"fr": "Epic", "en": "Epic"}', 'bolt', 'epic', false, false, 0,
         '{}', workflow),
        (uuidv7(), tenant, p_version, story, 'story', '{"fr": "Story", "en": "Story"}', 'bookmark', 'story', false,
         false, 1, ARRAY[epic], workflow),
        (uuidv7(), tenant, p_version, task, 'task', '{"fr": "Tâche", "en": "Task"}', 'task_alt', 'task', false, false,
         2, ARRAY[epic], workflow),
        (uuidv7(), tenant, p_version, bug, 'bug', '{"fr": "Bug", "en": "Bug"}', 'bug_report', 'bug', false, false, 3,
         ARRAY[epic], workflow),
        (uuidv7(), tenant, p_version, uuidv7(), 'subtask', '{"fr": "Sous-tâche", "en": "Sub-task"}',
         'subdirectory_arrow_right', 'task', true, false, 4, ARRAY[story, task, bug], workflow),
        (uuidv7(), tenant, p_version, uuidv7(), 'milestone', '{"fr": "Jalon", "en": "Milestone"}', 'diamond', 'task',
         false, true, 5, ARRAY[epic], workflow);
END
$$;
