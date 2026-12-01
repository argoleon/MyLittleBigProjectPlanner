-- Time logged on tickets (specification §10, L10-US01).
--
-- * `time_entry`: the time a member spent on a ticket, logged by
--   themselves: a local work date (the day they worked, no time zone), a
--   duration in minutes (more than nothing, at most a day), a comment, a
--   billable flag, where it was logged from. The member's resource, when
--   they have one, is kept for the planned vs. actual comparison to come.
-- * An erased member's entries stay, shown under their pseudonym (the time
--   was spent); their comments go when the erasure purges comments.
-- * The entries of one person on one date add up to at most 24 h: the
--   application checks it under a transaction-level advisory lock on the
--   person and the date.
-- * Logging records `time_logged` in the ticket's history (the Activity
--   tab); changes and deletions are audited, not shown there.

CREATE TABLE time_entry (
    id          uuid PRIMARY KEY,
    tenant_id   uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    issue_id    uuid NOT NULL,
    -- Who logged it, for themselves. None: an account removed for good.
    account_id  uuid REFERENCES account (id) ON DELETE SET NULL,
    -- The member's resource when they logged it, if they had one.
    resource_id uuid,
    work_date   date NOT NULL,
    minutes     integer NOT NULL CHECK (minutes > 0 AND minutes <= 1440),
    comment     text CHECK (comment IS NULL OR length(comment) BETWEEN 1 AND 2000),
    billable    boolean NOT NULL DEFAULT false,
    origin      text NOT NULL CHECK (origin IN ('interface', 'api', 'mcp', 'import', 'system')),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, issue_id) REFERENCES issue (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, resource_id) REFERENCES resource (tenant_id, id) ON DELETE SET NULL (resource_id)
);

CREATE INDEX time_entry_tenant_issue_idx ON time_entry (tenant_id, issue_id, work_date, id);
CREATE INDEX time_entry_tenant_account_idx ON time_entry (tenant_id, account_id, work_date, id);

SELECT app_setup_business_table('time_entry');

ALTER TABLE audit_log DROP CONSTRAINT audit_log_action_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_action_check CHECK (action IN (
    'created', 'updated', 'moved', 'link_added', 'link_removed',
    'comment_created', 'comment_updated', 'comment_deleted',
    'attachment_added', 'attachment_removed', 'overload_forced', 'resource_replaced',
    'time_logged'));
