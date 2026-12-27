/**
 * [INPUT]: 依赖 api 的快照、工具与浏览器状态命令；依赖 snapshot 的 shareEqual 与 pollDelay。
 * [OUTPUT]: 导出 useBackend，提供快照、工具、浏览器、连接错误与 refresh、refreshTools、refreshBrowser。
 * [POS]: 前端唯一轮询者。串行读取权威快照，按活跃度调整节奏，卸载后丢弃异步响应。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { api, errorMessage } from './api';
import type { BrowserStatus, QueueSnapshot, ToolStatus } from './contracts';
import { pollDelay, shareEqual } from './snapshot';

const BROWSER_INTERVAL_MS = 15000;

export function useBackend() {
  const [snapshot, setSnapshot] = useState<QueueSnapshot | null>(null);
  const [tools, setTools] = useState<ToolStatus[]>([]);
  const [browser, setBrowser] = useState<BrowserStatus | null>(null);
  const [connectionError, setConnectionError] = useState<string | null>(null);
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
      const next = await api.tools();
      if (!mounted.current || currentGeneration !== generation.current || sequence !== toolSequence.current) return;
      latest.current.toolsHealthy = next.length > 0 && next.every((tool) => tool.available);
      setTools((current) => shareEqual(current, next));
    } catch { /* 保留上次结果，侧栏状态继续提示检查 */ }
  }, []);

  const refreshBrowser = useCallback(async () => {
    const currentGeneration = generation.current;
    const sequence = ++browserSequence.current;
    try {
      const next = await api.browser();
      if (!mounted.current || currentGeneration !== generation.current || sequence !== browserSequence.current) return;
      setBrowser((current) => shareEqual(current, next));
    } catch { /* 浏览器状态只作提示，失败时保留上次结果 */ }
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

  return { snapshot, tools, browser, connectionError, refresh, refreshTools, refreshBrowser };
}
