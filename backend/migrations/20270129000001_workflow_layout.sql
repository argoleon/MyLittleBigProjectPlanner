-- Where each status stands on the diagram of its workflow (P02-US01),
-- edited by drag and drop.
--
-- Null, for every existing workflow and every new status: the application
-- computes its place. The positions belong to the version like the rest of
-- the status, so copies and publications keep them.

ALTER TABLE workflow_status
    ADD COLUMN layout_x integer,
    ADD COLUMN layout_y integer,
    -- domain::workflows::LAYOUT_MAX.
    ADD CONSTRAINT workflow_status_layout_check CHECK (
        (layout_x IS NULL AND layout_y IS NULL)
        OR (layout_x IS NOT NULL AND layout_y IS NOT NULL
            AND layout_x BETWEEN 0 AND 5000 AND layout_y BETWEEN 0 AND 5000)
    );
