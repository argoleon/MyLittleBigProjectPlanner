-- Search tickets by their history (P03-US01): `WAS` and `CHANGED` read the
-- changes of one field, over a period or all of them. The index of a
-- ticket's own history (`audit_log_entity_idx`) starts with the ticket.
-- The partitions created later inherit it.
CREATE INDEX audit_log_field_idx ON audit_log (tenant_id, field, created_at) WHERE field IS NOT NULL;
