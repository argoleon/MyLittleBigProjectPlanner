-- Requests without an account on a portal (specification §11, §14,
-- L13-US05).
--
-- * `anonymous_requester`: an email that submitted requests on a portal of
--   the tenant without an account, one row per tenant and email. Its
--   tickets have it as `issue.anonymous_requester_id` and no reporter; its
--   comments have it as `comment.anonymous_requester_id` and no author.
--   Once an account of the tenant proves the email (verified sign-up,
--   accepted invitation, or a member opening the emailed link), the
--   tickets are attached to it: it becomes their reporter, and the author of
--   the comments; `account_id` says to which account. Erasing the requester
--   (by its email, or with the account of the same email) removes the email
--   and every tracking link; the tickets and the comments stay.
-- * `tracking_link`: the emailed link of one ticket of a requester, through
--   one portal. Stored as the SHA-256 of its token only; it does not
--   expire, and is revoked by deleting it.

CREATE TABLE anonymous_requester (
    id          uuid PRIMARY KEY,
    tenant_id   uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    -- Normalized by the application (trimmed, lower case); NULL once erased.
    email       text
                CHECK (email = lower(email) AND length(email) BETWEEN 3 AND 254
                       AND position('@' IN email) > 1),
    -- First time one of its tracking links was opened: the email is proven.
    verified_at timestamptz,
    -- The account its tickets were attached to.
    account_id  uuid REFERENCES account (id) ON DELETE SET NULL,
    attached_at timestamptz,
    erased_at   timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    CONSTRAINT anonymous_requester_erased CHECK ((email IS NULL) = (erased_at IS NOT NULL))
);
CREATE UNIQUE INDEX anonymous_requester_email_idx ON anonymous_requester (tenant_id, email)
    WHERE email IS NOT NULL;
SELECT app_setup_business_table('anonymous_requester');

ALTER TABLE issue ADD COLUMN anonymous_requester_id uuid;
ALTER TABLE issue ADD CONSTRAINT issue_anonymous_requester_fk
    FOREIGN KEY (tenant_id, anonymous_requester_id) REFERENCES anonymous_requester (tenant_id, id);
CREATE INDEX issue_anonymous_requester_idx ON issue (tenant_id, anonymous_requester_id)
    WHERE anonymous_requester_id IS NOT NULL;

ALTER TABLE comment ADD COLUMN anonymous_requester_id uuid;
ALTER TABLE comment ADD CONSTRAINT comment_anonymous_requester_fk
    FOREIGN KEY (tenant_id, anonymous_requester_id) REFERENCES anonymous_requester (tenant_id, id);
CREATE INDEX comment_anonymous_requester_idx ON comment (tenant_id, anonymous_requester_id)
    WHERE anonymous_requester_id IS NOT NULL;

CREATE TABLE tracking_link (
    id                     uuid PRIMARY KEY,
    tenant_id              uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    issue_id               uuid NOT NULL,
    anonymous_requester_id uuid NOT NULL,
    -- The portal the link opens the ticket on.
    portal_id              uuid NOT NULL,
    token_hash             bytea NOT NULL,
    last_used_at           timestamptz,
    created_at             timestamptz NOT NULL DEFAULT now(),
    updated_at             timestamptz NOT NULL DEFAULT now(),
    version                bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, token_hash),
    FOREIGN KEY (tenant_id, issue_id) REFERENCES issue (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, anonymous_requester_id) REFERENCES anonymous_requester (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX tracking_link_requester_idx ON tracking_link (tenant_id, anonymous_requester_id);
CREATE INDEX tracking_link_issue_idx ON tracking_link (tenant_id, issue_id);
SELECT app_setup_business_table('tracking_link');

-- The erasure of an account (app_erase_account, owned by mlbpp_owner)
-- reaches every tenant: the owner sees these tables whole.
CREATE POLICY anonymous_requester_platform ON anonymous_requester TO mlbpp_owner USING (true) WITH CHECK (true);
CREATE POLICY tracking_link_platform ON tracking_link TO mlbpp_owner USING (true) WITH CHECK (true);

-- An erased account leaves no email behind: its invitations and sign-ups
-- (L13-US04), and now the requests it sent without an account, lose it.
CREATE OR REPLACE FUNCTION app_forget_portal_emails() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    DELETE FROM public.portal_invitation WHERE email = OLD.email;
    DELETE FROM public.portal_sign_up WHERE email = OLD.email;
    DELETE FROM public.tracking_link
        WHERE anonymous_requester_id IN (SELECT id FROM public.anonymous_requester WHERE email = OLD.email);
    UPDATE public.anonymous_requester SET email = NULL, erased_at = now() WHERE email = OLD.email;
    RETURN NULL;
END
$$;
