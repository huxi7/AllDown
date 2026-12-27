/**
 * [INPUT]: 依赖 snapshot 的 shareEqual、hasLiveWork、pollDelay 与最小队列快照。
 * [OUTPUT]: 验证结构共享保留未变引用、按 id 配对任务、轮询节奏随活跃度与可见性变化。
 * [POS]: useBackend 渲染性能的纯规则回归测试。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { describe, expect, it } from 'vitest';
import type { QueueSnapshot, TaskRecord } from './contracts';
import { POLL_HIDDEN_MS, POLL_IDLE_MS, POLL_LIVE_MS, hasLiveWork, pollDelay, shareEqual } from './snapshot';

const task = (id: string, state: TaskRecord['state'] = 'completed', progress: number | null = 1) => ({
  id, state, progress, item: { title: id, video_sizes: { best: 1 } }, error: null,
}) as unknown as TaskRecord;
const snapshot = (tasks: TaskRecord[]): QueueSnapshot => ({
  tasks,
  settings: { output_directory: '/Downloads', auto_concurrency: true, max_concurrency: 4 },
  scheduler: { active_tasks: 0, target_concurrency: 4, fragment_concurrency: 8, processing_tasks: 0, reason: '', throughput_bytes_per_sec: 0 },
});

describe('快照结构共享', () => {
  it('内容相同的新快照返回旧引用，React 跳过渲染', () => {
    const previous = snapshot([task('a'), task('b')]);
    expect(shareEqual(previous, structuredClone(previous))).toBe(previous);
  });

  it('只有变化的任务换新对象，其余任务与设置沿用旧引用', () => {
    const previous = snapshot([task('a', 'downloading', .1), task('b')]);
    const next = structuredClone(previous);
    next.tasks[0].progress = .2;
    const shared = shareEqual(previous, next);
    expect(shared).not.toBe(previous);
    expect(shared.tasks[0]).not.toBe(previous.tasks[0]);
    expect(shared.tasks[0].item).toBe(previous.tasks[0].item);
    expect(shared.tasks[1]).toBe(previous.tasks[1]);
    expect(shared.settings).toBe(previous.settings);
  });

  it('移除中间任务后，后续任务仍按 id 沿用旧对象', () => {
    const previous = snapshot([task('a'), task('b'), task('c')]);
    const shared = shareEqual(previous, snapshot([task('a'), task('c')]));
    expect(shared.tasks.map((item) => item.id)).toEqual(['a', 'c']);
    expect(shared.tasks[1]).toBe(previous.tasks[2]);
  });
});

describe('轮询节奏', () => {
  it('有排队或传输时加快，空闲与隐藏时放缓', () => {
    const live = snapshot([task('a', 'queued', null)]);
    const idle = snapshot([task('a'), task('b', 'paused', .5)]);
    expect(hasLiveWork(live)).toBe(true);
    expect(hasLiveWork(idle)).toBe(false);
    expect(pollDelay(live, false, false)).toBe(POLL_LIVE_MS);
    expect(pollDelay(idle, false, false)).toBe(POLL_IDLE_MS);
    expect(pollDelay(live, false, true)).toBe(POLL_HIDDEN_MS);
  });
});
