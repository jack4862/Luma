import type { TrackInfo } from '../../bindings';
import { trackKindLabel } from '../../shared/labels';

/** 轨道显示名：标题 > 语言 > “类型 + 序号”。外部文本纯文本渲染。 */
export function trackLabel(track: TrackInfo): string {
  if (track.title && track.title.trim().length > 0) return track.title;
  if (track.language && track.language.trim().length > 0) return track.language;
  return `${trackKindLabel(track.kind)} ${track.id}`;
}

/** 轨道补充说明：编码 · 外挂 · 默认。 */
export function trackDetail(track: TrackInfo): string {
  const parts: string[] = [];
  if (track.codec) parts.push(track.codec);
  if (track.external) parts.push('外挂');
  if (track.defaultTrack) parts.push('默认');
  return parts.join(' · ');
}

export function tracksOfKind(tracks: TrackInfo[], kind: TrackInfo['kind']): TrackInfo[] {
  return tracks.filter((track) => track.kind === kind);
}
