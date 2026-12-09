-- Emails to requesters (specification §11, §12, L13-US06).
--
-- * `issue.portal_id`: the portal a request was sent through, with or
--   without an account. Only such tickets email their requester, with that
--   portal's templates; a ticket loses it when its portal is deleted.
-- * `anonymous_requester.locale`: the language of the browser of its last
--   request, for its emails (else the tenant's).
-- * `portal_email_template`: a portal's own template of one of the emails
--   (`received`, `status_changed`, `commented`), replacing the default one.
--   Plain text (`text`: the bodies are strings) or rich text (`rich`: the
--   bodies are editor documents, read through the allow-list); subjects and
--   bodies in French and English. Deleting it restores the default.

ALTER TABLE issue ADD COLUMN portal_id uuid;
ALTER TABLE issue ADD CONSTRAINT issue_portal_fk
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE SET NULL (portal_id);
CREATE INDEX issue_portal_idx ON issue (tenant_id, portal_id) WHERE portal_id IS NOT NULL;

ALTER TABLE anonymous_requester ADD COLUMN locale text CHECK (locale IN ('fr', 'en'));

CREATE TABLE portal_email_template (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    portal_id  uuid NOT NULL,
    notice     text NOT NULL CHECK (notice IN ('received', 'status_changed', 'commented')),
    format     text NOT NULL CHECK (format IN ('text', 'rich')),
    -- {"fr": …, "en": …}
    subject    jsonb NOT NULL CHECK (jsonb_typeof(subject) = 'object'),
    -- {"fr": …, "en": …}: strings (`text`) or documents (`rich`).
    body       jsonb NOT NULL CHECK (jsonb_typeof(body) = 'object'),
    updated_by uuid REFERENCES account (id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    version    bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, portal_id, notice),
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE
);
SELECT app_setup_business_table('portal_email_template');
