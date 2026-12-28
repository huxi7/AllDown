/**
 * [INPUT]: 依赖 api 的选目录与登录恢复命令。App 提供下载设置、调度与环境检测结果。
 *          依赖共享 Select、Notice、AppIcon 的浅深色应用图标与 package.json 的版本。
 * [OUTPUT]: 导出 SettingsPanel（memo）。提供下载偏好、按站点展开的登录入口及环境复检。
 * [POS]: 设置页视图。每组设置是一个圆角列表，名称与说明在左，控制在右。
 *        草稿覆盖后端设置，提交成功后才成为默认配置。保存栏吸附在正文底部，
 *        就地呈现保存结果。登录状态与错误会展开对应面板。页面可见时 ⌘S 保存。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { memo, useEffect, useRef, useState } from 'react';
import {
  ChevronRight, CircleAlert, CircleCheck, CircleX, FolderOpen, Globe, LoaderCircle, RefreshCw,
} from 'lucide-react';
import { api, errorMessage } from './api';
import type { BrowserStatus, SchedulerStatus, Settings, ToolStatus } from './contracts';
import { displayPath } from './format';
import { Notice } from './Notice';
import Select from './Select';
import AppIcon from './AppIcon';
import { version } from '../package.json';

type Busy = 'directory' | 'login' | 'refresh' | 'save';
const SAVED_MS = 3000;
const LOGIN_SITES = [
  ['哔哩哔哩', 'www.bilibili.com', '公开视频可直接下载。4K 等画质需要账号具备大会员权限。'],
  ['抖音', 'www.douyin.com'], ['快手', 'www.kuaishou.com'], ['小红书', 'www.xiaohongshu.com'],
  ['微信视频号 · 元宝', 'yuanbao.tencent.com', '解析视频号分享码需要登录腾讯元宝。'],
  ['Pixiv', 'www.pixiv.net', '读取插画、漫画和画师作品列表需要登录 Pixiv。'],
  ['X', 'x.com'], ['Instagram', 'www.instagram.com'],
  ['YouTube', 'www.youtube.com'], ['TikTok', 'www.tiktok.com'], ['微博', 'weibo.com'],
  ['Vimeo', 'vimeo.com'], ['Facebook', 'www.facebook.com'], ['Twitch', 'www.twitch.tv'],
  ['Niconico', 'www.nicovideo.jp'], ['Reddit', 'www.reddit.com'],
].map(([name, host, hint]) => ({ name, url: `https://${host}/`, hint }));

function SettingsPanel({ active, settings, tools, browser, toolError, browserError, scheduler, onSave, onLogin, onRefresh }: {
  active: boolean;
  settings: Settings; tools: ToolStatus[]; browser: BrowserStatus | null; scheduler: SchedulerStatus;
  toolError: string | null; browserError: string | null;
  onSave: (settings: Settings) => Promise<void>; onLogin: (url: string) => Promise<void>; onRefresh: () => Promise<void>;
}) {
  const [changes, setChanges] = useState<Partial<Settings>>({});
  const draft = { ...settings, ...changes };
  const dirty = draft.output_directory !== settings.output_directory
    || draft.auto_concurrency !== settings.auto_concurrency
    || draft.max_concurrency !== settings.max_concurrency;
  const [busy, setBusy] = useState<Busy | null>(null);
  // 错误归属于触发它的位置：保存栏、登录输入，其余显示在页面顶部。
  const [error, setError] = useState<{ scope: Busy; message: string } | null>(null);
  const [saved, setSaved] = useState(false);
  const [shopUrl, setShopUrl] = useState('');
  const [site, setSite] = useState('');
  const [opened, setOpened] = useState(false);
  const loginUrl = site || shopUrl.trim();
  const siteHint = site
    ? LOGIN_SITES.find(({ url }) => url === site)?.hint ?? '先直接解析链接。网站要求登录或验证时，再使用此入口。'
    : '粘贴小鹅通店铺或课程链接，使用购买课程的账号登录。';
  const canLogin = !!loginUrl && !busy && !browserError && !!browser?.installed;
  const valid = !!draft.output_directory && Number.isInteger(draft.max_concurrency) && draft.max_concurrency >= 1 && draft.max_concurrency <= 8;

  useEffect(() => {
    if (!saved) return;
    const timer = window.setTimeout(() => setSaved(false), SAVED_MS);
    return () => window.clearTimeout(timer);
  }, [saved]);

  function change(next: Partial<Settings>) { setChanges((current) => ({ ...current, ...next })); setSaved(false); }
  async function perform(scope: Busy, operation: () => Promise<void>) {
    setBusy(scope); setError(null);
    try { await operation(); } catch (reason) { setError({ scope, message: errorMessage(reason) }); } finally { setBusy(null); }
  }
  async function chooseDirectory() { const directory = await api.chooseDirectory(); if (directory) change({ output_directory: directory }); }
  async function save() { await onSave(draft); setChanges({}); setSaved(true); }
  function resetLogin() {
    setOpened(false);
    if (error?.scope === 'login') setError(null);
  }

  // ---- ⌘S：只在设置页可见、草稿有效且空闲时保存 ----
  const saveShortcut = useRef<() => void>(() => {});
  useEffect(() => { saveShortcut.current = () => { if (dirty && valid && !busy) void perform('save', save); }; });
  useEffect(() => {
    if (!active) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== 's') return;
      event.preventDefault();
      saveShortcut.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [active]);

  const browserLabel = browserError ? 'Chrome 检测失败' : browser?.running ? browser.message
    : browser?.installed ? 'Chrome 可用' : browser ? '需要安装 Chrome' : '正在检测';
  const browserReady = !browserError && (browser?.running || browser?.installed);
  const BrowserIcon = browserReady ? CircleCheck : CircleAlert;
  const toolWarning = toolError ? '检测失败' : tools.some((tool) => !tool.available) ? '部分工具不可用' : null;
  const details = useRef<HTMLDetailsElement>(null);
  useEffect(() => {
    if (toolWarning && details.current) details.current.open = true;
  }, [toolWarning]);
  const loginError = error?.scope === 'login' ? error.message : null;
  const loginDetails = useRef<HTMLDetailsElement>(null);
  useEffect(() => {
    if ((browserError || loginError || opened) && loginDetails.current) loginDetails.current.open = true;
  }, [browserError, loginError, opened]);
  const saveError = error?.scope === 'save' ? error.message : null;
  const pageError = error && error.scope !== 'login' && error.scope !== 'save' ? error.message : null;

  return <section className="settings-panel" aria-label="应用设置">
    <header className="app-identity">
      <AppIcon />
      <div className="app-identity-copy">
        <h2>AllDown</h2>
        <p>音视频、图文与课程下载器</p>
      </div>
      <span className="app-version">版本 {version}</span>
    </header>
    {pageError && <Notice onDismiss={() => setError(null)}>{pageError}</Notice>}

    <h2 className="settings-group">下载</h2>
    <div className="card settings-list">
      <div className="setting-row">
        <div className="setting-copy">
          <div className="setting-name">保存位置</div>
          <p className="setting-description">导入时可另选文件夹</p>
        </div>
        <div className="destination">
          <FolderOpen aria-hidden="true" />
          <span title={draft.output_directory}>{draft.output_directory ? displayPath(draft.output_directory) : '尚未选择'}</span>
          <button type="button" className="button" title="选择保存目录" disabled={!!busy}
            onClick={() => void perform('directory', chooseDirectory)}>{busy === 'directory' ? '选择中' : '更改'}</button>
        </div>
      </div>
      <label className="setting-row">
        <span className="setting-copy">
          <span className="setting-name">自动调节并发</span>
          <span className="setting-description">按网速调整同时下载的任务数</span>
        </span>
        <span className="switch">
          <input type="checkbox" role="switch" aria-label="自动调节并发" checked={draft.auto_concurrency} disabled={!!busy}
            onChange={(event) => change({ auto_concurrency: event.target.checked })} /><span className="switch-track" />
        </span>
      </label>
      <label className="setting-row">
        <span className="setting-copy">
          <span className="setting-name">{draft.auto_concurrency ? '最多同时下载' : '同时下载'}</span>
          <span className="setting-description">{draft.auto_concurrency ? '自动调节的上限' : '多出的任务排队等待'}</span>
        </span>
        <Select aria-label="最大任务并发" value={draft.max_concurrency} disabled={!!busy}
          onChange={(event) => change({ max_concurrency: Number(event.target.value) })}>
          {Array.from({ length: 8 }, (_, i) => <option key={i + 1} value={i + 1}>{i + 1} 个任务</option>)}
        </Select>
      </label>
    </div>

    <details className="tool-details" ref={loginDetails}>
      <summary>
        <ChevronRight aria-hidden="true" /><span>网站登录（可选）</span>
        {browserError || loginError ? <span className="badge danger">{browserError ? '浏览器检测失败' : '登录操作失败'}</span>
          : opened ? <span className="badge">等待完成登录</span>
          : <span className="setting-description">多数公开内容可直接下载</span>}
      </summary>
      <div className="card settings-list">
        <div className="setting-row">
          <div className="setting-copy">
            <div className="setting-name">专用浏览器</div>
            <p className="setting-description">登录信息仅保存在本机的 AllDown 专用 Chrome 中</p>
            {browserError && <p className="field-error" role="alert">{browserError}</p>}
          </div>
          <span className="setting-status" role="status">
            <BrowserIcon className={browserReady ? 'ready' : browserError ? 'missing' : 'idle'} aria-hidden="true" />
            <span title={browserLabel}>{browserLabel}</span>
            {browserError && <button type="button" className="button secondary" aria-label="重新检测 Chrome"
              disabled={!!busy} onClick={() => void perform('refresh', onRefresh)}>重新检测</button>}
          </span>
        </div>
        <form className="setting-row stacked" onSubmit={(event) => {
          event.preventDefault();
          if (canLogin) void perform('login', async () => {
            await onLogin(loginUrl); setOpened(true);
          });
        }}>
          <div className="login-form">
            <Select aria-label="登录网站" value={site} disabled={!!busy}
              aria-describedby={site && loginError ? 'site-hint shop-url-error' : 'site-hint'}
              onChange={(event) => { setSite(event.target.value); resetLogin(); }}>
              <option value="">小鹅通</option>
              {LOGIN_SITES.map(({ name, url }) => <option key={url} value={url}>{name}</option>)}
            </Select>
            {!site && <div className="field" data-invalid={loginError ? true : undefined} data-disabled={busy ? true : undefined}>
              <Globe aria-hidden="true" />
              <label className="sr-only" htmlFor="shop-url">店铺或课程链接</label>
              <input id="shop-url" className="field-input" placeholder="店铺或课程链接" value={shopUrl}
                aria-invalid={loginError ? true : undefined} aria-describedby={loginError ? 'shop-url-error' : undefined}
                onChange={(event) => { setShopUrl(event.target.value); resetLogin(); }}
                spellCheck={false} autoCorrect="off" autoCapitalize="off" autoComplete="off" disabled={!!busy} />
            </div>}
            <button type="submit" className="button secondary" disabled={!canLogin}>
              {busy === 'login' && <LoaderCircle className="spinner" aria-hidden="true" />}打开登录
            </button>
          </div>
          <p className="setting-description" id="site-hint" aria-live="polite">{siteHint}</p>
          {opened && <div className="auth-actions">
            <span className="setting-description">完成登录将关闭专用窗口并继续所有等待登录的任务。</span>
            <button type="button" className="button" disabled={!!busy} onClick={() => void perform('login', async () => {
              await api.resumeWaitingLogin(); setOpened(false); await onRefresh();
            })}>完成登录</button>
          </div>}
          {loginError && <p className="field-error" id="shop-url-error" role="alert">{loginError}</p>}
        </form>
      </div>
    </details>

    <details className="tool-details" ref={details}>
      <summary><ChevronRight aria-hidden="true" />下载工具{toolWarning && <span className="badge danger">{toolWarning}</span>}</summary>
      <div className="card settings-list">
        <div className="setting-row">
          <div className="setting-copy">
            <div className="setting-name">当前运行</div>
            <p className="setting-description">队列自动分配分片数</p>
          </div>
          <span className="setting-status numeric">{scheduler.active_tasks} 个任务 · 每任务 {scheduler.fragment_concurrency} 路分片</span>
        </div>
        <div className="setting-row">
          <div className="setting-copy">
            <div className="setting-name">工具状态</div>
            {toolError && <p className="field-error" role="alert">{toolError}</p>}
          </div>
          <button type="button" className="icon-button" title="重新检测工具"
            aria-label="重新检测工具" disabled={!!busy} onClick={() => void perform('refresh', onRefresh)}>
            <RefreshCw size={14} className={busy === 'refresh' ? 'spinner' : ''} /></button>
        </div>
        {!tools.length && !toolError && <div className="setting-row"><span className="setting-description">正在检测</span></div>}
        {tools.map((tool) => <div className="setting-row" key={tool.name}>
          <div className="setting-copy">
            <div className="setting-name">{tool.name}</div>
            {tool.message && <p className="setting-description">{tool.message}</p>}
          </div>
          <span className="setting-status">
            {tool.available ? <CircleCheck className="ready" aria-hidden="true" /> : <CircleX className="missing" aria-hidden="true" />}
            <span title={tool.version ?? undefined}>{tool.version || (tool.available ? '可用' : '不可用')}</span>
          </span>
        </div>)}
      </div>
    </details>

    {(dirty || saved) && <div className="save-dock">
      <div className="save-bar" role="region" aria-label={dirty ? '未保存的更改' : '已保存的设置'}>
        {saveError ? <span className="save-status error" role="alert"><CircleX aria-hidden="true" />{saveError}</span>
          : dirty ? <span className="save-status" role="status"><CircleAlert aria-hidden="true" />有未保存的更改</span>
            : <span className="save-status success" role="status"><CircleCheck aria-hidden="true" />设置已保存</span>}
        {dirty && <>
          <button type="button" className="button secondary" disabled={!!busy} onClick={() => { setChanges({}); setSaved(false); setError(null); }}>还原</button>
          <button type="button" className="button primary" disabled={!valid || !!busy} onClick={() => void perform('save', save)}>
            {busy === 'save' && <LoaderCircle className="spinner" aria-hidden="true" />}{busy === 'save' ? '保存中' : '保存更改'}
            {busy !== 'save' && <kbd className="kbd" aria-hidden="true">⌘S</kbd>}
          </button>
        </>}
      </div>
    </div>}
  </section>;
}

export default memo(SettingsPanel);
