-- Luma 2.0 核心迁移（可执行基线，方案 6.2）。
-- 所有时间戳为 UTC 毫秒整数；ID 为 Rust 生成的 UUIDv7 文本。

CREATE TABLE media_sources (
  id                TEXT PRIMARY KEY,
  root_path         TEXT NOT NULL,
  normalized_root   TEXT NOT NULL UNIQUE,
  label             TEXT NOT NULL,
  enabled           INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
  online_state      TEXT NOT NULL DEFAULT 'unknown'
                    CHECK (online_state IN ('unknown','online','offline')),
  last_scan_id      TEXT,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL
);

CREATE TABLE scans (
  id                TEXT PRIMARY KEY,
  source_id         TEXT NOT NULL REFERENCES media_sources(id) ON DELETE CASCADE,
  mode              TEXT NOT NULL CHECK (mode IN ('full','incremental')),
  state             TEXT NOT NULL CHECK (state IN ('queued','walking','reconciling','done','cancelled','failed')),
  started_at        INTEGER,
  finished_at       INTEGER,
  total_seen        INTEGER NOT NULL DEFAULT 0,
  added_count       INTEGER NOT NULL DEFAULT 0,
  updated_count     INTEGER NOT NULL DEFAULT 0,
  missing_count     INTEGER NOT NULL DEFAULT 0,
  error_code        TEXT,
  created_at        INTEGER NOT NULL
);
CREATE INDEX ix_scans_source_created ON scans(source_id, created_at DESC);

CREATE TABLE media_items (
  id                TEXT PRIMARY KEY,
  kind              TEXT NOT NULL CHECK (kind IN ('movie','series','episode')),
  parent_id         TEXT,
  tmdb_id           INTEGER,
  season_number     INTEGER,
  episode_number    INTEGER,
  title             TEXT NOT NULL,
  original_title    TEXT,
  overview          TEXT,
  release_date      TEXT,
  runtime_min       INTEGER,
  vote_average_x10  INTEGER,
  genres_json       TEXT NOT NULL DEFAULT '[]',
  dominant_color    TEXT,
  poster_key        TEXT,
  backdrop_key      TEXT,
  match_state       TEXT NOT NULL DEFAULT 'unmatched'
                    CHECK (match_state IN ('auto','manual','review','unmatched')),
  match_score       REAL,
  match_source      TEXT,
  metadata_rev      INTEGER NOT NULL DEFAULT 0,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL,
  FOREIGN KEY (parent_id) REFERENCES media_items(id) ON DELETE CASCADE,
  CHECK (
    (kind = 'episode' AND parent_id IS NOT NULL
      AND season_number >= 0 AND episode_number >= 1)
    OR
    (kind IN ('movie','series') AND parent_id IS NULL
      AND season_number IS NULL AND episode_number IS NULL)
  )
);

CREATE UNIQUE INDEX ux_items_tmdb_movie
  ON media_items(tmdb_id)
  WHERE kind = 'movie' AND tmdb_id IS NOT NULL;
CREATE UNIQUE INDEX ux_items_tmdb_series
  ON media_items(tmdb_id)
  WHERE kind = 'series' AND tmdb_id IS NOT NULL;
CREATE UNIQUE INDEX ux_items_episode_number
  ON media_items(parent_id, season_number, episode_number)
  WHERE kind = 'episode';
CREATE INDEX ix_items_library
  ON media_items(kind, updated_at DESC, id DESC);
CREATE INDEX ix_items_parent
  ON media_items(parent_id, season_number, episode_number);

CREATE TABLE media_files (
  id                  TEXT PRIMARY KEY,
  source_id           TEXT NOT NULL REFERENCES media_sources(id) ON DELETE CASCADE,
  item_id             TEXT REFERENCES media_items(id) ON DELETE SET NULL,
  path                TEXT NOT NULL,
  normalized_path     TEXT NOT NULL,
  volume_serial       TEXT,
  file_index          TEXT,
  size_bytes          INTEGER NOT NULL CHECK (size_bytes >= 0),
  mtime_ns            INTEGER NOT NULL,
  head_tail_hash      TEXT,
  parse_state         TEXT NOT NULL DEFAULT 'pending'
                      CHECK (parse_state IN ('pending','parsed','ambiguous','failed')),
  parsed_title        TEXT,
  parsed_year         INTEGER,
  parsed_season       INTEGER,
  parsed_episode      INTEGER,
  parse_confidence_x1000 INTEGER,
  probe_state         TEXT NOT NULL DEFAULT 'pending'
                      CHECK (probe_state IN ('pending','probed','failed','skipped')),
  technical_json      TEXT,
  missing_since       INTEGER,
  last_seen_scan_id   TEXT,
  created_at          INTEGER NOT NULL,
  updated_at          INTEGER NOT NULL,
  UNIQUE (source_id, normalized_path)
);
CREATE INDEX ix_files_item_active ON media_files(item_id, missing_since);
CREATE INDEX ix_files_parse ON media_files(parse_state, updated_at);
CREATE INDEX ix_files_seen ON media_files(source_id, last_seen_scan_id);
CREATE INDEX ix_files_identity ON media_files(volume_serial, file_index)
  WHERE volume_serial IS NOT NULL AND file_index IS NOT NULL;

