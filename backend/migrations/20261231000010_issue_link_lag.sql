-- Finish-to-start dependencies with a lag (L12-US04, specification §7):
-- the "blocks" and "depends on" links carry a lag in working days of the
-- organization's calendar, positive (the successor waits) or negative (it
-- may overlap). Other links have none.
ALTER TABLE issue_link
    ADD COLUMN lag_days integer NOT NULL DEFAULT 0,
    ADD CONSTRAINT issue_link_lag_range CHECK (lag_days BETWEEN -365 AND 365),
    ADD CONSTRAINT issue_link_lag_dependency CHECK (lag_days = 0 OR link_type IN ('blocks', 'depends_on'));
