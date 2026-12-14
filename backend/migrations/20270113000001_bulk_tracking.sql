-- Bulk actions followed in real time, from the interface or the API
-- (L15-US05).
--
-- * `origin`: where the request came from (the web application or a
--   token), written to the history of each ticket it changes.
-- * `signalled_at`: when the requester's browsers were last told that a
--   background action moved on. The worker tells them at most about once a
--   second (and always at the end), so that 10,000 tickets do not flood the
--   tenant's event log.

ALTER TABLE bulk_action
    ADD COLUMN origin text NOT NULL DEFAULT 'interface' CHECK (origin IN ('interface', 'api', 'mcp')),
    ADD COLUMN signalled_at timestamptz;
