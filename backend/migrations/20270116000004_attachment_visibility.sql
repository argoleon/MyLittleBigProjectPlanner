-- Who sees a file of a ticket (L17-US03), as for comments: internal, the
-- team; or public, also the requester on the portal. A member's file is
-- internal until made public; a requester's is public.
ALTER TABLE attachment ADD COLUMN visibility text NOT NULL DEFAULT 'internal'
    CHECK (visibility IN ('internal', 'public'));

-- The files attached so far by the ticket's reporter: on a portal, its
-- requester, who saw them there.
UPDATE attachment a SET visibility = 'public'
FROM issue i
WHERE i.id = a.issue_id AND i.reporter_id = a.uploaded_by;
