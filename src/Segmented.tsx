/**
 * [INPUT]: 依赖 react 的 useLayoutEffect、useRef 与调用方的选项、当前值、变更回调。
 * [OUTPUT]: 导出 Segmented 分段控件与 SegmentOption 类型。提供 name 时为原生单选，否则为 aria-pressed 按钮。
 * [POS]: 下载类型与队列筛选共用的唯一分段控件。指示器测量选中项位置，以 duration-segment 滑动；
 *        首帧直接定位，不从左侧滑入。隐藏页面恢复显示时由 ResizeObserver 重新测量。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { useLayoutEffect, useRef, type ReactNode } from 'react';

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: ReactNode;
  count?: number;
}

export default function Segmented<T extends string>({ label, options, value, onChange, name, disabled }: {
  label: string;
  options: SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
  name?: string;
  disabled?: boolean;
}) {
  const track = useRef<HTMLDivElement>(null);
  const thumb = useRef<HTMLSpanElement>(null);

  // ---- 指示器跟随选中项的位置与宽度；计数变化也会改变宽度 ----
  useLayoutEffect(() => {
    const group = track.current;
    const indicator = thumb.current;
    if (!group || !indicator) return;
    const align = () => {
      const selected = group.querySelector<HTMLElement>('[data-selected]');
      indicator.hidden = !selected || selected.offsetWidth === 0;
      if (indicator.hidden || !selected) return;
      indicator.style.transform = `translateX(${selected.offsetLeft}px)`;
      indicator.style.width = `${selected.offsetWidth}px`;
      if (!indicator.dataset.ready) requestAnimationFrame(() => { indicator.dataset.ready = 'true'; });
    };
    align();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(align);
    observer.observe(group);
    return () => observer.disconnect();
  });

  return <div ref={track} className="segmented" role={name ? 'radiogroup' : 'group'} aria-label={label}>
    <span ref={thumb} className="segment-thumb" aria-hidden="true" hidden />
    {options.map((option) => {
      const selected = option.value === value;
      const content = <>
        {option.icon}{option.label}
        {!!option.count && <span className="segment-count" aria-hidden="true">{option.count}</span>}
      </>;
      return name
        ? <label key={option.value} className="segment" data-selected={selected || undefined}>
          <input type="radio" name={name} value={option.value} checked={selected} disabled={disabled}
            aria-label={option.label} onChange={() => onChange(option.value)} />
          <span className="segment-face">{content}</span>
        </label>
        : <button key={option.value} type="button" className="segment" data-selected={selected || undefined}
          aria-pressed={selected} disabled={disabled} onClick={() => onChange(option.value)}>
          {content}
        </button>;
    })}
  </div>;
}
