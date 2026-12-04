-- Rescheduling from the Gantt (specification §7, L12-US03): a ticket moved
-- with its assignments shifted records it in its history
-- (`assignments_shifted`: the offset, its unit and how many assignments).
ALTER TABLE audit_log DROP CONSTRAINT audit_log_action_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_action_check CHECK (action IN (
    'created', 'updated', 'moved', 'link_added', 'link_removed',
    'comment_created', 'comment_updated', 'comment_deleted',
    'attachment_added', 'attachment_removed', 'overload_forced', 'resource_replaced',
    'time_logged', 'series_detached', 'closed_not_done', 'assignments_shifted'));
