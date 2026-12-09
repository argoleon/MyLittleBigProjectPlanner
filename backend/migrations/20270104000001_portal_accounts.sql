-- External accounts of the request portal (specification §11, §14,
-- L13-US04): invitations to a portal, self sign-ups waiting for their email
-- to be verified, and magic links. Every token is stored as its SHA-256 only
-- and works once.
--
-- * `portal_invitation`: a tenant admin invites an email to a portal. Its
--   link lets the owner of the email create an external account (or bring
--   the account they have) and grants them the portal once accepted: an
--   invitation-only portal lets in the accounts of its accepted invitations.
--   One row per portal and email: inviting again a revoked or expired email
--   renews it. Revoking an accepted invitation takes the access back. The
--   row goes with the membership of the account that accepted it.
-- * `portal_sign_up`: someone asks to sign up on a portal that allows it;
--   the emailed link proves the address, then they choose a name and a
--   password. Nothing about the account exists until then.
-- * `magic_link`: signs an external member in to a portal without password,
--   once, within minutes.

CREATE TABLE portal_invitation (
    id          uuid PRIMARY KEY,
    tenant_id   uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    portal_id   uuid NOT NULL,
    -- Normalized by the application (trimmed, lower case).
    email       text NOT NULL
                CHECK (email = lower(email) AND length(email) BETWEEN 3 AND 254
                       AND position('@' IN email) > 1),
    token_hash  bytea NOT NULL,
    expires_at  timestamptz NOT NULL,
    status      text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'accepted', 'revoked')),
    -- The admin who sent it; NULL once their account is erased.
    invited_by  uuid REFERENCES account (id) ON DELETE SET NULL,
    -- The account that accepted it.
    account_id  uuid,
    accepted_at timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, token_hash),
    CONSTRAINT portal_invitation_accepted CHECK (status <> 'accepted' OR (account_id IS NOT NULL AND accepted_at IS NOT NULL)),
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, account_id) REFERENCES membership (tenant_id, account_id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX portal_invitation_email_idx ON portal_invitation (tenant_id, portal_id, email);
-- The list of a portal's invitations, in creation order (keyset pagination).
CREATE INDEX portal_invitation_created_idx ON portal_invitation (tenant_id, portal_id, created_at, id);
-- Whether an account was invited to a portal.
CREATE INDEX portal_invitation_account_idx ON portal_invitation (tenant_id, account_id, portal_id)
    WHERE status = 'accepted';
SELECT app_setup_business_table('portal_invitation');

CREATE TABLE portal_sign_up (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    portal_id  uuid NOT NULL,
    email      text NOT NULL
               CHECK (email = lower(email) AND length(email) BETWEEN 3 AND 254
                      AND position('@' IN email) > 1),
    token_hash bytea NOT NULL,
    expires_at timestamptz NOT NULL,
    used_at    timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    version    bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, token_hash),
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX portal_sign_up_email_idx ON portal_sign_up (tenant_id, email);
SELECT app_setup_business_table('portal_sign_up');

CREATE TABLE magic_link (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    account_id uuid NOT NULL,
    -- The portal the link signs in to.
    portal_id  uuid NOT NULL,
    token_hash bytea NOT NULL,
    expires_at timestamptz NOT NULL,
    used_at    timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    version    bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, token_hash),
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, account_id) REFERENCES membership (tenant_id, account_id) ON DELETE CASCADE
);
CREATE INDEX magic_link_account_idx ON magic_link (tenant_id, account_id);
SELECT app_setup_business_table('magic_link');

-- The erasure of an account (app_erase_account, owned by mlbpp_owner)
-- reaches every tenant: the owner sees these tables whole.
CREATE POLICY portal_invitation_platform ON portal_invitation TO mlbpp_owner USING (true) WITH CHECK (true);
CREATE POLICY portal_sign_up_platform ON portal_sign_up TO mlbpp_owner USING (true) WITH CHECK (true);
CREATE POLICY magic_link_platform ON magic_link TO mlbpp_owner USING (true) WITH CHECK (true);

-- An erased account leaves no email behind: the invitations and sign-ups
-- not tied to its memberships (which go with them) are deleted too.
CREATE FUNCTION app_forget_portal_emails() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    DELETE FROM public.portal_invitation WHERE email = OLD.email;
    DELETE FROM public.portal_sign_up WHERE email = OLD.email;
    RETURN NULL;
END
$$;
REVOKE EXECUTE ON FUNCTION app_forget_portal_emails() FROM PUBLIC;
CREATE TRIGGER forget_portal_emails AFTER UPDATE OF erased_at ON account
    FOR EACH ROW WHEN (OLD.erased_at IS NULL AND NEW.erased_at IS NOT NULL)
    EXECUTE FUNCTION app_forget_portal_emails();
