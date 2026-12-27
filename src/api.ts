/**
 * [INPUT]: 依赖 Tauri invoke、窗口 API 与共享 IPC 类型。
 * [OUTPUT]: 提供可取消解析、图片预览、入队新增数、设置、登录与窗口命令。
 * [POS]: 前端唯一 IPC 入口，组件不执行系统命令。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type {
  AppError,
  BrowserStatus,
  CatalogResult,
  OutputSpec,
  QueueSnapshot,
  ResolvedItem,
  ResolveRequest,
  Settings,
  ToolStatus,
} from './contracts';

export type TaskAction = 'pause' | 'resume' | 'cancel' | 'retry' | 'remove';
export type ClearScope = 'completed' | 'stopped' | 'inactive';

export const api = {
  closeWindow: () => getCurrentWindow().close(),
  minimizeWindow: () => getCurrentWindow().minimize(),
  cancelResolve: (requestId: string) => invoke<void>('cancel_resolve', { requestId }),
  previewImage: (sourceUrl: string, resourceId: string) =>
    invoke<string | null>('preview_image', { sourceUrl, resourceId }),
  resolve: (request: ResolveRequest) => invoke<CatalogResult>('resolve_link', { request }),
  createTasks: (items: ResolvedItem[], output: OutputSpec) =>
    invoke<number>('create_tasks', { items, output }),
  snapshot: () => invoke<QueueSnapshot>('get_snapshot'),
  taskAction: (taskId: string, action: TaskAction) =>
    invoke<void>('task_action', { taskId, action }),
  clearTasks: (scope: ClearScope) => invoke<number>('clear_tasks', { scope }),
  saveSettings: (settings: Settings) => invoke<Settings>('update_settings', { settings }),
  chooseDirectory: () => invoke<string | null>('choose_output_directory'),
  openOutput: (taskId: string, reveal: boolean) =>
    invoke<void>('open_task_output', { taskId, reveal }),
  tools: () => invoke<ToolStatus[]>('get_tool_status'),
  browser: () => invoke<BrowserStatus>('get_browser_status'),
  openLogin: (url: string) => invoke<BrowserStatus>('open_login', { url }),
  resumeWaitingLogin: () => invoke<void>('resume_waiting_login'),
};

export function errorMessage(error: unknown): string {
  if (typeof error === 'object' && error !== null && 'message' in error) {
    return String((error as AppError).message);
  }
  if (typeof error === 'string') return error;
  return '操作未完成，请重试。';
}

export function loginTarget(error: unknown): 'browser' | null {
  if (typeof error !== 'object' || error === null || !('code' in error)) return null;
  switch (String(error.code).toLowerCase()) {
    case 'login_required':
    case 'session_expired': return 'browser';
    default: return null;
  }
}
