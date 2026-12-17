// Loaded only by preview-panel.mjs, before the unchanged WebView panel script.
(() => {
  const get = async (path) => {
    const response = await fetch(path);
    if (!response.ok) throw Error(path + " " + response.status);
    return response;
  };
  async function watch() {
    try {
      const next = await (await get("/revision")).json();
      if (next.page !== previewRevision.page) {
        if (typeof build !== "undefined" && build)
          sessionStorage.setItem(
            "panel-reload",
            JSON.stringify({ bd: build.bd, variantIndex, category }),
          );
        location.reload();
        return;
      }
      if (next.css !== previewRevision.css) {
        document.querySelector("style").textContent = await (
          await get("/style")
        ).text();
        previewRevision.css = next.css;
      }
    } catch {
      /* Retry while the dev server restarts or an editor replaces a file. */
    }
    setTimeout(watch, 600);
  }
  watch();

  const settings = {
    enabled: false,
    maxMb: 2,
    path: "浏览器预览 · 不写入文件",
    hellwyrmAvailable: true,
  };
  const settingKeys = {
    perf_telemetry: "enabled",
    diagnostics_max_mb: "maxMb",
    always_show_affix_details: "alwaysShowDetails",
    hellwyrm_minimap: "hellwyrmMinimap",
    hellwyrm_world: "hellwyrmWorld",
  };
  let boss = { lead: 0, sound: false, pinned: false };
  const now = () => Math.floor(Date.now() / 1000);
  const next = now() + 1800;
  let alertUntil = 0;
  const tick = () => bossTick(now(), next, 12600, null, now() < alertUntil);
  let visible = true;
  function status() {
    runtime({ variant: variantIndex, visible, state: "idle" });
    setEngine("neutral", "浏览器预览 · 未连接游戏");
  }
  function load(b, i) {
    const plans = {};
    for (const branch of b.warplanCatalog || []) {
      const ids = new Set(branch.nodes.map((n) => String(n.id)));
      plans[branch.key] = b.variants.map((v) => {
        const raw = v.source?.warplan?.[branch.key];
        return raw
          ? Object.fromEntries(
              Object.entries(raw).filter(
                ([id, n]) => ids.has(id) && Number.isFinite(n),
              ),
            )
          : null;
      });
    }
    show(b, i, 1, true, null, [], plans);
    setShelf([
      {
        id: b.bd,
        title: b.title,
        class: b.class,
        variant: i,
        name: b.variants[i].name,
        season: b.source?.season,
        complete: !b.source?.issues?.length,
        starred: cards[0]?.starred,
      },
    ]);
    status();
  }
  async function ready() {
    const [catalogs, snapshot] = await Promise.all(
      ["/catalogs", "/snapshot"].map(async (path) => (await get(path)).json()),
    );
    loadCatalogs(...catalogs);
    const saved = JSON.parse(sessionStorage.getItem("panel-reload") || "null");
    sessionStorage.removeItem("panel-reload");
    const b = snapshot.build,
      same = saved?.bd === b.bd;
    const i = same ? saved.variantIndex : snapshot.variant;
    load(b, b.variants[i] ? i : 0);
    if (same && Object.hasOwn(pages, saved.category)) browse(saved.category);
    diagnosticsSettings(settings);
    bossSettings(boss.lead, boss.sound, null, boss.pinned);
    tick();
    setInterval(tick, 1000);
    window.addEventListener("keydown", (e) => {
      if (e.key === "F9" && !e.repeat) {
        e.preventDefault();
        visible = !visible;
        status();
      }
    });
  }
  function dispatch(cmd) {
    if (cmd.ready)
      return ready().catch((e) => {
        console.error(e);
        feedback("预览数据加载失败，请查看控制台。", false, true);
      });
    if (cmd.variant != null) {
      selected(cmd.variant);
      status();
    } else if (cmd.core_affix) {
      const keys = new Set(build.coreAffixes);
      if (cmd.checked) keys.add(cmd.core_affix);
      else keys.delete(cmd.core_affix);
      coreUpdated(cmd.bd, [...keys]);
    } else if (cmd.guide) {
      if (cmd.action === "star")
        setShelf(cards.map((c) => ({ ...c, starred: cmd.on })));
      else if (cmd.action === "open") load(build, variantIndex);
      else setShelf(cards, "浏览器预览不会删除本机攻略。");
    } else if (cmd.update) {
      updateStatus({ state: "error", message: "浏览器预览不执行更新。" });
    } else if (cmd.boss) {
      if (cmd.boss === "preview") alertUntil = now() + 5;
      else boss = cmd.boss;
      bossSettings(boss.lead, boss.sound, null, boss.pinned);
      tick();
    } else if (cmd.offer_ticket != null) {
      if (cmd.choose_index == null) dismissOffer();
      else load(build, cmd.choose_index);
    } else if (cmd.refresh || cmd.import) {
      if (cmd.import && !cmd.import.includes(build.bd))
        return feedback(
          "浏览器只预览当前缓存。导入其他攻略请使用桌面端。",
          false,
          true,
        );
      offerPlans(
        1,
        build.bd,
        build.title,
        build.variants.map((v) => v.name),
        build.source?.issues || [],
        !!cmd.refresh,
      );
    } else {
      for (const [key, value] of Object.entries(cmd))
        if (Object.hasOwn(settingKeys, key)) settings[settingKeys[key]] = value;
      diagnosticsSettings(settings);
    }
  }
  window.ipc = { postMessage: (message) => dispatch(JSON.parse(message)) };
})();
