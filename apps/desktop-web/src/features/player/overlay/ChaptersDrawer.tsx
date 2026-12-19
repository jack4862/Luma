import type { ChapterInfo } from '../../../bindings';
import { cx } from '../../../shared/cx';
import { formatTimecode } from '../../../shared/format';
import { Drawer } from '../../../shared/ui';

export interface ChaptersDrawerProps {
  open: boolean;
  onClose: () => void;
  chapters: ChapterInfo[];
  positionMs: number;
  onSeek: (positionMs: number) => void;
}

function chapterTitle(chapter: ChapterInfo, index: number): string {
  const title = chapter.title?.trim();
  return title && title.length > 0 ? title : `章节 ${index + 1}`;
}

/** 章节抽屉：当前章节高亮，点击跳转到章节起点。 */
export function ChaptersDrawer({
  open,
  onClose,
  chapters,
  positionMs,
  onSeek,
}: ChaptersDrawerProps) {
  let currentIndex = -1;
  for (let index = 0; index < chapters.length; index += 1) {
    if (chapters[index].startMs <= positionMs) currentIndex = index;
  }

  return (
    <Drawer
      open={open}
      title="章节"
      onClose={onClose}
      id="ov-chapters"
      transparentBackdrop
    >
      {chapters.length === 0 ? (
        <p className="ov-drawer-note">这个文件没有章节信息。</p>
      ) : (
        <ul className="ov-chapters">
          {chapters.map((chapter, index) => (
            <li key={`${chapter.startMs}-${index}`}>
              <button
                type="button"
                className={cx('ov-chapters__item', index === currentIndex && 'ov-chapters__item--current')}
                aria-current={index === currentIndex ? 'true' : undefined}
                onClick={() => onSeek(chapter.startMs)}
              >
                <span className="ov-chapters__title">{chapterTitle(chapter, index)}</span>
                <span className="ov-chapters__time mono">{formatTimecode(chapter.startMs)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </Drawer>
  );
}
