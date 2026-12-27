/**
 * [INPUT]: 依赖 useBackend、api 替身与 Vitest 假时钟。
 * [OUTPUT]: 验证快照引用在内容不变时保持稳定，工具检测不随轮询重复执行。
 * [POS]: 轮询性能回归测试，不连接本机引擎。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { api } from './api';
import type { QueueSnapshot } from './contracts';
import { useBackend } from './useBackend';

vi.mock('./api', async (importOriginal) => ({
  ...await importOriginal<typeof import('./api')>(),
  api: { snapshot: vi.fn(), tools: vi.fn(), browser: vi.fn() },
}));

const idle: QueueSnapshot = {
  tasks: [],
  settings: { output_directory: '/Downloads', auto_concurrency: true, max_concurrency: 4 },
  scheduler: { active_tasks: 0, target_concurrency: 4, fragment_concurrency: 8, processing_tasks: 0, reason: '', throughput_bytes_per_sec: 0 },
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(api.snapshot).mockImplementation(async () => structuredClone(idle));
  vi.mocked(api.tools).mockResolvedValue([{ name: 'FFmpeg', available: true, version: '8', message: null }]);
  vi.mocked(api.browser).mockResolvedValue({ installed: true, running: false, message: '' });
});
afterEach(() => { vi.useRealTimers(); vi.clearAllMocks(); });

it('内容不变的轮询保持快照引用，工具只在启动时检测', async () => {
  const { result } = renderHook(() => useBackend());
  await act(() => vi.advanceTimersByTimeAsync(0));
  const first = result.current.snapshot;
  expect(first).not.toBeNull();
  await act(() => vi.advanceTimersByTimeAsync(20000));
  expect(vi.mocked(api.snapshot).mock.calls.length).toBeGreaterThan(3);
  expect(result.current.snapshot).toBe(first);
  expect(api.tools).toHaveBeenCalledTimes(1);
});

it('读取失败后报告连接错误，恢复后清除', async () => {
  vi.mocked(api.snapshot).mockRejectedValueOnce({ code: 'ipc', message: '引擎未响应', retryable: true, retry_after_secs: null });
  const { result } = renderHook(() => useBackend());
  await act(() => vi.advanceTimersByTimeAsync(0));
  expect(result.current.connectionError).toBe('引擎未响应');
  await act(() => vi.advanceTimersByTimeAsync(2500));
  expect(result.current.connectionError).toBeNull();
  expect(result.current.snapshot).not.toBeNull();
});
