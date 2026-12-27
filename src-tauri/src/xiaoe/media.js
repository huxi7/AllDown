/**
 * [INPUT]: 读取当前单课的媒体元素、Vue 状态与同店铺授权接口。
 * [OUTPUT]: 返回完整媒体的短期地址，独立报告试看与权限限制。
 * [POS]: 小鹅通单课解析脚本，结果仅供一次下载执行。先读状态码，再解析接口正文。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 *
 * Adapted from jackwener/OpenCLI clis/xiaoe/play-url.js, Apache-2.0.
 * Upstream commit 36bbbd7f60bd361a96e62e417a28ea09d6c2266b.
 * Modified by AllDown on 2026-11-06. Adds media checks, bounded
 * traversal, audio support and same-origin request boundaries.
 * License retained in third-party/licenses/OpenCLI-Apache-2.0.txt.
 */
(async () => {
  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const text = document.body?.innerText || "";
  if (/\/login(?:\/|\?|$)/.test(location.pathname)
      || (/密码登录|验证码登录/.test(text) && document.querySelector('input[type="password"],input[type="tel"]'))) {
    return { error: "LOGIN_REQUIRED" };
  }
  const players = [...document.querySelectorAll("video, audio")];
  // 自动播放不占用下载带宽；缺播放地址时再按需启动。
  for (const media of players) { media.muted = true; media.pause(); }
  if (players.some((media) => media.mediaKeys)) return { error: "PROTECTED_MEDIA" };
  if (/仅支持.{0,12}(学员|小鹅通).{0,5}App|增强防护|DRM保护/.test(text)) return { error: "PROTECTED_MEDIA" };
  const finiteDuration = players.some((media) => Number.isFinite(media.duration) && media.duration > 0);
  const liveStatus = document.querySelector('[class*="live-status"], [class*="live_state"]')?.textContent || "";
  if (!finiteDuration && (/直播中|正在直播/.test(liveStatus) || players.some((media) => media.duration === Infinity))) return { error: "LIVE_UNSUPPORTED" };
  const resourceId = location.pathname.match(/(?:\/)([val]_[a-zA-Z0-9]+)/)?.[1] || "";
  const productId = new URL(location.href).searchParams.get("product_id") || resourceId;
  const appId = location.hostname.match(/^(app[a-zA-Z0-9]+)\./)?.[1] || "";
  const origin = location.origin;
  const candidates = new Set();
  let detailData = null;
  const enabled = (value) => value === true || value === 1 || value === "1";
  const disabled = (value) => value === false || value === 0 || value === "0";

  function walkComponents(root, visit) {
    const seen = new Set();
    const walk = (component, depth) => {
      if (!component || depth > 10 || seen.has(component) || seen.size >= 1200) return;
      seen.add(component);
      visit(component);
      for (const child of component.$children || []) walk(child, depth + 1);
    };
    walk(root, 0);
  }

  // --- 当前课权限与当前播放状态，资源的试看配置不等同于正在试看 ---
  function accessError() {
    const root = document.querySelector("#app")?.__vue__ || document.querySelector("#root")?.__vue__;
    const state = root?.$store?.state || {};
    const video = detailData?.video_info || {};
    const permissionObjects = [state.permission, state.RoomModule?.availableInfo,
      detailData?.permission, detailData?.permission_info, detailData?.auth_info, detailData, video]
      .filter((value) => value && typeof value === "object");
    const permissionKeys = ["has_permission", "is_permission", "can_watch", "can_learn", "can_play", "is_can_play", "is_can_watch"];
    const fullAccess = enabled(detailData?.permission)
      || permissionObjects.some((value) => permissionKeys.some((key) => enabled(value[key])));
    const denied = disabled(detailData?.permission)
      || permissionObjects.some((value) => permissionKeys.some((key) => disabled(value[key]))
      || enabled(value.need_purchase) || enabled(value.need_buy));
    const playback = state.PlayerModule?.lookBackPlayData || {};
    let resourceTrial = false;
    walkComponents(root, (component) => {
      if (["CourseMainContent", "CourseCommonComponent"].includes(component.$options?.name)
          && enabled(component.$data?.isTryResource)) resourceTrial = true;
    });
    const activeTrial = resourceTrial || enabled(state.videoIsTry) || enabled(video.is_preview)
      || enabled(playback.is_try) || enabled(playback.is_preview)
      || (!fullAccess && (enabled(video.is_try) || enabled(detailData?.is_try)));
    const trialOffered = enabled(video.is_try) || enabled(detailData?.is_try)
      || Number(video.try_length || detailData?.try_length || 0) > 0;
    const playerContainers = [...document.querySelectorAll("video, audio")]
      .map((media) => media.closest?.('[class*="player"], [class*="video-container"], [class*="video_container"]'))
      .filter(Boolean);
    const banners = playerContainers.flatMap((container) => [...container.querySelectorAll(
      '[class*="trial"], [class*="try-play"], [class*="try_play"], [class*="preview-tip"], [class*="permission"], [class*="buy-tip"], [class*="buy_tip"]',
    )]).filter((element) => element.getClientRects().length > 0);
    const playerNotice = banners.map((element) => element.textContent || "").join(" ");
    const trialNotice = /(?:试看|试听)(?:已)?(?:结束|中)|(?:剩余|仅可|正在)(?:试看|试听)/.test(playerNotice);
    if (activeTrial || trialNotice || (denied && trialOffered)) return "TRIAL_ONLY";
    if (denied || (!fullAccess && /购买后(?:观看|收听|继续)|购买(?:完整|课程)|暂无权限|无权观看/.test(playerNotice))) return "ACCESS_DENIED";
    return null;
  }

  const initialAccessError = accessError();
  if (initialAccessError) return { error: initialAccessError };
  const addUrl = (value) => {
    if (typeof value !== "string") return;
    const clean = value.replace(/\\u0026/g, "&").replace(/\\\//g, "/");
    if (/^https?:\/\//.test(clean) && /\.(m3u8|mp4|m4a|mp3|aac)(?:[?#]|$)/i.test(clean)) candidates.add(clean);
  };
  function scan(value, depth, seen) {
    if (typeof value === "string") { addUrl(value); return; }
    if (!value || typeof value !== "object" || depth > 7 || seen.has(value) || seen.size > 1500) return;
    seen.add(value);
    for (const key of Object.keys(value)) {
      if (key.startsWith("_") || key.startsWith("$") || /cookie|token|password|secret/i.test(key)) continue;
      if (/^(?:try|trial|preview|warmup|sample|teaser)(?:$|_|[A-Z])/.test(key)) continue;
      scan(value[key], depth + 1, seen);
    }
  }
  // --- 调用与当前页面同源的已授权播放接口 ---
  if (resourceId.startsWith("v_")) {
    try {
      const detailResponse = await fetch(`${origin}/xe.course.business.video.detail_info.get/2.0.0`, {
        method: "POST", credentials: "include", signal: AbortSignal.timeout(12000),
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({ "bizData[resource_id]": resourceId, "bizData[product_id]": productId, "bizData[opr_sys]": "MacIntel" }),
      });
      // 401 与 403 的正文可为 HTML。先判状态码，避免解析异常吞掉登录失效。
      if (detailResponse.status === 401) return { error: "LOGIN_REQUIRED" };
      if (detailResponse.status === 403) return { error: "ACCESS_DENIED" };
      const detail = await detailResponse.json();
      if (detail.code != null && Number(detail.code) !== 0) {
        const message = String(detail.msg || detail.message || "");
        if (/未登录|登录.{0,4}(过期|失效)|请先登录/.test(message)) return { error: "LOGIN_REQUIRED" };
        if (/未购买|无权|没有权限|暂无权限|购买后/.test(message)) return { error: "ACCESS_DENIED" };
      }
      detailData = detail.data || {};
      const deniedAccess = accessError();
      if (deniedAccess) return { error: deniedAccess };
      const video = detailData.video_info || {};
      if (video.play_sign) {
        const userId = document.cookie.match(/(?:^|;\s*)ctx_user_id=([^;]+)/)?.[1] || window.__user_id || "";
        const response = await fetch(`${origin}/xe.material-center.play/getPlayUrl`, {
          method: "POST", credentials: "include", signal: AbortSignal.timeout(12000),
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ org_app_id: appId, app_id: video.material_app_id || appId, user_id: userId, play_sign: [video.play_sign], play_line: "A", opr_sys: "MacIntel" }),
        });
        const result = await response.json();
        if (result.code === 0) scan(result.data, 0, new Set());
      }
    } catch { /* 页面播放器继续提供备用发现入口。 */ }
  }

  // --- 已有媒体地址时不播放，避免与下载器重复缓冲 ---
  if (!candidates.size) {
    for (const media of document.querySelectorAll("video, audio")) {
      addUrl(media.currentSrc);
      addUrl(media.src);
      for (const source of media.querySelectorAll("source")) addUrl(source.src);
    }
  }
  // --- 播放器按需加载媒体，保持静音以免打断用户 ---
  if (!candidates.size) {
    for (const media of players) {
      media.muted = true;
      // play() 可因缓冲或空音轨长期 pending，媒体发现不能等待它。
      try { media.play().catch(() => {}); } catch { /* 浏览器可要求用户点击播放。 */ }
    }
  }
  // 轮询总时长保持 15 秒，缩短间隔以更早取得播放器地址。
  for (let attempt = 0; attempt < 75 && candidates.size === 0; attempt += 1) {
    const deniedAccess = accessError();
    if (deniedAccess) {
      for (const media of players) media.pause();
      return { error: deniedAccess };
    }
    for (const media of document.querySelectorAll("video, audio")) {
      addUrl(media.currentSrc);
      addUrl(media.src);
      for (const source of media.querySelectorAll("source")) addUrl(source.src);
    }
    if (candidates.size) break;
    const root = document.querySelector("#app")?.__vue__ || document.querySelector("#root")?.__vue__;
    const playback = root?.$store?.state?.PlayerModule;
    // 回放页明确暴露当前回放数据，优先于组件中的预告素材。
    if (playback?.lookBackPlayData) scan(playback.lookBackPlayData, 0, new Set());
    if (candidates.size) break;
    walkComponents(root, (component) => {
      if (candidates.size) return;
      const data = component.$data || {};
      if (component.$options?.name === "AudioContent") {
        const audio = data.audioBaseInfo || {};
        addUrl(audio.sign_url);
        if (!candidates.size) addUrl(audio.audio_url);
      }
      if (candidates.size) return;
      for (const key of ["playUrl", "play_url", "videoUrl", "video_url", "audioUrl", "audio_url", "audioSrc", "m3u8Url", "m3u8_url", "playInfo", "videoInfo", "audioInfo", "currentSrc", "src"]) {
        scan(data[key], 0, new Set());
      }
    });
    if (!candidates.size) {
      for (const entry of performance.getEntriesByType("resource")) {
        if (entry.name.includes(".m3u8")) addUrl(entry.name);
      }
    }
    if (!candidates.size) await pause(200);
  }
  for (const media of document.querySelectorAll("video, audio")) media.pause();
  if ([...document.querySelectorAll("video, audio")].some((media) => media.mediaKeys)) return { error: "PROTECTED_MEDIA" };
  const finalAccessError = accessError();
  if (finalAccessError) return { error: finalAccessError };
  if (!candidates.size) {
    return { error: "MEDIA_NOT_FOUND" };
  }
  const urls = [...candidates];
  const url = urls.find((candidate) => candidate.includes(".m3u8")) || urls[0];
  const media = document.querySelector("video, audio");
  return { url, referer: location.href, title: document.title, duration: Number.isFinite(media?.duration) ? media.duration : null };
})()
