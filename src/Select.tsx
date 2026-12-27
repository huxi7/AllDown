/**
 * [INPUT]: 依赖原生 select 属性与 lucide-react 的 ChevronDown。
 * [OUTPUT]: 导出 Select 组件，以设计系统选择器的外观包裹原生菜单。
 * [POS]: 全部选择器共用的外层表面。原生菜单负责键盘与选项语义，外层绘制控件底色与下拉箭头。
 *        禁用时外层整体降为 .5，原生字段退出 Tab 顺序。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import type { ComponentProps } from 'react';
import { ChevronDown } from 'lucide-react';

export default function Select(props: ComponentProps<'select'>) {
  return <span className="picker" data-disabled={props.disabled || undefined}>
    <select {...props} />
    <ChevronDown aria-hidden="true" />
  </span>;
}
