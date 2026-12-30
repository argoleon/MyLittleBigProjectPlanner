-- The history of tickets is only added to: the application's role may
-- insert and read entries, neither change nor remove them. The one change
-- an erasure asks for, removing the content of a person's comments
-- (specification §14), goes through a function that does nothing else.
REVOKE UPDATE, DELETE ON audit_log FROM mlbpp_app;

-- Removes the content of the comments of `p_author` from the history of the
-- current tenant (row-level security applies to the function too); the
-- number of entries changed. They keep their action, comment, time and actor.
CREATE FUNCTION app_purge_comment_history(p_author uuid) RETURNS bigint
    LANGUAGE sql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    WITH purged AS (
        UPDATE public.audit_log l
        SET old_value = l.old_value - 'content', new_value = l.new_value - 'content'
        FROM public.comment c
        WHERE l.tenant_id = public.app_current_tenant()
          AND l.action IN ('comment_created', 'comment_updated', 'comment_deleted')
          AND c.id = coalesce(l.new_value ->> 'commentId', l.old_value ->> 'commentId')::uuid
          AND c.author_id = p_author
          AND (l.old_value ? 'content' OR l.new_value ? 'content')
        RETURNING 1)
    SELECT count(*) FROM purged
$$;
REVOKE EXECUTE ON FUNCTION app_purge_comment_history(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_purge_comment_history(uuid) TO mlbpp_app;
