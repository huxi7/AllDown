/**
 * [INPUT]: 依赖 queueStats 的 summarizeQueue 与最小任务记录。
 * [OUTPUT]: 验证剩余流量只计调度中任务、未知大小单独计数、完成时间依赖真实吞吐。
 * [POS]: 下载页概览格的纯规则回归测试，防止概览把未知量折算为零。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { describe, expect, it } from 'vitest';
import type { TaskRecord } from './contracts';
import { summarizeQueue } from './queueStats';

const task = (overrides: Partial<TaskRecord>): TaskRecord => ({
  id: 'task', state: 'downloading', downloaded_bytes: 0, total_bytes: null,
  output: { mode: 'video', directory: '/Downloads', quality: 'best', audio_format: 'original', audio_quality: 'original' },
  item: { platform: 'generic', kind: 'video', estimated_size_bytes: null, video_sizes: {}, duration_seconds: null },
  ...overrides,
}) as TaskRecord;

describe('队列概览', () => {
  it('引擎总量优先，尚未开始的任务按来源格式预估', () => {
    const summary = summarizeQueue([
      task({ downloaded_bytes: 4_000_000, total_bytes: 10_000_000 }),
      task({ id: 'next', state: 'queued', item: { ...task({}).item, video_sizes: { best: 6_000_000 } } }),
    ], 2_000_000);
    expect(summary).toEqual({ remaining: 12_000_000, unknown: 0, eta: 6 });
  });

  it('未知大小单独计数，不折算为零字节', () => {
    const summary = summarizeQueue([task({ total_bytes: 5_000_000 }), task({ id: 'unknown', state: 'queued' })], 1_000_000);
    expect(summary).toEqual({ remaining: 5_000_000, unknown: 1, eta: 5 });
  });

  it('暂停、失败与导出中的任务不计入，没有吞吐时不给出完成时间', () => {
    const summary = summarizeQueue([
      task({ state: 'paused', total_bytes: 9 }), task({ state: 'failed', total_bytes: 9 }),
      task({ state: 'processing', total_bytes: 9 }), task({ state: 'retry_wait', total_bytes: 3_000 }),
    ], 0);
    expect(summary).toEqual({ remaining: 3_000, unknown: 0, eta: null });
  });

  it('全部未知时剩余流量保持未知', () => {
    expect(summarizeQueue([task({ state: 'queued' })], 1_000)).toEqual({ remaining: null, unknown: 1, eta: null });
  });
});
