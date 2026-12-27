/**
 * [INPUT]: 依赖 ResolvedItem 的来源与类型、lucide-react 的媒体图标。
 * [OUTPUT]: 提供目录导航、图文展开合并、公开预览、原件判定与媒体标识。
 * [POS]: 导入预估按 Rust 的逐项输出策略区分原件与可转换媒体。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import { File, FileAudio, FileImage, FileText, FileVideo, FolderOpen, Images, type LucideIcon } from 'lucide-react';
import type { CatalogResult, ResolvedItem } from './contracts';

const mediaKinds = new Map<string, [string, LucideIcon]>([
  ['image', ['图片', FileImage]], ['text', ['正文', FileText]],
  ['animation', ['动图', Images]], ['file', ['文件', File]],
  ['audio', ['音频', FileAudio]], ['video', ['视频', FileVideo]],
  ['collection', ['作品', FolderOpen]],
  ['post', ['图文作品', Images]],
]);

export function mediaKind(kind: string): [string, LucideIcon] {
  return mediaKinds.get(kind) ?? ['媒体', File];
}

export function isNavigation(item: ResolvedItem): boolean {
  return item.kind === 'collection' || item.kind === 'post';
}

// 只请求尚未解析的帖子。直接可下载的选择沿用已有身份和临时原件。
export function expandedCatalog(result: CatalogResult, retained: ResolvedItem[]): CatalogResult {
  if (!retained.length) return result;
  const identity = (item: ResolvedItem) => JSON.stringify([item.platform, item.shop_id, item.resource_id]);
  const known = new Set(retained.map(identity));
  const fresh = result.items.filter((item) => isNavigation(item) || !known.has(identity(item)));
  const items = [...retained, ...fresh].map((item, index) => ({ ...item, position: index + 1 }));
  return { ...result, title: '所选作品', items };
}

export function selectable(item: ResolvedItem): boolean {
  return item.available && !isNavigation(item);
}

export function isPublicPreview(item: ResolvedItem): boolean {
  return item.platform === 'telegram' && item.resource_id.startsWith('web-');
}

export function isOriginal(item: ResolvedItem): boolean {
  return item.platform === 'telegram' || ['image', 'text', 'animation'].includes(item.kind);
}
