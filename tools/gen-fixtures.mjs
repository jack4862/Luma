// 生成黄金文件名语料与离线匹配候选池。
// 用法: node tools/gen-fixtures.mjs
// 输入: fixtures/filenames/base_cases.json（手写基线）
// 输出: fixtures/filenames/golden.json（≥300 条）、fixtures/tmdb/candidates.json
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const base = JSON.parse(
  fs.readFileSync(path.join(root, 'fixtures/filenames/base_cases.json'), 'utf8'),
);

const tagSets = [
  ['1080p', 'BluRay', 'x264-GRP'],
  ['2160p', 'UHD', 'BluRay', 'x265-GRP'],
  ['720p', 'WEB-DL', 'x264-GRP'],
  ['1080p', 'WEB-DL', 'DDP5.1', 'H.264-GRP'],
  ['1080p', 'HEVC', 'HDR10', '中字'],
  ['4K', 'HDR', '中英双字'],
];

const golden = [];
for (const c of base.cases) {
  const hasSpace = c.bare.includes(' ');
  tagSets.forEach((tags, i) => {
    const sep = hasSpace ? ' ' : '.';
    const fileName = `${c.bare}${sep}${tags.join(sep)}.mkv`;
    golden.push({
      id: `${c.id}#t${i}`,
      baseId: c.id,
      file: fileName,
      parent: c.parent,
      grandparent: c.grandparent,
      expect: c.expect,
      tmdbId: c.tmdb ? c.tmdb.id : null,
      category: c.tmdb ? (c.expect.isSeries ? 'series' : 'movie') : 'trap',
    });
    if (i === 0 && !hasSpace) {
      golden.push({
        id: `${c.id}#s0`,
        baseId: c.id,
        file: `${c.bare.replace(/\./g, ' ')} ${tags.join(' ')}.mkv`,
        parent: c.parent,
        grandparent: c.grandparent,
        expect: c.expect,
        tmdbId: c.tmdb ? c.tmdb.id : null,
        category: c.tmdb ? (c.expect.isSeries ? 'series' : 'movie') : 'trap',
      });
    }
  });
}

const candidates = [];
const seen = new Set();
for (const c of base.cases) {
  if (c.tmdb && !seen.has(c.tmdb.id)) {
    seen.add(c.tmdb.id);
    candidates.push(c.tmdb);
  }
}
for (const d of base.distractors) {
  if (!seen.has(d.id)) {
    seen.add(d.id);
    candidates.push(d);
  }
}

fs.mkdirSync(path.join(root, 'fixtures/tmdb'), { recursive: true });
fs.writeFileSync(
  path.join(root, 'fixtures/filenames/golden.json'),
  JSON.stringify({ generatedBy: 'tools/gen-fixtures.mjs', cases: golden }, null, 2) + '\n',
);
fs.writeFileSync(
  path.join(root, 'fixtures/tmdb/candidates.json'),
  JSON.stringify({ generatedBy: 'tools/gen-fixtures.mjs', candidates }, null, 2) + '\n',
);

console.log(`golden cases: ${golden.length}`);
console.log(`candidates: ${candidates.length}`);
