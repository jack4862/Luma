-- AI Lab 派生数据（方案 6.3）。这些表都可以整批删除重建，不影响核心库。
-- 中文检索基线：原文保留在 text/summary，search_text 由 Rust 生成 CJK 双字 + ASCII 词元。

CREATE TABLE ai_chunks (
  id              INTEGER PRIMARY KEY,
  item_id         TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
  file_id         TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
  source_kind     TEXT NOT NULL
                  CHECK (source_kind IN ('transcript','scene','chapter','metadata')),
  start_ms        INTEGER NOT NULL CHECK (start_ms >= 0),
  end_ms          INTEGER NOT NULL CHECK (end_ms >= start_ms),
  text            TEXT NOT NULL DEFAULT '',
  summary         TEXT NOT NULL DEFAULT '',
  tags_json       TEXT NOT NULL DEFAULT '[]',
  search_text     TEXT NOT NULL DEFAULT '',
  model_id        TEXT NOT NULL,
  model_hash      TEXT NOT NULL,
  prompt_version  TEXT NOT NULL,
  confidence_x1000 INTEGER,
  created_at      INTEGER NOT NULL,
  UNIQUE (item_id, file_id, source_kind, start_ms, end_ms, model_hash, prompt_version)
);
CREATE INDEX ix_chunks_item_time ON ai_chunks(item_id, start_ms);
CREATE INDEX ix_chunks_model ON ai_chunks(model_hash);

CREATE VIRTUAL TABLE ai_chunks_fts USING fts5(
  search_text,
  content = 'ai_chunks',
  content_rowid = 'id',
  tokenize = 'unicode61'
);

CREATE TRIGGER ai_chunks_ai AFTER INSERT ON ai_chunks BEGIN
  INSERT INTO ai_chunks_fts(rowid, search_text)
  VALUES (new.id, new.search_text);
END;
CREATE TRIGGER ai_chunks_ad AFTER DELETE ON ai_chunks BEGIN
  INSERT INTO ai_chunks_fts(ai_chunks_fts, rowid, search_text)
  VALUES ('delete', old.id, old.search_text);
END;
CREATE TRIGGER ai_chunks_au AFTER UPDATE ON ai_chunks BEGIN
  INSERT INTO ai_chunks_fts(ai_chunks_fts, rowid, search_text)
  VALUES ('delete', old.id, old.search_text);
  INSERT INTO ai_chunks_fts(rowid, search_text)
  VALUES (new.id, new.search_text);
END;

-- 断点续跑：记录每个 (item, file, stage, model, prompt) 的下一个起点。
CREATE TABLE ai_runs (
  id               TEXT PRIMARY KEY,
  item_id          TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
  file_id          TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
  stage            TEXT NOT NULL,
  model_id         TEXT NOT NULL,
  model_hash       TEXT NOT NULL,
  prompt_version   TEXT NOT NULL,
  state            TEXT NOT NULL CHECK (state IN ('running','paused','done','failed','cancelled')),
  next_start_ms    INTEGER NOT NULL DEFAULT 0,
  processed_chunks INTEGER NOT NULL DEFAULT 0,
  last_error       TEXT,
  started_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL,
  UNIQUE (item_id, file_id, stage, model_hash, prompt_version)
);
CREATE INDEX ix_ai_runs_state ON ai_runs(state, updated_at);
