import type {
  EndReason,
  ItemKind,
  MatchState,
  OnlineState,
  PlaybackState,
  PolicyDecision,
  TrackKind,
} from '../bindings';

/**
 * 枚举到界面文案的映射。未知取值一律原样显示（纯文本），
 * 不伪造含义，也不解析后端消息文本。
 */

export function itemKindLabel(kind: ItemKind): string {
  switch (kind) {
    case 'movie':
      return '电影';
    case 'series':
      return '剧集';
    case 'episode':
      return '单集';
  }
}

export type Tone = 'neutral' | 'sea' | 'brass' | 'ember';

export interface MatchStateView {
  label: string;
  tone: Tone;
}

/** 匹配状态：自动（绿）/人工（图标）/待确认（黄铜）/未匹配（中性）。 */
export function matchStateView(state: MatchState, matchSource: string | null): MatchStateView {
  // 人工绑定在库里写作 `manual`，以 matchSource 或运行时取值为准。
  const raw: string = state;
  if (raw === 'manual' || matchSource === 'manual') return { label: '人工匹配', tone: 'neutral' };
  if (raw === 'auto') return { label: '自动匹配', tone: 'sea' };
  if (raw === 'review') return { label: '待确认', tone: 'brass' };
  return { label: '未匹配', tone: 'neutral' };
}

const HARD_CONFLICT_LABELS: Record<string, string> = {
  generic_title: '文件名过于通用',
  title_only_generic_match: '只有通用词相似',
  year_gap: '年份相差超过一年',
  movie_vs_series: '电影与剧集类型冲突',
  series_vs_movie: '剧集与电影类型冲突',
  season_not_found: '候选里没有这一季',
};

export function hardConflictLabel(code: string): string {
  return HARD_CONFLICT_LABELS[code] ?? code;
}

/** 匹配判定原因：只解释到用户可读的层面，不展示内部阈值名。 */
export function matchReasonLabel(reason: string): string {
  if (reason === 'no_candidates') return '没有找到候选';
  if (reason === 'auto_threshold_met') return '分数与差距都达到自动绑定门槛';
  if (reason === 'margin_too_small') return '前两名分数太接近，需要人工确认';
  if (reason === 'below_auto_threshold') return '分数未达到自动绑定门槛';
  if (reason === 'below_review_threshold') return '分数过低，未给出候选建议';
  if (reason.startsWith('hard_conflict:')) return '存在硬冲突，需要人工确认';
  return '需要人工确认';
}

export function onlineStateLabel(state: OnlineState): string {
  switch (state) {
    case 'online':
      return '在线';
    case 'offline':
      return '离线';
    case 'unknown':
      return '未检测';
  }
}

export function onlineStateTone(state: OnlineState): Tone {
  if (state === 'online') return 'sea';
  if (state === 'offline') return 'ember';
  return 'neutral';
}

export function trackKindLabel(kind: TrackKind): string {
  switch (kind) {
    case 'video':
      return '视频轨';
    case 'audio':
      return '音轨';
    case 'subtitle':
      return '字幕';
  }
}

const SOURCE_KIND_LABELS: Record<string, string> = {
  transcript: '字幕',
  scene: '画面',
  chapter: '章节',
  metadata: '元数据',
};

export function sourceKindLabel(sourceKind: string): string {
  return SOURCE_KIND_LABELS[sourceKind] ?? sourceKind;
}

const JOB_KIND_EXACT: Record<string, string> = {
  scan: '扫描',
  match: '匹配',
  image: '图片',
  ai: 'AI',
};

const JOB_KIND_PATTERNS: ReadonlyArray<readonly [RegExp, string]> = [
  // 解析/探测属于入库扫描流水线；只有真正请求 TMDB/元数据的任务归为“匹配”。
  [/scan|walk|probe|parse/i, '扫描'],
  [/match|scrape|metadata|tmdb/i, '匹配'],
  [/image|poster|backdrop|thumb/i, '图片'],
  [/ai|embed|index|vector|chunk/i, 'AI'],
];

