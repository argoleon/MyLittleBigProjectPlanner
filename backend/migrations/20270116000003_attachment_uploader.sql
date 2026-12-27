-- The uploads of one account (L17-US03): those it announced and has not
-- sent, and what a portal requester attached in the last 24 hours, are
-- counted at each announcement.
CREATE INDEX attachment_tenant_uploader_idx ON attachment (tenant_id, uploaded_by, created_at);
