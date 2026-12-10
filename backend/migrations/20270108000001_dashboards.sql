-- Dashboards (specification §13, L14-US01): a member's page of gadgets.
--
-- * A dashboard belongs to its owner (an account, not a membership: a
--   shared dashboard, L14-US04, will outlive its owner's departure). Their
--   private dashboards go with their membership (`infra::members::remove`,
--   and the erasure job across tenants).
-- * Its gadgets flow in a grid of four columns, in `position` order (0
--   first, no gaps), each `width` columns wide (1 to 4) and `height` rows
--   high (1 to 3). Their `kind` and `settings` are checked by
--   `domain::dashboards` (the kinds grow with L14-US02 and US03).
-- * `version` covers the dashboard and its gadgets: every change to either
--   bumps it, so a stale tab cannot overwrite a newer layout.
-- * `dashboard_last_viewed`: the dashboard each member opened last, which
--   the dashboards page opens first.

CREATE TABLE dashboard (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    -- None: the account no longer exists.
    owner_id   uuid REFERENCES account (id) ON DELETE SET NULL,
    name       text NOT NULL CHECK (length(name) BETWEEN 1 AND 100 AND name = btrim(name)),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    version    bigint NOT NULL DEFAULT 1,
    -- Target of the tenant-checked foreign keys below.
    UNIQUE (tenant_id, id)
);
CREATE INDEX dashboard_owner_idx ON dashboard (tenant_id, owner_id);
SELECT app_setup_business_table('dashboard');

CREATE TABLE gadget (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    dashboard_id uuid NOT NULL,
    kind         text NOT NULL CHECK (kind ~ '^[a-z][a-z_]{0,39}$'),
    -- None: the kind's own title, in the reader's language.
    title        text CHECK (length(title) BETWEEN 1 AND 100 AND title = btrim(title)),
    position     integer NOT NULL CHECK (position >= 0),
    width        smallint NOT NULL CHECK (width BETWEEN 1 AND 4),
    height       smallint NOT NULL CHECK (height BETWEEN 1 AND 3),
    settings     jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    -- Checked at commit: a new layout rewrites every position at once.
    CONSTRAINT gadget_position_key UNIQUE (tenant_id, dashboard_id, position) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (tenant_id, dashboard_id) REFERENCES dashboard (tenant_id, id) ON DELETE CASCADE
);
SELECT app_setup_business_table('gadget');

CREATE TABLE dashboard_last_viewed (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    account_id   uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    dashboard_id uuid NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, account_id),
    FOREIGN KEY (tenant_id, dashboard_id) REFERENCES dashboard (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX dashboard_last_viewed_dashboard_idx ON dashboard_last_viewed (tenant_id, dashboard_id);
SELECT app_setup_business_table('dashboard_last_viewed');
