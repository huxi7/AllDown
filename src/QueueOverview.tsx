/**
 * [INPUT]: 依赖 contracts 的 TaskRecord、SchedulerStatus；依赖 format 的 bytesParts、durationParts；
 *          依赖 queueStats 的 summarizeQueue。
 * [OUTPUT]: 导出 QueueOverview（memo），四格概览：下载速度、剩余流量、预计完成、同时下载。
 * [POS]: 下载页列表前的统计格。只呈现快照已有的事实；未知量显示占位并在注释行说明，不推测。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { Fragment, memo, useMemo } from 'react';
import type { SchedulerStatus, TaskRecord } from './contracts';
import { bytesParts, durationParts } from './format';
import { summarizeQueue } from './queueStats';

type Parts = [value: string, unit: string][];

function QueueOverview({ tasks, scheduler, autoConcurrency }: {
  tasks: TaskRecord[];
  scheduler: SchedulerStatus;
  autoConcurrency: boolean;
}) {
  const throughput = scheduler.throughput_bytes_per_sec;
  const summary = useMemo(() => summarizeQueue(tasks, throughput), [tasks, throughput]);
  const speed = throughput > 0 ? bytesParts(throughput) : null;
  const remaining = summary.remaining !== null ? bytesParts(summary.remaining) : null;
  const unknownNote = summary.unknown ? `${summary.unknown} 项大小未知` : null;

  return <section className="stats card queue-overview" aria-label="下载概览">
    <Metric label="下载速度" value={speed ? [[speed[0], `${speed[1]}/s`]] : null}
      note={scheduler.active_tasks ? '所有任务合计' : '暂无传输'} />
    <Metric label="剩余流量" value={remaining ? [remaining] : null} note={unknownNote ?? '来源文件大小'} />
    <Metric label="预计完成" value={summary.eta !== null ? durationParts(summary.eta) : null}
      note={unknownNote ? '不含大小未知项' : throughput > 0 ? '按当前速度' : '等待传输'} />
    <Metric label="同时下载" value={[[String(scheduler.active_tasks), `/ ${scheduler.target_concurrency}`]]}
      note={autoConcurrency ? '自动调节' : '固定上限'} />
  </section>;
}

export default memo(QueueOverview);

// ---- 概览格：大号数字配小号单位，未知值使用占位符 ----
function Metric({ label, value, note }: { label: string; value: Parts | null; note: string }) {
  return <div className="kpi">
    <b className={`kpi-value${value ? '' : ' empty'}`}>
      {value ? value.map(([number, unit], index) => <Fragment key={index}>
        {number}<span className="kpi-unit">{unit}</span>
      </Fragment>) : '—'}
    </b>
    <span className="kpi-label">{label}</span>
    <small className="kpi-note">{note}</small>
  </div>;
}
