-- Comments, files and time entries brought by an import (P01-US02).
--
-- Their author may have no account here: none is created, the name the
-- source gives is kept and shown. `external_id` is their identifier at the
-- source of the ticket they are on.

ALTER TABLE comment
    ADD COLUMN external_author text CHECK (length(external_author) BETWEEN 1 AND 255),
    ADD COLUMN external_id     text CHECK (length(external_id) BETWEEN 1 AND 255),
    ADD CONSTRAINT comment_one_author CHECK (external_author IS NULL OR author_id IS NULL);
CREATE UNIQUE INDEX comment_external_idx ON comment (tenant_id, issue_id, external_id)
    WHERE external_id IS NOT NULL;

ALTER TABLE attachment
    ADD COLUMN external_author text CHECK (length(external_author) BETWEEN 1 AND 255),
    ADD COLUMN external_id     text CHECK (length(external_id) BETWEEN 1 AND 255),
    ADD CONSTRAINT attachment_one_author CHECK (external_author IS NULL OR uploaded_by IS NULL);
CREATE UNIQUE INDEX attachment_external_idx ON attachment (tenant_id, issue_id, external_id)
    WHERE external_id IS NOT NULL;

-- One entry of the source may be several here: 24 hours at most each.
ALTER TABLE time_entry
    ADD COLUMN external_author text CHECK (length(external_author) BETWEEN 1 AND 255),
    ADD COLUMN external_id     text CHECK (length(external_id) BETWEEN 1 AND 255),
    ADD CONSTRAINT time_entry_one_author CHECK (external_author IS NULL OR account_id IS NULL);
CREATE INDEX time_entry_external_idx ON time_entry (tenant_id, issue_id, external_id)
    WHERE external_id IS NOT NULL;

-- A file of a ticket written by an import, still to copy from the source.
-- Its row goes once handled; `id` becomes the attachment's, so that a copy
-- that starts again writes the same object.
CREATE TABLE data_import_file (
    id              uuid PRIMARY KEY,
    tenant_id       uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    import_id       uuid NOT NULL,
    issue_id        uuid NOT NULL,
    -- The key of the ticket at the source, for the report.
    external_key    text NOT NULL CHECK (length(external_key) BETWEEN 1 AND 255),
    external_id     text NOT NULL CHECK (length(external_id) BETWEEN 1 AND 255),
    name            text NOT NULL CHECK (length(name) BETWEEN 1 AND 255),
    size            bigint NOT NULL CHECK (size >= 0),
    media_type      text NOT NULL CHECK (length(media_type) <= 255),
    author_id       uuid REFERENCES account (id) ON DELETE SET NULL,
    external_author text CHECK (length(external_author) BETWEEN 1 AND 255),
    attached_at     timestamptz NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, import_id, issue_id, external_id),
    FOREIGN KEY (tenant_id, import_id) REFERENCES data_import (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, issue_id) REFERENCES issue (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX data_import_file_next_idx ON data_import_file (tenant_id, import_id, id);
CREATE INDEX data_import_file_issue_idx ON data_import_file (tenant_id, issue_id);
SELECT app_setup_business_table('data_import_file');
