/**
 * [INPUT]: 依赖 assets 的浅色与深色应用图标。
 * [OUTPUT]: 输出随系统外观切换的装饰图标。
 * [POS]: 新建下载与设置共用的品牌图像。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import dark from './assets/app-icon-dark.png';
import light from './assets/app-icon-light.png';

export default function AppIcon() {
  return <picture>
    <source media="(prefers-color-scheme: dark)" srcSet={dark} />
    <img src={light} width={48} height={48} alt="" />
  </picture>;
}
