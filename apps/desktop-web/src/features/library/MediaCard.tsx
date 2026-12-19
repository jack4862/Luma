import { ChevronRight, LoaderCircle, Play } from 'lucide-react';
import type { MediaCard as MediaCardItem } from '../../bindings';
import { cx } from '../../shared/cx';
import { formatYear } from '../../shared/format';
import { itemKindLabel, matchStateView } from '../../shared/labels';
import { Badge, Poster, ProgressBar } from '../../shared/ui';
import type { PosterRatio } from '../../shared/ui';

/** 卡片标题：单集显示“父剧名 · 第 N 集”，其余显示片名。 */
export function cardTitle(card: MediaCardItem): string {
  if (card.kind === 'episode' && card.parentTitle !== null && card.episodeNumber !== null) {
    const season = card.seasonNumber === null ? '' : `第 ${card.seasonNumber} 季 `;
    return `${card.parentTitle} · ${season}第 ${card.episodeNumber} 集`;
  }
  return card.title;
}

/** 卡片次行：年份 · 类型；单集显示剧名与季集号。 */
export function cardSubtitle(card: MediaCardItem): string {
  if (card.kind === 'episode') {
    return `${card.parentTitle ?? '剧集'} · ${itemKindLabel(card.kind)}`;
  }
  return `${formatYear(card.year)} · ${itemKindLabel(card.kind)}`;
}

/** 需要人工处理匹配：未匹配或待确认（运行时的人工绑定不在此列）。 */
export function needsMatch(card: MediaCardItem): boolean {
  const raw: string = card.matchState;
  return raw === 'unmatched' || raw === 'review';
}

export interface MediaCardProps {
  card: MediaCardItem;
  imageBaseUrl: string;
  onPlay: (card: MediaCardItem) => void;
  onOpenDetail: (card: MediaCardItem) => void;
  onOpenMatch?: (card: MediaCardItem) => void;
  ratio?: PosterRatio;
  pending?: boolean;
  /** 没有可直接播放的文件时，封面按钮改为进入详情。 */
  playable?: boolean;
}

export function MediaCard({
  card,
  imageBaseUrl,
  onPlay,
  onOpenDetail,
  onOpenMatch,
  ratio = '2/3',
  pending = false,
  playable = true,
}: MediaCardProps) {
  const title = cardTitle(card);
  const match = matchStateView(card.matchState, null);
  const showMatchBadge = (card.matchState as string) !== 'auto';

  return (
    <article className="mcard">
      <div className="mcard__cover">
        <Poster
          imageBaseUrl={imageBaseUrl}
          posterKey={card.posterKey}
          title={card.title}
          dominantColor={card.dominantColor}
          ratio={ratio}
        />
        {card.progressRatio !== null && card.progressRatio > 0 ? (
          <ProgressBar className="mcard__progress" ratio={card.progressRatio} />
        ) : null}
        <button
          type="button"
          className={cx('mcard__play', pending && 'mcard__play--pending')}
          aria-label={playable ? `播放 ${title}` : `查看 ${title}`}
          onClick={() => (playable ? onPlay(card) : onOpenDetail(card))}
        >
          <span className="mcard__play-icon" aria-hidden="true">
            {pending ? (
              <LoaderCircle className="spin" size={22} />
            ) : playable ? (
              <Play size={22} />
            ) : (
              <ChevronRight size={22} />
            )}
          </span>
        </button>
        {showMatchBadge || card.missingFiles > 0 ? (
          <div className="mcard__badges">
            {showMatchBadge ? <Badge tone={match.tone}>{match.label}</Badge> : null}
            {card.missingFiles > 0 ? <Badge tone="ember">缺 {card.missingFiles} 个文件</Badge> : null}
          </div>
        ) : null}
      </div>
      <h3 className="mcard__title" title={title}>
        {title}
      </h3>
      <p className="mcard__sub">{cardSubtitle(card)}</p>
      <div className="mcard__actions">
        <button type="button" className="mcard__link" onClick={() => onOpenDetail(card)}>
          详情
        </button>
        {needsMatch(card) && onOpenMatch ? (
          <button type="button" className="mcard__link" onClick={() => onOpenMatch(card)}>
            手动匹配
          </button>
        ) : null}
      </div>
    </article>
  );
}
