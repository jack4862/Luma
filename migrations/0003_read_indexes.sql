-- 读取路径索引：为媒体库游标分页提供有序扫描，避免 10k 库下对全表求值相关子查询。
-- 排序键与 crates/luma-adapters/src/db/library.rs 中的 ORDER BY 保持一致。

CREATE INDEX IF NOT EXISTS ix_items_updated
  ON media_items(updated_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS ix_items_title
  ON media_items(title COLLATE NOCASE, id);

CREATE INDEX IF NOT EXISTS ix_items_year
  ON media_items(COALESCE(CAST(substr(release_date, 1, 4) AS INTEGER), 0) DESC, id DESC);

CREATE INDEX IF NOT EXISTS ix_items_kind
  ON media_items(kind);

-- 详情与列表卡片都要按 item 取文件与片段。
CREATE INDEX IF NOT EXISTS ix_files_item_size
  ON media_files(item_id, size_bytes DESC);
