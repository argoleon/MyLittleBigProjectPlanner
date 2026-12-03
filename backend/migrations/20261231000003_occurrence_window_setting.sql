-- The occurrence window is one of the tenant's workload settings
-- (L11-US02, Admin › Workload): `app_update_workload_settings` takes it too.

DROP FUNCTION app_update_workload_settings(uuid, bigint[], integer[], smallint, text, boolean);

-- Changes the workload settings of the current tenant for `p_actor`, who
-- must be one of its active internal tenant admins, if the tenant's version
-- is one of `p_versions` (NULL: any). Returns the tenant row, none when
-- the version does not match.
CREATE FUNCTION app_update_workload_settings(
    p_actor uuid, p_versions bigint[], p_capacity integer[], p_tolerance smallint, p_overload_mode text,
    p_counts_provisional boolean, p_occurrence_window integer
) RETURNS SETOF public.tenant
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.membership m
        WHERE m.tenant_id = app_current_tenant() AND m.account_id = p_actor
          AND m.tenant_role = 'tenant_admin' AND m.status = 'active' AND m.account_type = 'internal'
    ) THEN
        RAISE EXCEPTION 'tenant admins only' USING ERRCODE = 'insufficient_privilege';
    END IF;
    RETURN QUERY
        UPDATE public.tenant t
        SET default_capacity_minutes = p_capacity, overload_tolerance_percent = p_tolerance,
            overload_mode = p_overload_mode, overload_counts_provisional = p_counts_provisional,
            occurrence_window_days = p_occurrence_window,
            version = t.version + 1
        WHERE t.id = app_current_tenant() AND t.status = 'active'
          AND (p_versions IS NULL OR t.version = ANY (p_versions))
        RETURNING *;
END
$$;
REVOKE EXECUTE ON FUNCTION app_update_workload_settings(uuid, bigint[], integer[], smallint, text, boolean, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_update_workload_settings(uuid, bigint[], integer[], smallint, text, boolean, integer) TO mlbpp_app;
