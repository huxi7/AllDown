/**
 * [INPUT]: 依赖 api 的解析、建任务与选目录命令；依赖 estimates 的预估规则、format 的格式函数；
 *          依赖 AppIcon、media 的原件和导航判定、Select、Segmented 与 Notice。
 * [OUTPUT]: 导出 ImportPanel。提供批量展开图文、目录导航、筛选选择、逐类输出与大小预估。
 * [POS]: 新建下载页的输入框与结果目录。分享文案独立于导航目标，图集与混合列表复用选择状态。
 *        主动作随选择切换为解析链接、展开所选图文或加入队列。
 *        解析可取消：编辑链接、Esc 或取消按钮都会丢弃迟到结果；解析期间显示保留行结构的骨架。
 *        全选只作用于可见条目，隐藏选择可单独移除。下载页响应 Esc 与 ⌘↩。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { memo, useCallback, useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { ArrowLeft, ArrowRight, ArrowUp, Download, FolderOpen, Headphones, Images, LockKeyhole, LoaderCircle, Search, Video, X } from 'lucide-react';
import { api, errorMessage, loginTarget } from './api';
import type { CatalogResult, OutputMode, ResolvedItem } from './contracts';
import { bytes, clock, displayPath, duration, platformLabel } from './format';
import { estimateDownloadSeconds, estimateSize, estimateTotal } from './estimates';
import { expandedCatalog, isNavigation, isOriginal, isPublicPreview, mediaKind, selectable } from './media';
import { Notice } from './Notice';
import AppIcon from './AppIcon';
import Segmented from './Segmented';
import Select from './Select';

interface ImportPanelProps {
  defaultDirectory: string;
  connected: boolean;
  throughput?: number;
  inputRef?: RefObject<HTMLTextAreaElement | null>;
  onCreated: (added: number, existing: number, atRoot: boolean) => Promise<void>;
  onLogin: (url: string) => Promise<void>;
}
const AUDIO_QUALITIES = [
  ['32', '极小 · 32 kbps'],
  ['64', '语音 · 64 kbps（推荐）'],
  ['96', '语音 · 96 kbps'],
  ['128', '标准 · 128 kbps'],
  ['192', '高品质 · 192 kbps'],
  ['320', '最高 · 320 kbps'],
];
const SEARCH_THRESHOLD = 8;
const MAX_INPUT_ROWS = 5;
const VIDEO_OPTIONS = [['best', '最佳可用'], ['1080', '最高 1080p'], ['720', '最高 720p'], ['480', '最高 480p']] as const;
const HISTORY_LIMIT = 8;
const MAX_POSTS = 32;
const MAX_TASKS = 1000;
interface CatalogLocation {
  retained: ResolvedItem[];
  target: string;
  scrollTop: number;
  catalog: CatalogResult;
  selected: ReadonlySet<number>;
  search: string;
  kind: string;
  mode: 'video' | 'audio';
  quality: string;
  audioFormat: string;
  audioQuality: string;
  customDirectory: string | null;
}
const MODES = [
  { value: 'video' as const, label: '视频', icon: <Video aria-hidden="true" /> },
  { value: 'audio' as const, label: '音频', icon: <Headphones aria-hidden="true" /> },
];

function ImportPanel({ defaultDirectory, connected, throughput = 0, inputRef: externalInputRef, onCreated, onLogin }: ImportPanelProps) {
  const [url, setUrl] = useState('');
  const [catalog, setCatalog] = useState<CatalogResult | null>(null);
  const [selected, setSelected] = useState<ReadonlySet<number>>(() => new Set());
  const [mode, setMode] = useState<'video' | 'audio'>('video');
  const [audioOnly, setAudioOnly] = useState(false);
  const [quality, setQuality] = useState('best');
  const [audioFormat, setAudioFormat] = useState('original');
  const [audioQuality, setAudioQuality] = useState('original');
  const [directory, setDirectory] = useState(defaultDirectory);
  const [resolving, setResolving] = useState(false);
  const [creating, setCreating] = useState(false);
  const [choosingDirectory, setChoosingDirectory] = useState(false);
  const [loggingIn, setLoggingIn] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [login, setLogin] = useState<ReturnType<typeof loginTarget>>(null);
  const [browserOpened, setBrowserOpened] = useState(false);
  const [kind, setKind] = useState('');
  const [history, setHistory] = useState<CatalogLocation[]>([]);
  const [search, setSearch] = useState('');
  const requestSequence = useRef(0);
  const activeRequest = useRef<string | null>(null);
  const ownInputRef = useRef<HTMLTextAreaElement>(null);
  const inputRef = externalInputRef ?? ownInputRef;
  const directoryCustomized = useRef(false);
  const listRef = useRef<HTMLDivElement>(null);
  const restoreScroll = useRef<number | null>(null);
  const location = history.at(-1);
  const anchor = useRef<number | null>(null);      // 上次点击的条目，Shift 连选的起点
  const shiftPressed = useRef(false);               // 点击事件早于 change 事件，借此传递 Shift

  useEffect(() => { if (!directoryCustomized.current) setDirectory(defaultDirectory); }, [defaultDirectory]);
  useEffect(() => () => { requestSequence.current += 1; }, []);

  useLayoutEffect(() => {
    if (listRef.current && restoreScroll.current !== null) listRef.current.scrollTop = restoreScroll.current;
    restoreScroll.current = null;
  }, [catalog]);

  // ---- 派生数据：目录较大时避免每次轮询重算 ----
  const kinds = useMemo(() => [...new Set(catalog?.items.filter((item) => item.kind === 'post' || !isNavigation(item)).map((item) => item.kind))], [catalog]);
  const mixedSources = useMemo(() => new Set(catalog?.items.map((item) => item.platform)).size > 1, [catalog]);
  const haystacks = useMemo(() => catalog?.items.map((item) =>
    `${item.title} ${item.chapter ?? ''} ${platformLabel(item.platform)}`.toLocaleLowerCase()) ?? [], [catalog]);
  const filteredItems = useMemo(() => {
    const needle = search.trim().toLocaleLowerCase();
    return catalog?.items.flatMap((item, index) =>
      (!kind || item.kind === kind) && (!needle || haystacks[index].includes(needle)) ? [{ item, index }] : []) ?? [];
  }, [catalog, haystacks, kind, search]);
  const { imageGrid, singleGallery } = useMemo(() => {
    const visible = filteredItems.map(({ item }) => item);
    const photos = visible.filter((item) => item.kind === 'image');
    const imageGrid = photos.length > 1 && photos.every((item) => item.platform !== 'image')
      && visible.every((item) => ['image', 'text', 'collection'].includes(item.kind));
    return { imageGrid, singleGallery: imageGrid && photos.every((item) => item.source_url === photos[0].source_url) };
  }, [filteredItems]);
  const unavailableCount = useMemo(() => catalog?.items.filter((item) => !item.available && !isNavigation(item)).length ?? 0, [catalog]);
  const downloadable = useMemo(() => catalog?.items.filter(selectable) ?? [], [catalog]);
  const visibleAvailable = useMemo(() => filteredItems.flatMap(({ item, index }) =>
    item.kind === 'post' || selectable(item) ? [index] : []), [filteredItems]);
  const selectedItems = useMemo(() => catalog?.items.filter((item, index) => selected.has(index) && selectable(item)) ?? [], [catalog, selected]);
  const posts = useMemo(() => catalog?.items.filter((item, index) => selected.has(index) && item.kind === 'post') ?? [], [catalog, selected]);
  const configurable = useMemo(() => (selectedItems.length ? selectedItems : downloadable).filter((item) => !isOriginal(item)),
    [selectedItems, downloadable]);
  const hasVideo = configurable.some((item) => item.kind !== 'audio');
  const effectiveMode: OutputMode = !configurable.length ? 'original' : hasVideo ? mode : 'audio';
  const output = useMemo(() => ({
    mode: effectiveMode, quality, audio_format: effectiveMode === 'audio' ? audioFormat : 'original',
    audio_quality: effectiveMode === 'audio' ? audioQuality : 'original',
  }), [effectiveMode, quality, audioFormat, audioQuality]);
  const estimate = useMemo(() => estimateTotal(selectedItems, output), [selectedItems, output]);
  const eta = useMemo(() => estimateDownloadSeconds(selectedItems, output, throughput), [selectedItems, output, throughput]);
  const ready = connected && !resolving && !creating && !choosingDirectory && !loggingIn;
  const hasResults = filteredItems.length > 0;
  const canCreate = ready && hasResults && !!directory && !posts.length && selectedItems.length > 0 && selectedItems.length <= MAX_TASKS;
  const canExpand = ready && hasResults && posts.length > 0 && posts.length <= MAX_POSTS;
  const hiddenSelectedCount = selected.size - filteredItems.filter(({ index }) => selected.has(index)).length;
  const allVisibleSelected = visibleAvailable.length > 0 && visibleAvailable.every((index) => selected.has(index));
  const searching = search.trim().length > 0 || !!kind;
  const course = catalog?.items.every((item) => item.platform === 'xiaoe');
  const previewCount = selectedItems.filter(isPublicPreview).length;
  const originalCount = selectedItems.filter((item) => isOriginal(item) && item.kind !== 'text').length - previewCount;
  const originalNote = [originalCount > 0 && `${originalCount} 项按原件保存`,
    previewCount > 0 && `${previewCount} 项按公开预览保存`,
    selectedItems.some((item) => item.kind === 'text') && '正文以 TXT 导出'].filter(Boolean).join('，');

  // ---- 解析：序号递增即作废迟到结果 ----
  function invalidateRequest() {
    const sequence = ++requestSequence.current;
    if (activeRequest.current) {
      void api.cancelResolve(activeRequest.current).catch(() => {
        if (sequence === requestSequence.current) setError('无法通知后台停止解析，已忽略本次结果。');
      });
      activeRequest.current = null;
    }
    setResolving(false);
  }

  function changeUrl(next: string) {
    if (catalog || location || !next) {
      directoryCustomized.current = false; setDirectory(defaultDirectory); setAudioOnly(false);
    }
    invalidateRequest();
    setHistory([]);
    setUrl(next); setCatalog(null); setSelected(new Set()); setError(null); setLogin(null); setBrowserOpened(false);
  }

  function cancelResolve() {
    if (location) goBack();
    else { invalidateRequest(); inputRef.current?.focus(); }
  }

  function resolveInput() {
    if (!ready || !url.trim()) return;
    setHistory([]);
    void resolve(url.trim(), []);
  }

  async function resolve(sourceUrl = location?.target ?? url.trim(), retained = location?.retained ?? []) {
    if (!sourceUrl || resolving || creating || !connected) return;
    const sequence = ++requestSequence.current;
    setResolving(true); setCatalog(null); setSelected(new Set());
    setSearch(''); setKind(''); setError(null); setLogin(null); setBrowserOpened(false);
    anchor.current = null;
    try {
      activeRequest.current = crypto.randomUUID();
      const response = await api.resolve({ url: sourceUrl, session_ref: null, request_id: activeRequest.current });
      if (sequence !== requestSequence.current) return;
      const result = expandedCatalog(response, retained);
      setCatalog(result);
      if (!retained.length) {
        setMode(audioOnly ? 'audio' : 'video'); setQuality('best'); setAudioFormat('original'); setAudioQuality('original');
      }
      setSelected(new Set(result.items.flatMap((item, index) =>
        selectable(item) && (index < retained.length || item.kind !== 'text') ? [index] : [])));
    } catch (reason) {
      if (sequence !== requestSequence.current) return;
      setError(errorMessage(reason)); setLogin(loginTarget(reason));
    } finally { if (sequence === requestSequence.current) { activeRequest.current = null; setResolving(false); } }
  }

  function navigate(target: string, retained: ResolvedItem[] = []) {
    if (!ready) return;
    if (catalog) {
      const customDirectory = directoryCustomized.current ? directory : null;
      setHistory((stack) => [...stack, {
        catalog, target, selected, search, kind, mode, quality, audioFormat, audioQuality, customDirectory, retained,
        scrollTop: listRef.current?.scrollTop ?? 0,
      }].slice(-HISTORY_LIMIT));
    }
    void resolve(target, retained);
  }

  function goBack() {
    const previous = history.at(-1);
    if (!previous) return;
    invalidateRequest();
    setHistory(history.slice(0, -1));
    restoreScroll.current = previous.scrollTop;
    setCatalog(previous.catalog); setSelected(previous.selected);
    setMode(previous.mode); setQuality(previous.quality); setAudioFormat(previous.audioFormat); setAudioQuality(previous.audioQuality);
    directoryCustomized.current = previous.customDirectory !== null; setDirectory(previous.customDirectory ?? defaultDirectory);
    setKind(previous.kind); setSearch(previous.search); setError(null); setLogin(null); setBrowserOpened(false);
    anchor.current = null;
  }

  // ---- 选择：Shift 按可见顺序连选，范围取被点条目的新状态 ----
  const toggleItem = useCallback((index: number) => {
    const shift = shiftPressed.current;
    shiftPressed.current = false;
    const from = anchor.current === null ? -1 : visibleAvailable.indexOf(anchor.current);
    const to = visibleAvailable.indexOf(index);
    const range = shift && from >= 0 && to >= 0
      ? visibleAvailable.slice(Math.min(from, to), Math.max(from, to) + 1) : [index];
    anchor.current = index;
    setSelected((current) => {
      const next = new Set(current);
      const checked = !current.has(index);
      for (const value of range) { if (checked) next.add(value); else next.delete(value); }
      return next;
    });
  }, [visibleAvailable]);
  const notePointer = useCallback((shift: boolean) => { shiftPressed.current = shift; }, []);

  function toggleVisible() {
    setSelected((current) => {
      const next = new Set(current);
      for (const index of visibleAvailable) { if (allVisibleSelected) next.delete(index); else next.add(index); }
      return next;
    });
  }

  async function chooseDirectory() {
    const sequence = requestSequence.current;
    setChoosingDirectory(true);
    try {
      const next = await api.chooseDirectory();
      if (next && sequence === requestSequence.current) { directoryCustomized.current = true; setDirectory(next); }
    } catch (reason) { if (sequence === requestSequence.current) setError(errorMessage(reason)); }
    finally { setChoosingDirectory(false); }
  }

  async function create() {
    if (canExpand) {
      navigate(posts.map((post) => post.source_url).join('\n'), selectedItems);
      return;
    }
    if (!canCreate) return;
    setCreating(true); setError(null);
    try {
      const added = await api.createTasks(selectedItems, { ...output, directory });
      if (history.length) goBack();
      else changeUrl('');
      await onCreated(added, selectedItems.length - added, !history.length);
      inputRef.current?.focus();
    } catch (reason) { setError(errorMessage(reason)); }
    finally { setCreating(false); }
  }

  async function browserLogin(source?: string) {
    setLoggingIn(true);
    const sequence = requestSequence.current;
    try {
      if (browserOpened) {
        await api.resumeWaitingLogin();
        if (sequence === requestSequence.current) await resolve();
      } else {
        await onLogin(source ?? location?.target ?? url.trim());
        if (sequence === requestSequence.current) setBrowserOpened(true);
      }
    }
    catch (reason) { if (sequence === requestSequence.current) setError(errorMessage(reason)); }
    finally { setLoggingIn(false); }
  }

  function changeFormat(format: string) {
    setAudioFormat(format);
    setAudioQuality(format === 'original' ? 'original' : '128');
  }

  function qualityLabel(value: string, label: string) {
    const size = estimateTotal(selectedItems, { ...output, audio_quality: value });
    return `${label}${size.size !== null && !size.unknown ? ` · 约 ${bytes(size.size)}` : ''}`;
  }

  // WebKit 点击解析后焦点可能回到窗口。仅在导入页可见时响应快捷键。
  const onShortcut = useEffectEvent((event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey
      || !inputRef.current || inputRef.current.closest('[hidden]')) return;
    if (event.key === 'Escape' && resolving) { event.preventDefault(); cancelResolve(); }
    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && catalog && !event.repeat) {
      event.preventDefault();
      void create();
    }
  });
  useEffect(() => {
    const handle = (event: KeyboardEvent) => onShortcut(event);
    window.addEventListener('keydown', handle);
    return () => window.removeEventListener('keydown', handle);
  }, []);

  const hiddenSelection = hiddenSelectedCount > 0 && <span className="hidden-selection">
    <span>含 {hiddenSelectedCount} 项未显示</span>
    <button type="button" className="button" disabled={creating}
      onClick={() => setSelected(new Set(visibleAvailable.filter((index) => selected.has(index))))}>
      取消隐藏项勾选
    </button>
  </span>;

  const back = location && <button type="button" className="icon-button" aria-label="返回上级目录"
    title={location.catalog.title || '返回上级目录'} disabled={creating} onClick={goBack}><ArrowLeft size={14} /></button>;

  const composing = !catalog && !location && !resolving;
  const video = configurable.length === 1 && configurable[0].kind === 'video' ? configurable[0] : null;
  const single = catalog?.items.length === 1 && !catalog.parent_url && video && !course ? video : null;
  const locked = video?.locked_formats?.join('、');
  const heights = video?.video_heights;
  const videoOptions = VIDEO_OPTIONS.filter(([key], index) => key === quality || !heights?.best ||
    (heights[key] && !VIDEO_OPTIONS.slice(0, index).some(([prior]) => heights[prior] === heights[key])));

  return (
    <section className={composing ? 'import-card composing' : 'import-card'} aria-label="导入资源" aria-busy={resolving || creating}>
      {composing && <div className="import-brand"><AppIcon /><h2>AllDown</h2></div>}
      <form className="card url-form" onSubmit={(event) => { event.preventDefault(); resolveInput(); }}>
        <div className="composer-input">
          <textarea ref={inputRef} className="field-input" aria-label="资源链接" placeholder="粘贴链接、分享文案或 BV 号"
            rows={composing ? Math.max(3, Math.min(MAX_INPUT_ROWS, url.split('\n').length)) : 1}
            wrap={composing ? 'soft' : 'off'}
            value={url} onChange={(event) => changeUrl(event.target.value)} disabled={creating}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === 'Enter' && !event.shiftKey && !(catalog && (event.metaKey || event.ctrlKey))) {
                event.preventDefault();
                if (!event.repeat) resolveInput();
              }
            }}
            title="可粘贴多条链接，按 Shift ↩ 换行" autoCorrect="off" autoCapitalize="off" autoComplete="off" spellCheck={false} autoFocus />
          {!!url && !resolving && <button type="button" className="icon-button" aria-label="清空链接" disabled={creating}
            onClick={() => { changeUrl(''); inputRef.current?.focus(); }}><X size={14} /></button>}
        </div>
        {composing && <div className="composer-actions">
          <button type="button" className="button composer-directory" title={directory || '选择保存位置'}
            aria-label="选择保存位置" disabled={choosingDirectory || creating} onClick={() => void chooseDirectory()}>
            <FolderOpen aria-hidden="true" /><span>{choosingDirectory ? '选择中' : displayPath(directory) || '保存位置'}</span>
          </button>
          <button type="button" className="button audio-toggle" aria-pressed={audioOnly}
            title="从视频提取音频，图文仍保存原件" onClick={() => setAudioOnly(!audioOnly)}>
            <Headphones aria-hidden="true" />仅音频
          </button>
        </div>}
        {resolving
          ? <button type="button" className="button secondary" aria-label="取消解析" onClick={cancelResolve}>
            <LoaderCircle className="spinner" aria-hidden="true" />取消
          </button>
          : <button type="submit" className={composing ? 'button primary send' : 'button'}
            aria-label="解析链接" title="解析链接（↩）" disabled={!ready || !url.trim()}>
            {composing ? <ArrowUp aria-hidden="true" strokeWidth={2.3} /> : '重新解析'}
          </button>}
      </form>
      {!catalog && !resolving && !error && !location && <div className="import-hint">
        <span>一次最多解析 32 条链接</span>
        <span><kbd>↩</kbd> 解析 <kbd>⇧ ↩</kbd> 换行</span>
      </div>}
      {location && !catalog && <div className="catalog-parent">
        {back}<span className="row-title">{location.catalog.title}</span>
        {!resolving && !login && <button type="button" className="button" disabled={!ready} onClick={() => void resolve()}>重试</button>}
      </div>}
      {resolving && <div className="catalog-loading" aria-busy="true">
        {[0, 1, 2].map((index) => <div key={index} className="catalog-skeleton" aria-hidden="true">
          <span className="skeleton" /><span className="skeleton" /><span className="skeleton" />
        </div>)}
        <p className="loading-caption" role="status">正在解析链接…</p>
      </div>}
      {error && <Notice onDismiss={() => { setError(null); setLogin(null); }}>
          {error}
          {login === 'browser' && <div className="note-action">
            <button type="button" className="button secondary" disabled={!ready} onClick={() => void browserLogin()}>
              {browserOpened ? '已登录，重新解析' : loggingIn ? '正在打开' : '打开专用 Chrome 登录'}
            </button>
          </div>}
        </Notice>}
      {catalog && <div className="card catalog">
        {single ? <div className="catalog-header single">
          {back}
          <span className="badge"><Video aria-hidden="true" /></span>
          <div className="catalog-heading">
            <h2 title={single.title}>{single.title}</h2>
            <span className="catalog-count">{[platformLabel(single.platform), single.chapter, clock(single.duration_seconds)].filter(Boolean).join(' · ')}</span>
          </div>
        </div> : <div className="catalog-header">
          {back}
          <div className="catalog-heading">
            <h2 title={catalog.title || undefined}>{catalog.title || '资源'}</h2>
            <span className="catalog-count">{!mixedSources && catalog.items.length > 0 && `${platformLabel(catalog.items[0].platform)} · `}{catalog.items.filter((entry) => entry.kind !== 'collection').length || catalog.items.length} 项{unavailableCount > 0
              ? ` · ${unavailableCount} 项不可下载` : ''}</span>
          </div>
          <div className="catalog-tools">
            {kinds.length > 1 && <Select aria-label="筛选类型" value={kind} disabled={creating}
              onChange={(event) => setKind(event.target.value)}>
              <option value="">全部类型</option>
              {kinds.map((value) => <option key={value} value={value}>{mediaKind(value)[0]}</option>)}
            </Select>}
            {catalog.items.length > SEARCH_THRESHOLD && <div className="field search" data-disabled={creating || undefined}>
              <Search aria-hidden="true" />
              <input className="field-input" type="search" aria-label={course ? '筛选课程' : '筛选资源'} placeholder={course ? '搜索课程或章节' : '搜索标题或平台'}
                autoCorrect="off" autoCapitalize="off" spellCheck={false}
                value={search} onChange={(event) => setSearch(event.target.value)} disabled={creating} />
              {!!search && <button type="button" className="icon-button" aria-label="清除筛选" onClick={() => setSearch('')}>
                <X size={14} /></button>}
            </div>}
            {(downloadable.length > 0 || kinds.includes('post')) && <button type="button" className="button" disabled={!visibleAvailable.length || creating} onClick={toggleVisible}>
              {allVisibleSelected ? searching ? '取消选择结果' : '取消全选' : searching ? '选择全部结果' : '全选'}
            </button>}
          </div>
        </div>}
        {catalog.parent_url && <div className="parent-course">
          <span title={catalog.parent_title ?? undefined}>{catalog.parent_title || (course ? '所属课程' : '上级目录')}</span>
          <button type="button" className="button" disabled={!ready} onClick={() => {
            navigate(catalog.parent_url!);
          }}>{course ? '查看所属课程' : '查看上级目录'}<ArrowRight aria-hidden="true" /></button>
        </div>}
        {catalog.completeness !== 'complete' && <Notice kind="warning">
          {catalog.reasons.join(' ') || '目录尚未完整读取。'}
        </Notice>}
        {!catalog.items.length && <Notice kind="warning">没有找到可下载的媒体。</Notice>}
        {!single && catalog.items.length > 0 && <div ref={listRef} className={imageGrid ? 'catalog-list thumbnail-grid' : 'catalog-list'} aria-label="资源列表">
          {filteredItems.map(({ item, index }) => item.kind === 'post'
            ? <div key={index} className={selected.has(index) ? 'catalog-item checked' : 'catalog-item'}>
              <label className="post-choice" onClick={(event) => notePointer(event.shiftKey)}>
                <input type="checkbox" checked={selected.has(index)} disabled={creating}
                  onChange={() => toggleItem(index)} aria-label={`选择 ${item.title}`} />
                <span className="row-copy"><span className="row-title" title={item.title}>{item.title}</span></span>
              </label>
              <button type="button" className="icon-button" aria-label={`查看 ${item.title}`} title="查看作品"
                disabled={!ready} onClick={() => navigate(item.source_url)}><ArrowRight size={14} aria-hidden="true" /></button>
            </div>
            : isNavigation(item)
            ? <button key={index} type="button" className="catalog-item navigate" disabled={!ready}
              onClick={() => navigate(item.source_url)}>
              <span className="row-copy">
                <span className="row-title" title={item.title}>{item.title}</span>
                {item.chapter && <span className="row-subtitle">{item.chapter}</span>}
              </span>
              <ArrowRight className="catalog-kind" aria-hidden="true" />
            </button>
            : <CatalogItem shortLabel={singleGallery} grid={imageGrid && item.kind === 'image'} showSource={mixedSources} key={`${item.resource_id}-${index}`} item={item} index={index}
            checked={selected.has(index)} disabled={creating} onToggle={toggleItem} onPointer={notePointer}
            size={item.available && (effectiveMode !== 'original' || isOriginal(item)) ? estimateSize(item, output).size : null} />)}
          {!filteredItems.length && <div className="catalog-empty" role="status">没有匹配的资源
            <button type="button" className="button secondary" disabled={creating}
              onClick={() => { setSearch(''); setKind(''); }}>显示全部资源</button>
          </div>}
        </div>}
        {posts.length > 0 || (!downloadable.length && kinds.includes('post')) ? <div className="catalog-footer">
          <div className="selection-hint" aria-live="polite">
            <span>已选 {posts.length} 篇图文</span>
            {selectedItems.length > 0 && <span>保留 {selectedItems.length} 项媒体</span>}
            {hiddenSelection}
            {posts.length > MAX_POSTS && <span>每批最多解析 {MAX_POSTS} 篇</span>}
          </div>
          <button type="button" className="button primary" disabled={!canExpand} onClick={() => void create()}>
            <ArrowRight aria-hidden="true" />解析所选图文
          </button>
        </div> : downloadable.length > 0 && <>
          <div className="output-config">
            {hasVideo && <fieldset className="config-row" disabled={creating}>
              <legend className="sr-only">下载类型</legend>
              <span>{originalCount ? '音视频输出' : '下载类型'}</span>
              <Segmented label="下载类型" name="output-mode" options={MODES} value={mode} onChange={setMode} />
            </fieldset>}
            {effectiveMode === 'original' ? null : effectiveMode === 'video' ? <label className="config-row">画质
              <Select aria-label="视频画质" value={quality} onChange={(event) => setQuality(event.target.value)} disabled={creating}>
                {videoOptions.map(([key, label]) => {
                  const height = heights?.[key];
                  const size = video?.video_sizes?.[key];
                  return <option key={key} value={key}>
                    {height ? `${height}p${key === 'best' ? ' · 最佳' : ''}` : label}{size ? ` · 约 ${bytes(size)}` : ''}
                  </option>;
                })}
                {locked && <option disabled value="locked">{locked} · 需大会员</option>}
              </Select>
            </label> : <>
              <label className="config-row">格式
                <Select aria-label="音频格式" value={audioFormat} onChange={(event) => changeFormat(event.target.value)} disabled={creating}>
                  <option value="original">原始音轨</option><option value="mp3">MP3</option><option value="m4a">M4A</option>
                </Select>
              </label>
              <label className="config-row audio-quality">音质
                {audioFormat === 'original' ? <span className="field-value">原声 · 无转换</span> :
                  <Select aria-label="音频质量" value={audioQuality} onChange={(event) => setAudioQuality(event.target.value)} disabled={creating}>
                    {AUDIO_QUALITIES.map(([value, label]) => <option key={value} value={value}>{qualityLabel(value, label)}</option>)}
                  </Select>}
              </label>
            </>}
            {effectiveMode === 'video' && locked && video && <div className="config-row locked-quality">
              <LockKeyhole aria-hidden="true" /><span>{locked} 需哔哩哔哩大会员</span>
              <button type="button" className="button" disabled={!ready}
                onClick={() => void browserLogin(video.source_url)}>{browserOpened ? '已登录，重新解析' : '登录哔哩哔哩'}</button>
            </div>}
            <div className="config-row"><span>保存到</span><div className="destination">
              <FolderOpen aria-hidden="true" /><span title={directory}>{directory ? displayPath(directory) : '请选择目录'}</span>
              <button type="button" className="button" onClick={() => void chooseDirectory()} disabled={choosingDirectory || creating}>
                {choosingDirectory ? '选择中' : '更改'}</button>
            </div></div>
          </div>
          {originalNote && <p className="estimate-note">{originalNote}。</p>}
          {effectiveMode === 'video' && configurable.some((item) => item.kind === 'audio') &&
            <p className="estimate-note">纯音频条目保留原声。</p>}
          {effectiveMode === 'audio' && audioFormat !== 'original' && audioQuality === '64' &&
            <p className="estimate-note">单声道，适合课程和语音转文字。1 小时约 29 MB。</p>}
          {effectiveMode === 'audio' && audioFormat !== 'original' && audioQuality === '32' &&
            <p className="estimate-note">单声道，适合限制文件大小的转写服务。音质低于 64 kbps。</p>}
          {estimate.assumed && selectedItems.length > 0 && <p className="estimate-note">原音轨码率未提供，大小按 128 kbps 估算。</p>}
          <div className="catalog-footer">
            <div className="selection-hint" aria-live="polite">
              {!single && <span className="selection-count">已选 {selectedItems.length} 项</span>}
              {selectedItems.length > MAX_TASKS && <span>每批最多加入 {MAX_TASKS} 项</span>}
              {hiddenSelection}
              {estimate.size !== null && <span>约 {bytes(estimate.size)}{estimate.unknown ? ` + ${estimate.unknown} 项大小未知` : ''}</span>}
              {selectedItems.length > 0 && estimate.size === null && <span>大小暂未知</span>}
              {eta !== null && <span title="按当前队列速度估算，不含等待与转换">预计 {duration(eta)}</span>}
            </div>
            <button type="button" className="button primary" disabled={!canCreate} onClick={() => void create()}
              title="⌘↩ 加入下载队列">
              {creating ? <LoaderCircle className="spinner" aria-hidden="true" /> : <Download aria-hidden="true" />}
              {creating ? '正在加入' : '加入下载队列'}
              {!creating && <kbd className="kbd" aria-hidden="true">⌘↩</kbd>}
            </button>
          </div>
        </>}
      </div>}
    </section>
  );
}

export default memo(ImportPanel);

// ---- 目录条目：紧凑行。memo 后只有勾选、禁用或体积变化才重绘 ----
const CatalogItem = memo(function CatalogItem({ item, index, grid, shortLabel, showSource, checked, disabled, onToggle, onPointer, size }: {
  item: ResolvedItem; index: number; grid: boolean; shortLabel: boolean; showSource: boolean; checked: boolean; disabled: boolean;
  onToggle: (index: number) => void; onPointer: (shift: boolean) => void; size: number | null;
}) {
  const [label, Icon] = mediaKind(item.kind);
  const page = grid && shortLabel ? item.title.match(/ · ([0-9]+)$/)?.[1] : null;
  const subtitle = [showSource && platformLabel(item.platform), isPublicPreview(item) && '公开预览', item.chapter].filter(Boolean).join(' · ');
  // 点击标签会向复选框派发带修饰键的合成点击；change 事件之前记录 Shift。
  return <label className={`catalog-item${grid ? ' thumbnail-tile' : ''}${!item.available ? ' unavailable' : ''}${checked ? ' checked' : ''}`}
    onClick={(event) => onPointer(event.shiftKey)}>
    <input type="checkbox" checked={checked} disabled={!item.available || disabled}
      onChange={() => onToggle(index)} aria-label={`选择 ${item.title}`} />
    {item.kind === 'image' && item.platform !== 'image' &&
      <ImagePreview key={item.source_url} item={item} />}
    <span className="row-copy">
      <span className="row-title" title={item.title}>{page ?? item.title}</span>
      {(subtitle || !item.available) && <span className="row-subtitle">
        {item.available ? subtitle : item.unavailable_reason || '无法下载'}
      </span>}
    </span>
    <span className="catalog-facts">
      {item.duration_seconds !== null && <span>{clock(item.duration_seconds)}</span>}
      {size !== null && <span>约 {bytes(size)}</span>}
    </span>
    <span className="catalog-kind" title={label}><Icon aria-label={label} /></span>
  </label>;
});

// 列表外不请求预览。临时地址和防盗链请求头只在 Rust 中可见。
function ImagePreview({ item }: { item: ResolvedItem }) {
  const anchor = useRef<HTMLSpanElement>(null);
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    const node = anchor.current?.parentElement;
    if (!node || typeof IntersectionObserver === 'undefined') return;
    let mounted = true;
    const observer = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) return;
      observer.disconnect();
      void api.previewImage(item.source_url, item.resource_id)
        .then((url) => { if (mounted) setSrc(url); })
        .catch(() => { if (mounted) setSrc(null); });
    });
    observer.observe(node);
    return () => { mounted = false; observer.disconnect(); };
  }, [item.source_url, item.resource_id]);
  return <span ref={anchor} className="image-preview" aria-hidden="true">
    {src ? <img src={src} alt="" onError={() => setSrc(null)} /> : <Images />}
  </span>;
}
