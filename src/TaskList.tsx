/**
 * [INPUT]: 依赖 contracts 的 TaskRecord；依赖 format 的状态分组与格式函数、media 的媒体图标；
 *          依赖 ConfirmButton 两段式确认、Segmented 分段筛选、StateView 容器内状态、Notice 就地提示。
 * [OUTPUT]: 导出 TaskList 队列视图（默认）与 TaskRow 任务行，两者均经 memo 包装。
 * [POS]: 下载与已完成两页共用的只读队列视图。移除记录保留成品，后端负责取消活跃执行。
 *        行首为媒体图标，尾部为状态徽章与操作；状态以符号与文字同时表达。
 *        普通附件提供 Finder 定位。双击操作限于媒体和正文。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { memo, useCallback, useMemo, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import {
  CheckCheck, CircleX, Download, ExternalLink, FolderOpen, ListFilter,
  LoaderCircle, Pause, Play, RotateCcw, Trash2, X,
} from 'lucide-react';
import type { ClearScope, TaskAction } from './api';
import type { TaskRecord, TaskState } from './contracts';
import ConfirmButton from './ConfirmButton';
import {
  attentionStates, bytes, dateTime, duration, outputLabel, pauseStates, platformLabel,
  runningStates, stateLabels, stoppedStates,
} from './format';
import { isPublicPreview, mediaKind } from './media';
import { Notice } from './Notice';
import Segmented from './Segmented';
import StateView from './StateView';

type Filter = 'all' | 'running' | 'attention';
type ActionHandler = (taskId: string, action: TaskAction) => void;
type OpenHandler = (taskId: string, reveal: boolean) => void;

const FILTER_LABELS: Record<Filter, string> = { all: '全部', running: '进行中', attention: '待处理' };
const matchesFilter: Record<Filter, (task: TaskRecord) => boolean> = {
  all: () => true,
  running: (task) => task.state === 'queued' || runningStates.includes(task.state),
  attention: (task) => attentionStates.includes(task.state),
};
// 徽章语气与符号：失败用 ×，需要处理用 !，其余中性状态只用文字。
const BADGES: Partial<Record<TaskState, [tone: string, mark: string]>> = {
  failed: ['danger', '×'], waiting_login: ['warning', '!'], retry_wait: ['warning', '!'],
};

function TaskList({
  tasks, completed, loading, connectionError = null, onReconnect, onAction, onOpen, onResumeLogin, onClear,
}: {
  tasks: TaskRecord[];
  completed: boolean;
  loading: boolean;
  connectionError?: string | null;
  onReconnect?: () => void;
  onAction: (taskId: string, action: TaskAction) => Promise<void>;
  onOpen: (taskId: string, reveal: boolean) => Promise<void>;
  onResumeLogin: () => Promise<void>;
  onClear: (scope: ClearScope) => Promise<void>;
}) {
  const [selectedFilter, setFilter] = useState<Filter>('all');
  const [pending, setPending] = useState<ReadonlySet<string>>(() => new Set());
  const busy = useRef(new Set<string>());

  // ---- 分组：已完成按完成时间倒序，队列保持后端调度顺序 ----
  const groupTasks = useMemo(() => completed
    ? tasks.filter((task) => task.state === 'completed').sort((a, b) => b.updated_at - a.updated_at)
    : tasks.filter((task) => task.state !== 'completed'), [tasks, completed]);
  // 队列清空后筛选失去意义，回到全部，空态不再误报“无符合筛选”。
  const filter = groupTasks.length ? selectedFilter : 'all';
  const counts = useMemo(() => ({
    running: groupTasks.filter(matchesFilter.running).length,
    attention: groupTasks.filter(matchesFilter.attention).length,
  }), [groupTasks]);
  const visibleTasks = useMemo(() => groupTasks.filter(matchesFilter[filter]), [groupTasks, filter]);
  const waitingLogin = groupTasks.some((task) => task.state === 'waiting_login');
  const clearable = completed ? groupTasks.length > 0 : groupTasks.some((task) => stoppedStates.includes(task.state));
  const clearLosesProgress = !completed && groupTasks.some((task) => task.state === 'paused' || task.state === 'failed');

  // ---- 同一对象的操作串行；忙碌集合放在 ref，回调引用保持稳定 ----
  const run = useCallback(async (id: string, operation: () => Promise<void>) => {
    if (busy.current.has(id)) return;
    busy.current.add(id);
    setPending(new Set(busy.current));
    try { await operation(); } finally {
      busy.current.delete(id);
      setPending(new Set(busy.current));
    }
  }, []);
  const handleAction = useCallback<ActionHandler>(
    (taskId, action) => void run(taskId, () => onAction(taskId, action)), [run, onAction]);
  const handleOpen = useCallback<OpenHandler>(
    (taskId, reveal) => void run(taskId, () => onOpen(taskId, reveal)), [run, onOpen]);

  const clearing = pending.has('clear');
  const filters = (Object.keys(FILTER_LABELS) as Filter[]).map((value) => ({
    value, label: FILTER_LABELS[value], count: value === 'all' ? 0 : counts[value],
  }));
  const retry = onReconnect && <button type="button" className="button secondary" onClick={onReconnect}>重试</button>;

  return (
    <section className="queue" aria-label={completed ? '已完成任务' : '下载队列'}>
      <div className="queue-header">
        <div className="queue-heading">
          <h2>{completed ? '下载记录' : '下载队列'}</h2>
          {groupTasks.length > 0 && <span>{groupTasks.length}</span>}
        </div>
        <div className="queue-tools">
          {waitingLogin && <button type="button" className="button secondary" disabled={pending.has('login')}
            onClick={() => void run('login', onResumeLogin)}>已登录，继续</button>}
          {!completed && groupTasks.length > 0 &&
            <Segmented label="任务筛选" options={filters} value={filter} onChange={setFilter} />}
          {clearable && <ConfirmButton className="button danger" disabled={clearing}
            label={completed ? '清空记录' : '清除已停止'} confirm={clearLosesProgress}
            title={clearLosesProgress ? '移除停止项并丢弃续传进度，已完成文件保留' : '移除列表记录，保留已下载文件'}
            onConfirm={() => void run('clear', () => onClear(completed ? 'completed' : 'stopped'))} />}
        </div>
      </div>
      {/* 已有快照时连接中断：保留列表，在列表前就地提示 */}
      {connectionError && !loading && groupTasks.length > 0 && <Notice>
        无法连接下载引擎。{connectionError}
        <div className="note-action">{retry}</div>
      </Notice>}
      <div className="card queue-list">
        {loading ? <QueueSkeleton />
          : visibleTasks.length > 0 ? visibleTasks.map((task) => <TaskRow key={task.id} task={task}
            pending={clearing || pending.has(task.id)} onAction={handleAction} onOpen={handleOpen} />)
            : connectionError ? <StateView tone="error" icon={<CircleX aria-hidden="true" />}
              title={completed ? '无法读取下载记录' : '无法读取下载队列'} body={connectionError} action={retry} />
              : filter !== 'all' ? <StateView icon={<ListFilter aria-hidden="true" />}
                title="暂无符合筛选的任务" body={`当前筛选为“${FILTER_LABELS[filter]}”。`}
                action={<button type="button" className="button secondary" onClick={() => setFilter('all')}>显示全部任务</button>} />
                : completed ? <StateView icon={<CheckCheck aria-hidden="true" />} title="暂无已完成下载"
                  body="下载完成后，可在这里打开媒体或在 Finder 中查看文件。" />
                  : <StateView icon={<Download aria-hidden="true" />} title="暂无下载任务"
                    body="在上方粘贴链接，解析后选择要下载的内容。" />}
      </div>
    </section>
  );
}

