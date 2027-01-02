-- Automation rules of a project configuration (P02-US03). Specification §5.
--
-- A rule belongs to a version of its configuration, like its workflows, and
-- keeps `item_id` from one version to the next. Switching it off applies at
-- once, without publishing: `automation_off` is apart from the versions.
-- The worker runs the rules from the outbox, as the "Automation" principal
-- of the tenant, and logs each run.

CREATE TABLE automation_rule (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    version_id   uuid NOT NULL,
    item_id      uuid NOT NULL,
    -- They run in this order.
    position     integer NOT NULL,
    name         jsonb NOT NULL CHECK (jsonb_typeof(name) = 'object'),
    trigger_kind text NOT NULL
                 CHECK (trigger_kind IN ('created', 'field_changed', 'transitioned', 'commented', 'scheduled')),
    -- What starts it and what it does, as `infra::automations` writes them.
    trigger      jsonb NOT NULL CHECK (jsonb_typeof(trigger) = 'object'),
    condition    text NOT NULL DEFAULT '' CHECK (length(condition) <= 2000),
    actions      jsonb NOT NULL CHECK (jsonb_typeof(actions) = 'array'),
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      bigint NOT NULL DEFAULT 1,
    UNIQUE (version_id, item_id),
    FOREIGN KEY (tenant_id, version_id) REFERENCES project_config_version (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX automation_rule_tenant_version_idx ON automation_rule (tenant_id, version_id);
SELECT app_setup_business_table('automation_rule');
CREATE POLICY automation_rule_platform ON automation_rule TO mlbpp_owner USING (true) WITH CHECK (true);

ALTER TABLE project_config_change DROP CONSTRAINT project_config_change_item_kind_check;
ALTER TABLE project_config_change ADD CONSTRAINT project_config_change_item_kind_check
    CHECK (item_kind IN ('issue_type', 'field', 'workflow', 'screen', 'notification', 'automation'));

-- The rules switched off, whatever the version.
CREATE TABLE automation_off (
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    config_id  uuid NOT NULL,
    item_id    uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (config_id, item_id),
    FOREIGN KEY (tenant_id, config_id) REFERENCES project_config (tenant_id, id) ON DELETE CASCADE
);
SELECT app_setup_business_table('automation_off');
CREATE POLICY automation_off_platform ON automation_off TO mlbpp_owner USING (true) WITH CHECK (true);

-- The days whose run of a scheduled rule was queued: one each.
CREATE TABLE automation_slot (
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    config_id  uuid NOT NULL,
    item_id    uuid NOT NULL,
    day        date NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (config_id, item_id, day),
    FOREIGN KEY (tenant_id, config_id) REFERENCES project_config (tenant_id, id) ON DELETE CASCADE
);
SELECT app_setup_business_table('automation_slot');
CREATE POLICY automation_slot_platform ON automation_slot TO mlbpp_owner USING (true) WITH CHECK (true);

-- The log of the runs, kept 30 days. A rule runs once per ticket for an
-- event or a day (`run_of`), whatever the retries.
CREATE TABLE automation_run (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    config_id    uuid NOT NULL,
    item_id      uuid NOT NULL,
    -- Its name then.
    rule_name    jsonb NOT NULL,
    trigger_kind text NOT NULL,
    run_of       text NOT NULL,
    issue_id     uuid NOT NULL,
    issue_key    text NOT NULL,
    depth        integer NOT NULL,
    status       text NOT NULL CHECK (status IN ('done', 'failed', 'stopped', 'limited')),
    -- What its actions did, or why one could not.
    outcome      jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(outcome) = 'object'),
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (config_id, item_id, run_of, issue_id),
    FOREIGN KEY (tenant_id, config_id) REFERENCES project_config (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX automation_run_config_idx ON automation_run (tenant_id, config_id, created_at DESC, id DESC);
CREATE INDEX automation_run_recent_idx ON automation_run (tenant_id, created_at);
SELECT app_setup_business_table('automation_run');
CREATE POLICY automation_run_platform ON automation_run TO mlbpp_owner USING (true) WITH CHECK (true);

-- ---------------------------------------------------------------------------
-- The identity the rules act as: one principal per tenant, which never
-- signs in and holds no role.
-- ---------------------------------------------------------------------------
ALTER TABLE principal DROP CONSTRAINT principal_kind_check;
ALTER TABLE principal ADD CONSTRAINT principal_kind_check
    CHECK (kind IN ('account', 'service_account', 'automation'));

CREATE TABLE automation_identity (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL UNIQUE REFERENCES tenant (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
SELECT app_setup_business_table('automation_identity');
CREATE TRIGGER register_principal AFTER INSERT OR DELETE ON automation_identity
    FOR EACH ROW EXECUTE FUNCTION app_register_principal('automation');

DROP POLICY principal_visible ON principal;
CREATE POLICY principal_visible ON principal FOR SELECT TO mlbpp_app USING (
    EXISTS (SELECT 1 FROM account a WHERE a.id = principal.id)
    OR EXISTS (SELECT 1 FROM service_account s WHERE s.id = principal.id)
    OR EXISTS (SELECT 1 FROM automation_identity r WHERE r.id = principal.id));

-- It shows as "Automation" (keep the three alike).
CREATE OR REPLACE FUNCTION app_member_name(p_account uuid) RETURNS text
    LANGUAGE sql STABLE
    SET search_path = pg_catalog, public
AS $$
    SELECT coalesce(
        (SELECT 'Deleted user #' || pseudonym_number FROM public.erased_member WHERE account_id = p_account),
        (SELECT display_name FROM public.account WHERE id = p_account),
        (SELECT name FROM public.service_account WHERE id = p_account),
        (SELECT 'Automation' FROM public.automation_identity WHERE id = p_account))
$$;

CREATE OR REPLACE FUNCTION app_member_name_in(p_tenant uuid, p_account uuid) RETURNS text
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT coalesce(
        (SELECT 'Deleted user #' || pseudonym_number FROM public.erased_member
         WHERE tenant_id = p_tenant AND account_id = p_account),
        (SELECT display_name FROM public.account WHERE id = p_account),
        (SELECT name FROM public.service_account WHERE tenant_id = p_tenant AND id = p_account),
        (SELECT 'Automation' FROM public.automation_identity WHERE tenant_id = p_tenant AND id = p_account))
$$;
CREATE POLICY automation_identity_platform ON automation_identity TO mlbpp_owner USING (true) WITH CHECK (true);

CREATE OR REPLACE FUNCTION app_member_names(p_accounts uuid[]) RETURNS TABLE (account_id uuid, name text)
    LANGUAGE sql STABLE
    SET search_path = pg_catalog, public
AS $$
    SELECT ids.id, coalesce('Deleted user #' || e.pseudonym_number, a.display_name, s.name,
                            CASE WHEN r.id IS NOT NULL THEN 'Automation' END)
    FROM unnest(p_accounts) AS ids (id)
    LEFT JOIN public.erased_member e ON e.account_id = ids.id
    LEFT JOIN public.account a ON a.id = ids.id
    LEFT JOIN public.service_account s ON s.id = ids.id
    LEFT JOIN public.automation_identity r ON r.id = ids.id
$$;

-- ---------------------------------------------------------------------------
-- What a rule writes says so. Both settings are local to the transaction of
-- the run: whatever writes an event or an entry of the history meanwhile
-- carries them, and nothing else does.
-- ---------------------------------------------------------------------------
-- How many rules, one after the other, led to the event; 0 for a person's.
ALTER TABLE outbox_event ADD COLUMN automation_depth integer NOT NULL
    DEFAULT coalesce(nullif(current_setting('app.automation_depth', true), '')::integer, 0);
-- The name of the rule that made the change.
ALTER TABLE audit_log ADD COLUMN rule_name jsonb
    DEFAULT nullif(current_setting('app.automation_rule', true), '')::jsonb;
ALTER TABLE audit_log DROP CONSTRAINT audit_log_origin_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_origin_check
    CHECK (origin IN ('interface', 'api', 'mcp', 'import', 'system', 'portal', 'automation'));
ALTER TABLE comment DROP CONSTRAINT comment_source_check;
ALTER TABLE comment ADD CONSTRAINT comment_source_check
    CHECK (source IN ('member', 'transition', 'automation'));

ALTER TABLE notification DROP CONSTRAINT notification_event_check;
ALTER TABLE notification ADD CONSTRAINT notification_event_check
    CHECK (event IN ('created', 'assigned', 'status_changed', 'commented', 'mentioned', 'absence_conflict',
                     'occurrence_late', 'export_ready', 'bulk_done', 'automation'));

-- ---------------------------------------------------------------------------
-- Schedules: the worker asks which published rules there are, with the time
-- it is in their tenant; it tells those due (`domain::automation::Schedule`).
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_scheduled_automations() RETURNS TABLE (
    tenant_id uuid, config_id uuid, item_id uuid, trigger jsonb, is_off boolean, local_now timestamp, published_at timestamp)
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT r.tenant_id, v.config_id, r.item_id, r.trigger,
           EXISTS (SELECT 1 FROM public.automation_off o
                   WHERE o.config_id = v.config_id AND o.item_id = r.item_id),
           now() AT TIME ZONE t.time_zone, v.published_at AT TIME ZONE t.time_zone
    FROM public.automation_rule r
    JOIN public.project_config_version v ON v.id = r.version_id AND v.state = 'published'
    JOIN public.tenant t ON t.id = r.tenant_id AND t.status = 'active'
    WHERE r.trigger_kind = 'scheduled'
$$;
REVOKE EXECUTE ON FUNCTION app_scheduled_automations() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_scheduled_automations() TO mlbpp_app;

-- Queues the run of a scheduled rule for `p_day`; false if that day was
-- already taken. A rule switched off takes its day without a run
-- (`p_run` false): switched on later, it does not catch up.
CREATE FUNCTION app_queue_scheduled_automation(p_tenant uuid, p_config uuid, p_item uuid, p_day date, p_run boolean)
    RETURNS boolean
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    INSERT INTO public.automation_slot (tenant_id, config_id, item_id, day)
    VALUES (p_tenant, p_config, p_item, p_day)
    ON CONFLICT DO NOTHING;
    IF NOT FOUND OR NOT p_run THEN
        RETURN false;
    END IF;
    INSERT INTO public.job (id, tenant_id, kind, payload)
    VALUES (uuidv7(), p_tenant, 'automation.schedule',
            jsonb_build_object('configId', p_config, 'ruleId', p_item, 'day', p_day));
    RETURN true;
END
$$;
REVOKE EXECUTE ON FUNCTION app_queue_scheduled_automation(uuid, uuid, uuid, date, boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_queue_scheduled_automation(uuid, uuid, uuid, date, boolean) TO mlbpp_app;

-- Removes the runs and days older than `p_days` days; how many runs.
CREATE FUNCTION app_purge_automation_log(p_days integer) RETURNS bigint
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    removed bigint;
BEGIN
    DELETE FROM public.automation_slot WHERE day < current_date - p_days;
    DELETE FROM public.automation_run WHERE created_at < now() - make_interval(days => p_days);
    GET DIAGNOSTICS removed = ROW_COUNT;
    RETURN removed;
END
$$;
REVOKE EXECUTE ON FUNCTION app_purge_automation_log(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_purge_automation_log(integer) TO mlbpp_app;
