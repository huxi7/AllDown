/**
 * [INPUT]: 依赖 media 原件判定、资源时长、来源码率与输出选择。
 * [OUTPUT]: 提供成品大小、选中项汇总、单项下载流量及有依据的传输时长预估。
 * [POS]: 导入预估与队列概览共用的纯规则。区分成品大小与下载流量。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { isOriginal } from './media';
import type { OutputSpec, ResolvedItem } from './contracts';

type Selection = Pick<OutputSpec, 'mode' | 'quality' | 'audio_format' | 'audio_quality'>;
export interface SizeEstimate { size: number | null; assumed: boolean }
const FALLBACK_AUDIO_KBPS = 128;
const CONTAINER_OVERHEAD = 1.01;

function positive(value: number | undefined | null): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0;
}

export function estimateSize(item: ResolvedItem, output: Selection): SizeEstimate {
  if (isOriginal(item) || (output.mode === 'video' && item.kind === 'audio')) {
    return { size: positive(item.estimated_size_bytes) ? item.estimated_size_bytes : null, assumed: false };
  }
  if (output.mode === 'video') {
    const size = item.video_sizes?.[output.quality] ??
      (output.quality === 'best' ? item.estimated_size_bytes : null);
    return { size: positive(size) ? size : null, assumed: false };
  }
  const numeric = output.audio_format !== 'original' && output.audio_quality !== 'original';
  const bitrate = numeric ? Number(output.audio_quality) : item.audio_bitrate_kbps;
  if (!numeric && item.kind === 'audio' && positive(item.estimated_size_bytes)) {
    return { size: item.estimated_size_bytes, assumed: false };
  }
  if (!positive(item.duration_seconds)) return { size: null, assumed: false };
  const knownBitrate = positive(bitrate);
  return {
    size: item.duration_seconds * (knownBitrate ? bitrate : FALLBACK_AUDIO_KBPS) * 1000 / 8 * CONTAINER_OVERHEAD,
    assumed: !knownBitrate,
  };
}

export function estimateTotal(items: ResolvedItem[], output: Selection) {
  const estimates = items.map((item) => estimateSize(item, output));
  const known = estimates.filter((estimate) => estimate.size !== null);
  return {
    size: known.length ? known.reduce((sum, estimate) => sum + estimate.size!, 0) : null,
    unknown: estimates.length - known.length,
    assumed: estimates.some((estimate) => estimate.assumed),
  };
}

// ---- 单项下载流量：视频取来源格式；音频取来源音轨 ----
// 小鹅通视频抽取音频仍须下载视频流。成品码率不能推算流量。
export function estimateTransfer(item: ResolvedItem, output: Selection): number | null {
  const size = isOriginal(item) || output.mode === 'video'
    ? estimateSize(item, output).size
    : item.kind === 'audio' ? item.estimated_size_bytes
      : positive(item.audio_bitrate_kbps) && positive(item.duration_seconds) && item.platform !== 'xiaoe'
        ? item.audio_bitrate_kbps * 1000 / 8 * item.duration_seconds : null;
  return positive(size) ? size : null;
}

export function estimateDownloadSeconds(items: ResolvedItem[], output: Selection, speed: number): number | null {
  if (!positive(speed) || items.length === 0) return null;
  let transfer = 0;
  for (const item of items) {
    const size = estimateTransfer(item, output);
    if (size === null) return null;
    transfer += size;
  }
  return transfer / speed;
}
