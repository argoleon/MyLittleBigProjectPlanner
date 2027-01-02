-- Imports from OpenProject too (specification §21, P01-US03).
ALTER TABLE import_connection
    DROP CONSTRAINT import_connection_system_check,
    ADD CONSTRAINT import_connection_system_check CHECK (system IN ('jira', 'openproject'));
