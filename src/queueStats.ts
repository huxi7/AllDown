/**
 * [INPUT]: 依赖 contracts 的 TaskRecord、TaskState；依赖 estimates 的 estimateTransfer。
 * [OUTPUT]: 导出 summarizeQueue，汇总待传输流量、未知项数与按当前速度的完成时间。
 * [POS]: 下载页概览格的纯规则。只统计无需用户操作即会继续的任务，未知大小单独计数，不折算为零。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import type { TaskRecord, TaskState } from './contracts';
import { estimateTransfer } from './estimates';

// 暂停、等待登录与失败需要用户操作，不计入预计完成。导出阶段已无传输。
const SCHEDULED: TaskState[] = ['queued', 'resolving', 'downloading', 'retry_wait'];

export interface QueueSummary {
  remaining: number | null;   // 已知大小任务的剩余来源流量
  unknown: number;            // 大小未知、未计入 remaining 的任务数
  eta: number | null;         // remaining ÷ 当前吞吐，秒
}

export function summarizeQueue(tasks: TaskRecord[], throughput: number): QueueSummary {
  let remaining = 0;
  let known = 0;
  let unknown = 0;
  for (const task of tasks) {
    if (!SCHEDULED.includes(task.state)) continue;
    // 引擎报告的总量是来源轨道；尚未开始的任务按解析时的来源格式预估。
    const total = task.total_bytes ?? estimateTransfer(task.item, task.output);
    if (total === null) { unknown += 1; continue; }
    remaining += Math.max(0, total - task.downloaded_bytes);
    known += 1;
  }
  const eta = known > 0 && remaining > 0 && throughput > 0 ? remaining / throughput : null;
  return { remaining: known > 0 ? remaining : null, unknown, eta };
}
