-- 20261225_settings_origin_stamp.sql
--
-- G3.3: per-key winning origin stamp for synced settings. Two terminals
-- editing the same setting offline used to keep each other's value
-- forever (SETTINGS-CONCURRENT-WRITE-DIVERGES-01): the settings arm
-- applied on arrival with no ordering rule. Each row now records the
-- `(origin_created_at, origin_terminal_id)` stamp of the write that
-- won it; a local set stamps itself, and a remote item applies only
-- if its stamp sorts after the stored one. The stamp travels with the
-- item, so clock skew cannot split the decision between tills.
--
-- NULL stamp = a row written before this migration (or by a lane that
-- does not stamp): any stamped remote write wins over it, and the
-- next local set stamps the row. ADD COLUMN has no IF NOT EXISTS in
-- SQLite, so the columns stand on the drift path's pragma_table_info
-- fallback (precedent: 20261225_offline_queue_envelope_v.sql). No
-- index, table or trigger — the schema surface pins are unchanged.

ALTER TABLE settings ADD COLUMN origin_created_at TEXT;
ALTER TABLE settings ADD COLUMN origin_terminal_id TEXT;
