/**
 * [INPUT]: 依赖 react 的 useState、useEffect 与调用方提供的图标和文案。
 * [OUTPUT]: 导出 ConfirmButton 两段式确认按钮。
 * [POS]: TaskList 的取消、移除与批量清除共用此入口。确认态持有键盘焦点。
 *        首次点击进入确认态，3 秒、失焦或 Esc 后退回，不弹出模态窗口。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { useEffect, useState, type ReactNode } from 'react';

const ARMED_MS = 3000;

export default function ConfirmButton({
  className, label, name, confirm, icon, disabled, title, onConfirm,
}: {
  className: string;
  label: string;          // 可见文字；图标按钮时作为提示
  name?: string;          // 无障碍名称，默认等于 label
  confirm: boolean;       // false 时单击直接执行
  icon?: ReactNode;       // 提供图标时，空闲态只显示图标
  disabled?: boolean;
  title?: string;
  onConfirm: () => void;
}) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const timer = window.setTimeout(() => setArmed(false), ARMED_MS);
    return () => window.clearTimeout(timer);
  }, [armed]);
  useEffect(() => { if (disabled) setArmed(false); }, [disabled]);

  const accessibleName = name ?? label;
  return <button type="button" disabled={disabled}
    className={`${className}${armed ? ' armed' : ''}`}
    title={armed ? '再次点击确认' : title ?? (icon ? label : undefined)}
    aria-label={armed ? `确认${accessibleName}` : icon ? accessibleName : undefined}
    onBlur={() => setArmed(false)}
    onKeyDown={(event) => { if (event.key === 'Escape' && armed) { event.stopPropagation(); setArmed(false); } }}
    onClick={(event) => {
      if (!confirm || armed) { setArmed(false); onConfirm(); return; }
      // macOS WebKit 点击按钮默认不聚焦，主动接收 Esc 和失焦事件。
      event.currentTarget.focus({ preventScroll: true });
      setArmed(true);
    }}>
    {armed ? `确认${label}` : icon ?? label}
  </button>;
}