CREATE TABLE playback_progress (
  item_id       TEXT PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
  position_ms   INTEGER NOT NULL DEFAULT 0 CHECK (position_ms >= 0),
  duration_ms   INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
  completed     INTEGER NOT NULL DEFAULT 0 CHECK (completed IN (0,1)),
  completed_at  INTEGER,
  updated_at    INTEGER NOT NULL
);
CREATE INDEX ix_progress_recent ON playback_progress(updated_at DESC);
CREATE INDEX ix_progress_incomplete
  ON playback_progress(updated_at DESC) WHERE completed = 0;

CREATE TABLE playback_sessions (
  id            TEXT PRIMARY KEY,
  item_id       TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
  file_id       TEXT REFERENCES media_files(id) ON DELETE SET NULL,
  generation    INTEGER NOT NULL CHECK (generation >= 1),
  state         TEXT NOT NULL CHECK (state IN
                 ('launching','loading','playing','paused','ended','failed','crashed')),
  checkpoint_ms INTEGER NOT NULL DEFAULT 0 CHECK (checkpoint_ms >= 0),
  exit_kind     TEXT CHECK (exit_kind IN ('graceful','crashed','app_shutdown')),
  started_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL
);
CREATE INDEX ix_sessions_item ON playback_sessions(item_id, started_at DESC);
CREATE INDEX ix_sessions_recover ON playback_sessions(state, updated_at DESC);

CREATE TABLE jobs (
  id                 TEXT PRIMARY KEY,
  kind               TEXT NOT NULL,
  priority           INTEGER NOT NULL DEFAULT 0,
  payload_json       TEXT NOT NULL,
  payload_version    INTEGER NOT NULL DEFAULT 1,
  idempotency_key    TEXT NOT NULL UNIQUE,
  state              TEXT NOT NULL DEFAULT 'queued'
                     CHECK (state IN ('queued','leased','done','failed','cancelled')),
  available_at       INTEGER NOT NULL,
  lease_until        INTEGER,
  attempts           INTEGER NOT NULL DEFAULT 0,
  max_attempts       INTEGER NOT NULL DEFAULT 5,
  last_error_kind    TEXT,
  last_error_message TEXT,
  created_at         INTEGER NOT NULL,
  updated_at         INTEGER NOT NULL
);
CREATE INDEX ix_jobs_claim ON jobs(state, kind, priority DESC, available_at);
CREATE INDEX ix_jobs_lease ON jobs(state, lease_until);

CREATE TABLE outbox (
  id              TEXT PRIMARY KEY,
  aggregate_type  TEXT NOT NULL,
  aggregate_id    TEXT NOT NULL,
  event_type      TEXT NOT NULL,
  event_version   INTEGER NOT NULL DEFAULT 1,
  payload_json    TEXT NOT NULL,
  available_at    INTEGER NOT NULL,
  attempts        INTEGER NOT NULL DEFAULT 0,
  published_at    INTEGER,
  last_error      TEXT,
  created_at      INTEGER NOT NULL
);
CREATE INDEX ix_outbox_unpublished
  ON outbox(published_at, available_at, created_at)
  WHERE published_at IS NULL;

CREATE TABLE http_cache (
  cache_key       TEXT PRIMARY KEY,
  etag            TEXT,
  last_modified   TEXT,
  status          INTEGER NOT NULL,
  content_type    TEXT,
  response_json   TEXT NOT NULL,
  fetched_at      INTEGER NOT NULL,
  expires_at      INTEGER NOT NULL
);

CREATE TABLE image_cache (
  cache_key       TEXT PRIMARY KEY,
  tmdb_path       TEXT NOT NULL,
  size_name       TEXT NOT NULL,
  relative_path   TEXT NOT NULL,
  byte_len        INTEGER NOT NULL CHECK (byte_len >= 0),
  width           INTEGER,
  height          INTEGER,
  dominant_color  TEXT,
  state           TEXT NOT NULL DEFAULT 'pending'
                  CHECK (state IN ('pending','ready','failed')),
  last_accessed_at INTEGER NOT NULL,
  created_at      INTEGER NOT NULL,
  UNIQUE (tmdb_path, size_name)
);
CREATE INDEX ix_image_lru ON image_cache(state, last_accessed_at);

CREATE TABLE app_settings (
  key        TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);
