// [INPUT]: 依赖 Node 测试运行器与目录脚本，提供 Vue 页面契约夹具。
// [OUTPUT]: 验证新版资源类型、章节总数、顶层渲染核对、滚动跳过与单课父课程行为。
// [POS]: 小鹅通目录回归测试，补足 Rust 无法执行的页面分支。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";

const script = await readFile(new URL("./catalog.js", import.meta.url), "utf8");
const origin = "https://app1.h5.xet.pomoho.com";

function page({ items = [], expected = items.length, pagination = "no-more", single = false, mediaDuration = NaN, collapsedWithoutAria = false, singleAudioDuration = null,
  topLevel = 1, scrolls = [] } = {}) {
  const chapter = {
    chapterItem: { chapter_title: "章节", section_num: expected },
    chapterChildren: items,
    $data: { chapterChildren: items },
  };
  const header = { getAttribute: () => null, click: () => {
    chapter.chapterChildren = items;
    chapter.$data.chapterChildren = items;
    chapter.isShowSecitonsList = true;
  } };
  if (collapsedWithoutAria) {
    chapter.chapterChildren = [];
    chapter.$data.chapterChildren = [];
    chapter.isShowSecitonsList = false;
  }
  const singleChildren = [];
  if (singleAudioDuration) singleChildren.push({ $options: { name: "AudioContent" }, $data: { audioBaseInfo: { audio_length: singleAudioDuration } } });
  const root = {
    $store: { state: { coreInfo: single ? {} : { resource_id: "course_abc", resource_type: 50 },
      RoomModule: single ? { productInfo: { product_list: [{ title: "父课程", url: `${origin}/p/course/ecourse/course_abc` }] } } : undefined } },
    $data: { courseCatalogList: single ? [] : Array.from({ length: topLevel }, () => ({})), catalogListTotal: single ? 1 : topLevel,
      nextPageLoadStatus: pagination, lastPageLoadStatus: "no-more" },
    $children: single ? singleChildren : [chapter],
  };
  const chapterElement = { __vue__: chapter, querySelector: (selector) => collapsedWithoutAria && selector === '.chapter_info, [role="button"]' ? header : null,
    querySelectorAll: () => [], scrollIntoView: () => {} };
  const document = {
    title: "测试课程", body: { innerText: "已登录的测试课程", scrollHeight: 100 },
    querySelector: () => null,
    querySelectorAll: (selector) => {
      if (selector === "video, audio") return [{ duration: mediaDuration }];
      if (selector.includes("#root")) return [{ __vue__: root }];
      if (selector === ".chapter_box") return single ? [] : [chapterElement];
      return [];
    },
  };
  let pathname = "/p/course/ecourse/course_abc";
  if (single) pathname = "/v4/course/alive/l_abc";
  if (singleAudioDuration) pathname = "/p/course/audio/a_abc";
  return vm.runInNewContext(script, { document, location: { origin, hostname: "app1.h5.xet.pomoho.com", pathname, href: origin + pathname }, window: { scrollTo() { scrolls.push("window"); } }, URL, setTimeout: (callback) => callback() });
}

test("新版 resource_type 由稳定资源身份纠正，目录总数可核对", async () => {
  const result = await page({ items: [
    { resource_id: "v_abc", resource_type: 3, title: "视频", url: "/p/course/video/v_abc" },
    { resource_id: "a_abc", resource_type: 2, title: "音频", url: "/p/course/audio/a_abc" },
    { resource_id: "l_abc", resource_type: 4, title: "回放", url: "/v4/course/alive/l_abc" },
  ] });
  assert.deepEqual(Array.from(result.items, (item) => item.resource_type), [4, 3, 2]);
  assert.equal(result.completeness, "complete");
});

test("章节缺项或顶层仍有分页时不宣称目录完整", async () => {
  const items = [{ resource_id: "v_abc", resource_type: 3, url: "/p/course/video/v_abc" }];
  assert.equal((await page({ items, expected: 2 })).completeness, "partial");
  assert.equal((await page({ items, pagination: "more" })).completeness, "unknown");
});

test("单课保留单项结果并显式提供父课程链接", async () => {
  const result = await page({ single: true, mediaDuration: 6135.183 });
  assert.equal(result.items.length, 1);
  assert.equal(result.items[0].resource_id, "l_abc");
  assert.equal(result.parent.url, `${origin}/p/course/ecourse/course_abc`);
  assert.equal(result.completeness, "partial");
  assert.equal(result.items[0].duration_seconds, 6135.183);
});

test("章节时长保留来源数值，未知与无限时长保持为空", async () => {
  const result = await page({ items: [{ resource_id: "v_abc", resource_type: 3, video_length: 2607, url: "/p/course/video/v_abc" }] });
  assert.equal(result.items[0].duration_seconds, 2607);
  assert.equal((await page({ single: true, mediaDuration: Infinity })).items[0].duration_seconds, null);
});

test("折叠章节缺少aria-expanded属性时仍按Vue状态展开", async () => {
  const result = await page({ collapsedWithoutAria: true, items: [{ resource_id: "v_abc", resource_type: 3, video_length: 2607, url: "/p/course/video/v_abc" }] });
  assert.equal(result.items.length, 1);
  assert.equal(result.completeness, "complete");
});

test("无audio DOM的单课保留AudioContent声明时长", async () => {
  const result = await page({ single: true, singleAudioDuration: 6163 });
  assert.equal(result.items[0].duration_seconds, 6163);
  assert.equal(result.items[0].resource_type, 3);
});

test("顶层分页已到底且章节均已渲染时跳过滚动观察", async () => {
  const items = [{ resource_id: "v_abc", resource_type: 3, url: "/p/course/video/v_abc" }];
  const loaded = [];
  assert.equal((await page({ items, scrolls: loaded })).completeness, "complete");
  assert.equal(loaded.length, 0);
  const paging = [];
  await page({ items, pagination: "more", scrolls: paging });
  assert.ok(paging.length >= 3);
});

test("顶层条目多于已渲染章节时不宣称目录完整", async () => {
  const items = [{ resource_id: "v_abc", resource_type: 3, url: "/p/course/video/v_abc" }];
  const result = await page({ items, topLevel: 2 });
  assert.notEqual(result.completeness, "complete");
  assert.ok(result.reasons.length > 0);
});
