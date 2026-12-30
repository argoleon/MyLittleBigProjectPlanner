-- An idempotency key belongs to whoever sent it (specification §15): two
-- accounts of a tenant may use the same one, and nobody gets the answer of
-- another. The keys stored before belong to nobody and expire within a day.
ALTER TABLE idempotency_key
    ADD COLUMN owner_id uuid NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000',
    DROP CONSTRAINT idempotency_key_tenant_key_uq,
    ADD CONSTRAINT idempotency_key_tenant_owner_key_uq UNIQUE (tenant_id, owner_id, key);
-- The account of the transaction, a person or a service account; the nil id
-- without one.
ALTER TABLE idempotency_key ALTER COLUMN owner_id
    SET DEFAULT coalesce(app_current_account(), '00000000-0000-0000-0000-000000000000');
