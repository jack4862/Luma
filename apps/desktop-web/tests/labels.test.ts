import { describe, expect, it } from 'vitest';
import type { MatchState } from '../src/bindings';
import {
  degradedView,
  hardConflictLabel,
  jobKindLabel,
  jobStateLabel,
  matchReasonLabel,
  matchStateView,
  sourceKindLabel,
} from '../src/shared/labels';

describe('jobKindLabel', () => {
  it('把内部任务种类映射到四类用户语言', () => {
    expect(jobKindLabel('scan.walk')).toBe('扫描');
    expect(jobKindLabel('file.probe')).toBe('扫描');
    expect(jobKindLabel('file.parse')).toBe('扫描');
    expect(jobKindLabel('item.match')).toBe('匹配');
    expect(jobKindLabel('image.fetch')).toBe('图片');
    expect(jobKindLabel('ai.subtitle_index')).toBe('AI');
  });

  it('无法归类时原样显示', () => {
    expect(jobKindLabel('unknown.kind')).toBe('unknown.kind');
  });
});

describe('jobStateLabel', () => {
  it('覆盖契约内的状态', () => {
    expect(jobStateLabel('queued')).toBe('排队中');
    expect(jobStateLabel('leased')).toBe('进行中');
    expect(jobStateLabel('done')).toBe('已完成');
    expect(jobStateLabel('failed')).toBe('失败');
    expect(jobStateLabel('cancelled')).toBe('已取消');
  });
});

describe('matchStateView', () => {
  it('区分自动/人工/待确认/未匹配', () => {
    expect(matchStateView('auto', 'auto')).toEqual({ label: '自动匹配', tone: 'sea' });
    expect(matchStateView('auto', 'manual')).toEqual({ label: '人工匹配', tone: 'neutral' });
    expect(matchStateView('review', null)).toEqual({ label: '待确认', tone: 'brass' });
    expect(matchStateView('unmatched', null)).toEqual({ label: '未匹配', tone: 'neutral' });
  });

  it('运行时的人工绑定状态按人工匹配展示', () => {
    expect(matchStateView('manual' as MatchState, null)).toEqual({ label: '人工匹配', tone: 'neutral' });
  });
});

describe('匹配原因与硬冲突', () => {
  it('不暴露内部阈值名', () => {
    expect(matchReasonLabel('auto_threshold_met')).toBe('分数与差距都达到自动绑定门槛');
    expect(matchReasonLabel('margin_too_small')).toBe('前两名分数太接近，需要人工确认');
    expect(matchReasonLabel('hard_conflict:year_gap')).toBe('存在硬冲突，需要人工确认');
    expect(matchReasonLabel('no_candidates')).toBe('没有找到候选');
  });

  it('硬冲突码转成可读文案', () => {
    expect(hardConflictLabel('year_gap')).toBe('年份相差超过一年');
    expect(hardConflictLabel('season_not_found')).toBe('候选里没有这一季');
    expect(hardConflictLabel('other')).toBe('other');
  });
});

describe('degradedView', () => {
  it('none 不显示任何提示', () => {
    expect(degradedView('none')).toBeNull();
  });

  it('降级取值给出说明', () => {
    expect(degradedView('like')?.label).toBe('单字降级');
    expect(degradedView('lexicalOnly')?.label).toBe('仅词法排序');
    expect(degradedView('something-else')?.label).toBe('降级');
  });
});

describe('sourceKindLabel', () => {
  it('命中来源转成中文，未知来源原样显示', () => {
    expect(sourceKindLabel('transcript')).toBe('字幕');
    expect(sourceKindLabel('scene')).toBe('画面');
    expect(sourceKindLabel('metadata')).toBe('元数据');
    expect(sourceKindLabel('other')).toBe('other');
  });
});
