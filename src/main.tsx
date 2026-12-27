/**
 * [INPUT]: 依赖 React 根节点、App 与全局样式。
 * [OUTPUT]: 将应用挂载到页面 root 节点。
 * [POS]: 前端唯一启动入口，业务交互交给 App。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import App from './App';
import './styles.css';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
