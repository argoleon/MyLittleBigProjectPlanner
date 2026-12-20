-- How many organizations the signed-in account belongs to, whatever the
-- state of its memberships and of the organizations (L17-US03): a sign-in
-- through one organization's identity provider erases the account only
-- when it belongs to that organization alone. Row-level security applies:
-- the account reads its own memberships only.
CREATE FUNCTION app_my_tenant_count() RETURNS bigint
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT count(*) FROM public.membership WHERE account_id = app_current_account()
$$;
REVOKE EXECUTE ON FUNCTION app_my_tenant_count() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_my_tenant_count() TO mlbpp_app;
