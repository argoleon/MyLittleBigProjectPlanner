-- Dashboard shares (specification §13, L14-US04): who else sees a
-- dashboard, and who else changes it.
--
-- * A share names a member, a group, a team (the members its resources
--   are, as the team changes) or the whole organization, with the role
--   `viewer` (reads it) or `editor` (also renames it, changes its gadgets
--   and its shares). A reader with several shares gets the strongest role;
--   only the owner deletes it (and a tenant admin, once it is shared).
-- * A member, group or team that goes takes its shares with it. A member
--   who leaves the tenant keeps the dashboards they shared (shown under
--   their former name), the others go (`infra::dashboards::delete_private_of`).
-- * Gadgets always read their data with the reader's own rights: a share
--   gives the layout, never the tickets behind it.

CREATE TABLE dashboard_share (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    dashboard_id uuid NOT NULL,
    target       text NOT NULL CHECK (target IN ('member', 'group', 'team', 'organization')),
    account_id   uuid,
    group_id     uuid,
    team_id      uuid,
    role         text NOT NULL CHECK (role IN ('viewer', 'editor')),
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    -- Exactly the column of its target, none for the organization.
    CHECK ((target = 'member') = (account_id IS NOT NULL)
       AND (target = 'group') = (group_id IS NOT NULL)
       AND (target = 'team') = (team_id IS NOT NULL)),
    -- One share per target and dashboard.
    UNIQUE NULLS NOT DISTINCT (tenant_id, dashboard_id, target, account_id, group_id, team_id),
    FOREIGN KEY (tenant_id, dashboard_id) REFERENCES dashboard (tenant_id, id) ON DELETE CASCADE,
    -- All in the same tenant as the row.
    FOREIGN KEY (tenant_id, account_id) REFERENCES membership (tenant_id, account_id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, group_id) REFERENCES "group" (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, team_id) REFERENCES team (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX dashboard_share_account_idx ON dashboard_share (tenant_id, account_id) WHERE account_id IS NOT NULL;
CREATE INDEX dashboard_share_group_idx ON dashboard_share (tenant_id, group_id) WHERE group_id IS NOT NULL;
CREATE INDEX dashboard_share_team_idx ON dashboard_share (tenant_id, team_id) WHERE team_id IS NOT NULL;
CREATE INDEX dashboard_share_organization_idx ON dashboard_share (tenant_id) WHERE target = 'organization';
SELECT app_setup_business_table('dashboard_share');
