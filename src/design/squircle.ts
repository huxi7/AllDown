/**
 * [INPUT]: 无运行期依赖。只使用三角函数计算角形。
 * [OUTPUT]: 导出 SQUIRCLE 几何常量、squirclePath 与 squircleMask。
 * [POS]: design 模块的连续曲率角形唯一来源。extensions.css 的 --squircle-mask 由它生成，
 *        design.test 逐字核对二者。运行期不导入本文件，样式只读取生成后的 Token。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */

// ============================================================================
// 连续曲率圆角
//   采用 Figma 角平滑算法（Daniel Furse，Desperately seeking squircles）。
//   平滑度 0.6 对应 iOS 连续圆角：每个角由「贝塞尔 → 圆弧 → 贝塞尔」三段组成。
//   直边与贝塞尔起点的前三个控制点共线，曲率从零渐增，没有圆弧角的曲率突变。
//   每个角沿直边占用 (1 + 平滑度) × 半径；中段圆弧与同半径圆角同心。
// ============================================================================

// 九切片蒙版：64 像素画布，半径 16。角区切片 27 大于角形占用 25.6，小于画布一半。
export const SQUIRCLE = { canvas: 64, radius: 16, smoothing: 0.6, slice: 27 } as const;

const radians = (degrees: number) => degrees * Math.PI / 180;
const n = (value: number) => Number(value.toFixed(4)).toString();

function corner(radius: number, smoothing: number) {
  const p = (1 + smoothing) * radius;
  const arcMeasure = 90 * (1 - smoothing);
  const arc = Math.sin(radians(arcMeasure / 2)) * radius * Math.SQRT2;
  const alpha = (90 - arcMeasure) / 2;
  const beta = 45 * smoothing;
  const c = radius * Math.tan(radians(alpha / 2)) * Math.cos(radians(beta));
  const d = c * Math.tan(radians(beta));
  const b = (p - arc - c - d) / 3;
  return { p, arc, a: 2 * b, b, c, d };
}

// ---- 路径从上边右侧起笔，顺时针绘制四角 ----
export function squirclePath(size: number, radius: number, smoothing: number): string {
  const { p, arc, a, b, c, d } = corner(radius, smoothing);
  const r = n(radius);
  const s = (x: number, y: number) => `${n(x)} ${n(y)}`;
  return [
    `M${s(size - p, 0)}`,
    `c${s(a, 0)} ${s(a + b, 0)} ${s(a + b + c, d)}`,
    `a${r} ${r} 0 0 1 ${s(arc, arc)}`,
    `c${s(d, c)} ${s(d, b + c)} ${s(d, a + b + c)}`,
    `L${s(size, size - p)}`,
    `c${s(0, a)} ${s(0, a + b)} ${s(-d, a + b + c)}`,
    `a${r} ${r} 0 0 1 ${s(-arc, arc)}`,
    `c${s(-c, d)} ${s(-(b + c), d)} ${s(-(a + b + c), d)}`,
    `L${s(p, size)}`,
    `c${s(-a, 0)} ${s(-(a + b), 0)} ${s(-(a + b + c), -d)}`,
    `a${r} ${r} 0 0 1 ${s(-arc, -arc)}`,
    `c${s(-d, -c)} ${s(-d, -(b + c))} ${s(-d, -(a + b + c))}`,
    `L${s(0, p)}`,
    `c${s(0, -a)} ${s(0, -(a + b))} ${s(d, -(a + b + c))}`,
    `a${r} ${r} 0 0 1 ${s(arc, -arc)}`,
    `c${s(c, -d)} ${s(b + c, -d)} ${s(a + b + c, -d)}`,
    'Z',
  ].join('');
}

// ---- CSS 数据地址：只编码 URL 保留字符，保持 SVG 可读 ----
export function squircleMask({ canvas, radius, smoothing } = SQUIRCLE): string {
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' width='${canvas}' height='${canvas}' viewBox='0 0 ${canvas} ${canvas}'>`
    + `<path fill='black' d='${squirclePath(canvas, radius, smoothing)}'/></svg>`;
  return `url("data:image/svg+xml,${svg.replace(/[<>#%]/g, (character) => encodeURIComponent(character))}")`;
}
