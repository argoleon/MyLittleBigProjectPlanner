-- The names of many accounts at once (L17-US01, load tests).
--
-- `app_member_name` reads three tables for one account: called for each
-- person of a board or a search (hundreds), it made most of their time.
-- This gives, in one statement, what it gives for each account of
-- `p_accounts`: "Deleted user #N" once erased in the current tenant, else
-- the account's name, else the service account's; NULL for none of them.
-- Row-level security applies: the caller's tenant only. Keep both alike.
CREATE FUNCTION app_member_names(p_accounts uuid[]) RETURNS TABLE (account_id uuid, name text)
    LANGUAGE sql STABLE
    SET search_path = pg_catalog, public
AS $$
    SELECT ids.id, coalesce('Deleted user #' || e.pseudonym_number, a.display_name, s.name)
    FROM unnest(p_accounts) AS ids (id)
    LEFT JOIN public.erased_member e ON e.account_id = ids.id
    LEFT JOIN public.account a ON a.id = ids.id
    LEFT JOIN public.service_account s ON s.id = ids.id
$$;
GRANT EXECUTE ON FUNCTION app_member_names(uuid[]) TO mlbpp_app;
