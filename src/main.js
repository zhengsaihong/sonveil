const state = {
  folder: "",
  ffmpegAvailable: false,
  ffmpegPath: "",
  videos: [],
  running: false,
  totalToProcess: 0,
  processedCount: 0,
  errors: [],
  runtimeStatusByFile: {},
  fileProgress: {},
  startedAt: 0,
};

const el = {
  ffmpegBadge: document.getElementById("ffmpeg-badge"),
  folderPath: document.getElementById("folder-path"),
  pickFolderBtn: document.getElementById("pick-folder-btn"),
  startBtn: document.getElementById("start-btn"),
  stopBtn: document.getElementById("stop-btn"),
  refreshBtn: document.getElementById("refresh-btn"),
  openAudioBtn: document.getElementById("open-audio-btn"),
  pendingCount: document.getElementById("pending-count"),
  doneCount: document.getElementById("done-count"),
  errorCount: document.getElementById("error-count"),
  statusText: document.getElementById("status-text"),
  progressText: document.getElementById("progress-text"),
  heroMeta: document.getElementById("hero-meta"),
  progressBar: document.getElementById("progress-bar"),
  currentFile: document.getElementById("current-file"),
  videoList: document.getElementById("video-list"),
  errorPanel: document.getElementById("error-panel"),
  errorList: document.getElementById("error-list"),
};

let tauriApi = null;

async function getTauriApi() {
  if (tauriApi) return tauriApi;

  if (window.__TAURI__?.core?.invoke) {
    tauriApi = {
      invoke: window.__TAURI__.core.invoke,
      listen: window.__TAURI__.event?.listen,
    };
    return tauriApi;
  }

  const [coreMod, eventMod] = await Promise.allSettled([
    import("@tauri-apps/api/core"),
    import("@tauri-apps/api/event"),
  ]);

  tauriApi = {
    invoke: coreMod.status === "fulfilled" ? coreMod.value.invoke : null,
    listen: eventMod.status === "fulfilled" ? eventMod.value.listen : null,
  };
  return tauriApi;
}

async function callInvoke(cmd, args = {}) {
  const api = await getTauriApi();
  if (!api.invoke) {
    throw new Error("Tauri 后端接口不可用，请确认正在 Tauri 窗口中运行");
  }
  return api.invoke(cmd, args);
}

