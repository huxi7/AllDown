// [INPUT]: 依赖 Node 测试运行器与媒体脚本，提供播放器和登录页夹具。
// [OUTPUT]: 验证权限分类、音频源优先与已知地址避免重复播放。
// [POS]: 媒体发现回归测试，不替代真实平台兼容验收。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";

const script = await readFile(new URL("./media.js", import.meta.url), "utf8");
const origin = "https://app1.h5.xet.pomoho.com";

function run({ text = "可播放课程", source = "", duration = NaN, keys = null, login = false, live = "", pendingPlay = false,
  state = {}, banner = "", detail = null, detailStatus = 200, calls = [], playerCalls = [], sourceOnPlay = "", components = [], noDomPlayer = false } = {}) {
  const notices = banner ? [{ textContent: banner, getClientRects: () => [{}] }] : [];
  const player = {
    currentSrc: source, src: source, duration, mediaKeys: keys,
    querySelectorAll: () => [], play: () => {
      playerCalls.push("play");
      if (sourceOnPlay) player.currentSrc = sourceOnPlay;
      return pendingPlay ? new Promise(() => {}) : Promise.resolve();
    }, pause() {},
    closest: () => ({ querySelectorAll: () => notices }),
  };
  const document = {
    title: "样本", body: { innerText: text }, cookie: "",
    querySelectorAll: (selector) => selector === "video, audio" && !noDomPlayer ? [player] : [],
    querySelector: (selector) => {
      if (selector === "video, audio") return noDomPlayer ? null : player;
      if (selector.includes("live-status")) return { textContent: live };
      if (selector === "#app") return { __vue__: { $data: { preview: "https://media.example/advert.m3u8" }, $store: { state }, $children: components } };
      return null;
    },
  };
  const pathname = login ? "/p/login/auth" : detail ? "/p/course/video/v_abc" : "/p/course/audio/a_abc";
  return vm.runInNewContext(script, {
    document, location: { origin, hostname: "app1.h5.xet.pomoho.com", pathname, href: origin + pathname },
    window: {}, performance: { getEntriesByType: () => [] }, URL, URLSearchParams, AbortSignal,
    fetch: async (url) => {
      calls.push(url);
      if (url.includes("detail_info") && detailStatus !== 200) {
        return { status: detailStatus, json: async () => { throw new SyntaxError("HTML 正文"); } };
      }
      return { status: 200, json: async () => url.includes("detail_info") ? detail : { code: 0, data: { url: "https://media.example/full.m3u8" } } };
    },
    setTimeout: (callback) => callback(),
  });
}

test("当前音轨优先于页面预告视频", async () => {
  const result = await run({ source: "https://media.example/audio.m4a", duration: 30 });
  assert.equal(result.url, "https://media.example/audio.m4a");
  assert.equal(result.duration, 30);
});

test("登录失效、直播与受保护播放器具有独立错误", async () => {
  assert.equal((await run({ login: true })).error, "LOGIN_REQUIRED");
  assert.equal((await run({ duration: Infinity, live: "正在直播" })).error, "LIVE_UNSUPPORTED");
  assert.equal((await run({ keys: {} })).error, "PROTECTED_MEDIA");
});

test("有限时长回放不被聊天中的直播字样误判", async () => {
  const result = await run({ text: "评论 正在直播", live: "直播中", source: "https://media.example/replay.m3u8", duration: 600 });
  assert.equal(result.url, "https://media.example/replay.m3u8");
});

test("无权限页面不会下载预告素材，未知结构单独报告", async () => {
  assert.equal((await run({ banner: "购买后观看" })).error, "ACCESS_DENIED");
  assert.equal((await run()).error, "MEDIA_NOT_FOUND");
});

test("播放器缓冲中的 play Promise 不阻塞媒体发现", { timeout: 1000 }, async () => {
  const result = await run({ sourceOnPlay: "https://media.example/audio.m4a", duration: 30, pendingPlay: true });
  assert.equal(result.url, "https://media.example/audio.m4a");
});

