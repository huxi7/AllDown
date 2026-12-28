/**
 * [INPUT]: 依赖 api 的快照、工具与浏览器状态命令；依赖 snapshot 的 shareEqual 与 pollDelay。
 * [OUTPUT]: 导出 useBackend，分别返回队列、工具、Chrome 的数据、错误与刷新入口。
 * [POS]: 前端唯一轮询者。快照串行读取，环境检测限时并丢弃迟到结果。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { api, errorMessage } from './api';
import type { BrowserStatus, QueueSnapshot, ToolStatus } from './contracts';
import { pollDelay, shareEqual } from './snapshot';

const BROWSER_INTERVAL_MS = 15000;
// Chrome 检测在下一轮前结束。工具检测为后端 60 秒上限留出 IPC 时间。
const BROWSER_TIMEOUT_MS = 10000;
const TOOLS_TIMEOUT_MS = 65000;

async function timedProbe<T>(request: Promise<T>, deadline: number): Promise<T> {
  let timer = 0;
  const timeout = new Promise<never>((_, reject) => {
    timer = window.setTimeout(() => reject(new Error('检测超时，请重试。')), deadline);
  });
  try { return await Promise.race([request, timeout]); }
  finally { window.clearTimeout(timer); }
}

export function useBackend() {
  const [snapshot, setSnapshot] = useState<QueueSnapshot | null>(null);
  const [tools, setTools] = useState<ToolStatus[]>([]);
  const [browser, setBrowser] = useState<BrowserStatus | null>(null);
  const [connectionError, setConnectionError] = useState<string | null>(null);
  const [toolError, setToolError] = useState<string | null>(null);
  const [browserError, setBrowserError] = useState<string | null>(null);
  const mounted = useRef(false);
  const generation = useRef(0);
  const toolSequence = useRef(0);
  const browserSequence = useRef(0);
  const inFlight = useRef<Promise<void> | null>(null);
  // 轮询调度读取最新结果，不进入渲染。
  const latest = useRef<{ snapshot: QueueSnapshot | null; failed: boolean; toolsHealthy: boolean }>({
    snapshot: null, failed: false, toolsHealthy: false,
  });
  const reschedule = useRef<() => void>(() => {});

  // ---- 队列快照：请求串行，完成后重排下一次轮询 ----
  const refresh = useCallback(async () => {
    const currentGeneration = generation.current;
    const request = (inFlight.current ?? Promise.resolve())
      .then(() => api.snapshot())
      .then((next) => {
        if (!mounted.current || currentGeneration !== generation.current) return;
        latest.current.snapshot = shareEqual(latest.current.snapshot, next);
        latest.current.failed = false;
        setSnapshot(latest.current.snapshot);
        setConnectionError(null);
      })
      .catch((error: unknown) => {
        if (!mounted.current || currentGeneration !== generation.current) return;
        latest.current.failed = true;
        setConnectionError(errorMessage(error));
      });
    inFlight.current = request;
    await request;
    if (inFlight.current === request) inFlight.current = null;
    if (mounted.current && currentGeneration === generation.current) reschedule.current();
  }, []);

  // ---- 环境状态：工具检测会启动子进程，只在启动、手动刷新与异常时执行 ----
  const refreshTools = useCallback(async () => {
    const currentGeneration = generation.current;
    const sequence = ++toolSequence.current;
    try {
      const next = await timedProbe(api.tools(), TOOLS_TIMEOUT_MS);
      if (!next.length) throw new Error('未收到工具列表。');
      if (!mounted.current || currentGeneration !== generation.current || sequence !== toolSequence.current) return;
      latest.current.toolsHealthy = next.every((tool) => tool.available);
      setToolError(null);
      setTools((current) => shareEqual(current, next));
    } catch (error) {
      if (!mounted.current || currentGeneration !== generation.current || sequence !== toolSequence.current) return;
      latest.current.toolsHealthy = false;
      setTools([]);
      setToolError(errorMessage(error) || '无法读取工具状态。');
    }
  }, []);

  const refreshBrowser = useCallback(async () => {
    const currentGeneration = generation.current;
    const sequence = ++browserSequence.current;
    try {
      const next = await timedProbe(api.browser(), BROWSER_TIMEOUT_MS);
      if (!mounted.current || currentGeneration !== generation.current || sequence !== browserSequence.current) return;
      setBrowserError(null);
      setBrowser((current) => shareEqual(current, next));
    } catch (error) {
      if (!mounted.current || currentGeneration !== generation.current || sequence !== browserSequence.current) return;
      setBrowser(null);
      setBrowserError(errorMessage(error) || '无法读取 Chrome 状态。');
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    generation.current += 1;
    let queueTimer = 0;
    reschedule.current = () => {
      window.clearTimeout(queueTimer);
      const { snapshot: current, failed } = latest.current;
      queueTimer = window.setTimeout(() => void refresh(), pollDelay(current, failed, document.hidden));
    };
    void refresh();
    void refreshTools();
    void refreshBrowser();
    const browserTimer = window.setInterval(() => void refreshBrowser(), BROWSER_INTERVAL_MS);
    const onFocus = () => {
      void refresh();
      void refreshBrowser();
      if (!latest.current.toolsHealthy) void refreshTools();
    };
    const onVisibility = () => { if (!document.hidden) void refresh(); };
    window.addEventListener('focus', onFocus);
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      mounted.current = false;
      generation.current += 1;
      reschedule.current = () => {};
      window.clearTimeout(queueTimer);
      window.clearInterval(browserTimer);
      window.removeEventListener('focus', onFocus);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [refresh, refreshTools, refreshBrowser]);

  return { snapshot, tools, browser, connectionError, toolError, browserError, refresh, refreshTools, refreshBrowser };
}