function formatClock(sec) {
  sec = Math.max(0, Math.round(sec));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function etaLabel(progress) {
  if (!progress || progress.ratio < 0.02 || progress.speed < 0.2) return "";
  const total = progress.encoded_secs / progress.ratio;
  const left = (total - progress.encoded_secs) / progress.speed;
  if (!Number.isFinite(left) || left < 0) return "";
  return formatClock(left);
}

function activeEntries() {
  return Object.entries(state.fileProgress);
}

function renderFfmpegBadge() {
  if (state.ffmpegAvailable) {
    el.ffmpegBadge.className = "badge badge-ok";
    el.ffmpegBadge.textContent = "ffmpeg 就绪";
    el.ffmpegBadge.title = state.ffmpegPath;
  } else {
    el.ffmpegBadge.className = "badge badge-warn";
    el.ffmpegBadge.textContent = "未找到 ffmpeg";
    el.ffmpegBadge.title = "";
  }
}

function renderFolder() {
  if (state.folder) {
    el.folderPath.textContent = state.folder;
    el.folderPath.classList.remove("is-empty");
    el.folderPath.title = state.folder;
  } else {
    el.folderPath.textContent = "选择包含视频的文件夹";
    el.folderPath.classList.add("is-empty");
    el.folderPath.title = "选择文件夹";
  }
}

function renderCounts() {
  const alreadyDone = state.videos.filter((v) => v.converted).length;
  const sessionErrors = state.errors.length;
  el.pendingCount.textContent = String(Math.max(0, state.videos.length - alreadyDone));
  el.doneCount.textContent = String(alreadyDone);
  el.errorCount.textContent = String(sessionErrors);
}

function statusOf(video) {
  const runtime = state.runtimeStatusByFile[video.file_name];
  if (runtime === "error") return "error";
  if (video.converted || runtime === "done") return "done";
  if (runtime === "converting" || state.fileProgress[video.file_name]) return "converting";
  return "pending";
}

function metaText(video) {
  const kind = statusOf(video);
  if (kind === "error") return "失败";
  if (kind === "done") return "完成";
  if (kind === "converting") {
    const progress = state.fileProgress[video.file_name];
    const pct = Math.round((progress?.ratio || 0) * 100);
    const speed = progress?.speed || 0;
    return speed >= 1 ? `${pct}% · ${Math.round(speed)}×` : `${pct}%`;
  }
  return "等待";
}

function paintRow(row, video) {
  const kind = statusOf(video);
  row.className = `row is-${kind}`;
  const fill = row.querySelector(".row-fill");
  const ratio = kind === "converting" ? state.fileProgress[video.file_name]?.ratio || 0 : 0;
  fill.style.width = `${Math.round(ratio * 100)}%`;
  row.querySelector(".row-meta").textContent = metaText(video);
}

function renderVideoList(scrollName) {
  const scrollTop = el.videoList.scrollTop;
  el.videoList.replaceChildren();

  if (!state.folder) {
    const tip = document.createElement("li");
    tip.className = "empty-tip";
    tip.textContent = "尚未选择文件夹";
    el.videoList.append(tip);
    return;
  }
  if (state.videos.length === 0) {
    const tip = document.createElement("li");
    tip.className = "empty-tip";
    tip.textContent = "这一层没有支持的视频";
    el.videoList.append(tip);
    return;
  }

  for (const video of state.videos) {
    const row = document.createElement("li");
    row.dataset.file = video.file_name;
    const fill = document.createElement("span");
    fill.className = "row-fill";
    const name = document.createElement("span");
    name.className = "row-name";
    name.textContent = video.file_name;
    name.title = video.file_name;
    const meta = document.createElement("span");
    meta.className = "row-meta";
    row.append(fill, name, meta);
    paintRow(row, video);
    el.videoList.append(row);
  }

  el.videoList.scrollTop = scrollTop;
  if (scrollName) {
    const row = [...el.videoList.children].find((node) => node.dataset.file === scrollName);
    row?.scrollIntoView({ block: "nearest" });
  }
}

function patchRow(fileName) {
  const video = state.videos.find((v) => v.file_name === fileName);
  const row = [...el.videoList.children].find((node) => node.dataset.file === fileName);
  if (video && row) paintRow(row, video);
}

function renderErrors() {
  if (state.errors.length === 0) {
    el.errorPanel.classList.add("hidden");
    el.errorList.replaceChildren();
    return;
  }
  el.errorPanel.classList.remove("hidden");
  el.errorList.replaceChildren();
  for (const item of state.errors) {
    const li = document.createElement("li");
    li.className = "error-item";
    li.textContent = `${item.file}: ${item.reason}`;
    el.errorList.append(li);
  }
}

function renderHero() {
  const total = state.totalToProcess;
  const inflight = activeEntries();
  const inflightSum = inflight.reduce((sum, [, progress]) => sum + (progress.ratio || 0), 0);
  const ratio = total > 0 ? Math.min(1, (state.processedCount + inflightSum) / total) : 0;
  el.progressBar.style.width = `${ratio * 100}%`;
  el.progressText.textContent = total ? `${state.processedCount} / ${total}` : "0 / 0";
  el.progressBar.classList.toggle("is-waiting", state.running && ratio === 0);

  const speed = inflight.reduce((sum, [, progress]) => sum + (progress.speed || 0), 0);
  const parts = [];
  if (state.running && state.startedAt) {
    parts.push(`已用 ${formatClock((Date.now() - state.startedAt) / 1000)}`);
  }
  if (speed >= 1) parts.push(`合计 ${Math.round(speed)}×`);
  el.heroMeta.textContent = parts.join("  ·  ");

  if (state.running) {
    el.statusText.textContent = inflight.length > 1 ? `正在提取 · ${inflight.length} 路` : "正在提取";
  }

  if (inflight.length === 1) {
    const [name, progress] = inflight[0];
    const pct = Math.round((progress.ratio || 0) * 100);
    const eta = etaLabel(progress);
    el.currentFile.textContent = eta ? `${name} · ${pct}% · 剩余 ${eta}` : `${name} · ${pct}%`;
    el.currentFile.title = name;
  } else if (inflight.length > 1) {
    const bits = inflight.map(([name, progress]) => `${name} ${Math.round((progress.ratio || 0) * 100)}%`);
    el.currentFile.textContent = bits.join("    ");
    el.currentFile.title = bits.join("\n");
  } else if (!state.running) {
    el.currentFile.textContent = state.folder
      ? "保存到所选文件夹的 audio 目录，已有的 mp3 不会覆盖。"
      : "只扫描这一层。结果写到该文件夹的 audio 目录，已有的 mp3 不会覆盖。";
    el.currentFile.title = "";
  }
}

function renderButtons() {
  const pendingCount = state.videos.filter((v) => !v.converted).length;
  const doneCount = state.videos.filter((v) => v.converted).length;
  el.pickFolderBtn.disabled = state.running;
  el.folderPath.disabled = state.running;
  el.refreshBtn.disabled = state.running || !state.folder;
  el.openAudioBtn.disabled = state.running || !state.folder || doneCount === 0;
  el.startBtn.disabled = state.running || !state.folder || !state.ffmpegAvailable || pendingCount === 0;
  el.stopBtn.disabled = !state.running;
}

function renderAll() {
  renderFfmpegBadge();
  renderFolder();
  renderCounts();
  renderVideoList();
  renderErrors();
  renderHero();
  renderButtons();
}

async function checkFfmpeg() {
  try {
    const info = await callInvoke("check_ffmpeg");
    state.ffmpegAvailable = Boolean(info?.available);
    state.ffmpegPath = info?.path || "";
  } catch {
    state.ffmpegAvailable = false;
    state.ffmpegPath = "";
  }
  renderAll();
}

async function scanFolder(folder) {
  if (!folder) return;
  state.folder = folder;
  state.errors = [];
  state.runtimeStatusByFile = {};
  state.fileProgress = {};
  state.totalToProcess = 0;
  state.processedCount = 0;
  renderFolder();

  try {
    const videos = await callInvoke("scan_videos", { folder });
    state.videos = Array.isArray(videos) ? videos : [];
    const pending = state.videos.filter((v) => !v.converted).length;
    el.statusText.textContent =
      state.videos.length === 0
        ? "这一层没有视频"
        : pending === 0
          ? "都已经提取过了"
          : `${state.videos.length} 个视频，${pending} 个还没提取`;
  } catch (err) {
    state.videos = [];
    el.statusText.textContent = `扫描失败：${err}`;
  }
  renderAll();
}

async function pickFolder() {
  if (state.running) return;
  el.statusText.textContent = "正在打开文件夹…";
  try {
    const selected = await callInvoke("pick_folder");
    if (typeof selected === "string" && selected) {
      await scanFolder(selected);
    } else if (!state.folder) {
      el.statusText.textContent = "请选择文件夹";
    } else {
      renderAll();
    }
  } catch (err) {
    el.statusText.textContent = `打开文件夹失败：${err}`;
  }
}

el.pickFolderBtn.addEventListener("click", pickFolder);
el.folderPath.addEventListener("click", pickFolder);

el.refreshBtn.addEventListener("click", async () => {
  await checkFfmpeg();
  if (state.folder) await scanFolder(state.folder);
});

el.openAudioBtn.addEventListener("click", async () => {
  if (!state.folder || state.running) return;
  try {
    await callInvoke("open_audio_folder", { folder: state.folder });
  } catch (err) {
    el.statusText.textContent = `打开 audio 目录失败：${err}`;
  }
});

el.startBtn.addEventListener("click", async () => {
  if (!state.folder || state.running) return;
  state.running = true;
  state.errors = [];
  state.runtimeStatusByFile = {};
  state.fileProgress = {};
  state.processedCount = 0;
  state.startedAt = Date.now();
  el.statusText.textContent = "正在开始…";
  renderAll();

  try {
    await callInvoke("start_conversion", { folder: state.folder });
  } catch (err) {
    state.running = false;
    el.statusText.textContent = `启动失败：${err}`;
    renderAll();
  }
});

el.stopBtn.addEventListener("click", async () => {
  if (!state.running) return;
  el.statusText.textContent = "正在停止…";
  el.stopBtn.disabled = true;
  try {
    await callInvoke("stop_conversion");
  } catch (err) {
    el.statusText.textContent = `停止异常：${err}`;
  }
});

async function handleConversionEvent(event) {
  const payload = event?.payload || {};
  switch (payload.type) {
    case "started": {
      state.running = true;
      state.totalToProcess = payload.total || 0;
      state.processedCount = 0;
      state.startedAt = state.startedAt || Date.now();
      renderHero();
      renderButtons();
      break;
    }
    case "file_start": {
      const name = payload.file_name || "";
      state.runtimeStatusByFile[name] = "converting";
      state.fileProgress[name] = { ratio: 0, speed: 0, encoded_secs: 0 };
      renderVideoList(name);
      renderHero();
      break;
    }
    case "file_progress": {
      const name = payload.file_name || "";
      state.fileProgress[name] = {
        ratio: payload.ratio || 0,
        speed: payload.speed || 0,
        encoded_secs: payload.encoded_secs || 0,
      };
      patchRow(name);
      renderHero();
      break;
    }
    case "file_done": {
      const name = payload.file_name || "";
      delete state.fileProgress[name];
      state.runtimeStatusByFile[name] = "done";
      state.processedCount = payload.processed ?? state.processedCount + 1;
      const target = state.videos.find((v) => v.file_name === name);
      if (target) target.converted = true;
      renderCounts();
      renderVideoList();
      renderHero();
      renderButtons();
      break;
    }
    case "file_error": {
      const name = payload.file_name || "";
      delete state.fileProgress[name];
      state.runtimeStatusByFile[name] = "error";
      state.processedCount = payload.processed ?? state.processedCount + 1;
      state.errors.push({ file: name, reason: payload.reason || "转换失败" });
      renderCounts();
      renderVideoList();
      renderErrors();
      renderHero();
      renderButtons();
      break;
    }
    case "finished": {
      state.running = false;
      state.fileProgress = {};
      state.runtimeStatusByFile = {};
      el.statusText.textContent = payload.stopped ? "已停止，转完的文件还在" : "提取完成";
      if (state.folder) {
        try {
          const refreshed = await callInvoke("scan_videos", { folder: state.folder });
          if (Array.isArray(refreshed)) state.videos = refreshed;
        } catch {
          /* keep the list we already have */
        }
      }
      renderAll();
      if (!state.running) {
        el.statusText.textContent = payload.stopped ? "已停止，转完的文件还在" : "提取完成";
      }
      break;
    }
  }
}

setInterval(() => {
  if (state.running) renderHero();
}, 500);

(async () => {
  const api = await getTauriApi();
  if (typeof api.listen === "function") {
    await api.listen("conversion-event", handleConversionEvent);
  }
  await checkFfmpeg();
})();
