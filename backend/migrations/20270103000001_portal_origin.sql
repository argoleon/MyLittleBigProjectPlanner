-- Requests submitted on a portal (L13-US03) are recorded in the ticket
-- history with their own origin, `portal`. The constraint of the
-- partitioned table carries over to its partitions.
ALTER TABLE audit_log DROP CONSTRAINT audit_log_origin_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_origin_check
    CHECK (origin IN ('interface', 'api', 'mcp', 'import', 'system', 'portal'));
