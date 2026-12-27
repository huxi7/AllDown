/**
 * [INPUT]: 依赖调用方提供的图标、标题、说明与动作。
 * [OUTPUT]: 导出 StateView，呈现列表容器内的空态、无结果与读取失败。
 * [POS]: 队列、已完成与设置共用的唯一状态视图。始终放在原列表容器内，不撑满窗口。
 *        error 语气使用 alert，并以 × 图形与文字同时表达失败。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import type { ReactNode } from 'react';

export default function StateView({ icon, title, body, action, tone = 'neutral', busy = false }: {
  icon: ReactNode;
  title: string;
  body?: ReactNode;
  action?: ReactNode;
  tone?: 'neutral' | 'error';
  busy?: boolean;
}) {
  return <div className={`empty-state${tone === 'error' ? ' error' : ''}`}
    role={tone === 'error' ? 'alert' : 'status'} aria-busy={busy || undefined}>
    {icon}
    <h3>{title}</h3>
    {body && <p>{body}</p>}
    {action}
  </div>;
}
