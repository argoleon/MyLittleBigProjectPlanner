-- What a ticket left by a bulk status change does not meet of the condition
-- of the transition (P02-US02): a list of texts per language,
-- {"fr": [...], "en": [...]}, as they read when it was refused.
ALTER TABLE bulk_action_item ADD COLUMN conditions jsonb;