test("已获授权地址或播放器地址不再启动重复缓冲", async () => {
  const playerCalls = [];
  assert.equal((await run({ source: "https://media.example/audio.m4a", duration: 30, playerCalls })).url,
    "https://media.example/audio.m4a");
  assert.equal((await run({ duration: 300, playerCalls,
    detail: { code: 0, data: { permission: 1, video_info: { play_sign: "fixture" } } } })).url,
    "https://media.example/full.m3u8");
  assert.deepEqual(playerCalls, []);
});

test("已有试看URL仍由当前播放状态拦截", async () => {
  const result = await run({ source: "https://media.example/trial.mp4", duration: 30, state: { videoIsTry: true } });
  assert.equal(result.error, "TRIAL_ONLY");
  assert.equal(result.url, undefined);
});

test("detail API明确要求购买且提供试看时阻止完整播放接口调用", async () => {
  const calls = [];
  const result = await run({ source: "https://media.example/trial.mp4", duration: 30, calls,
    detail: { code: 0, data: { permission: { has_permission: 0, need_purchase: 1 }, video_info: { play_sign: "fixture", is_try: 1, try_length: 30 } } } });
  assert.equal(result.error, "TRIAL_ONLY");
  assert.equal(calls.length, 1);
});

test("已获完整权限时允许试看配置和购买文案存在", async () => {
  const result = await run({ text: "购买后可观看；你已购买本课", duration: 300,
    state: { permission: { has_permission: true }, videoIsTry: false },
    detail: { code: 0, data: { permission: { has_permission: 1 }, video_info: { play_sign: "fixture", is_try: 1, try_length: 30 } } } });
  assert.equal(result.url, "https://media.example/full.m3u8");
});

test("真实回放页的空课程权限壳不否定单课访问", async () => {
  const result = await run({ source: "https://media.example/full.m3u8", duration: 600,
    state: { RoomModule: { eCourseData: { course_id: "", is_permission: 0, is_try: 0 } } } });
  assert.equal(result.url, "https://media.example/full.m3u8");
});

test("正文提及购买不影响整课媒体，播放器试看提示独立生效", async () => {
  const source = "https://media.example/full.m3u8";
  assert.equal((await run({ source, duration: 600, text: "讨论购买后的学习方法" })).url, source);
  assert.equal((await run({ source, duration: 30, banner: "试看中，购买完整课程" })).error, "TRIAL_ONLY");
});

test("纯音频使用AudioContent签名源且不依赖audio DOM", async () => {
  const result = await run({ noDomPlayer: true, state: { permission: { permission_buy: 0, permission_visit: 0 } }, components: [
    { $options: { name: "AudioContent" }, $data: { audioBaseInfo: { audio_url: "https://media.example/unsigned.mp3", sign_url: "https://media.example/signed.mp3" } } },
    { $options: { name: "AudioPlayer" }, $data: { audioSrc: "", isShowPartTryTips: true } },
    { $options: { name: "CourseMainContent" }, $data: { isTryResource: false } },
  ] });
  assert.equal(result.url, "https://media.example/signed.mp3");
});

test("纯音频当前资源试看状态阻止签名试听源成为整课", async () => {
  const result = await run({ noDomPlayer: true, components: [
    { $options: { name: "AudioContent" }, $data: { audioBaseInfo: { sign_url: "https://media.example/trial.mp3" } } },
    { $options: { name: "CourseMainContent" }, $data: { isTryResource: true } },
  ] });
  assert.equal(result.error, "TRIAL_ONLY");
});

test("detail 接口返回非 JSON 的 401 或 403 时保留登录与权限分类", async () => {
  const detail = { code: 0, data: {} };
  assert.equal((await run({ duration: 300, detail, detailStatus: 401 })).error, "LOGIN_REQUIRED");
  assert.equal((await run({ duration: 300, detail, detailStatus: 403 })).error, "ACCESS_DENIED");
});
