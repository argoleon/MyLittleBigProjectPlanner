-- The first admin of an organization, invited by a platform super admin
-- (L18-US04). Only while it has no active admin: afterwards its admins
-- manage its members, and the platform opens no door to its data.

-- Whether the active tenant `p_tenant` has an active admin, and its open
-- invitation of an admin, if any. No row: no such tenant.
CREATE FUNCTION app_platform_first_admin(p_actor uuid, p_tenant uuid)
    RETURNS TABLE (has_admin boolean, email text, expires_at timestamptz)
    LANGUAGE plpgsql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    PERFORM app_require_platform_admin(p_actor);
    RETURN QUERY
        SELECT a.has_admin, i.email, i.expires_at
        FROM public.tenant t
        CROSS JOIN LATERAL (
            SELECT EXISTS (
                SELECT 1 FROM public.membership m
                WHERE m.tenant_id = t.id AND m.tenant_role = 'tenant_admin'
                  AND m.status = 'active' AND m.account_type = 'internal'
            ) AS has_admin
        ) a
        -- Once it has an admin, its invitations are its own business.
        LEFT JOIN LATERAL (
            SELECT v.email, v.expires_at FROM public.invitation v
            WHERE v.tenant_id = t.id AND v.tenant_role = 'tenant_admin' AND v.status = 'pending'
            ORDER BY v.created_at DESC, v.id DESC
            LIMIT 1
        ) i ON NOT a.has_admin
        WHERE t.id = p_tenant AND t.status = 'active';
END
$$;

-- Invites `p_email` (normalized) as the first admin of `p_tenant`, and
-- queues the email `p_payload`. Replaces the invitation sent before, whose
-- link stops working. Returns `invited`, `has_admin` or `already_member`;
-- NULL: no such tenant.
CREATE FUNCTION app_platform_invite_first_admin(
    p_actor uuid, p_tenant uuid, p_id uuid, p_email text, p_token_hash bytea, p_expires_at timestamptz,
    p_job_id uuid, p_job_kind text, p_payload jsonb, p_max_attempts integer
) RETURNS text
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    PERFORM app_require_platform_admin(p_actor);
    -- One at a time for a tenant.
    PERFORM 1 FROM public.tenant t WHERE t.id = p_tenant AND t.status = 'active' FOR UPDATE;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    IF EXISTS (
        SELECT 1 FROM public.membership m
        WHERE m.tenant_id = p_tenant AND m.tenant_role = 'tenant_admin'
          AND m.status = 'active' AND m.account_type = 'internal'
    ) THEN
        RETURN 'has_admin';
    END IF;
    IF EXISTS (
        SELECT 1 FROM public.membership m JOIN public.account a ON a.id = m.account_id
        WHERE m.tenant_id = p_tenant AND a.email = p_email
    ) THEN
        RETURN 'already_member';
    END IF;
    UPDATE public.invitation i SET status = 'revoked', version = i.version + 1
    WHERE i.tenant_id = p_tenant AND i.status = 'pending' AND (i.tenant_role = 'tenant_admin' OR i.email = p_email);
    INSERT INTO public.invitation (id, tenant_id, email, account_type, tenant_role, token_hash, expires_at, invited_by)
    VALUES (p_id, p_tenant, p_email, 'internal', 'tenant_admin', p_token_hash, p_expires_at, p_actor);
    INSERT INTO public.job (id, tenant_id, kind, payload, max_attempts)
    VALUES (p_job_id, p_tenant, p_job_kind, p_payload, p_max_attempts);
    RETURN 'invited';
END
$$;

REVOKE EXECUTE ON FUNCTION app_platform_first_admin(uuid, uuid) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION app_platform_invite_first_admin(uuid, uuid, uuid, text, bytea, timestamptz, uuid, text, jsonb, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_platform_first_admin(uuid, uuid) TO mlbpp_app;
GRANT EXECUTE ON FUNCTION app_platform_invite_first_admin(uuid, uuid, uuid, text, bytea, timestamptz, uuid, text, jsonb, integer) TO mlbpp_app;
