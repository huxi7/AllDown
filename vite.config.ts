// [INPUT]: 依赖 Vite、React 插件与 Vitest 配置。
// [OUTPUT]: 定义本机开发服务、生产构建与组件测试；测试只为样式原文开启 CSS 处理。
// [POS]: 根工程构建入口，端口与 Tauri devUrl 对齐。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
export default defineConfig({
  plugins: [react()],
  server: { port: 1420, strictPort: true },
  clearScreen: false,
  test: {
    environment: 'jsdom', globals: true, include: ['src/**/*.test.{ts,tsx}'],
    // 设计守门测试以 ?raw 读取样式原文；其余测试不处理样式。
    css: { include: [/\/src\/(design\/)?[\w-]+\.css/] },
  },
});
