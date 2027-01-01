-- The home page (L18-US03): the dashboard each member chose to see on it.
-- Kept while it is not shared with them for a time: it shows again once it
-- is. No row: none chosen.

CREATE TABLE dashboard_home (
    id           uuid PRIMARY KEY,
    tenant_id    uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    account_id   uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    dashboard_id uuid NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, account_id),
    FOREIGN KEY (tenant_id, dashboard_id) REFERENCES dashboard (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX dashboard_home_dashboard_idx ON dashboard_home (tenant_id, dashboard_id);
SELECT app_setup_business_table('dashboard_home');
