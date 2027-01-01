-- Imports run again (P01-US04): only what changed at the source since the
-- last time is read, and a ticket changed on both sides follows the rule the
-- admin chose.

ALTER TABLE data_import
    -- The completed import this one runs again.
    ADD COLUMN previous_id   uuid,
    ADD COLUMN conflict_rule text NOT NULL DEFAULT 'report'
        CHECK (conflict_rule IN ('keep', 'overwrite', 'report')),
    ADD FOREIGN KEY (tenant_id, previous_id) REFERENCES data_import (tenant_id, id)
        ON DELETE SET NULL (previous_id);
CREATE INDEX data_import_previous_idx ON data_import (tenant_id, previous_id) WHERE previous_id IS NOT NULL;
-- Two at once would bring the same changes twice.
CREATE UNIQUE INDEX data_import_again_idx ON data_import (tenant_id, system, site)
    WHERE previous_id IS NOT NULL AND state <> 'completed';

ALTER TABLE data_import_project
    -- Where this project was left: what changed before is already here.
    ADD COLUMN since         timestamptz,
    -- Created by an import: its new tickets keep their numbers as well.
    ADD COLUMN keeps_numbers boolean NOT NULL DEFAULT false;

-- The version of the ticket last brought, on both sides.
ALTER TABLE external_ref
    ADD COLUMN source_updated_at timestamptz,
    -- Of the values of the ticket at the source: a comment added there
    -- changes its date, not its values.
    ADD COLUMN source_hash       text CHECK (length(source_hash) = 64),
    ADD COLUMN issue_version     bigint,
    -- What was brought of its comments, time, files and links, by kind and
    -- identifier: what was deleted here since does not come back.
    ADD COLUMN parts             text[] NOT NULL DEFAULT '{}',
    -- When the source changed, for a change seen and not brought: the next
    -- run reads from there.
    ADD COLUMN behind_since      timestamptz;
CREATE INDEX external_ref_behind_idx ON external_ref (tenant_id, system, site, behind_since)
    WHERE behind_since IS NOT NULL;

-- The version an import last wrote: another one means someone here edited or
-- deleted the comment.
ALTER TABLE comment ADD COLUMN imported_version bigint;
