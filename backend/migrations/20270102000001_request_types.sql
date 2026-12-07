-- Request types of a portal and public status labels (specification §11,
-- L13-US02).
--
-- * `request_type`: what a requester picks on a portal. It creates tickets
--   of an issue type of the portal's project configuration (by its item id,
--   stable across versions) and lists the fields of its form, in order
--   (`fields`, see domain::request_types): built-in ones by key, the
--   configuration's fields by item id, each with an optional label and help
--   text and whether it is required. The configuration may change later:
--   the form is resolved against it when read, so the item ids are checked
--   when written only (trigger below), like the rest of the application.
-- * `portal_status_label`: the label requesters see for a status of the
--   project's workflows, set per portal. Without one, the status's portal
--   label of the configuration (`workflow_status.portal_label`), else the
--   label of its category: requesters never see the internal name.

CREATE TABLE request_type (
    id            uuid PRIMARY KEY,
    tenant_id     uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    portal_id     uuid NOT NULL,
    -- Item id of an issue type of the configuration of the portal's project.
    issue_type_id uuid NOT NULL,
    -- Translatable: {"fr": …, "en": …}, at least one.
    name          jsonb NOT NULL CHECK (jsonb_typeof(name) = 'object' AND name <> '{}'::jsonb),
    description   jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(description) = 'object'),
    -- A Material Symbols name.
    icon          text NOT NULL CHECK (icon ~ '^[a-z0-9_]{1,60}$'),
    position      integer NOT NULL CHECK (position >= 0),
    -- [{"builtin": "summary" | "fieldId": "<item id>", "label": {…}, "help": {…}, "required": bool}]
    fields        jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(fields) = 'array'),
    created_by    uuid REFERENCES account (id) ON DELETE SET NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       bigint NOT NULL DEFAULT 1,
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX request_type_portal_idx ON request_type (tenant_id, portal_id, position);
SELECT app_setup_business_table('request_type');

-- The issue type must be one of the published configuration of the
-- portal's project, and may create tickets on its own: neither a sub-task
-- type nor a milestone type.
CREATE FUNCTION app_check_request_type() RETURNS trigger
    LANGUAGE plpgsql
AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM portal p
        JOIN node n ON n.tenant_id = p.tenant_id AND n.id = p.project_id
        JOIN project_config_version v ON v.tenant_id = n.tenant_id AND v.config_id = n.config_id
                                     AND v.state = 'published'
        JOIN issue_type t ON t.version_id = v.id AND t.item_id = NEW.issue_type_id
        WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.portal_id
          AND NOT t.is_subtask AND NOT t.is_milestone
    ) THEN
        RAISE EXCEPTION 'request_type.issue_type_not_allowed' USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER check_request_type BEFORE INSERT OR UPDATE OF issue_type_id, portal_id ON request_type
    FOR EACH ROW EXECUTE FUNCTION app_check_request_type();

CREATE TABLE portal_status_label (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL REFERENCES tenant (id) ON DELETE CASCADE,
    portal_id  uuid NOT NULL,
    -- Item id of a status of the project configuration's workflows.
    status_id  uuid NOT NULL,
    label      jsonb NOT NULL CHECK (jsonb_typeof(label) = 'object' AND label <> '{}'::jsonb),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (portal_id, status_id),
    FOREIGN KEY (tenant_id, portal_id) REFERENCES portal (tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX portal_status_label_tenant_idx ON portal_status_label (tenant_id, portal_id);
SELECT app_setup_business_table('portal_status_label');
