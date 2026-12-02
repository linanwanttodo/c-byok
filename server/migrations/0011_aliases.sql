-- Model aliases: a stable model ID Cursor can select, routing to an ordered
-- list of configured BYOK model hashes. Target hashes intentionally have no
-- foreign key: a deleted or reconfigured target stays visible so the alias can
-- be repaired instead of silently dropping configuration.
CREATE TABLE aliases (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE
        CHECK(length(name) BETWEEN 1 AND 64 AND name NOT GLOB '*[^a-z0-9._-]*'),
    description TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
    targets_json TEXT NOT NULL CHECK(json_valid(targets_json) AND json_type(targets_json) = 'array'),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    CHECK(enabled = 0 OR json_array_length(targets_json) > 0)
);
