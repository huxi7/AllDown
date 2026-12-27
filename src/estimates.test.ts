/**
 * [INPUT]: 依赖预估纯规则与不完整来源字段。
 * [OUTPUT]: 验证原件字节、码率体积、部分汇总与传输边界。
 * [POS]: 防止下载前预估误导用户的回归测试。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { describe, expect, it } from 'vitest';
import type { ResolvedItem } from './contracts';
import { estimateDownloadSeconds, estimateSize, estimateTotal } from './estimates';

const item: ResolvedItem = {
  platform: 'xiaoe', shop_id: null, resource_id: 'lesson', title: '课程', chapter: null,
  position: 0, source_url: 'https://example.test/lesson', kind: 'video', available: true,
  unavailable_reason: null, duration_seconds: 3600,
};
const speech = { mode: 'audio' as const, quality: 'best', audio_format: 'mp3', audio_quality: '64' };

describe('下载前预估', () => {
  it('一小时64 kbps单声道约29 MB，改码率同步改变体积', () => {
    expect(estimateSize(item, speech)).toEqual({ size: 29_088_000, assumed: false });
    expect(estimateSize(item, { ...speech, audio_quality: '128' }).size).toBe(58_176_000);
    expect(estimateSize({ ...item, duration_seconds: 6135 }, { ...speech, audio_quality: '32' }).size).toBe(24_785_400);
  });
  it('原音轨使用来源码率，缺失时明确标为假设', () => {
    const original = { ...speech, audio_format: 'original', audio_quality: 'original' };
    expect(estimateSize(item, original).assumed).toBe(true);
    expect(estimateSize({ ...item, audio_bitrate_kbps: 192 }, original)).toEqual({ size: 87_264_000, assumed: false });
  });
  it('部分条目无时长时，不把已知体积伪装成整个课程体积', () => {
    expect(estimateTotal([item, { ...item, duration_seconds: null }], speech)).toEqual({ size: 29_088_000, unknown: 1, assumed: false });
    expect(estimateSize({ ...item, duration_seconds: Number.NaN }, speech).size).toBeNull();
  });
  it('视频选择分辨率对应的来源大小，未知低分辨率不冒用原画大小', () => {
    const video = { ...speech, mode: 'video' as const };
    expect(estimateSize({ ...item, video_sizes: { best: 1000, '720': 500 } }, { ...video, quality: '720' }).size).toBe(500);
    expect(estimateSize({ ...item, estimated_size_bytes: 1000 }, { ...video, quality: '720' }).size).toBeNull();
  });
  it('压缩后的MP3体积不能当作小鹅通视频流量推算耗时', () => {
    expect(estimateDownloadSeconds([item], speech, 1_000_000)).toBeNull();
    expect(estimateDownloadSeconds([{ ...item, kind: 'audio', estimated_size_bytes: 10_000_000 }], speech, 1_000_000)).toBe(10);
    expect(estimateDownloadSeconds([item], speech, 0)).toBeNull();
  });
});

it('混合选择保持图片和 Telegram 媒体的原始字节，画质和音质只影响可转换条目', () => {
  const photo = { ...item, kind: 'image', estimated_size_bytes: 12_000 };
  const telegram = { ...item, platform: 'telegram', estimated_size_bytes: 988_000 };
  const items = [photo, telegram];
  expect(estimateTotal(items, speech)).toEqual({ size: 1_000_000, assumed: false, unknown: 0 });
  expect(estimateDownloadSeconds(items, { ...speech, mode: 'video', quality: '480' }, 100_000)).toBe(10);
});
