/**
 * [INPUT]: 依赖 contracts 的 QueueSnapshot 与 TaskState。
 * [OUTPUT]: 提供快照结构共享、自动执行任务判定与轮询间隔。
 * [POS]: useBackend 的纯协调规则。未变子树沿用旧引用，memo 任务行因此跳过重绘。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import type { QueueSnapshot, TaskRecord, TaskState } from './contracts';

type Plain = Record<string, unknown>;
type Keyed = { id: string };

function isPlain(value: unknown): value is Plain {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
function isKeyed(value: unknown): value is Keyed {
  return isPlain(value) && typeof value.id === 'string';
}

// ---- 结构共享 ----
// 新快照与旧快照逐层比较，相等子树返回旧引用。
// 带 id 的数组按 id 配对，中途移除一项不会让后续任务全部换新对象。
export function shareEqual<T>(previous: unknown, next: T): T {
  if (Object.is(previous, next)) return previous as T;
  if (Array.isArray(previous) && Array.isArray(next)) {
    const byId = previous.every(isKeyed) ? new Map(previous.map((value) => [value.id, value])) : null;
    let same = previous.length === next.length;
    const shared = next.map((value: unknown, index) => {
      const base = byId && isKeyed(value) ? byId.get(value.id) : previous[index];
      const result = shareEqual(base, value);
      if (result !== previous[index]) same = false;
      return result;
    });
    return (same ? previous : shared) as T;
  }
  if (isPlain(previous) && isPlain(next)) {
    const keys = Object.keys(next);
    let same = keys.length === Object.keys(previous).length;
    const shared: Plain = {};
    for (const key of keys) {
      shared[key] = shareEqual(previous[key], next[key]);
      if (shared[key] !== previous[key]) same = false;
    }
    return (same ? previous : shared) as T;
  }
  return next;
}

// ---- 轮询节奏 ----
// 有传输或排队时 1 秒；空闲时放缓；窗口不可见时只保持心跳。
const LIVE_STATES: TaskState[] = ['queued', 'resolving', 'downloading', 'processing', 'retry_wait'];
export const POLL_LIVE_MS = 1000;
export const POLL_IDLE_MS = 2500;
export const POLL_ERROR_MS = 2000;
export const POLL_HIDDEN_MS = 5000;

export function isLiveTask(task: TaskRecord): boolean {
  return LIVE_STATES.includes(task.state);
}

export function hasLiveWork(snapshot: QueueSnapshot | null): boolean {
  return !!snapshot && snapshot.tasks.some(isLiveTask);
}

export function pollDelay(snapshot: QueueSnapshot | null, failed: boolean, hidden: boolean): number {
  if (hidden) return POLL_HIDDEN_MS;
  if (failed) return POLL_ERROR_MS;
  return hasLiveWork(snapshot) ? POLL_LIVE_MS : POLL_IDLE_MS;
}
