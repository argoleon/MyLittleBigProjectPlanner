-- Editing recurring series (specification §9, L11-US04).
--
-- An occurrence edited on its own is detached from its series: it keeps
-- its series and rule date (so that the series never creates it again, nor
-- counts its load twice) but series changes no longer touch it.
ALTER TABLE issue ADD COLUMN series_detached boolean NOT NULL DEFAULT false;

-- "This and following" splits a series: the new one remembers the one it
-- comes from.
ALTER TABLE recurring_series ADD COLUMN split_from uuid;
ALTER TABLE recurring_series ADD CONSTRAINT recurring_series_split_from_fkey
    FOREIGN KEY (tenant_id, split_from) REFERENCES recurring_series (tenant_id, id) ON DELETE SET NULL (split_from);

-- Its history tells it.
ALTER TABLE audit_log DROP CONSTRAINT audit_log_action_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_action_check CHECK (action IN (
    'created', 'updated', 'moved', 'link_added', 'link_removed',
    'comment_created', 'comment_updated', 'comment_deleted',
    'attachment_added', 'attachment_removed', 'overload_forced', 'resource_replaced',
    'time_logged', 'series_detached'));
