/**
 * [INPUT]: 依赖 contracts 与 media 的媒体标识。
 * [OUTPUT]: 提供任务状态与操作分组、大小、耗时、重试时刻、路径和媒体名称。
 * [POS]: 前端唯一展示格式来源。未知值保留未知含义，组件不自行拼接单位。
 *        *Parts 返回数值与单位，概览格据此排出大号数字与小号单位。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { mediaKind } from './media';
import type { OutputSpec, TaskState } from './contracts';

export const stateLabels: Record<TaskState, string> = {
  queued: '等待下载',
  resolving: '解析媒体',
  downloading: '正在下载',
  processing: '正在导出',
  paused: '已暂停',
  waiting_login: '等待登录',
  retry_wait: '等待重试',
  completed: '已完成',
  failed: '下载失败',
  cancelled: '已取消',
};

export const runningStates: TaskState[] = ['resolving', 'downloading', 'processing'];
export const pauseStates: TaskState[] = [
  'queued',
  'resolving',
  'downloading',
  'processing',
  'retry_wait',
];
export const stoppedStates: TaskState[] = ['paused', 'failed', 'cancelled'];

type Part = [value: string, unit: string];

// ---- 十进制大小，与 Finder 一致 ----
export function bytesParts(value: number | null): Part | null {
  if (value === null || !Number.isFinite(value)) return null;
  if (value < 1000) return [String(Math.round(value)), 'B'];
  if (value < 1000 ** 2) return [(value / 1000).toFixed(1), 'KB'];
  if (value < 1000 ** 3) return [(value / 1000 ** 2).toFixed(1), 'MB'];
  return [(value / 1000 ** 3).toFixed(2), 'GB'];
}

export function bytes(value: number | null): string {
  return bytesParts(value)?.join(' ') ?? '大小未知';
}

// ---- 任务耗时用中文单位，媒体时长另用 clock ----
export function durationParts(seconds: number | null): Part[] {
  if (seconds === null || !Number.isFinite(seconds)) return [];
  const rounded = Math.max(0, Math.round(seconds));
  if (rounded < 60) return [[String(rounded), '秒']];
  if (rounded < 3600) return [[String(Math.floor(rounded / 60)), '分'], [String(rounded % 60), '秒']];
  return [[String(Math.floor(rounded / 3600)), '小时'], [String(Math.floor((rounded % 3600) / 60)), '分']];
}

export function duration(seconds: number | null): string {
  return durationParts(seconds).map((part) => part.join(' ')).join(' ');
}

export function platformLabel(platform: string): string {
  if (platform === 'image') return '图片直链';
  if (/xiaoe|小鹅通/i.test(platform)) return '小鹅通';
  if (/youtube/i.test(platform)) return 'YouTube';
  if (/bilibili/i.test(platform)) return '哔哩哔哩';
  if (/douyin/i.test(platform)) return '抖音';
  if (/kuaishou/i.test(platform)) return '快手';
  if (/xiaohongshu|^xhs/i.test(platform)) return '小红书';
  if (/weixin/i.test(platform)) return '微信视频号';
  if (/weibo/i.test(platform)) return '微博';
  if (/twitter|^x$/i.test(platform)) return 'X';
  if (/tiktok/i.test(platform)) return 'TikTok';
  if (/instagram/i.test(platform)) return 'Instagram';
  if (/pixiv/i.test(platform)) return 'Pixiv';
  if (/telegram/i.test(platform)) return 'Telegram';
  if (/generic/i.test(platform)) return '通用媒体';
  return platform;
}

// ---- 媒体时长用时钟格式，任务耗时用中文单位 ----
export function clock(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) return '';
  const total = Math.round(seconds);
  const pad = (value: number) => String(value).padStart(2, '0');
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  return hours ? `${hours}:${pad(minutes)}:${pad(total % 60)}` : `${minutes}:${pad(total % 60)}`;
}

export function retryTime(milliseconds: number): string {
  return new Date(milliseconds).toLocaleTimeString('zh-CN', {
    hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false,
  });
}

export function dateTime(milliseconds: number): string {
  if (!Number.isFinite(milliseconds) || milliseconds <= 0) return '';
  return new Date(milliseconds).toLocaleString('zh-CN', {
    month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}

// ---- 用户目录缩写为 ~，与 Finder 路径栏一致；完整路径交给 title ----
export function displayPath(path: string): string {
  return path.replace(/^\/Users\/[^/]+(?=\/|$)/, '~');
}

export function outputLabel(output: Pick<OutputSpec, 'mode' | 'audio_format' | 'quality'>, kind: string): string {
  if (output.mode === 'original') return kind === 'text' ? '正文 TXT' : `${mediaKind(kind)[0]}原件`;
  if (output.mode === 'video') return output.quality === 'best' ? '视频' : `视频 ${output.quality}p`;
  return output.audio_format === 'original' ? '原声' : output.audio_format.toUpperCase();
}
