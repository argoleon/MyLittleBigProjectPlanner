-- Notifications (specification §12) are for the members of the internal
-- application: an account external to a tenant gets none of its own, by
-- email or in a digest. The request portal writes to requesters apart.
CREATE OR REPLACE FUNCTION app_notification_recipients(p_accounts uuid[]) RETURNS TABLE (
    account_id uuid, email text, display_name text, locale text, preferences jsonb, daily_digest boolean
)
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT a.id, a.email, a.display_name, coalesce(a.locale, t.default_locale),
           coalesce(s.preferences, '{}'), coalesce(s.daily_digest, false)
    FROM public.account a
    JOIN public.membership m ON m.account_id = a.id AND m.tenant_id = app_current_tenant()
        AND m.status = 'active' AND m.account_type = 'internal'
    JOIN public.tenant t ON t.id = m.tenant_id
    LEFT JOIN public.notification_settings s ON s.account_id = a.id
    WHERE a.id = ANY (p_accounts)
$$;

-- The worker, in a tenant's transaction: where the request portal writes to
-- the requester `p_account`, an active member of the current tenant, internal
-- or external, and in which language.
CREATE FUNCTION app_portal_recipient(p_account uuid) RETURNS TABLE (
    email text, locale text
)
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT a.email, coalesce(a.locale, t.default_locale)
    FROM public.account a
    JOIN public.membership m ON m.account_id = a.id AND m.tenant_id = app_current_tenant()
        AND m.status = 'active'
    JOIN public.tenant t ON t.id = m.tenant_id
    WHERE a.id = p_account
$$;
REVOKE EXECUTE ON FUNCTION app_portal_recipient(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_portal_recipient(uuid) TO mlbpp_app;

CREATE OR REPLACE FUNCTION app_digest_notifications(p_account uuid) RETURNS TABLE (
    id uuid, created_at timestamptz, tenant_slug text, tenant_name text, event text,
    actor_name text, details jsonb
)
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT n.id, n.created_at, t.slug, t.name, n.event,
           public.app_member_name_in(n.tenant_id, n.actor_id), n.details
    FROM public.notification n
    JOIN public.tenant t ON t.id = n.tenant_id AND t.status = 'active'
    JOIN public.membership m ON m.tenant_id = n.tenant_id AND m.account_id = p_account
        AND m.status = 'active' AND m.account_type = 'internal'
    WHERE n.account_id = p_account AND n.email_wanted AND n.emailed_at IS NULL
    ORDER BY n.created_at, n.id
$$;
