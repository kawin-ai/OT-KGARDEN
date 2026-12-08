ALTER TABLE line_outbox ADD COLUMN retry_key uuid, ADD COLUMN next_try_at bigint;
CREATE INDEX line_outbox_due ON line_outbox(next_try_at) WHERE next_try_at IS NOT NULL AND NOT sent;
