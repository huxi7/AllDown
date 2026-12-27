/**
 * [INPUT]: 依赖 lucide-react 图标与调用方的反馈文案、语气、关闭回调。
 * [OUTPUT]: 导出 Notice 反馈组件与 NoticeKind。error 为 alert，其余为 status。
 * [POS]: 就地提示与浮动提示共用的唯一反馈组件。variant 决定就地样式（note）或浮层样式（toast）。
 *        成功、警告、失败分别使用 ✓、!、× 图形，不只靠颜色区分。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { CircleAlert, CircleCheck, CircleX, X } from 'lucide-react';
import type { ReactNode } from 'react';

export type NoticeKind = 'error' | 'success' | 'warning';
const ICONS = { success: CircleCheck, warning: CircleAlert, error: CircleX };

export function Notice({ children, kind = 'error', variant = 'note', onDismiss }: {
  children: ReactNode;
  kind?: NoticeKind;
  variant?: 'note' | 'toast';
  onDismiss?: () => void;
}) {
  const Icon = ICONS[kind];
  return (
    <div className={`${variant} ${kind}`} role={kind === 'error' ? 'alert' : 'status'}>
      <Icon aria-hidden="true" />
      <div className="note-content">{children}</div>
      {onDismiss && (
        <button type="button" className="icon-button" aria-label="关闭提示" onClick={onDismiss}>
          <X size={14} />
        </button>
      )}
    </div>
  );
}
