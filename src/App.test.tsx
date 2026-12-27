/**
 * [INPUT]: 依赖组合根、后端快照替身与 DOM 用户操作。
 * [OUTPUT]: 验证页面草稿、设置保存、快捷键、统一导入与网站登录。
 * [POS]: 页面交互回归，不启动本机引擎或浏览器登录。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import '@testing-library/jest-dom/vitest';
import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from './App';
import { api } from './api';

vi.mock('./api', async (importOriginal) => ({
  ...await importOriginal<typeof import('./api')>(),
  api: { saveSettings: vi.fn(), openLogin: vi.fn() },
}));
const { refreshMock } = vi.hoisted(() => ({ refreshMock: vi.fn() }));
vi.mock('./useBackend', () => ({ useBackend: () => ({
  snapshot: {
    tasks: [], settings: { output_directory: '/Downloads', auto_concurrency: true, max_concurrency: 4 },
    scheduler: { active_tasks: 0, target_concurrency: 4, fragment_concurrency: 8, processing_tasks: 0, reason: '', throughput_bytes_per_sec: 0 },
  },
  tools: [{ name: 'FFmpeg', available: true, version: '8', message: null }],
  browser: { installed: true, running: false, message: '' },
  connectionError: null, refresh: refreshMock, refreshTools: vi.fn(), refreshBrowser: vi.fn(),
}) }));

beforeEach(() => vi.clearAllMocks());
afterEach(cleanup);

it('导入和设置草稿跨页面保留，隐藏字段退出键盘访问范围', async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.type(screen.getByRole('textbox', { name: '资源链接' }), 'https://example.com/course');
  await user.click(screen.getByRole('button', { name: '设置' }));
  expect(screen.queryByRole('textbox', { name: '资源链接' })).not.toBeInTheDocument();
  await user.selectOptions(screen.getByRole('combobox', { name: '最大任务并发' }), '6');
  await user.type(screen.getByRole('textbox', { name: '店铺或课程链接' }), 'https://example.com/shop');
  const navigation = within(screen.getByRole('navigation', { name: '主导航' }));
  await user.click(navigation.getByRole('button', { name: '下载' }));
  expect(screen.getByRole('textbox', { name: '资源链接' })).toHaveValue('https://example.com/course');
  await user.click(screen.getByRole('button', { name: '设置' }));
  expect(screen.getByRole('combobox', { name: '最大任务并发' })).toHaveValue('6');
  expect(screen.getByRole('textbox', { name: '店铺或课程链接' })).toHaveValue('https://example.com/shop');
  expect(screen.getByText('有未保存的更改')).toBeVisible();
});

it('改回原值不保留虚假的未保存状态，还原恢复当前设置', async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole('button', { name: '设置' }));
  const select = screen.getByRole('combobox', { name: '最大任务并发' });
  await user.selectOptions(select, '6');
  await user.selectOptions(select, '4');
  expect(screen.queryByText('有未保存的更改')).not.toBeInTheDocument();
  await user.selectOptions(select, '8');
  await user.click(screen.getByRole('button', { name: '还原' }));
  expect(select).toHaveValue('4');
  expect(screen.queryByRole('button', { name: '保存更改' })).not.toBeInTheDocument();
});

it('保存失败保留草稿并显示错误，允许再次保存', async () => {
  vi.mocked(api.saveSettings).mockRejectedValue(new Error('保存失败，请重试。'));
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole('button', { name: '设置' }));
  await user.selectOptions(screen.getByRole('combobox', { name: '最大任务并发' }), '6');
  await user.click(screen.getByRole('button', { name: '保存更改' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('保存失败，请重试。');
  expect(screen.getByRole('combobox', { name: '最大任务并发' })).toHaveValue('6');
  expect(screen.getByRole('button', { name: '保存更改' })).toBeEnabled();
});

it('⌘, 打开设置，⌘N 回到下载并聚焦链接输入', async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.keyboard('{Meta>},{/Meta}');
  expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('设置');
  await user.keyboard('{Meta>}2{/Meta}');
  expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('已完成');
  await user.keyboard('{Meta>}n{/Meta}');
  expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('下载');
  expect(screen.getByRole('textbox', { name: '资源链接' })).toHaveFocus();
});

it('设置页可见时 ⌘S 保存草稿', async () => {
  vi.mocked(api.saveSettings).mockResolvedValue({ output_directory: '/Downloads', auto_concurrency: true, max_concurrency: 6 });
  const user = userEvent.setup();
  render(<App />);
  await user.keyboard('{Meta>}s{/Meta}');
  expect(api.saveSettings).not.toHaveBeenCalled();
  await user.click(screen.getByRole('button', { name: '设置' }));
  await user.selectOptions(screen.getByRole('combobox', { name: '最大任务并发' }), '6');
  await user.keyboard('{Meta>}s{/Meta}');
  expect(api.saveSettings).toHaveBeenCalledWith(expect.objectContaining({ max_concurrency: 6 }));
  expect(await screen.findByText('设置已保存')).toBeVisible();
});

it('统一链接输入不要求预选平台，设置只提供有用的网站登录', async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole('button', { name: '设置' }));
  await user.selectOptions(screen.getByRole('combobox', { name: '登录网站' }), 'https://www.bilibili.com/');
  await user.click(screen.getByRole('button', { name: '打开登录' }));
  expect(api.openLogin).toHaveBeenCalledWith('https://www.bilibili.com/');
  expect(screen.queryByText('Telegram')).not.toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: '下载' }));
  const form = within(screen.getByRole('region', { name: '导入资源' }));
  expect(form.queryByRole('combobox')).not.toBeInTheDocument();
  expect(form.getByRole('textbox', { name: '资源链接' })).toBeVisible();
  expect(form.getByRole('button', { name: '解析链接' })).toBeDisabled();
});
