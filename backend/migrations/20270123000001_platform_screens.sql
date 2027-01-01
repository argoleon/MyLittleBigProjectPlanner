-- What the platform administration screens need (L18-US04): the search of
-- the tenants, and the lookup of a global account by its email, with its
-- tenants, before its erasure. For platform super admins only.

-- A page of the tenants whose name or slug contains `p_query` (all when
-- NULL), case ignored, in creation order, after (p_after_created, p_after_id).
CREATE FUNCTION app_platform_search_tenants(
    p_actor uuid, p_query text, p_after_created timestamptz, p_after_id uuid, p_limit integer
) RETURNS SETOF public.tenant
    LANGUAGE plpgsql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    PERFORM app_require_platform_admin(p_actor);
    RETURN QUERY
        SELECT * FROM public.tenant t
        WHERE (p_query IS NULL OR strpos(lower(t.name), lower(p_query)) > 0 OR strpos(t.slug, lower(p_query)) > 0)
          AND (p_after_id IS NULL OR (t.created_at, t.id) > (p_after_created, p_after_id))
        ORDER BY t.created_at, t.id
        LIMIT p_limit;
END
$$;

-- The account holding `p_email` (normalized), not erased.
CREATE FUNCTION app_platform_account(p_actor uuid, p_email text)
    RETURNS TABLE (id uuid, email text, display_name text, platform_admin boolean, created_at timestamptz)
    LANGUAGE plpgsql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    PERFORM app_require_platform_admin(p_actor);
    RETURN QUERY
        SELECT a.id, a.email, a.display_name,
               EXISTS (SELECT 1 FROM public.platform_admin p WHERE p.account_id = a.id), a.created_at
        FROM public.account a
        WHERE a.email = p_email AND a.erased_at IS NULL;
END
$$;

-- The tenants of the account `p_account`, by name. `last_admin`: it is the
-- only active tenant admin there, which `app_erase_account` refuses.
CREATE FUNCTION app_platform_account_tenants(p_actor uuid, p_account uuid)
    RETURNS TABLE (id uuid, slug text, name text, account_type text, tenant_role text, last_admin boolean)
    LANGUAGE plpgsql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    PERFORM app_require_platform_admin(p_actor);
    RETURN QUERY
        SELECT t.id, t.slug, t.name, m.account_type, m.tenant_role,
               m.tenant_role = 'tenant_admin' AND m.status = 'active' AND m.account_type = 'internal'
               AND NOT EXISTS (
                   SELECT 1 FROM public.membership o
                   WHERE o.tenant_id = m.tenant_id AND o.account_id <> p_account
                     AND o.tenant_role = 'tenant_admin' AND o.status = 'active' AND o.account_type = 'internal'
               )
        FROM public.membership m JOIN public.tenant t ON t.id = m.tenant_id
        WHERE m.account_id = p_account
        ORDER BY lower(t.name), t.id;
END
$$;

REVOKE EXECUTE ON FUNCTION app_platform_search_tenants(uuid, text, timestamptz, uuid, integer) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_platform_account(uuid, text) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_platform_account_tenants(uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_platform_search_tenants(uuid, text, timestamptz, uuid, integer) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_platform_account(uuid, text) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_platform_account_tenants(uuid, uuid) TO mlbpp_app;

-- Replaced by app_platform_search_tenants.
DROP FUNCTION app_platform_tenants(uuid, timestamptz, uuid, integer);

-- An address where the platform super admin who asked for the export
-- `p_id` of the current tenant can sign in: the slug of their oldest tenant.
CREATE FUNCTION app_tenant_export_platform_slug(p_id uuid) RETURNS text
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT t.slug
    FROM public.tenant_export e
    JOIN public.membership m ON m.account_id = e.requested_by
    JOIN public.tenant t ON t.id = m.tenant_id
    WHERE e.id = p_id AND e.tenant_id = public.app_current_tenant() AND e.by_platform
      AND m.account_type = 'internal' AND m.status = 'active' AND t.status = 'active'
    ORDER BY m.created_at, t.id
    LIMIT 1
$$;
REVOKE EXECUTE ON FUNCTION app_tenant_export_platform_slug(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_tenant_export_platform_slug(uuid) TO mlbpp_app;
