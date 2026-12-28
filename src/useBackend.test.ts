/**
 * [INPUT]: 依赖 useBackend、api 替身与 Vitest 假时钟。
 * [OUTPUT]: 验证快照引用、检测频率、错误隔离、超时与重试恢复。
 * [POS]: 轮询与环境检测回归测试，不连接本机引擎。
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

it('工具和 Chrome 首次检测异常互不影响，分别重试后恢复', async () => {
  vi.mocked(api.tools).mockRejectedValueOnce(new Error('工具未响应'));
  vi.mocked(api.browser).mockRejectedValueOnce('Chrome 未响应');
  const { result } = renderHook(() => useBackend());
  await act(() => vi.advanceTimersByTimeAsync(0));
  expect(result.current.toolError).toBe('工具未响应');
  expect(result.current.browserError).toBe('Chrome 未响应');
  expect(result.current.connectionError).toBeNull();
  expect(result.current.snapshot).toEqual(idle);

  await act(() => result.current.refreshTools());
  expect(result.current.toolError).toBeNull();
  expect(result.current.tools[0].available).toBe(true);
  expect(result.current.browserError).toBe('Chrome 未响应');
  await act(() => result.current.refreshBrowser());
  expect(result.current.browserError).toBeNull();
  expect(result.current.browser?.installed).toBe(true);
});

it('复检空列表和浏览器失败会清除过期状态，窗口激活时再次检测', async () => {
  const { result } = renderHook(() => useBackend());
  await act(() => vi.advanceTimersByTimeAsync(0));
  vi.mocked(api.tools).mockResolvedValueOnce([]);
  vi.mocked(api.browser).mockRejectedValueOnce(new Error('无法检测'));
  await act(() => result.current.refreshTools());
  await act(() => result.current.refreshBrowser());
  expect(result.current.toolError).toBe('未收到工具列表。');
  expect(result.current.tools).toEqual([]);
  expect(result.current.browser).toBeNull();
  await act(async () => { window.dispatchEvent(new Event('focus')); });
  expect(result.current.toolError).toBeNull();
  expect(result.current.browserError).toBeNull();
  expect(result.current.tools).toHaveLength(1);
  expect(result.current.browser?.installed).toBe(true);
});

it('无响应的环境检测超时后退出等待，Chrome 下次轮询可以恢复', async () => {
  vi.mocked(api.tools).mockReturnValueOnce(new Promise<never>(() => {}));
  vi.mocked(api.browser).mockReturnValueOnce(new Promise<never>(() => {}));
  const { result } = renderHook(() => useBackend());
  await act(() => vi.advanceTimersByTimeAsync(10000));
  expect(result.current.browserError).toContain('超时');
  await act(() => vi.advanceTimersByTimeAsync(55000));
  expect(result.current.toolError).toContain('超时');
  expect(result.current.browserError).toBeNull();
});

it('旧检测迟到的失败不会覆盖手动重试的成功', async () => {
  let failTools!: (reason: Error) => void;
  let failBrowser!: (reason: Error) => void;
  vi.mocked(api.tools).mockReturnValueOnce(new Promise<never>((_, reject) => { failTools = reject; }));
  vi.mocked(api.browser).mockReturnValueOnce(new Promise<never>((_, reject) => { failBrowser = reject; }));
  const { result } = renderHook(() => useBackend());
  await act(() => result.current.refreshTools());
  await act(() => result.current.refreshBrowser());
  await act(async () => {
    failTools(new Error('旧工具错误'));
    failBrowser(new Error('旧 Chrome 错误'));
  });
  expect(result.current.toolError).toBeNull();
  expect(result.current.browserError).toBeNull();
  expect(result.current.tools[0].available).toBe(true);
  expect(result.current.browser?.installed).toBe(true);
});
