/**
 * [INPUT]: 依赖 Vite 的 ?raw 与 import.meta.glob 读取 design 模块、页面样式与组件源码；
 *          依赖 Web Crypto 计算摘要；依赖 squircle 的生成函数。
 * [OUTPUT]: 验证设计系统接入的防呆约束：上游 Token 未被改写、连续曲率角形与生成器一致、
 *           组件层无裸色值与 --p-*、引用的变量均有定义、按钮输入徽章圆角不统一、减少动效生效。
 * [POS]: design 模块的守门测试。随 npm test 运行，让设计规范的绝对禁令成为可执行检查。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
// @vitest-environment node
import { describe, expect, it } from 'vitest';
import pages from '../styles.css?raw';
import components from './components.css?raw';
import extensions from './extensions.css?raw';
import source from './source.json';
import { squircleMask } from './squircle';
import tokens from './tokens.css?raw';

const scripts = Object.entries(import.meta.glob<string>('../*.tsx', { query: '?raw', import: 'default', eager: true }));

async function sha256(text: string) {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
}
const declared = (css: string) => new Set([...css.matchAll(/(--[\w-]+)\s*:/g)].map((match) => match[1]));
const referenced = (css: string) => [...css.matchAll(/var\((--[\w-]+)/g)].map((match) => match[1]);
const withoutComments = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, '');

describe('设计系统接入', () => {
  it('上游 tokens.css 逐字保留，扩展只写在 extensions.css', async () => {
    expect(await sha256(tokens), '不要修改 tokens.css；新增值写入 extensions.css 并标注来源').toBe(source.files['tokens.css']);
  });

  it('连续曲率角形与生成器一致', () => {
    const mask = extensions.match(/--squircle-mask:\s*(url\("[^"]+"\))/)?.[1];
    expect(mask, '运行 squircleMask() 并替换 extensions.css 的 --squircle-mask').toBe(squircleMask());
  });

  it('组件层与页面层不写裸色值、裸缓动，也不读取基础变量', () => {
    for (const [name, css] of [['components.css', components], ['styles.css', pages]] as const) {
      const code = withoutComments(css);
      expect(code, `${name} 含裸色值`).not.toMatch(/#[\da-f]{3,8}\b|rgba?\(|hsla?\(/i);
      expect(code, `${name} 含裸缓动`).not.toMatch(/cubic-bezier\(/);
      expect(code, `${name} 读取了 --p-* 基础变量`).not.toMatch(/var\(--p-/);
    }
    for (const [name, code] of scripts) {
      expect(code, `${name} 含裸色值`).not.toMatch(/['"`]#[\da-f]{3,8}['"`]|rgba?\(|hsla?\(/i);
    }
  });

  it('引用的变量都有定义', () => {
    const known = new Set([...declared(tokens), ...declared(extensions), ...declared(components), ...declared(pages)]);
    const missing = [...referenced(extensions), ...referenced(components), ...referenced(pages)]
      .filter((name) => !known.has(name));
    expect([...new Set(missing)]).toEqual([]);
  });

  it('按钮、输入与徽章保持各自的圆角职责', () => {
    const radius = (selector: string) =>
      components.match(new RegExp(`^\\.${selector} \\{[^}]*--surface-radius:\\s*var\\((--radius-\\d+)\\)`, 'm'))?.[1];
    const roles = { button: radius('button'), field: radius('field'), badge: radius('badge') };
    expect(roles).toEqual({ button: '--radius-6', field: '--radius-7', badge: '--radius-4' });
  });

  it('减少动态效果时停止全部动画与过渡', () => {
    expect(withoutComments(components)).toMatch(
      /@media \(prefers-reduced-motion: reduce\)\s*\{\s*\*, \*::before, \*::after \{ animation: none !important; transition: none !important; \}/);
  });
});
