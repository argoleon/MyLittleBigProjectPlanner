-- A new password reaches what the account left in every tenant (specification
-- §14): row-level security limits the application to the current one, hence
-- these functions, for an account that is a member of the current tenant.

-- Ends the unused reset links of the account, in every tenant. How many.
CREATE FUNCTION app_revoke_password_resets(p_account uuid) RETURNS bigint
    LANGUAGE sql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    WITH revoked AS (
        UPDATE public.password_reset SET used_at = now(), version = version + 1
        WHERE account_id = p_account AND used_at IS NULL
          AND EXISTS (SELECT 1 FROM public.membership m
                      WHERE m.account_id = p_account AND m.tenant_id = app_current_tenant())
        RETURNING 1
    )
    SELECT count(*) FROM revoked
$$;
REVOKE EXECUTE ON FUNCTION app_revoke_password_resets(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_revoke_password_resets(uuid) TO mlbpp_app;

-- Revokes the personal API tokens of the account and the applications it
-- authorized, in every tenant. How many.
CREATE FUNCTION app_revoke_account_access(p_account uuid) RETURNS bigint
    LANGUAGE sql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    WITH mine AS (
        SELECT 1 FROM public.membership m
        WHERE m.account_id = p_account AND m.tenant_id = app_current_tenant()
    ), tokens AS (
        UPDATE public.api_token SET revoked_at = now()
        WHERE account_id = p_account AND revoked_at IS NULL AND EXISTS (SELECT 1 FROM mine)
        RETURNING 1
    ), grants AS (
        UPDATE public.oauth_grant SET revoked_at = now()
        WHERE account_id = p_account AND revoked_at IS NULL AND EXISTS (SELECT 1 FROM mine)
        RETURNING 1
    )
    SELECT (SELECT count(*) FROM tokens) + (SELECT count(*) FROM grants)
$$;
REVOKE EXECUTE ON FUNCTION app_revoke_account_access(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_revoke_account_access(uuid) TO mlbpp_app;
