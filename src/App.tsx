/**
 * [INPUT]: 依赖 useBackend 的快照与刷新入口；依赖 api 的业务与窗口命令；
 *          依赖 media 的文件图标、snapshot 的活跃判定与导入、概览、任务、设置和反馈视图。
 * [OUTPUT]: 导出 App。协调页面草稿、任务登录、环境检测反馈、入队提示与快捷键。
 * [POS]: 前端唯一组合根。持久状态由 Rust 提供，保留导入和设置草稿。
 *        新建下载独立于队列。最近完成的文件可从侧栏定位，非队列页提供进行中摘要。
 *        连接状态在侧栏底部常驻。
 *        所有下发回调保持稳定引用，memo 子视图只在自身数据变化时重绘。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type UIEvent } from 'react';
import { CheckCheck, CircleAlert, CircleX, Download, LoaderCircle, Settings2, SquarePen } from 'lucide-react';
import { api, errorMessage } from './api';
import type { ClearScope, TaskAction } from './api';
import type { Settings } from './contracts';
import { mediaKind } from './media';
import { bytes } from './format';
import ImportPanel from './ImportPanel';
import { Notice, type NoticeKind } from './Notice';
import QueueOverview from './QueueOverview';
import SettingsPanel from './SettingsPanel';
import { hasLiveWork } from './snapshot';
import StateView from './StateView';
import TaskList from './TaskList';
import { useBackend } from './useBackend';

const RECENT_LIMIT = 5;
type Page = 'new' | 'downloads' | 'completed' | 'settings';
const PAGE_TITLES: Record<Page, string> = { new: '新建下载', downloads: '下载任务', completed: '已完成', settings: '设置' };
// 成功与引导自动消失；错误保留到用户关闭。
const NOTICE_TIMEOUT: Partial<Record<NoticeKind, number>> = { success: 3500, warning: 8000 };

export default function App() {
  const backend = useBackend();
  const { refresh, refreshTools, refreshBrowser } = backend;
  const [page, setPage] = useState<Page>('new');
  const [notice, setNotice] = useState<{ kind: NoticeKind; text: string; id: number } | null>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const headerRef = useRef<HTMLElement>(null);
  const urlInputRef = useRef<HTMLTextAreaElement>(null);
  const focusUrlOnShow = useRef(false);

  const tasks = useMemo(() => backend.snapshot?.tasks ?? [], [backend.snapshot]);
  const recent = useMemo(() => tasks.filter((task) => task.state === 'completed' && task.final_path)
    .sort((a, b) => b.updated_at - a.updated_at).slice(0, RECENT_LIMIT), [tasks]);
  const queueTasks = useMemo(() => tasks.filter((task) => task.state !== 'completed'), [tasks]);
  const scheduler = backend.snapshot?.scheduler ?? null;
  const connected = !!backend.snapshot && !backend.connectionError;
  const toolsReady = backend.tools.length > 0 && backend.tools.every((tool) => tool.available);

  const report = useCallback((kind: NoticeKind, text: string) => setNotice({ kind, text, id: Date.now() }), []);
  const reportError = useCallback((reason: unknown) => report('error', errorMessage(reason)), [report]);

  // ---- 页面切换：正文回到顶部，标题栏分隔线复位 ----
  const pageRef = useRef(page);
  const focusUrl = useCallback(() => {
    urlInputRef.current?.focus();
    urlInputRef.current?.select();
  }, []);
  const newDownload = useCallback(() => {
    if (pageRef.current === 'new') focusUrl();
    else { focusUrlOnShow.current = true; setPage('new'); }
  }, [focusUrl]);
  useEffect(() => {
    pageRef.current = page;
    if (contentRef.current) contentRef.current.scrollTop = 0;
    headerRef.current?.removeAttribute('data-scrolled');
    // ⌘N 从其他页面进入时，输入框在本次提交后才可见，焦点在此处落下。
    if (page === 'new' && focusUrlOnShow.current) { focusUrlOnShow.current = false; focusUrl(); }
  }, [page, focusUrl]);

  // 分隔线只在越过阈值时改动 DOM 属性，不触发 React 渲染。
  const onContentScroll = useCallback((event: UIEvent<HTMLDivElement>) => {
    headerRef.current?.toggleAttribute('data-scrolled', event.currentTarget.scrollTop > 2);
  }, []);

  // ---- 键盘：⌘W 关闭、⌘M 最小化、⌘1/⌘2 切换列表、⌘, 设置、⌘N 新下载 ----
  useEffect(() => {
    const onWindowKey = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey || event.isComposing) return;
      const key = event.key.toLowerCase();
      const pages: Record<string, Page> = { '1': 'downloads', '2': 'completed', ',': 'settings' };
      if (key in pages) { event.preventDefault(); setPage(pages[key]); return; }
      if (key === 'n') {
        event.preventDefault();
        newDownload();
        return;
      }
      if (key !== 'w' && key !== 'm') return;
      event.preventDefault();
      const operation = key === 'w' ? api.closeWindow : api.minimizeWindow;
      void operation().catch(reportError);
    };
    window.addEventListener('keydown', onWindowKey);
    return () => window.removeEventListener('keydown', onWindowKey);
  }, [reportError, newDownload]);

  useEffect(() => {
    const timeout = notice && NOTICE_TIMEOUT[notice.kind];
    if (!timeout) return;
    const timer = window.setTimeout(() => setNotice(null), timeout);
    return () => window.clearTimeout(timer);
  }, [notice]);

  // ---- 稳定回调：只依赖稳定的刷新入口 ----
  const clearTasks = useCallback(async (scope: ClearScope) => {
    try {
      const count = await api.clearTasks(scope);
      await refresh();
      report('success', scope === 'completed' ? `已清除 ${count} 条记录，文件仍保留` : `已移除 ${count} 个已停止任务`);
    } catch (reason) { reportError(reason); }
  }, [refresh, reportError, report]);

  const taskAction = useCallback(async (taskId: string, action: TaskAction) => {
    try { await api.taskAction(taskId, action); await refresh(); } catch (reason) { reportError(reason); }
  }, [refresh, reportError]);

  const openOutput = useCallback(async (taskId: string, reveal: boolean) => {
    try { await api.openOutput(taskId, reveal); } catch (reason) { reportError(reason); }
  }, [reportError]);

  const openLogin = useCallback(async (url: string) => {
    await api.openLogin(url);
    await refreshBrowser();
    report('warning', '登录完成后，返回解析链接或继续下载。');
  }, [refreshBrowser, report]);

  const resumeWaitingLogin = useCallback(async () => {
    try {
      await api.resumeWaitingLogin();
      await Promise.all([refresh(), refreshBrowser()]);
      report('success', '已重新排队，正在检查登录状态。');
    } catch (reason) { reportError(reason); }
  }, [refresh, refreshBrowser, reportError, report]);

  const loginForTask = useCallback(async (url: string) => {
    try { await openLogin(url); } catch (reason) { reportError(reason); }
  }, [openLogin, reportError]);

  const saveSettings = useCallback(async (settings: Settings) => {
    await api.saveSettings(settings);
    await refresh();
  }, [refresh]);

  const refreshEnvironment = useCallback(async () => {
    await Promise.all([refreshTools(), refreshBrowser()]);
  }, [refreshTools, refreshBrowser]);

  const onCreated = useCallback(async (added: number, existing: number, atRoot: boolean) => {
    if (added && atRoot && pageRef.current === 'new') setPage('downloads');
    await refresh();
    const summary = added ? `已加入 ${added} 个下载任务` : '所选任务已存在';
    report('success', added && existing ? `${summary}，跳过 ${existing} 个重复项` : summary);
  }, [refresh, report]);

  const reconnect = useCallback(() => { void refresh(); }, [refresh]);

  const status = backend.connectionError ? '引擎连接失败'
    : !connected ? '正在连接引擎'
      : backend.toolError || backend.tools.length ? '请在设置中检查下载工具' : '正在检测下载工具';
  const activeSummary = page !== 'downloads' && scheduler && scheduler.active_tasks > 0
    ? `${scheduler.active_tasks} 项进行中${scheduler.throughput_bytes_per_sec > 0 ? ` · ${bytes(scheduler.throughput_bytes_per_sec)}/s` : ''}`
    : null;

  return (
    <div className="app-shell">
      <div className="window-drag-region" data-tauri-drag-region aria-hidden="true" />
      <aside className="sidebar">
        <div className="sidebar-titlebar" data-tauri-drag-region aria-hidden="true" />
        <nav className="nav-section" aria-label="主导航">
          <NavItem page="new" current={page} shortcut="⌘N" onSelect={newDownload}><SquarePen /></NavItem>
          <NavItem page="downloads" current={page} shortcut="⌘1" count={queueTasks.length}
            busy={!!scheduler?.active_tasks} onSelect={setPage}><Download /></NavItem>
          <NavItem page="completed" current={page} shortcut="⌘2" count={tasks.length - queueTasks.length}
            onSelect={setPage}><CheckCheck /></NavItem>
        </nav>
        {recent.length > 0 && <section className="recent" aria-label="最近完成">
          <h2>最近完成</h2>
          {recent.map(({ id, item, output, final_path }) => {
            const [, Icon] = mediaKind(output.mode === 'original' ? item.kind : output.mode);
            return <button key={id} type="button" className="nav-item"
              title={`在 Finder 中显示 · ${final_path}`} aria-label={`在 Finder 中显示 ${item.title}`}
              onClick={() => void openOutput(id, true)}>
              <Icon aria-hidden="true" /><span>{item.title}</span>
            </button>;
          })}
        </section>}
        <div className="sidebar-bottom">
          {(!connected || !toolsReady) && <div className={`local-status${backend.connectionError ? ' error' : ''}`} role="status">
            {backend.connectionError ? <CircleX aria-hidden="true" /> : <CircleAlert aria-hidden="true" />}
            {status}
            {backend.connectionError && <button className="button" onClick={reconnect}>重试</button>}
          </div>}
          <NavItem page="settings" current={page} shortcut="⌘," onSelect={setPage}><Settings2 /></NavItem>
        </div>
      </aside>
      <main className="main-content" data-page={page}>
        <header className="page-header" ref={headerRef} data-tauri-drag-region>
          <h1 className={page === 'new' ? 'sr-only' : undefined} data-tauri-drag-region>{PAGE_TITLES[page]}</h1>
          {activeSummary && <button type="button" className="button header-summary" title="查看下载任务" onClick={() => setPage('downloads')}>
            <span className="live-dot" aria-hidden="true" />{activeSummary}
          </button>}
        </header>
        <div className="page-content" ref={contentRef} onScroll={onContentScroll}>
          <div className="page-view import-view" hidden={page !== 'new'}>
            <ImportPanel
              defaultDirectory={backend.snapshot?.settings.output_directory ?? ''}
              connected={connected}
              throughput={scheduler?.throughput_bytes_per_sec ?? 0}
              inputRef={urlInputRef}
              onCreated={onCreated}
              onLogin={openLogin}
            />
          </div>
          {(page === 'downloads' || page === 'completed') && (
            <div className="page-view" key={page}>
              {page === 'downloads' && scheduler && hasLiveWork(backend.snapshot) &&
                <QueueOverview tasks={queueTasks} scheduler={scheduler} autoConcurrency={backend.snapshot?.settings.auto_concurrency ?? true} />}
              <TaskList
                tasks={tasks}
                completed={page === 'completed'}
                loading={!backend.snapshot && !backend.connectionError}
                connectionError={backend.connectionError}
                onReconnect={reconnect}
                onAction={taskAction}
                onOpen={openOutput}
                onLogin={loginForTask}
                onResumeLogin={resumeWaitingLogin}
                onClear={clearTasks}
              />
            </div>
          )}
          <div className="page-view" hidden={page !== 'settings'}>
            {backend.snapshot ? (
              <SettingsPanel
                active={page === 'settings'}
                settings={backend.snapshot.settings}
                tools={backend.tools}
                toolError={backend.toolError}
                browserError={backend.browserError}
                browser={backend.browser}
                scheduler={backend.snapshot.scheduler}
                onSave={saveSettings}
                onLogin={openLogin}
                onRefresh={refreshEnvironment}
              />
            ) : (
              <div className="card">
                {backend.connectionError
                  ? <StateView tone="error" icon={<CircleX aria-hidden="true" />} title="无法读取设置"
                    body={backend.connectionError}
                    action={<button type="button" className="button secondary" onClick={reconnect}>重试</button>} />
                  : <StateView busy icon={<LoaderCircle className="spinner" aria-hidden="true" />} title="正在读取设置" />}
              </div>
            )}
          </div>
        </div>
        <div className="toast-region">
          {notice && <Notice key={notice.id} kind={notice.kind} variant="toast" onDismiss={() => setNotice(null)}>
            {notice.text}
          </Notice>}
        </div>
      </main>
    </div>
  );
}

// ---- 侧栏导航行：计数与所属列表范围一致，快捷键写入提示 ----
function NavItem({ page, current, shortcut, count = 0, busy = false, onSelect, children }: {
  page: Page; current: Page; shortcut: string; count?: number; busy?: boolean;
  onSelect: (page: Page) => void; children: ReactNode;
}) {
  const selected = page === current;
  return <button type="button" className="nav-item"
    aria-current={selected ? 'page' : undefined} title={`${PAGE_TITLES[page]}（${shortcut}）`}
    onClick={() => onSelect(page)}>
    {children}
    {PAGE_TITLES[page]}
    {page === 'new' && <kbd className="nav-count" aria-hidden="true">{shortcut}</kbd>}
    {count > 0 && <span className="nav-count">{busy && <span className="live-dot" aria-hidden="true" />}{count}</span>}
  </button>;
}