/** 任务种类：扫描 / 匹配 / 图片 / AI；无法归类时原样显示。 */
export function jobKindLabel(kind: string): string {
  const exact = JOB_KIND_EXACT[kind];
  if (exact) return exact;
  for (const [pattern, label] of JOB_KIND_PATTERNS) {
    if (pattern.test(kind)) return label;
  }
  return kind;
}

export function jobStateLabel(state: string): string {
  switch (state) {
    case 'queued':
      return '排队中';
    case 'leased':
    case 'running':
      return '进行中';
    case 'done':
      return '已完成';
    case 'failed':
      return '失败';
    case 'cancelled':
      return '已取消';
    default:
      return state;
  }
}

export function jobStateTone(state: string): Tone {
  switch (state) {
    case 'done':
      return 'sea';
    case 'failed':
      return 'ember';
    case 'leased':
    case 'running':
      return 'brass';
    default:
      return 'neutral';
  }
}

export function scanPhaseLabel(phase: string): string {
  switch (phase) {
    case 'walk':
    case 'walking':
      return '遍历目录';
    case 'probe':
    case 'probing':
      return '探测媒体信息';
    case 'reconcile':
    case 'reconciling':
      return '核对缺失文件';
    case 'done':
    case 'finished':
      return '已完成';
    case 'running':
      return '进行中';
    case 'queued':
      return '排队中';
    default:
      return phase;
  }
}

export function aiDecisionLabel(decision: PolicyDecision): string {
  switch (decision) {
    case 'run':
      return '运行中';
    case 'pause':
      return '已暂停';
    case 'defer':
      return '已延后';
  }
}

const AI_REASON_LABELS: Record<string, string> = {
  user_disabled: '你已关闭 AI',
  fullscreen: '正在全屏播放',
  playing: '正在播放',
  on_battery: '使用电池供电',
  circuit_open: '运行时暂时熔断',
  low_memory: '可用内存不足',
  low_disk: '可用磁盘空间不足',
  ok: '空闲可运行',
};

export function aiReasonLabel(reason: string): string {
  return AI_REASON_LABELS[reason] ?? reason;
}

export function videoOutputLabel(value: string): string {
  switch (value) {
    case 'auto-safe':
      return '自动（安全优先）';
    case 'gpu':
      return '显卡硬解';
    case 'software':
      return '软件解码（不使用显卡硬解）';
    default:
      return value;
  }
}

export function probeStateLabel(state: string): string {
  switch (state) {
    case 'pending':
      return '探测中';
    case 'probed':
      return '已探测';
    case 'failed':
      return '探测失败';
    case 'skipped':
      return '已跳过';
    default:
      return state;
  }
}

export function playbackStateLabel(state: PlaybackState): string {
  switch (state) {
    case 'idle':
      return '空闲';
    case 'launching':
      return '正在启动';
    case 'loading':
      return '正在打开';
    case 'playing':
      return '播放中';
    case 'paused':
      return '已暂停';
    case 'ended':
      return '已结束';
    case 'crashed':
      return '播放器中断';
    case 'recovering':
      return '正在恢复';
    case 'failed':
      return '播放失败';
  }
}

export function endReasonLabel(reason: EndReason): string {
  switch (reason) {
    case 'eof':
      return '播放完毕';
    case 'stopped':
      return '已停止';
    case 'error':
      return '播放出错';
    case 'crashed':
      return '播放器中断';
    case 'replaced':
      return '已切换影片';
  }
}

export type DegradedView = { label: string; detail: string } | null;

/** 检索降级说明；`none` 不显示任何提示。 */
export function degradedView(degraded: string): DegradedView {
  switch (degraded) {
    case 'none':
      return null;
    case 'like':
      return {
        label: '单字降级',
        detail: '查询只有一个字，已改用限定范围的模糊匹配。',
      };
    case 'lexicalOnly':
      return {
        label: '仅词法排序',
        detail: '语义路未启用，结果按关键词命中排序。',
      };
    default:
      return { label: '降级', detail: '检索能力受限。' };
  }
}
