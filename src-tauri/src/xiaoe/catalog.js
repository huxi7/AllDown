/**
 * [INPUT]: 读取当前店铺页面的 DOM、Vue 状态和章节数据。
 * [OUTPUT]: 返回课程身份、章节时长与目录完整性证据。
 * [POS]: 小鹅通目录页面脚本，由 Rust 适配器在专属 Chrome 执行。
 *        等待以页面状态为条件提前结束；顶层分页已全部渲染时跳过滚动。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 *
 * Adapted from jackwener/OpenCLI clis/xiaoe/catalog.js, Apache-2.0.
 * Upstream commit 36bbbd7f60bd361a96e62e417a28ea09d6c2266b.
 * Modified by AllDown on 2026-11-06. Adds bounded traversal,
 * deduplication, single-resource discovery and explicit completeness.
 * License retained in third-party/licenses/OpenCLI-Apache-2.0.txt.
 */
(async () => {
  const deadline = Date.now() + 60000;
  const maxChapters = 80;
  const maxItems = 5000;
  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  // 条件满足即返回，否则最多等待 ms。轮询次数有界，不依赖时钟精度。
  const waitFor = async (ready, ms, step = 50) => {
    for (let waited = 0; waited < ms && !ready(); waited += step) await pause(step);
  };
  const visible = (element) => element.getClientRects().length > 0;
  const pageText = () => document.body?.innerText || "";
  const loginRequired = () => /\/login(?:\/|\?|$)/.test(location.pathname)
    || (!document.querySelector("video, audio")
      && /密码登录|验证码登录/.test(pageText())
      && !!document.querySelector('input[type="password"], input[type="tel"]'));
  if (loginRequired()) return { login_required: true };

  const root = [...document.querySelectorAll("#app, #root, #app > *, [data-v-app]")]
    .find((element) => element.__vue__)?.__vue__;
  const store = root?.$store;
  const core = store?.state?.coreInfo || {};
  const origin = location.origin;
  const resourceId = core.resource_id
    || location.pathname.match(/(?:^|\/)([pvlai]_[a-zA-Z0-9]+)(?:\/|$)/)?.[1] || "";
  const typeFromId = { v: 4, a: 3, l: 2, p: 6 };
  const resourceType = Number(core.resource_type || typeFromId[resourceId[0]] || 0);
  const room = store?.state?.RoomModule;
  const title = core.resource_name || core.resource_title || room?.aliveInfo?.title || document.title || "小鹅通课程";
  const rows = new Map();
  const reasons = new Set();
  const routes = { 2: "/v2/course/alive/", 3: "/v1/course/audio/", 4: "/v1/course/video/" };
  const chapterBoxes = () => document.querySelectorAll(".chapter_box").length;

  // 顶层目录的 Vue 分页状态。全部加载时返回列表长度，否则返回 -1。
  function loadedCatalogLength() {
    const seen = new Set();
    let length = -1;
    const walk = (vm, depth) => {
      if (!vm || seen.has(vm) || depth > 12 || seen.size >= 1500) return;
      seen.add(vm);
      const data = vm.$data || {};
      if (Array.isArray(data.courseCatalogList)) {
        length = data.catalogListTotal === data.courseCatalogList.length
          && data.nextPageLoadStatus === "no-more" && data.lastPageLoadStatus === "no-more"
          ? data.courseCatalogList.length : -1;
      }
      for (const child of vm.$children || []) walk(child, depth + 1);
    };
    walk(root, 0);
    return length;
  }

  function add(item, chapter, chapterIndex, position) {
    if (rows.size >= maxItems) { reasons.add("条目超过本轮发现上限，请按子目录分批解析。"); return; }
    const id = item.resource_id || item.chapter_id || "";
    if (!/^[pvlai]_[a-zA-Z0-9]+$/.test(id)) return;
    const type = Number(typeFromId[id[0]] || item.resource_type || item.chapter_type || 0);
    const rawUrl = item.jump_url || item.h5_url || item.url
      || (routes[type] ? `${routes[type]}${id}?type=2` : "");
    let url = "";
    try {
      if (rawUrl) {
        const parsed = new URL(rawUrl, origin);
        if (parsed.hostname === location.hostname && parsed.protocol === "http:") parsed.protocol = "https:";
        url = parsed.href;
      }
    } catch { /* 无效跳转保留为不可用条目。 */ }
    const container = type === 6 || type === 8;
    const allowed = [2, 3, 4].includes(type);
    if (container) reasons.add("目录包含嵌套专栏，请单独解析专栏链接以核对全部章节。");
    const denied = item.has_permission === false || item.has_permission === 0
      || item.is_can_learn === false || item.can_learn === false;
    const key = `${id}:${type}`;
    if (rows.has(key)) return;
    const duration = Number(item.duration_seconds || item.video_length || item.audio_length);
    rows.set(key, {
      resource_id: id,
      title: item.resource_title || item.title || item.chapter_title || id,
      source_url: url,
      chapter: chapter || title,
      chapter_index: chapterIndex,
      position,
      resource_type: type,
      duration_seconds: Number.isFinite(duration) && duration > 0 ? duration : null,
      available: allowed && !!url && !denied,
      availability_reason: denied ? "当前页面标记无学习权限" : container ? "嵌套专栏，需要单独解析" : !allowed ? "此条目不是音视频" : !url ? "未找到章节链接" : null,
    });
  }

  // --- 展开页面已提供的目录入口 ---
  const tab = [...document.querySelectorAll("span, div, button")]
    .find((element) => !element.children.length && visible(element) && element.textContent.trim() === "目录");
  if (tab) { tab.click(); await waitFor(() => chapterBoxes() > 0, 600); }
  let previousCount = -1;
  let stablePasses = 0;
  let reachedLimit = false;
  // 分页已到底且章节均已渲染时，滚动不会再发现顶层条目。
  const catalogLoaded = (() => { const length = loadedCatalogLength(); return length > 0 && chapterBoxes() === length; })();
  for (let pass = 0; pass < 12 && !catalogLoaded; pass += 1) {
    const scrollers = [...document.querySelectorAll(".scroll-view, .list-wrap, .scroller, #app")];
    window.scrollTo(0, document.body.scrollHeight);
    for (const element of scrollers) element.scrollTop = element.scrollHeight;
    const more = [...document.querySelectorAll("span, div, p, button")]
      .filter((element) => visible(element) && !element.children.length && /^(点击加载更多|展开更多|加载更多)$/.test(element.textContent.trim()));
    for (const element of more) element.click();
    await pause(350);
    const count = document.querySelectorAll(".chapter_box, a[href*='course'], [class*='chapter']").length
      + scrollers.reduce((sum, element) => sum + element.scrollHeight, 0);
    stablePasses = count === previousCount && more.length === 0 ? stablePasses + 1 : 0;
    previousCount = count;
    if (stablePasses >= 3) break;
    reachedLimit = pass === 11;
  }
  if (reachedLimit) reasons.add("已达到本轮滚动上限，后续章节可能尚未加载。");

  const allChapters = [...document.querySelectorAll(".chapter_box")];
  if (allChapters.length > maxChapters) reasons.add("章节超过本轮展开上限，请按子目录分批解析。");
  const chapters = allChapters.slice(0, maxChapters);
  let expectedChapterItems = 0;
  let chapterCountsVerified = chapters.length > 0;
  for (const [chapterIndex, element] of chapters.entries()) {
    if (Date.now() > deadline) { reasons.add("已达到本轮解析时限，部分章节尚未展开。"); break; }
    const vm = element.__vue__;
    if (!vm) { reasons.add("部分章节缺少可读取的页面状态。"); chapterCountsVerified = false; continue; }
    const header = element.querySelector('.chapter_info, [role="button"]');
    const expanded = typeof vm.isShowSecitonsList === "boolean"
      ? vm.isShowSecitonsList : header?.getAttribute("aria-expanded") === "true";
    const expected = Number(vm.chapterItem?.section_num || vm.chapterItem?.resource_count || vm.chapterItem?.section_count || 0);
    const loadedChildren = () => vm.chapterChildren?.length || 0;
    const complete = () => expected > 0 && loadedChildren() >= expected;
    if (header && !expanded) {
      header.click();
      await waitFor(() => complete() || (!expected && loadedChildren() > 0 && !vm.isLoading), 400);
    }
    for (let pass = 0; pass < 12; pass += 1) {
      if (Date.now() > deadline) break;
      if (complete()) break;
      element.scrollIntoView({ block: "end" });
      const more = [...element.querySelectorAll("span, div, p, button")]
        .filter((node) => visible(node) && !node.children.length && /^(点击加载更多|展开更多|加载更多)$/.test(node.textContent.trim()));
      const before = loadedChildren();
      for (const node of more) node.click();
      await waitFor(() => complete() || (loadedChildren() > before && !vm.isLoading), 350);
      if (!expected && more.length === 0 && !vm.isLoading) break;
    }
    const children = vm.chapterChildren || [];
    const chapter = vm.chapterItem?.chapter_title || title;
    children.forEach((item, position) => add(item, chapter, chapterIndex + 1, position + 1));
    if (expected > children.length) reasons.add("部分章节数量少于页面标记的总数。");
    chapterCountsVerified = chapterCountsVerified && expected > 0 && expected === children.length;
    expectedChapterItems += expected;
  }

  // --- 收集所有已暴露列表，避免只取第一个 Vue 分支 ---
  const seen = new Set();
  let topLevelVerified = false;
  let topLevelLength = -1;
  let declaredAudioDuration = null;
  const walk = (vm, depth) => {
    if (!vm || seen.has(vm)) return;
    if (depth > 12 || seen.size >= 1500) { reasons.add("页面组件超过本轮遍历边界。"); return; }
    seen.add(vm);
    const data = vm.$data || {};
    if (resourceId.startsWith("a_") && vm.$options?.name === "AudioContent") {
      const duration = Number(data.audioBaseInfo?.audio_length);
      if (Number.isFinite(duration) && duration > 0) declaredAudioDuration = duration;
    }
    if (Array.isArray(data.courseCatalogList)) {
      topLevelLength = data.courseCatalogList.length;
      topLevelVerified = data.catalogListTotal === data.courseCatalogList.length
        && data.nextPageLoadStatus === "no-more" && data.lastPageLoadStatus === "no-more";
    }
    for (const key of ["columnList", "SingleItemList", "chapterChildren", "resourceList", "courseList"]) {
      const list = data[key];
      if (Array.isArray(list)) list.forEach((item, position) => add(item, data.chapterItem?.chapter_title || title, 1, position + 1));
    }
    for (const child of vm.$children || []) walk(child, depth + 1);
  };
  walk(root, 0);

  if (rows.size === 0 && [2, 3, 4].includes(resourceType) && resourceId) {
    const media = [...document.querySelectorAll("video, audio")]
      .find((element) => Number.isFinite(element.duration) && element.duration > 0);
    add({ resource_id: resourceId, resource_type: resourceType, resource_title: title, url: location.href,
      duration_seconds: media?.duration || declaredAudioDuration }, title, 1, 1);
    reasons.add("当前入口为单课；所属课程的完整目录尚未确认。");
  }
  if (rows.size === 0) {
    for (const [position, anchor] of [...document.querySelectorAll("a[href]")].entries()) {
      const match = anchor.href.match(/(?:\/)([val]_[a-zA-Z0-9]+)/);
      if (match) add({ resource_id: match[1], title: anchor.innerText.trim(), url: anchor.href }, title, 1, position + 1);
    }
    if (rows.size) reasons.add("仅发现页面链接；课程目录结构尚未确认。");
  }
  const expectedCount = Number(core.resource_count || core.resource_cnt || core.section_count || 0);
  const all = [...rows.values()];
  let completeness = "unknown";
  if (reasons.size || (expectedCount > 0 && expectedCount > all.length)) completeness = "partial";
  if (!reasons.size && expectedCount > 0 && expectedCount === all.length) completeness = "complete";
  // 顶层条目必须全部渲染为章节，否则未渲染章节与顶层单课不会计入核对。
  const chaptersMatchTopLevel = allChapters.length === topLevelLength;
  if (!reasons.size && topLevelVerified && chaptersMatchTopLevel && chapterCountsVerified && expectedChapterItems === all.length) completeness = "complete";
  if (completeness === "unknown") reasons.add("页面没有可核对的目录总数，无法确认全部章节已发现。");
  const parents = (room?.productInfo?.product_list || []).map((product) => {
    try {
      const link = new URL(product.url, origin);
      if (link.hostname !== location.hostname) return null;
      link.protocol = "https:";
      return { title: product.title, url: link.href };
    } catch { return null; }
  }).filter(Boolean);
  return { title, resource_id: resourceId, resource_type: resourceType, items: all, completeness, reasons: [...reasons], parent: parents.length === 1 ? parents[0] : null, login_required: loginRequired() };
})()
