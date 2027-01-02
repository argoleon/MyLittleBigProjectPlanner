-- Calculated fields (P02-US04): the value of a formula is stored with the
-- other values of the ticket, and follows them (`infra::calculated`).

-- Calculating a value again is no edit of the ticket: its version stays,
-- and so must the date of its last change (imported tickets keep the one of
-- their source, and every ticket of a project would otherwise read as just
-- changed when a formula does). Any other update still touches it.
DROP TRIGGER touch_updated_at ON issue;
CREATE TRIGGER touch_updated_at BEFORE UPDATE ON issue
    FOR EACH ROW
    WHEN (NEW.version <> OLD.version OR NEW.fields IS NOT DISTINCT FROM OLD.fields)
    EXECUTE FUNCTION app_touch_updated_at();
