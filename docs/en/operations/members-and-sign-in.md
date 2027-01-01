# Members and sign-in

[Operations guide](README.md) › Members and sign-in

## Sessions

Members sign in with their email and password (Argon2id hashes), or through their organization's identity provider. Sessions live in Valkey: any `api` instance serves them, and they survive a restart.

- A session ends after `SESSION_IDLE_MINUTES` without use (8 hours by default), and `SESSION_MAX_AGE_HOURS` after sign-in at the latest (3 days). Signing out or resetting the password ends it at once.
- Its cookie is `HttpOnly`, `Secure` and `SameSite=Lax`, scoped to the organization's host name.
- After 5 failed sign-ins on an email, or 30 from one client address, sign-in is refused for 15 minutes. An account is never locked for longer: anybody who knows an email could then keep its owner out. Two-step verification or single sign-on protects an account better.
- Passwords have at least 12 characters, and the usual ones (`Password2026!`, a repeated pattern, a run of the keyboard) are refused.
- Resetting a forgotten password also revokes the account's API tokens and the applications it authorized, in every organization. Changing it from My account does so when asked.

In My account, members set their language and time zone (the organization's time zone applies until they choose one), change their password (which ends their other sessions, in every organization) and see their open sessions with the device and the latest activity, ending any of them.

## Two-step verification

Members can turn on two-step verification with an authenticator app (TOTP), with 8 single-use backup codes. A tenant admin can require it for every member signing in with a password (Administration › Authentication); members without it then enroll at their next sign-in. After 5 wrong codes, the account's verification is blocked for 15 minutes. The request portals ask for the code too, when an account with two-step verification signs in there with its password.

The backup codes have 20 characters since v0.18.0. Shorter ones given before still work: to get new ones, turn two-step verification off, then on again.

The TOTP secrets are encrypted with `data_encryption_key`: keep a copy of that key with the backups.

## Identity providers (OIDC)

Tenant admins add OIDC identity providers (Entra ID, Google, Okta, Keycloak…) in Administration › Authentication: issuer URL, client id and secret (stored encrypted with `data_encryption_key`). Register the redirect URI shown there at the provider: `https://<organization host>/api/v1/auth/oidc/callback`.

- Members are matched by their email, which the provider must vouch for (`email_verified`), or by a directory claim chosen by the admin (`upn`…). Nobody is created on the fly: members are invited first.
- The policy can then require SSO for internal members. Members marked as local accounts keep their password: contractors outside the directory, and the bootstrapped administrator, so that a broken SSO locks nobody out.
- Issuers must be HTTPS (`OIDC_ALLOW_HTTP=true` is for development only).
- Issuers on a private network are accepted with a single organization, and refused with several (`TENANCY_MODE=multi`) unless `OIDC_ALLOW_PRIVATE_ADDRESSES=true`. When a test fails, the reason is in the logs of the `api`.

**SAML and LDAP / Active Directory** go through Keycloak (profile `sso`): configure the SAML identity provider or the LDAP user federation in Keycloak (`https://<MLBPP_DOMAIN>/auth`, user `admin`, password in `deploy/secrets/keycloak_admin_password`), then add Keycloak to the organization as an OIDC provider, with the issuer `https://<MLBPP_DOMAIN>/auth/realms/<realm>`.

## Members, invitations and groups

Tenant admins manage members in Administration › Members.

- **Invite**: an email is invited as an internal member (the application) or an external one (the request portal only), with a role. The worker emails a link valid for 7 days, which can be sent again or revoked.
- **Accept**: opening the link creates the account with the name and password chosen there, or adds the organization to an existing account, whose password stays and which then signs in as usual.
- **Change or remove**: a role change applies to the member's next request. Removing a member, or making them external, ends their sessions in that organization at once; their account and their other organizations stay. The last active tenant admin cannot be demoted or removed.
- **Groups** gather members, to grant them roles together.
- These changes are logged with the `audit` log target.

## Several organizations

An account can belong to several organizations; a session holds one. In multi-tenant mode, the organization selector of the navigation drawer lists the member's organizations with their role in each. Picking one opens a session there through a one-time link valid for 60 seconds, under that organization's own policy (SSO, two-step verification). External members (request portal) are not offered the internal application.

## Platform super admin

The platform super admin (the first administrator, `BOOTSTRAP_ADMIN_EMAIL`) has a **Platform** entry in the navigation, which the others do not see:

- **Organizations**: search, create, invite the first admin of a new organization, change (language, time zone, quotas, default capacity), [export](organization-export.md) and delete the organizations (see [Installation](installation.md#5-first-organization-and-administrator)).
- **Accounts**: find an account by its email and erase it (see [Data protection](data-protection.md)).

Sign in with your password: a sign-in through an organization's identity provider does not open the platform. The API offers the same under `/api/v1/platform`.