export default memo(TaskList);

// ---- 加载骨架：保留真实行高、图标槽、两行文字与尾部状态 ----
function QueueSkeleton() {
  return <div className="queue-loading" aria-busy="true">
    {[0, 1, 2].map((index) => <div key={index} className="list-row queue-skeleton" aria-hidden="true">
      <span className="skeleton" />
      <span className="skeleton-copy"><span className="skeleton" /><span className="skeleton" /></span>
      <span className="skeleton" />
    </div>)}
    <p className="loading-caption" role="status">正在读取下载队列…</p>
  </div>;
}

// ---- 单个任务行：图标、标题与元信息、状态徽章与操作，活跃时展开进度 ----
export const TaskRow = memo(function TaskRow({ task, pending, onAction, onOpen }: {
  task: TaskRecord;
  pending: boolean;
  onAction: ActionHandler;
  onOpen: OpenHandler;
}) {
  const { id, state, item, output } = task;
  const complete = state === 'completed';
  const canOpen = complete && item.kind !== 'file';
  const active = runningStates.includes(state);
  const [, Icon] = mediaKind(output.mode === 'original' ? item.kind : output.mode);
  const OpenIcon = output.mode === 'original' ? ExternalLink : Play;
  const progress = task.progress === null || !Number.isFinite(task.progress)
    ? null : Math.max(0, Math.min(1, task.progress));
  const showProgress = active || state === 'paused';
  const downloading = state === 'downloading';
  const speed = downloading && task.speed_bytes_per_sec !== null && task.speed_bytes_per_sec > 0
    ? `${bytes(task.speed_bytes_per_sec)}/s` : null;
  const eta = downloading && task.eta_seconds !== null ? `剩余 ${duration(task.eta_seconds)}` : null;
  const retryTime = state === 'retry_wait' && task.next_retry_at
    ? new Date(task.next_retry_at).toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' }) : null;
  const bitrate = output.mode === 'audio' && output.audio_quality && output.audio_quality !== 'original'
    ? `${output.audio_quality} kbps` : null;
  // 已取消的任务没有续传材料，移除不再需要确认。
  const removeLosesProgress = !complete && state !== 'cancelled';
  const removeLabel = complete || stoppedStates.includes(state) ? '移除' : '取消';
  const transferred = task.downloaded_bytes > 0 ? bytes(task.downloaded_bytes) : active ? '准备中' : '尚未传输';
  const [tone, mark] = BADGES[state] ?? ['', ''];
  const meta = [platformLabel(item.platform), isPublicPreview(item) ? `${mediaKind(item.kind)[0]}公开预览` : outputLabel(output, item.kind), bitrate, retryTime && `${retryTime} 重试`]
    .filter(Boolean).join(' · ');

  return <article className="task-row" aria-label={`${item.title}，${stateLabels[state]}`}
    onDoubleClick={canOpen ? (event: MouseEvent) => {
      // 双击成品行打开文件；落在按钮上的双击属于按钮自身。
      if (!(event.target as HTMLElement).closest('button')) onOpen(id, false);
    } : undefined}>
    <div className="task-main">
      <Icon className="row-icon" strokeWidth={1.5} aria-hidden="true" />
      <div className="row-copy">
        <h3 className="row-title" title={task.final_path || item.title}>{item.title}</h3>
        <span className="row-subtitle">{meta}</span>
      </div>
      <div className="task-trail">
        {complete
          ? <span className="task-facts">{bytes(task.downloaded_bytes)}{dateTime(task.updated_at) && ` · ${dateTime(task.updated_at)}`}</span>
          : <span className={`badge ${tone}`.trim()} title={task.resume_note || undefined}>{mark && `${mark} `}{stateLabels[state]}</span>}
        <div className="task-actions">
          {pending ? <span className="icon-button" role="status" aria-label="正在处理">
            <LoaderCircle size={14} className="spinner" /></span> : <>
            {pauseStates.includes(state) && <IconAction label="暂停" title={item.title} onClick={() => onAction(id, 'pause')}><Pause size={14} /></IconAction>}
            {state === 'paused' && <IconAction label="继续" title={item.title} onClick={() => onAction(id, 'resume')}><Play size={14} /></IconAction>}
            {(state === 'failed' || state === 'cancelled') && <IconAction label="重试" title={item.title} onClick={() => onAction(id, 'retry')}><RotateCcw size={14} /></IconAction>}
            {complete && <>
              {canOpen && <IconAction label="打开文件" name={`打开 ${item.title}`} onClick={() => onOpen(id, false)}><OpenIcon size={14} /></IconAction>}
              <IconAction label="在 Finder 中显示" name={`显示 ${item.title}所在目录`} onClick={() => onOpen(id, true)}><FolderOpen size={14} /></IconAction>
            </>}
            <ConfirmButton className="icon-button danger" label={removeLabel} name={`${removeLabel} ${item.title}`}
              confirm={removeLosesProgress} icon={removeLabel === '取消' ? <X size={14} /> : <Trash2 size={14} />}
              title={complete ? '移除记录，保留文件' : undefined} onConfirm={() => onAction(id, 'remove')} />
          </>}
        </div>
      </div>
    </div>
    {(showProgress || (task.error && !complete)) && <div className="task-details">
      {showProgress && <>
        <div className={`progress${state === 'paused' ? ' paused' : ''}${progress === null && active ? ' indeterminate' : ''}`}
          role="progressbar" aria-label={`${item.title}下载进度`} aria-valuemin={0} aria-valuemax={100}
          aria-valuenow={progress === null ? undefined : Math.round(progress * 100)}>
          <div className="progress-fill" style={progress === null ? (active ? undefined : { width: 0 }) : { width: `${progress * 100}%` }} />
        </div>
        <div className="task-transfer">
          <span>{transferred}{task.total_bytes !== null ? ` / ${bytes(task.total_bytes)}` : ''}{speed ? ` · ${speed}` : ''}</span>
          <span>{progress === null ? '总大小未知' : `${Math.round(progress * 100)}%`}{eta ? ` · ${eta}` : ''}</span>
        </div>
      </>}
      {task.error && !complete && <p className="task-error">{task.error.message}</p>}
    </div>}
  </article>;
});

function IconAction({ label, title, name, onClick, children }: {
  label: string; title?: string; name?: string; onClick: () => void; children: ReactNode;
}) {
  return <button type="button" className="icon-button" title={label}
    aria-label={name ?? `${label} ${title}`} onClick={onClick}>{children}</button>;
}
