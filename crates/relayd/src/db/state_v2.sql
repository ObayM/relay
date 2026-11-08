ALTER TABLE drafts ADD COLUMN draft_json TEXT;
ALTER TABLE drafts ADD COLUMN mirrored_at INTEGER;
ALTER TABLE drafts ADD COLUMN close_requested INTEGER NOT NULL DEFAULT 0;
CREATE INDEX outbox_due ON outbox(status, send_at);
