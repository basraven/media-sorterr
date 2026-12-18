/* media-sorterr admin console — dependency-free. */
"use strict";

// The console can be served at "/" or under a path prefix (for example a
// browser-VM port tunnel at /port/http/<code>/8787/). Resolve every app URL
// against the page directory instead of the origin root.
const APP_BASE_URL = new URL("./", document.baseURI);
function appUrl(path) {
  return new URL(String(path).replace(/^\/+/, ""), APP_BASE_URL).href;
}

const state = {
  config: null,
  health: null,
  user: null,
  storage: null,
  plans: [],
  plan: null,
  selectedBatch: null,
  planFetching: null,
  planFetchPromise: null,
  jobs: [],
  runs: [],
  run: null,
  settings: null,
  settingsMeta: null,
  settingsLoading: false,
  settingsError: null,
  archiveStructure: null,
  archiveStructureLoading: false,
  archiveStructureError: null,
  view: "runs",
  search: "",
  filters: { status: "all", low: false, dupes: false, inferred: false },
  clusterSort: "confidence",
  planInitFor: null,
  selectedItems: new Set(),
  collapsedClusters: new Set(),
  jobStatus: new Map(),
  palette: { items: [], index: 0, seq: "" },
  folderPicker: null,
  busy: false,
};

const $ = (id) => document.getElementById(id);
const isMobile = () => window.innerWidth <= 980;
const isTyping = (target) => {
  const tag = target?.tagName?.toLowerCase();
  return tag === "input" || tag === "textarea" || tag === "select" || target?.isContentEditable;
};

const VIEWS = {
  runs: { title: "Runs", sub: "Analyze, review, approve, and execute media runs.", placeholder: "Search runs, plans, items, paths…" },
  settings: { title: "Settings", sub: "Folders, everyday behavior, and advanced configuration.", placeholder: "Search settings…" },
};

// Legacy hash routes from the older multi-tab UI.
const VIEW_ALIASES = {
  overview: "runs",
  review: "runs",
  jobs: "runs",
  history: "runs",
  system: "settings",
  runs: "runs",
  settings: "settings",
};

/* ------------------------------------------------------------------ */
/* DOM helpers                                                         */
/* ------------------------------------------------------------------ */

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === undefined || value === null || value === false) continue;
    if (key === "class") node.className = value;
    else if (key === "text") node.textContent = value;
    else if (key === "dataset") Object.assign(node.dataset, value);
    else if (key.startsWith("on") && typeof value === "function") node.addEventListener(key.slice(2), value);
    else if (value === true) node.setAttribute(key, "");
    else node.setAttribute(key, value);
  }
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return node;
}

function clear(node) { node.replaceChildren(); return node; }

const ICONS = {
  overview: '<rect x="3" y="3" width="7" height="7" rx="1.4"/><rect x="14" y="3" width="7" height="7" rx="1.4"/><rect x="3" y="14" width="7" height="7" rx="1.4"/><rect x="14" y="14" width="7" height="7" rx="1.4"/>',
  runs: '<path d="M4 6h16M4 12h16M4 18h9"/><path d="M16.5 16.5l4 2-4 2z"/>',
  settings: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M19.1 4.9L17 7M7 17l-2.1 2.1"/>',
  review: '<path d="M9 11l3 3L22 4"/><path d="M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11"/>',
  jobs: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
  history: '<rect x="4" y="3" width="16" height="18" rx="2"/><path d="M8 8h8M8 12h8M8 16h5"/>',
  system: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M19.1 4.9L17 7M7 17l-2.1 2.1"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  scan: '<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>',
  refresh: '<path d="M20 11a8 8 0 1 0-2.3 5.7"/><path d="M20 4v7h-7"/>',
  palette: '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M7 9h10M7 13h6"/>',
  play: '<path d="M8 5l11 7-11 7z"/>',
  archive: '<path d="M4 7h16v4H4zM6 11v9h12v-9M9 15h6"/>',
  shield: '<path d="M12 3l8 4v5c0 5-3.5 8-8 9-4.5-1-8-4-8-9V7z"/><path d="M9 12l2 2 4-5"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  arrow: '<path d="M5 12h14M13 6l6 6-6 6"/>',
  chevron: '<path d="M9 18l6-6-6-6"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
};
function iconSvg(name, size = 16) {
  const span = el("span", { class: "icon-svg" });
  span.innerHTML = `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name] || ICONS.overview}</svg>`;
  return span;
}
function installIcons() {
  document.querySelectorAll(".nav-item").forEach((button) => {
    const holder = button.querySelector(".nav-icon");
    if (holder) holder.replaceChildren(iconSvg(button.dataset.view, 16));
  });
  $("command-open").replaceChildren(iconSvg("palette", 16));
  $("refresh").replaceChildren(iconSvg("refresh", 16));
  $("options-icon")?.replaceChildren(iconSvg("settings", 14));
  $("preview-close").replaceChildren(iconSvg("close", 16));
  $("search-icon").replaceChildren(iconSvg("scan", 15));
  $("folder-picker-close")?.replaceChildren(iconSvg("close", 16));
  $("options-analyze-landing")?.querySelector(".nav-icon")?.replaceChildren(iconSvg("plus", 14));
  $("options-analyze-archive")?.querySelector(".nav-icon")?.replaceChildren(iconSvg("scan", 14));
  const commandSymbol = document.getElementById("command-symbol");
  if (commandSymbol) commandSymbol.replaceChildren(iconSvg("palette", 14));
}
function fmtBytes(n) {
  n = Number(n || 0);
  if (!n) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}
function fmtDate(value, fallback = "—") {
  if (!value) return fallback;
  return String(value).replace("T", " ").replace("Z", " UTC").replace(/\.\d+.*$/, "");
}
function relativeDate(value) {
  if (!value) return "";
  const then = new Date(value).getTime();
  if (!Number.isFinite(then)) return fmtDate(value);
  const seconds = Math.round((Date.now() - then) / 1000);
  if (seconds < 45) return "just now";
  if (seconds < 3600) return `${Math.round(seconds / 60)}m ago`;
  if (seconds < 86400) return `${Math.round(seconds / 3600)}h ago`;
  if (seconds < 604800) return `${Math.round(seconds / 86400)}d ago`;
  return fmtDate(value);
}
function pct(value) { return `${Math.round(Number(value || 0) * 100)}%`; }
function basename(path) { return String(path || "").split(/[\\/]/).filter(Boolean).pop() || String(path || ""); }
function shortId(id) { return String(id || "").replace(/^(batch|dedup|job)-/, "").slice(0, 26); }
function isPhoto(item) { return item?.metadata?.kind === "photo"; }
function isVideo(item) { return item?.metadata?.kind === "video"; }
function isInferred(source) { return !!source && !["exif", "quicktime"].includes(source); }
function statusClass(status) {
  if (["completed", "succeeded", "approved"].includes(status)) return "approved";
  if (["failed", "partially_completed", "declined", "denied"].includes(status)) return "failed";
  if (["executing", "running", "queued"].includes(status)) return "executing";
  if (["cancelled"].includes(status)) return "cancelled";
  if (["rolled_back", "partially_rolled_back"].includes(status)) return "rolled_back";
  return "draft";
}
const isActiveJob = (job) => !["succeeded", "failed", "cancelled"].includes(job.status);
function planKindLabel(kind) { return kind === "archive_dedup" ? "archive dedup" : "landing import"; }
function statusLabel(status) { return String(status || "").replaceAll("_", " "); }
function fmtOffset(minutes) {
  const n = Number(minutes);
  if (!Number.isFinite(n)) return "";
  const sign = n < 0 ? "-" : "+";
  const abs = Math.abs(n);
  return `UTC${sign}${String(Math.floor(abs / 60)).padStart(2, "0")}:${String(abs % 60).padStart(2, "0")}`;
}
function flagLabel(flag) { return String(flag || "").replaceAll("_", " "); }

/* ------------------------------------------------------------------ */
/* API / feedback                                                      */
/* ------------------------------------------------------------------ */

function toast(message, isError = false) {
  const node = $("toast");
  node.textContent = message;
  node.className = `toast${isError ? " error" : ""}`;
  clearTimeout(toast._timer);
  toast._timer = setTimeout(() => node.classList.add("hidden"), isError ? 7000 : 3600);
}
function banner(message, isError = false) {
  const node = $("banner");
  node.textContent = message;
  node.className = `banner${isError ? " error" : ""}`;
}
function hideBanner() { $("banner").classList.add("hidden"); }

async function api(path, options = {}) {
  const opts = { ...options, headers: { ...(options.headers || {}) } };
  if (opts.body && typeof opts.body !== "string") {
    opts.headers["Content-Type"] = "application/json";
    opts.body = JSON.stringify(opts.body);
  }
  const res = await fetch(appUrl(path), opts);
  const text = await res.text();
  let data = null;
  if (text) { try { data = JSON.parse(text); } catch { data = text; } }
  if (!res.ok) {
    const rawMessage = data?.error?.message || (typeof data === "string" ? data : "") || "";
    const msg = rawMessage || res.statusText;
    if (res.status === 401) banner(`Authentication required: ${msg}`, true);
    const err = new Error(msg || `HTTP ${res.status}`);
    err.status = res.status;
    err.data = data;
    err.rawMessage = rawMessage;
    throw err;
  }
  return data;
}

/* ------------------------------------------------------------------ */
/* Boot                                                                */
/* ------------------------------------------------------------------ */

document.addEventListener("DOMContentLoaded", init);

async function init() {
  installIcons();
  bindChrome();
  bindKeyboard();
  hideBanner();

  const hash = parseHash();
  state.view = hash.view;
  state.selectedBatch = hash.plan;
  if (hash.plan) state.view = "runs";

  try {
    await loadConfig();
  } catch (err) { banner(err.message, true); }

  await refreshAll();
  if (state.selectedBatch) {
    const exists = state.plans.some((p) => p.batch_id === state.selectedBatch);
    if (!exists) {
      state.selectedBatch = null;
      state.plan = null;
    }
  }
  setView(state.view, { updateHash: false, clearSelection: false });

  setInterval(pollJobs, 1500);
  setInterval(refreshHistory, 15000);
  window.addEventListener("resize", () => closeOptionsMenu());
  document.addEventListener("click", (event) => {
    if ($("options-menu")?.classList.contains("hidden")) return;
    if ($("options-menu").contains(event.target) || $("options-button").contains(event.target)) return;
    closeOptionsMenu();
  });
}

function parseHash() {
  const raw = location.hash.replace(/^#/, "");
  if (!raw) return { view: "runs", plan: null };
  if (raw.startsWith("plan=")) {
    try { return { view: "runs", plan: decodeURIComponent(raw.slice(5)) }; }
    catch { return { view: "runs", plan: null }; }
  }
  if (raw.startsWith("view=")) {
    const params = new URLSearchParams(raw);
    const requested = params.get("view") || "";
    const view = VIEW_ALIASES[requested] || "runs";
    const plan = params.get("plan") || null;
    return { view: plan ? "runs" : view, plan };
  }
  return { view: "runs", plan: null };
}

async function loadConfig() {
  const [config, health, user] = await Promise.allSettled([
    api("/api/config"),
    api("/api/health"),
    api("/api/whoami"),
  ]);
  if (config.status === "fulfilled") state.config = config.value;
  if (health.status === "fulfilled") state.health = health.value;
  if (user.status === "fulfilled") state.user = user.value;
  renderHealth();
}

async function loadStorage() {
  try {
    state.storage = await api("/api/storage");
  } catch {
    state.storage = null;
  }
}

function renderHealth() {
  const h = state.health || {};
  const ok = h.status === "ok";
  $("health-dot").className = `status-dot ${ok ? "ok" : "bad"}`;
  $("health-text").textContent = ok ? "Service online" : "Service unavailable";
  $("health-meta").textContent = [
    h.version ? `v${h.version}` : null,
    h.auth_mode ? `${h.auth_mode} auth` : null,
    state.user?.username ? `as ${state.user.username}` : null,
  ].filter(Boolean).join(" · ");
}

/* ------------------------------------------------------------------ */
/* Chrome / navigation / shortcuts                                     */
/* ------------------------------------------------------------------ */

function bindChrome() {
  $("options-button").addEventListener("click", (event) => {
    event.stopPropagation();
    toggleOptionsMenu();
  });
  document.querySelectorAll(".nav-item").forEach((button) => {
    button.addEventListener("click", () => {
      setView(button.dataset.view);
      closeOptionsMenu();
    });
  });
  $("options-analyze-landing")?.addEventListener("click", () => {
    closeOptionsMenu();
    startAnalysis("landing");
  });
  $("options-analyze-archive")?.addEventListener("click", () => {
    closeOptionsMenu();
    startAnalysis("archive");
  });
  $("refresh").addEventListener("click", refreshAll);
  $("command-open").addEventListener("click", openCommand);
  $("command-input").addEventListener("input", () => { state.palette.index = 0; renderCommand(); });
  $("command").addEventListener("click", (event) => { if (event.target === $("command")) closeCommand(); });
  $("preview-close").addEventListener("click", closePreview);
  $("preview").addEventListener("click", (event) => { if (event.target === $("preview")) closePreview(); });
  $("detail").addEventListener("click", (event) => { if (event.target === $("detail")) closeDetail(); });
  bindFolderPicker();

  let searchTimer = null;
  $("global-search").addEventListener("input", (event) => {
    state.search = event.target.value.trim();
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      if (state.view === "runs") {
        renderPastRunsRegion();
        renderReview();
      } else if (state.view === "settings") {
        renderCurrentView();
      }
    }, 120);
  });
  $("global-search").addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.target.value = "";
      state.search = "";
      event.target.blur();
      if (state.view === "runs") { renderPastRunsRegion(); renderReview(); }
      else renderCurrentView();
    }
  });
  window.addEventListener("hashchange", async () => {
    const hash = parseHash();
    if (hash.plan) {
      const exists = state.plans.some((p) => p.batch_id === hash.plan);
      if (exists) await selectPlan(hash.plan, { updateHash: false });
      else setView("runs", { updateHash: false });
    } else if (VIEWS[hash.view]) {
      setView(hash.view, { updateHash: false });
    }
  });
}

function openOptionsMenu() {
  const menu = $("options-menu");
  if (!menu) return;
  menu.classList.remove("hidden");
  $("options-button").setAttribute("aria-expanded", "true");
}
function closeOptionsMenu() {
  const menu = $("options-menu");
  if (!menu || menu.classList.contains("hidden")) return;
  menu.classList.add("hidden");
  $("options-button")?.setAttribute("aria-expanded", "false");
}
function toggleOptionsMenu() {
  if ($("options-menu")?.classList.contains("hidden")) openOptionsMenu();
  else closeOptionsMenu();
}
function closeMobileDrawer() {
  closeOptionsMenu();
}

function bindKeyboard() {
  document.addEventListener("keydown", (event) => {
    const typing = isTyping(event.target);
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
      event.preventDefault(); openCommand(); return;
    }
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "b") {
      event.preventDefault(); toggleOptionsMenu(); return;
    }
    if (event.key === "Escape") {
      if (!$("options-menu").classList.contains("hidden")) { closeOptionsMenu(); return; }
      if (state.folderPicker && !$("folder-picker").classList.contains("hidden")) { closeFolderPicker(); return; }
      if (!$("preview").classList.contains("hidden")) { closePreview(); return; }
      if (!$("detail").classList.contains("hidden")) { closeDetail(); return; }
      if (!$("command").classList.contains("hidden")) { closeCommand(); return; }
    }
    if (typing) return;
    if (event.key === "/") { event.preventDefault(); $("global-search").focus(); return; }
    if (event.key === "?") {
      toast("Shortcuts: Ctrl/Cmd+K command palette · Ctrl/Cmd+B options · / search · g then r/s · Esc closes panels");
      return;
    }
    if (event.key === "g") {
      state.palette.seq = "g";
      clearTimeout(bindKeyboard._seqTimer);
      bindKeyboard._seqTimer = setTimeout(() => { state.palette.seq = ""; }, 900);
      return;
    }
    if (state.palette.seq === "g") {
      const map = { r: "runs", s: "settings" };
      const target = map[event.key.toLowerCase()];
      state.palette.seq = "";
      if (target) { event.preventDefault(); setView(target); }
    }
  });
}

function applyViewChrome(view) {
  document.querySelectorAll(".nav-item").forEach((button) => button.classList.toggle("active", button.dataset.view === view));
  document.querySelectorAll(".view").forEach((section) => section.classList.toggle("hidden", section.id !== `view-${view}`));
  updateHeader();
}

function updateHashForView(view) {
  if (view === "runs" && state.selectedBatch) {
    window.history.replaceState(null, "", `#plan=${encodeURIComponent(state.selectedBatch)}`);
  } else {
    window.history.replaceState(null, "", `#view=${view}`);
  }
}

function setView(view, { updateHash = true, clearSelection = true } = {}) {
  if (!VIEWS[view]) view = "runs";
  if (view === "runs" && clearSelection) {
    state.selectedBatch = null;
    state.run = null;
  }
  state.view = view;
  applyViewChrome(view);
  if (updateHash) updateHashForView(view);
  if (view === "runs") syncDisplayedPlan({ render: false });
  renderCurrentView();
  window.scrollTo({ top: 0, behavior: "instant" });
  closeMobileDrawer();
}

function updateHeader() {
  const meta = VIEWS[state.view] || VIEWS.runs;
  $("crumb-current").textContent = meta.title;
  $("view-title").textContent = meta.title;
  $("global-search").placeholder = meta.placeholder;
  if ($("global-search").value !== state.search) $("global-search").value = state.search;
}

function renderCurrentView() {
  if (state.view === "runs") renderRuns();
  else if (state.view === "settings") renderSettings();
  else { state.view = "runs"; renderRuns(); }
}

/* ------------------------------------------------------------------ */
/* Data refresh                                                        */
/* ------------------------------------------------------------------ */

const ACTIVE_PLAN_STATUSES = new Set(["draft", "approved", "executing"]);
const isPastPlanStatus = (status) => !ACTIVE_PLAN_STATUSES.has(status);

function landingFolderPath() {
  return state.config?.paths?.landing_zone || state.storage?.landing_zone || state.health?.landing_zone || "";
}
function archiveFolderPath() {
  return state.config?.paths?.archive_root || state.storage?.archive_root || state.health?.archive_root || "";
}

function currentPlanSummary() {
  const active = state.plans.filter((p) => ACTIVE_PLAN_STATUSES.has(p.status));
  if (!active.length) return null;
  active.sort((a, b) => (Date.parse(b.updated_at || b.created_at || 0) || 0) - (Date.parse(a.updated_at || a.created_at || 0) || 0));
  return active[0];
}

function shownPlanSummary() {
  if (state.selectedBatch) {
    const selected = state.plans.find((p) => p.batch_id === state.selectedBatch);
    if (selected) return selected;
  }
  return currentPlanSummary();
}

function shownPlanBatchId() {
  return shownPlanSummary()?.batch_id || null;
}

async function refreshAll() {
  await Promise.allSettled([
    loadConfig(),
    loadStorage(),
    loadPlans(),
    loadJobs({ render: false }),
    refreshHistory({ render: false }),
    loadSettings(),
  ]);
  renderCurrentView();
}

async function loadPlans() {
  try {
    const data = await api("/api/plans");
    state.plans = data.plans || [];
    if (state.selectedBatch && !state.plans.some((p) => p.batch_id === state.selectedBatch)) {
      state.selectedBatch = null;
      state.plan = null;
    }
    updateBadges();
    const target = shownPlanBatchId();
    if (target) await fetchPlan(target, { explicit: false, render: false });
    else { state.plan = null; state.selectedItems.clear(); }
  } catch (err) { banner(err.message, true); }
}

async function fetchPlan(batchId, { render = true, explicit = false } = {}) {
  try {
    const plan = await api(`/api/plans/${encodeURIComponent(batchId)}`);
    state.plan = plan;
    if (explicit) state.selectedBatch = batchId;
    if (state.planInitFor !== plan.batch_id) {
      state.planInitFor = plan.batch_id;
      state.collapsedClusters = new Set((plan.clusters || []).map((c) => c.id));
      const firstLow = (plan.clusters || []).find((c) => c.low_confidence);
      if (firstLow) state.collapsedClusters.delete(firstLow.id);
    }
    state.selectedItems = new Set([...state.selectedItems].filter((id) => plan.items?.some((i) => i.id === id)));
    updateBadges();
    if (render && state.view === "runs") renderReview();
    return plan;
  } catch (err) {
    if (explicit) toast(err.message, true);
    return null;
  }
}

async function syncDisplayedPlan({ render = false } = {}) {
  const target = shownPlanBatchId();
  if (!target) {
    state.plan = null;
    state.selectedItems.clear();
    return null;
  }
  if (state.plan?.batch_id === target) return state.plan;
  if (state.planFetching === target && state.planFetchPromise) return state.planFetchPromise;
  state.planFetching = target;
  state.planFetchPromise = fetchPlan(target, { explicit: false, render }).finally(() => {
    if (state.planFetching === target) {
      state.planFetching = null;
      state.planFetchPromise = null;
    }
  });
  return state.planFetchPromise;
}

async function selectPlan(batchId, { switchView = true, updateHash = true, scroll = true } = {}) {
  const plan = await fetchPlan(batchId, { render: false, explicit: true });
  if (!plan) return;
  state.selectedItems.clear();
  state.run = null;
  if (switchView) {
    state.view = "runs";
    applyViewChrome("runs");
  }
  if (updateHash) window.history.replaceState(null, "", `#plan=${encodeURIComponent(batchId)}`);
  if (switchView) {
    renderCurrentView();
    if (scroll) {
      requestAnimationFrame(() => {
        const focus = $("run-focus");
        if (focus) focus.scrollIntoView({ behavior: "smooth", block: "start" });
        else window.scrollTo({ top: 0, behavior: "instant" });
      });
    }
  }
  closeMobileDrawer();
}

async function showCurrentRun() {
  state.selectedBatch = null;
  state.run = null;
  if (state.view === "runs") window.history.replaceState(null, "", "#view=runs");
  await syncDisplayedPlan({ render: false });
  renderCurrentView();
  requestAnimationFrame(() => $("run-focus")?.scrollIntoView({ behavior: "smooth", block: "start" }));
}

function jobsSignature(jobs) {
  return (jobs || []).map((j) => `${j.id}:${j.status}:${j.stage}:${j.done}:${j.total}:${j.message || ""}:${j.error || ""}:${j.events?.length || 0}`).join("|");
}
function runsSignature(runs) {
  return (runs || []).map((r) => `${r.batch_id}:${r.status}:${r.items}:${r.failures}:${r.updated_at || r.created_at || ""}`).join("|");
}

async function loadJobs({ render = true } = {}) {
  try {
    const before = jobsSignature(state.jobs);
    state.jobs = await api("/api/jobs");
    updateBadges();
    if (render && state.view === "runs" && before !== jobsSignature(state.jobs)) {
      renderActiveJobsRegion();
      renderSessionActivityRegion();
    }
  } catch { /* polling is best-effort */ }
}

async function pollJobs() {
  const beforeStatus = new Map(state.jobs.map((j) => [j.id, j.status]));
  const beforeSig = jobsSignature(state.jobs);
  await loadJobs({ render: false });
  let terminalChange = false;
  for (const job of state.jobs) {
    const was = beforeStatus.get(job.id) ?? state.jobStatus.get(job.id);
    if (was && was !== job.status && ["succeeded", "failed", "cancelled"].includes(job.status)) {
      terminalChange = true;
      if (job.status === "succeeded") toast(`${job.kind.replaceAll("_", " ")} completed${job.plan_id ? ` — ${shortId(job.plan_id)}` : ""}.`);
      else if (job.status === "cancelled") toast(`${job.kind.replaceAll("_", " ")} cancelled.`);
      else toast(`${job.kind.replaceAll("_", " ")} failed: ${job.error || job.message}`, true);
    }
    state.jobStatus.set(job.id, job.status);
  }
  const afterSig = jobsSignature(state.jobs);
  if (terminalChange) {
    await Promise.allSettled([loadPlans(), refreshHistory({ render: false }), loadStorage()]);
    if (state.run?.batch_id) {
      try { state.run = await api(`/api/runs/${encodeURIComponent(state.run.batch_id)}`); }
      catch { /* run detail refresh is best-effort */ }
    }
    if (state.view === "runs") renderCurrentView();
  } else if (beforeSig !== afterSig) {
    if (state.view === "runs") {
      renderActiveJobsRegion();
      renderSessionActivityRegion();
    }
  }
}

async function refreshHistory({ render = true } = {}) {
  try {
    const before = runsSignature(state.runs);
    const data = await api("/api/runs");
    state.runs = data.runs || [];
    updateBadges();
    if (render && state.view === "runs" && before !== runsSignature(state.runs)) renderPastRunsRegion();
  } catch { /* best-effort */ }
}

function updateBadges() {
  const drafts = state.plans.filter((p) => p.status === "draft");
  const pending = drafts.reduce((n, p) => n + (p.summary?.pending || 0), 0);
  const low = drafts.reduce((n, p) => n + (p.summary?.low_confidence_clusters || 0), 0);
  const running = state.jobs.filter(isActiveJob).length;
  const badge = $("nav-runs-badge");
  if (!badge) return;
  const count = drafts.length + running;
  badge.textContent = count ? String(count) : "";
  badge.classList.toggle("hidden", count === 0);
  badge.classList.toggle("warn", count > 0 && (pending > 0 || low > 0 || running > 0));
}

async function cancelJob(job) {
  try {
    await api(`/api/jobs/${encodeURIComponent(job.id)}/cancel`, { method: "POST", body: {} });
    toast(`Cancelling ${job.kind.replaceAll("_", " ")} — it will stop after the current step.`);
    await loadJobs({ render: false });
    renderCurrentView();
  } catch (err) {
    toast(err.message, true);
  }
}

function isNoMediaError(err) {
  if (err?.status !== 409) return false;
  const raw = String(err.rawMessage || "").trim();
  if (!raw) return true;
  return /no eligible|empty|no media|no files|nothing to analyze|contains no/i.test(raw) || /no eligible|empty|no media|no files/i.test(String(err.message || ""));
}

async function startAnalysis(kind, { skipStorageCheck = false } = {}) {
  const target = kind === "archive" ? "archive" : "landing";
  const label = target === "archive" ? "Archive" : "Landing";
  if (!skipStorageCheck) {
    await loadStorage();
    const s = state.storage;
    if (s) {
      const exists = target === "archive" ? s.archive_exists : s.landing_exists;
      const hasMedia = target === "archive" ? s.archive_has_media : s.landing_has_media;
      if (!exists || !hasMedia) {
        const reason = !exists
          ? `${label} folder doesn't exist — choose a folder that contains photos/videos.`
          : `${label} folder is empty — choose a folder that contains photos/videos.`;
        openFolderPicker({
          target,
          mode: "save",
          flowKind: kind,
          reason,
          currentPath: target === "archive" ? archiveFolderPath() : landingFolderPath(),
        });
        return;
      }
    }
  }
  try {
    const apiPath = target === "archive" ? "/api/analyze-archive" : "/api/analyze";
    const jobLabel = target === "archive" ? "archive dedup scan" : "landing analysis";
    const job = await api(apiPath, { method: "POST", body: {} });
    toast(`${jobLabel} started (${job.id}). Analysis is read-only; nothing moves until you approve.`);
    state.selectedBatch = null;
    state.run = null;
    if (state.view !== "runs") {
      state.view = "runs";
      applyViewChrome("runs");
    }
    window.history.replaceState(null, "", "#view=runs");
    await loadJobs({ render: false });
    renderCurrentView();
    requestAnimationFrame(() => $("active-jobs-region")?.scrollIntoView({ behavior: "smooth", block: "start" }));
  } catch (err) {
    if (isNoMediaError(err)) {
      await loadStorage();
      const reason = `${label} folder is empty — choose a folder that contains photos/videos.`;
      openFolderPicker({
        target,
        mode: "save",
        flowKind: kind,
        reason,
        currentPath: target === "archive" ? archiveFolderPath() : landingFolderPath(),
      });
      return;
    }
    toast(err.message, true);
  }
}

/* ------------------------------------------------------------------ */
/* Runs                                                                */
/* ------------------------------------------------------------------ */

function renderRuns() {
  const box = $("view-runs");
  clear(box);
  box.append(el("div", { class: "page-head runs-page-head" },
    el("div", null,
      el("h1", { text: "Runs" }),
      el("p", { text: "Analyze media, review the proposed plan, approve it, and execute. Nothing moves until you approve." }),
    ),
    el("div", { class: "row gap wrap" },
      el("button", { class: "btn primary", type: "button", onclick: () => startAnalysis("landing"), text: "Analyze landing" }),
      el("button", { class: "btn secondary", type: "button", onclick: () => startAnalysis("archive"), text: "Scan archive" }),
    ),
  ));
  box.append(renderStorageCards());
  box.append(el("div", { id: "active-jobs-region" }, renderActiveJobsContent()));
  const focus = el("section", { id: "run-focus", class: "run-focus" });
  box.append(focus);
  renderRunFocus(focus);
  const past = el("section", { id: "past-runs", class: "panel past-runs" });
  box.append(past);
  renderPastRuns(past);
  const session = el("div", { id: "session-activity-region" });
  box.append(session);
  renderSessionActivityRegion();
}

function storageStatusFor(target) {
  const s = state.storage;
  if (!s) return { label: "Status unknown", cls: "" };
  const exists = target === "archive" ? s.archive_exists : s.landing_exists;
  const hasMedia = target === "archive" ? s.archive_has_media : s.landing_has_media;
  if (exists === false) return { label: "Folder missing", cls: "failed" };
  if (hasMedia === true) return { label: "Media found", cls: "completed" };
  if (hasMedia === false) return { label: "No media", cls: "draft" };
  return { label: exists ? "Folder ready" : "Folder missing", cls: exists ? "approved" : "failed" };
}

function storageCard(target, title, desc, path) {
  const status = storageStatusFor(target);
  const changeFolder = () => openFolderPicker({
    target,
    mode: "save",
    currentPath: path,
    reason: target === "archive"
      ? "Choose the folder where sorted files are stored."
      : "Choose the source folder for new photos and videos.",
  });
  return el("article", {
    class: "storage-card is-editable",
    dataset: { folder: target },
    title: `Click to change the ${title.toLowerCase()}`,
    onclick: (event) => {
      if (event.target.closest("button")) return;
      changeFolder();
    },
  },
    el("div", { class: "storage-card-top" },
      el("div", { class: "storage-card-title" }, iconSvg("folder", 14), el("span", { text: title })),
      el("button", {
        class: "btn tiny secondary storage-change",
        type: "button",
        onclick: changeFolder,
        text: "Change",
      }),
    ),
    el("button", {
      class: "storage-path",
      type: "button",
      title: `Change ${title.toLowerCase()}`,
      "aria-label": `Change ${title.toLowerCase()} (${path || "not set"})`,
      onclick: changeFolder,
    },
      el("span", { class: "storage-path-text", text: path || "Not set" }),
      el("span", { class: "storage-path-edit", "aria-hidden": "true", text: "✎" }),
    ),
    el("div", { class: "storage-card-foot" },
      el("span", { class: `pill ${status.cls}`, text: status.label }),
      el("span", { class: "muted tiny storage-desc", text: desc }),
    ),
  );
}

function renderStorageCards() {
  return el("div", { class: "storage-cards" },
    storageCard("landing", "Landing folder", "Source folder for new photos and videos.", landingFolderPath()),
    storageCard("archive", "Archive folder", "Destination folder for sorted files.", archiveFolderPath()),
  );
}

/* Folder picker modal -------------------------------------------------- */

function folderPathFor(target) {
  return target === "archive" ? archiveFolderPath() : landingFolderPath();
}

function bindFolderPicker() {
  if (!$("folder-picker")) return;
  $("folder-picker-close").addEventListener("click", () => closeFolderPicker());
  $("folder-cancel").addEventListener("click", () => closeFolderPicker());
  $("folder-picker").addEventListener("click", (event) => { if (event.target === $("folder-picker")) closeFolderPicker(); });
  $("folder-up").addEventListener("click", () => {
    const parent = state.folderPicker?.data?.parent;
    if (parent) loadFolderPicker(parent);
  });
  $("folder-home").addEventListener("click", () => {
    const home = state.folderPicker?.data?.home;
    loadFolderPicker(home || "");
  });
  $("folder-go").addEventListener("click", () => {
    const value = $("folder-path-input").value.trim();
    loadFolderPicker(value);
  });
  attachPathAutocomplete($("folder-path-input"), {
    onSelect: (entry) => loadFolderPicker(entry.path),
    onEnter: (value) => loadFolderPicker(value),
  });
  $("folder-choose").addEventListener("click", chooseFolder);
}

let pathAutocompleteCounter = 0;

function splitPathForAutocomplete(value) {
  const raw = String(value || "").trim();
  if (!raw) return { dir: ".", prefix: "" };
  const index = Math.max(raw.lastIndexOf("/"), raw.lastIndexOf("\\"));
  if (index === -1) return { dir: ".", prefix: raw };
  return { dir: raw.slice(0, index + 1) || "/", prefix: raw.slice(index + 1) };
}

function attachPathAutocomplete(input, options = {}) {
  if (!input || input.dataset.pathAutocomplete === "1") return;
  input.dataset.pathAutocomplete = "1";
  const wrap = input.closest(".path-input-wrap") || input.parentElement;
  if (!wrap) return;
  wrap.classList.add("path-input-wrap");
  let menu = wrap.querySelector(".path-suggestions");
  if (!menu) {
    menu = el("div", { class: "path-suggestions hidden", role: "listbox", "aria-label": "Folder suggestions" });
    wrap.append(menu);
  }
  if (!menu.id) menu.id = `path-suggestions-${++pathAutocompleteCounter}`;
  input.setAttribute("autocomplete", "off");
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-autocomplete", "list");
  input.setAttribute("aria-expanded", "false");
  input.setAttribute("aria-controls", menu.id);

  let timer = null;
  let requestSeq = 0;
  let items = [];
  let active = -1;

  const closeMenu = () => {
    clearTimeout(timer);
    requestSeq += 1;
    menu.classList.add("hidden");
    clear(menu);
    items = [];
    active = -1;
    input.setAttribute("aria-expanded", "false");
  };

  const renderMenu = () => {
    clear(menu);
    if (!items.length) {
      menu.classList.add("hidden");
      input.setAttribute("aria-expanded", "false");
      active = -1;
      return;
    }
    menu.classList.remove("hidden");
    input.setAttribute("aria-expanded", "true");
    items.forEach((entry, index) => {
      menu.append(el("button", {
        class: `path-suggestion ${index === active ? "active" : ""}`,
        type: "button",
        role: "option",
        title: entry.path,
        onmousedown: (event) => event.preventDefault(),
        onclick: () => chooseSuggestion(index),
      },
        iconSvg("folder", 14),
        el("span", { class: "path-suggestion-name", text: entry.name }),
        el("span", { class: "path-suggestion-path", text: entry.path }),
      ));
    });
  };

  const chooseSuggestion = (index) => {
    const entry = items[index];
    if (!entry) return;
    input.value = entry.path;
    closeMenu();
    if (typeof options.onSelect === "function") options.onSelect(entry);
    else input.dispatchEvent(new Event("change", { bubbles: true }));
  };

  const fetchSuggestions = async () => {
    const value = input.value;
    if (!value.trim()) {
      closeMenu();
      return;
    }
    const { dir, prefix } = splitPathForAutocomplete(value);
    const seq = ++requestSeq;
    try {
      const data = await api(`/api/directories?path=${encodeURIComponent(dir)}`);
      if (seq !== requestSeq || document.activeElement !== input) return;
      const needle = prefix.toLowerCase();
      items = (data.entries || [])
        .filter((entry) => entry.name.toLowerCase().startsWith(needle))
        .slice(0, 12);
      active = -1;
      renderMenu();
    } catch {
      if (seq === requestSeq) {
        items = [];
        active = -1;
        renderMenu();
      }
    }
  };

  input.addEventListener("input", () => {
    clearTimeout(timer);
    if (!input.value.trim()) {
      closeMenu();
      return;
    }
    if (items.length) {
      active = -1;
      items = [];
      renderMenu();
    }
    timer = setTimeout(fetchSuggestions, 110);
  });

  input.addEventListener("keydown", (event) => {
    const open = !menu.classList.contains("hidden") && items.length > 0;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (!open) {
        clearTimeout(timer);
        fetchSuggestions();
        return;
      }
      active = (active + 1) % items.length;
      renderMenu();
      return;
    }
    if (event.key === "ArrowUp") {
      if (!open) return;
      event.preventDefault();
      active = active <= 0 ? items.length - 1 : active - 1;
      renderMenu();
      return;
    }
    if (event.key === "Tab" && open && active >= 0) {
      event.preventDefault();
      chooseSuggestion(active);
      return;
    }
    if (event.key === "Enter") {
      if (open && active >= 0) {
        event.preventDefault();
        chooseSuggestion(active);
        return;
      }
      closeMenu();
      if (typeof options.onEnter === "function") {
        event.preventDefault();
        options.onEnter(input.value.trim());
      }
      return;
    }
    if (event.key === "Escape" && open) {
      event.preventDefault();
      event.stopPropagation();
      closeMenu();
    }
  });

  input.addEventListener("blur", () => {
    setTimeout(() => {
      if (document.activeElement !== input) closeMenu();
    }, 120);
  });
}

function openFolderPicker({ target, mode = "save", flowKind = null, currentPath = null, reason = "", fieldInputId = null } = {}) {
  const id = target === "archive" ? "archive" : "landing";
  const returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  state.folderPicker = {
    target: id,
    mode,
    flowKind,
    fieldInputId,
    data: null,
    path: currentPath || "",
    loading: false,
    seq: 0,
    returnFocus,
  };
  $("folder-picker-title").textContent = id === "archive" ? "Choose archive folder" : "Choose landing folder";
  $("folder-picker-reason").textContent = reason || (id === "archive"
    ? "Choose the folder where sorted files are stored."
    : "Choose the folder where new photos and videos arrive.");
  setFolderPickerError("");
  $("folder-path-input").value = "";
  $("folder-selected-path").textContent = "—";
  clear($("folder-list"));
  $("folder-up").disabled = true;
  $("folder-choose").disabled = true;
  $("folder-choose").textContent = "Choose this folder";
  $("folder-picker").classList.remove("hidden");
  const startPath = currentPath || folderPathFor(id);
  loadFolderPicker(startPath, { initial: true });
  setTimeout(() => $("folder-path-input")?.focus(), 30);
}

function closeFolderPicker({ restoreFocus = true } = {}) {
  const ctx = state.folderPicker;
  $("folder-picker")?.classList.add("hidden");
  state.folderPicker = null;
  if ($("folder-list")) clear($("folder-list"));
  if (restoreFocus && ctx?.returnFocus && document.contains(ctx.returnFocus)) {
    try { ctx.returnFocus.focus({ preventScroll: true }); } catch { /* ignore */ }
  }
}

function restorePickerFocus(target) {
  const candidates = [
    document.querySelector(`.storage-card[data-folder="${target}"] .storage-change`),
    $("options-button"),
    document.querySelector(".nav-item.active"),
  ];
  for (const node of candidates) {
    if (node && document.contains(node)) {
      try { node.focus({ preventScroll: true }); } catch { /* ignore */ }
      return;
    }
  }
}

function setFolderPickerError(message) {
  const node = $("folder-picker-error");
  if (!node) return;
  node.textContent = message || "";
  node.classList.toggle("hidden", !message);
}

async function loadFolderPicker(path, { initial = false } = {}) {
  const ctx = state.folderPicker;
  if (!ctx) return;
  const requested = String(path ?? "").trim();
  ctx.seq += 1;
  const seq = ctx.seq;
  ctx.loading = true;
  setFolderPickerError("");
  const list = $("folder-list");
  clear(list);
  list.append(el("div", { class: "folder-empty", text: "Loading folders…" }));
  $("folder-choose").disabled = true;

  const applyData = (data) => {
    if (state.folderPicker !== ctx || seq !== ctx.seq) return false;
    ctx.data = data;
    ctx.path = data.path || requested;
    ctx.loading = false;
    $("folder-path-input").value = ctx.path;
    $("folder-selected-path").textContent = ctx.path || "—";
    $("folder-up").disabled = !data.parent;
    $("folder-up").title = data.parent ? `Up to ${data.parent}` : "No parent folder";
    renderFolderCrumbs(ctx.path);
    renderFolderList(data.entries || []);
    $("folder-choose").disabled = !ctx.path;
    return true;
  };

  try {
    const query = requested ? `?path=${encodeURIComponent(requested)}` : "";
    const data = await api(`/api/directories${query}`);
    if (state.folderPicker !== ctx || seq !== ctx.seq) return;
    applyData(data);
  } catch (err) {
    if (state.folderPicker !== ctx || seq !== ctx.seq) return;
    ctx.loading = false;
    if (initial && requested) {
      try {
        const fallback = await api("/api/directories");
        if (state.folderPicker !== ctx || seq !== ctx.seq) return;
        applyData(fallback);
        setFolderPickerError(`Could not open ${requested}. Showing ${fallback.path || "the home folder"} instead.`);
        return;
      } catch { /* fall through to error below */ }
    }
    setFolderPickerError(err.message || "Could not read this folder.");
    if (ctx.data) {
      $("folder-path-input").value = ctx.path || "";
      renderFolderList(ctx.data.entries || []);
      $("folder-choose").disabled = !ctx.path;
    } else {
      clear(list);
      list.append(el("div", { class: "folder-empty", text: "Unable to list folders here." }));
    }
    renderFolderCrumbs(ctx.path || "");
  }
}

function renderFolderCrumbs(path) {
  const box = clear($("folder-crumbs"));
  let normalized = String(path || "").replace(/\\/g, "/");
  if (normalized.length > 1) normalized = normalized.replace(/\/+$/, "");
  if (!normalized) return;
  if (normalized === "/") {
    box.append(el("button", { class: "folder-crumb", type: "button", title: "/", onclick: () => loadFolderPicker("/"), text: "/" }));
    return;
  }
  const isUnix = normalized.startsWith("/");
  const parts = normalized.split("/").filter(Boolean);
  let built = isUnix ? "/" : "";
  const crumbs = [];
  if (isUnix) crumbs.push({ label: "/", path: "/" });
  for (const part of parts) {
    if (!built) built = part;
    else if (built.endsWith("/")) built = `${built}${part}`;
    else built = `${built}/${part}`;
    crumbs.push({ label: part, path: built });
  }
  crumbs.forEach((crumb, index) => {
    if (index > 0) box.append(el("span", { class: "folder-crumb-sep", text: "›" }));
    box.append(el("button", {
      class: "folder-crumb",
      type: "button",
      title: crumb.path,
      onclick: () => loadFolderPicker(crumb.path),
      text: crumb.label,
    }));
  });
}

function renderFolderList(entries) {
  const list = clear($("folder-list"));
  if (!entries.length) {
    list.append(el("div", { class: "folder-empty", text: "No subfolders here. You can still choose this folder." }));
    return;
  }
  for (const entry of entries) {
    list.append(el("button", {
      class: "folder-entry",
      type: "button",
      role: "option",
      title: entry.path,
      onclick: () => loadFolderPicker(entry.path),
    },
      iconSvg("folder", 15),
      el("span", { class: "folder-name", text: entry.name }),
    ));
  }
}

async function saveFolderPath(target, path) {
  const fresh = await api("/api/settings");
  const settings = fresh?.settings || state.settings;
  if (!settings) throw new Error("Settings are unavailable.");
  const payload = structuredClone(settings);
  if (!payload.paths || typeof payload.paths !== "object") payload.paths = {};
  const key = target === "archive" ? "archive_root" : "landing_zone";
  payload.paths[key] = path;
  const result = await api("/api/settings", { method: "PUT", body: payload });
  state.settings = result?.settings || payload;
  state.settingsMeta = { ...(state.settingsMeta || {}), ...(fresh || {}), ...(result || {}) };
  if (result?.archive_structure) state.archiveStructure = result.archive_structure;
  await loadConfig();
  await Promise.allSettled([
    loadStorage(),
    loadSettings(),
    loadPlans(),
    loadJobs({ render: false }),
    refreshHistory({ render: false }),
  ]);
  updateHeader();
  return {
    settings: state.settings,
    archiveStructure: result?.archive_structure || null,
    archiveStructureApplied: !!result?.archive_structure_applied,
  };
}

async function chooseFolder() {
  const ctx = state.folderPicker;
  if (!ctx || ctx.loading) return;
  const chosen = ctx.path || $("folder-path-input").value.trim();
  if (!chosen) {
    setFolderPickerError("Choose a folder first.");
    return;
  }
  if (ctx.mode === "field") {
    const input = (ctx.fieldInputId && document.getElementById(ctx.fieldInputId))
      || document.querySelector(`[data-setting-path="paths.${ctx.target === "archive" ? "archive_root" : "landing_zone"}"]`);
    if (input) {
      input.value = chosen;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    }
    toast(`${ctx.target === "archive" ? "Archive" : "Landing"} folder selected. Save settings to apply.`);
    closeFolderPicker();
    return;
  }
  const button = $("folder-choose");
  if (button) { button.disabled = true; button.textContent = "Applying…"; }
  setFolderPickerError("");
  const flowKind = ctx.flowKind;
  const target = ctx.target;
  try {
    const saved = await saveFolderPath(target, chosen);
    closeFolderPicker({ restoreFocus: false });
    if (saved?.archiveStructureApplied && saved.archiveStructure?.folder_template) {
      toast(`${target === "archive" ? "Archive" : "Landing"} folder updated. Detected archive layout ${saved.archiveStructure.folder_template} and updated folder patterns.`);
    } else {
      toast(`${target === "archive" ? "Archive" : "Landing"} folder updated.`);
    }
    if (state.view === "runs") renderCurrentView();
    else if (state.view === "settings") renderSettings();
    if (flowKind) {
      const s = state.storage;
      const hasMedia = s ? (target === "archive" ? s.archive_has_media : s.landing_has_media) : true;
      if (hasMedia) {
        await startAnalysis(flowKind, { skipStorageCheck: true });
      } else {
        const label = target === "archive" ? "Archive" : "Landing";
        toast(`${label} folder has no photos or videos yet. Add media or choose another folder, then run again.`);
      }
    }
    restorePickerFocus(target);
  } catch (err) {
    setFolderPickerError(err.message || "Could not save folder.");
    toast(err.message || "Could not save folder.", true);
    if (button) { button.disabled = false; button.textContent = "Choose this folder"; }
  }
}

/* Active jobs / session activity -------------------------------------- */

function renderActiveJobsContent() {
  const active = state.jobs.filter(isActiveJob);
  if (!active.length) return null;
  return el("section", { class: "panel active-jobs-panel" },
    el("div", { class: "panel-head" },
      el("div", null,
        el("h3", { text: "In progress" }),
        el("p", { text: "Active job progress for this session. Jobs run one at a time." }),
      ),
    ),
    el("div", { class: "jobs-list" }, ...active.map((job) => renderJobCard(job, true))),
  );
}

function renderActiveJobsRegion() {
  const region = $("active-jobs-region");
  if (!region) return;
  clear(region);
  const content = renderActiveJobsContent();
  if (content) region.append(content);
}

function renderSessionActivityContent() {
  const finished = state.jobs
    .filter((job) => !isActiveJob(job))
    .sort((a, b) => (Date.parse(b.finished_at || b.created_at || 0) || 0) - (Date.parse(a.finished_at || a.created_at || 0) || 0));
  if (!finished.length) return null;
  const details = el("details", { class: "panel session-activity" },
    el("summary", null,
      el("span", { text: "Session activity" }),
      el("span", { class: "muted tiny", text: `${finished.length} finished job${finished.length === 1 ? "" : "s"}` }),
    ),
  );
  const body = el("div", { class: "activity-list session-activity-body" });
  for (const job of finished.slice(0, 25)) {
    const planExists = job.plan_id && state.plans.some((p) => p.batch_id === job.plan_id);
    body.append(el("div", { class: "activity-row" },
      el("span", { class: `status-dot ${job.status === "succeeded" ? "ok" : job.status === "failed" ? "bad" : ""}` }),
      el("div", { class: "activity-copy" },
        el("div", { class: "activity-title row gap wrap" },
          el("span", { text: job.kind.replaceAll("_", " ") }),
          el("span", { class: `pill ${statusClass(job.status)}`, text: job.status }),
        ),
        el("div", { class: "activity-sub", text: job.error || job.message || job.stage }),
      ),
      planExists ? el("button", { class: "btn tiny ghost", type: "button", onclick: () => selectPlan(job.plan_id), text: shortId(job.plan_id) }) : null,
      el("span", { class: "muted tiny", text: relativeDate(job.finished_at || job.created_at) }),
    ));
  }
  details.append(body);
  return details;
}

function renderSessionActivityRegion() {
  const region = $("session-activity-region");
  if (!region) return;
  const openWas = !!region.querySelector("details")?.open;
  clear(region);
  const content = renderSessionActivityContent();
  if (content) {
    if (openWas) content.setAttribute("open", "");
    region.append(content);
  }
}

/* Current / past plan focus ------------------------------------------ */

function renderRunFocus(container) {
  const summary = shownPlanSummary();
  const pastSelected = !!summary && isPastPlanStatus(summary.status);
  const activeJobs = state.jobs.filter(isActiveJob);
  const current = currentPlanSummary();
  clear(container);
  container.className = "run-focus";
  container.append(el("div", { class: "run-focus-head" },
    el("div", { class: "run-focus-copy" },
      el("div", { class: "run-focus-kicker", text: pastSelected ? "Past run" : "Current run" }),
      el("h2", { text: pastSelected ? "Past run" : "Current run" }),
      el("p", { class: "muted small", text: pastSelected
        ? "Read-only view of an earlier run. Review decisions are locked; rollback and reopen remain available where applicable."
        : "Review and correct the proposed plan before approving it. Analysis never moves files." }),
    ),
    el("div", { class: "row gap wrap" },
      pastSelected && current ? el("button", { class: "btn secondary tiny", type: "button", onclick: showCurrentRun, text: "Back to current run" }) : null,
      pastSelected ? el("button", { class: "btn ghost tiny", type: "button", onclick: showCurrentRun, text: "Close past run" }) : null,
    ),
  ));

  if (!summary) {
    if (activeJobs.length) {
      container.append(el("div", { class: "panel empty-run-state compact" },
        el("div", { class: "empty-state" },
          el("h2", { text: "Waiting for the active job" }),
          el("p", { text: "The new plan will appear here as soon as the analysis completes." }),
        ),
      ));
    } else {
      container.append(el("div", { class: "panel empty-run-state" },
        el("div", { class: "empty-state" },
          el("h2", { text: "Nothing waiting for review" }),
          el("p", { text: "Analyze the landing folder to import new media, or scan the archive for duplicates. Analysis is read-only; nothing moves until you approve a plan." }),
          el("div", { class: "row gap wrap empty-actions" },
            el("button", { class: "btn primary", type: "button", onclick: () => startAnalysis("landing"), text: "Analyze landing" }),
            el("button", { class: "btn secondary", type: "button", onclick: () => startAnalysis("archive"), text: "Scan archive" }),
          ),
        ),
      ));
    }
    return;
  }

  const target = summary.batch_id;
  if (!state.plan || state.plan.batch_id !== target) {
    syncDisplayedPlan({ render: false }).then((plan) => {
      if (plan && state.plan?.batch_id === target && state.view === "runs" && $("run-focus")) {
        renderReview();
      } else if (!plan && state.view === "runs" && $("run-focus")) {
        const loading = $("run-focus").querySelector(".empty-run-state .empty-state");
        if (loading) loading.textContent = "Could not load this plan. Try Refresh.";
      }
    });
    container.append(el("div", { class: "panel empty-run-state compact" }, el("div", { class: "empty-state", text: "Loading plan…" })));
    return;
  }
  container.append(renderReviewContent(state.plan, { past: pastSelected }));
  setupPlannedTreeAutoExpand();
}

/* Past runs / run records -------------------------------------------- */

function combinedPastEntries() {
  const pastPlans = new Map(state.plans.filter((p) => isPastPlanStatus(p.status)).map((p) => [p.batch_id, p]));
  const runMap = new Map(state.runs.filter((r) => r.status !== "executing").map((r) => [r.batch_id, r]));
  const ids = new Set([...pastPlans.keys(), ...runMap.keys()]);
  const query = state.search.toLowerCase();
  const entries = [];
  for (const batchId of ids) {
    const plan = pastPlans.get(batchId) || null;
    const run = runMap.get(batchId) || null;
    if (!plan && !run) continue;
    const kind = plan ? plan.kind : "run";
    const hay = [
      batchId, kind, plan?.status, run?.status, run?.mode,
      plan?.landing_zone, plan?.archive_root, run?.archive_root,
    ].filter(Boolean).join(" ").toLowerCase();
    if (query && !hay.includes(query)) continue;
    const status = run?.status || plan?.status || "completed";
    const dateValue = [run?.updated_at, run?.created_at, plan?.updated_at, plan?.created_at]
      .filter(Boolean)
      .sort((a, b) => (Date.parse(b) || 0) - (Date.parse(a) || 0))[0] || null;
    const items = run?.items ?? plan?.summary?.items ?? 0;
    const failures = run?.failures ?? 0;
    entries.push({ batchId, plan, run, kind, status, dateValue, items, failures });
  }
  entries.sort((a, b) => (Date.parse(b.dateValue || 0) || 0) - (Date.parse(a.dateValue || 0) || 0));
  return entries;
}

function renderPastRunRow(entry) {
  const selected = state.selectedBatch === entry.batchId || state.run?.batch_id === entry.batchId;
  const mainOnClick = () => {
    if (entry.plan) selectPlan(entry.batchId, { scroll: true });
    else openRunRecord(entry.batchId);
  };
  const kindLabel = entry.plan ? planKindLabel(entry.plan.kind) : "run record";
  const kindClass = entry.plan ? entry.plan.kind : "neutral";
  const metaBits = [`${entry.items} item${entry.items === 1 ? "" : "s"}`];
  if (entry.failures > 0) metaBits.push(`${entry.failures} failure${entry.failures === 1 ? "" : "s"}`);
  return el("div", { class: `past-run-row ${selected ? "selected" : ""}` },
    el("button", { class: "past-run-main", type: "button", title: entry.batchId, onclick: mainOnClick },
      el("span", { class: `pill ${kindClass}`, text: kindLabel }),
      el("span", { class: "past-run-id", text: shortId(entry.batchId) }),
      el("span", { class: `pill ${statusClass(entry.status)}`, text: statusLabel(entry.status) }),
      el("span", { class: "past-run-date", title: fmtDate(entry.dateValue), text: relativeDate(entry.dateValue) || "—" }),
      el("span", { class: "past-run-meta" }, ...metaBits.map((text) => el("span", { text }))),
    ),
    entry.plan && entry.run ? el("button", {
      class: "btn tiny ghost past-run-record",
      type: "button",
      onclick: (event) => { event.stopPropagation(); openRunRecord(entry.batchId); },
      text: "Run record",
    }) : null,
  );
}

function renderPastRuns(container) {
  clear(container);
  container.className = "panel past-runs";
  const entries = combinedPastEntries();
  container.append(el("div", { class: "panel-head" },
    el("div", null,
      el("h3", { text: "Past runs" }),
      el("p", { text: "Completed, declined, and rolled-back plans, plus durable run records." }),
    ),
    el("span", { class: "muted small", text: `${entries.length} shown` }),
  ));
  if (state.run) container.append(renderRunDetail(state.run));
  const list = el("div", { class: "past-runs-list" });
  if (!entries.length) {
    list.append(el("div", { class: "empty-state compact", text: state.search
      ? "No past runs match the search."
      : "No past runs yet. Completed or declined plans and durable run records land here." }));
  }
  for (const entry of entries) list.append(renderPastRunRow(entry));
  container.append(list);
}

function renderPastRunsRegion() {
  const past = $("past-runs");
  if (past) renderPastRuns(past);
}

async function openRunRecord(batchId) {
  try {
    state.run = await api(`/api/runs/${encodeURIComponent(batchId)}`);
    if (state.view !== "runs") {
      state.view = "runs";
      applyViewChrome("runs");
      window.history.replaceState(null, "", "#view=runs");
      renderCurrentView();
    } else if ($("past-runs")) {
      renderPastRuns($("past-runs"));
    } else {
      renderCurrentView();
    }
    requestAnimationFrame(() => $("run-detail")?.scrollIntoView({ behavior: "smooth", block: "nearest" }));
  } catch (err) {
    toast(err.message, true);
  }
}

/* ------------------------------------------------------------------ */
/* Review                                                              */
/* ------------------------------------------------------------------ */

function renderActionPreview(plan) {
  const items = plan.items || [];
  const clusterById = new Map((plan.clusters || []).map((cluster) => [cluster.id, cluster]));
  const actionable = items.filter((item) => item.decision !== "denied");
  let copyCount = 0;
  let moveCount = 0;
  let bytes = 0;
  for (const item of actionable) {
    const cluster = clusterById.get(item.cluster_id);
    const mode = item.overrides?.transfer_mode || cluster?.transfer_mode || item.transfer_mode || plan.default_transfer_mode || "copy";
    if (mode === "move") moveCount++;
    else copyCount++;
    bytes += item.size_bytes || 0;
  }
  const actionBits = [];
  if (copyCount) actionBits.push(`copy ${copyCount}`);
  if (moveCount) actionBits.push(`move ${moveCount}`);
  const action = plan.kind === "archive_dedup"
    ? `Move ${actionable.length} duplicate file(s) into quarantine`
    : actionable.length
      ? `${actionBits.join(" + ")} ${actionable.length} file(s) (${fmtBytes(bytes)})`
      : "Nothing will be transferred";
  const denied = items.length - actionable.length;
  const summaryItems = [
    ["Action", action, false],
    ["Items affected", `${actionable.length} of ${items.length}`, false],
    ["Source", plan.landing_zone || "—", false],
    ["Destination", plan.archive_root || "—", false],
    ["Rollback", "Per-item ledger written; can be rolled back", true],
  ];
  return el("section", { class: "panel action-preview" },
    el("div", { class: "panel-head" },
      el("div", null,
        el("h3", { text: plan.status === "draft" ? "What happens if you approve and execute" : "Planned action" }),
        el("p", { text: plan.status === "draft"
          ? "Nothing changes during approval. Execution runs only after this plan is approved."
          : "Execution is gated on approval; every transfer is verified and recorded." }),
      ),
      el("span", { class: "pill", text: plan.status === "draft" ? "preview" : statusLabel(plan.status) }),
    ),
    el("div", { class: "action-preview-body single" },
      el("div", { class: "action-summary-grid" },
        ...summaryItems.map(([key, value, wide]) => el("div", { class: `action-summary-item ${wide ? "wide" : ""}` },
          el("span", { class: "k", text: key }),
          el("span", { class: "v", text: value }),
        )),
      ),
      el("div", { class: "planned-tree-panel" },
        el("div", { class: "preview-label", text: plan.kind === "archive_dedup" ? "Planned quarantine structure" : "Planned folder structure" }),
        el("div", { class: "planned-tree-meta" },
          el("span", { text: `${actionable.length} file${actionable.length === 1 ? "" : "s"} organized` }),
          denied > 0 ? el("span", { text: `· ${denied} denied excluded` }) : null,
        ),
        renderTargetTree(plan),
      ),
    ),
  );
}

function metric(label, value, hint, cls = "") {
  return el("div", { class: `metric ${cls}` },
    el("div", { class: "metric-value", text: String(value ?? 0) }),
    el("div", { class: "metric-label", text: label }),
    hint ? el("div", { class: "metric-hint", text: hint }) : null,
  );
}

function renderReview() {
  if (state.view !== "runs") return;
  const focus = $("run-focus");
  if (!focus) { renderRuns(); return; }
  renderRunFocus(focus);
}

function renderReviewContent(plan, { past = false } = {}) {
  const box = el("div", { class: `review-content ${past ? "is-past" : ""}` });
  const summary = plan.summary || {};
  const stepState = workflowState(plan);

  const head = el("div", { class: "review-head" },
    el("div", { style: "min-width:0" },
      el("div", { class: "review-kicker" },
        el("span", { class: `pill ${plan.kind}`, text: planKindLabel(plan.kind) }),
        el("span", { class: `pill ${statusClass(plan.status)}`, text: statusLabel(plan.status) }),
        el("code", { text: plan.batch_id }),
      ),
      el("h2", { text: plan.kind === "archive_dedup" ? "Archive duplicate cleanup" : "Landing zone import" }),
      el("div", { class: "review-sub", text: `${plan.landing_zone}  ·  ${plan.archive_root}  ·  created ${fmtDate(plan.created_at)}` }),
      renderWorkflow(stepState),
    ),
    el("div", { class: "review-actions" }, ...renderPlanActions(plan)),
  );
  box.append(head);
  box.append(renderActionPreview(plan));
  box.append(renderPlanContactSheet(plan));

  const metrics = el("div", { class: "metrics review-metrics" },
    metric("Items", summary.items || 0, ""),
    metric("Approved", summary.approved || 0, "", "ok"),
    metric("Pending", summary.pending || 0, "", summary.pending ? "warn" : ""),
    metric("Denied", summary.denied || 0, ""),
    metric("Groups", summary.clusters || 0, ""),
    metric("Low confidence", summary.low_confidence_clusters || 0, "", summary.low_confidence_clusters ? "warn" : ""),
    metric("Duplicates", summary.duplicates || 0, "", summary.duplicates ? "bad" : ""),
    metric("Volume", fmtBytes(summary.total_bytes), ""),
  );
  box.append(metrics);
  renderPlanWarnings(box, plan);

  const visibleCountNode = el("span", { id: "visible-count", class: "muted small" });
  const toolbar = el("div", { class: "review-toolbar" },
    filterSelect("review-status", "Status", [["all", "All decisions"], ["pending", "Pending"], ["approved", "Approved"], ["denied", "Denied"]], state.filters.status, (value) => { state.filters.status = value; renderReview(); }),
    filterToggle("Low confidence", state.filters.low, (checked) => { state.filters.low = checked; renderReview(); }),
    filterToggle("Duplicates", state.filters.dupes, (checked) => { state.filters.dupes = checked; renderReview(); }),
    filterToggle("Inferred fields", state.filters.inferred, (checked) => { state.filters.inferred = checked; renderReview(); }),
    filterSelect("cluster-sort", "Sort", [["confidence", "Label confidence"], ["priority", "Review priority"], ["size", "Group size"], ["name", "Activity name"]], state.clusterSort, (value) => { state.clusterSort = value; renderReview(); }),
    el("span", { class: "toolbar-sep" }),
    el("button", { class: "btn tiny ghost", onclick: selectAllVisible, text: "Select visible" }),
    el("button", { class: "btn tiny ghost", onclick: () => { state.collapsedClusters.clear(); renderReview(); }, text: "Expand groups" }),
    el("button", { class: "btn tiny ghost", onclick: () => { state.collapsedClusters = new Set((plan.clusters || []).map((c) => c.id)); renderReview(); }, text: "Collapse groups" }),
    el("button", { class: "btn tiny ghost", onclick: () => { state.selectedItems.clear(); renderReview(); }, text: "Clear" }),
    el("span", { class: "spacer" }),
    visibleCountNode,
  );
  box.append(toolbar);
  if (state.selectedItems.size) box.append(renderBulkBar());

  const ordered = orderedClusters(plan);
  const visibleByCluster = new Map();
  let visibleCount = 0;
  for (const cluster of ordered) {
    const all = (plan.items || []).filter((item) => item.cluster_id === cluster.id);
    const visible = all.filter((item) => itemPassesFilters(item, cluster));
    visibleByCluster.set(cluster.id, visible);
    visibleCount += visible.length;
  }
  for (const [clusterId, items] of groupItemsByUnknownCluster(plan)) {
    if (!(plan.clusters || []).some((c) => c.id === clusterId)) visibleCount += items.filter((i) => itemPassesFilters(i, null)).length;
  }
  visibleCountNode.textContent = `${visibleCount} of ${plan.items?.length || 0} items visible`;

  const focusPanel = el("section", { class: "panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: "Review focus" }), el("p", { text: "Low-confidence groups and inferred evidence first." }))),
    renderFocus(plan),
  );
  if ((plan.clusters || []).length || (plan.items || []).length) {
    box.append(el("details", { class: "plan-details" },
      el("summary", null,
        el("span", { text: "Review focus" }),
        el("span", { class: "muted tiny", text: `${summary.low_confidence_clusters || 0} low-confidence group(s) · ${summary.duplicates || 0} duplicate(s)` }),
      ),
      focusPanel,
    ));
  }

  let renderedClusters = 0;
  for (const cluster of ordered) {
    const items = visibleByCluster.get(cluster.id) || [];
    if (filtersActive() && items.length === 0) continue;
    box.append(renderCluster(plan, cluster, items));
    renderedClusters++;
  }
  for (const [clusterId, items] of groupItemsByUnknownCluster(plan)) {
    if ((plan.clusters || []).some((c) => c.id === clusterId)) continue;
    const visible = filtersActive() ? items.filter((i) => itemPassesFilters(i, null)) : items;
    if (filtersActive() && visible.length === 0) continue;
    box.append(renderCluster(plan, { id: clusterId, label: { value: clusterId }, item_ids: [], warnings: [] }, visible));
    renderedClusters++;
  }
  if (!renderedClusters) {
    box.append(el("div", { class: "empty-state" },
      el("h2", { text: filtersActive() || state.search ? "No matching items" : "No items in this plan" }),
      el("p", { text: filtersActive() || state.search ? "Adjust the filters or clear the search." : (plan.warnings || []).join(" ") || "The analysis found no eligible media." }),
    ));
  }
  return box;
}

function focusActiveJobs() {
  if (!$("active-jobs-region")?.children.length) renderActiveJobsRegion();
  const region = $("active-jobs-region");
  if (region && region.children.length) region.scrollIntoView({ behavior: "smooth", block: "start" });
  else toast("No active job is running. Refresh to check again.");
}

function workflowState(plan) {
  const status = plan.status;
  const done = new Set(["analyzed"]);
  if (["approved", "executing", "completed", "partially_completed", "failed", "rolled_back"].includes(status)) done.add("approved");
  if (["executing"].includes(status)) done.add("executing");
  if (["completed", "partially_completed", "rolled_back"].includes(status)) {
    done.add("executing");
    done.add("run");
  }
  if (status === "declined") done.add("review");
  const active = status === "draft" ? "review" : status === "approved" ? "execute" : status === "executing" ? "executing" : null;
  return { status, done, active };
}

function renderWorkflow({ done, active }) {
  const steps = [
    ["analyzed", "Analyze"],
    ["review", "Review"],
    ["approved", "Approve"],
    ["executing", "Execute"],
    ["run", "Run record"],
  ];
  const wrap = el("div", { class: "workflow" });
  steps.forEach(([id, label], index) => {
    const isDone = done.has(id) || (id === "review" && !active && done.has("analyzed"));
    const isActive = active === id || (id === "review" && active === "review");
    wrap.append(el("span", { class: `workflow-step ${isDone ? "done" : isActive ? "active" : ""}` },
      el("span", { class: "dot", text: isDone ? "✓" : String(index + 1) }),
      label,
    ));
    if (index < steps.length - 1) wrap.append(el("span", { class: "workflow-arrow", text: "·" }));
  });
  return wrap;
}

function renderPlanActions(plan) {
  const actions = [];
  if (plan.status === "draft") {
    if ((plan.summary?.pending || 0) > 0) {
      actions.push(el("button", { class: "btn primary", onclick: approveAll, text: "Approve remaining" }));
      actions.push(el("button", { class: "btn secondary", onclick: approvePlan, text: "Approve plan" }));
    } else {
      actions.push(el("button", { class: "btn primary", onclick: approvePlan, text: "Approve plan" }));
    }
    actions.push(el("button", { class: "btn danger", onclick: declineRun, text: "Decline run" }));
  } else if (plan.status === "approved") {
    const mode = el("select", { id: "exec-mode", title: "Batch transfer mode override" },
      el("option", { value: "", text: "per-item mode" }),
      el("option", { value: "copy", text: "copy batch" }),
      el("option", { value: "move", text: "move batch" }),
    );
    const dry = el("input", { type: "checkbox", id: "dry-run" });
    actions.push(el("label", { class: "check" }, mode), el("label", { class: "check" }, dry, " dry run"));
    actions.push(el("button", { class: "btn primary", onclick: executePlan, text: "Execute approved" }));
  } else if (plan.status === "executing") {
    actions.push(el("button", { class: "btn secondary", onclick: focusActiveJobs, text: "View running job" }));
  } else if (["completed", "partially_completed", "failed"].includes(plan.status)) {
    actions.push(el("button", { class: "btn danger", onclick: rollbackCurrent, text: "Rollback batch" }));
    actions.push(el("button", { class: "btn secondary", onclick: () => openRunRecord(plan.batch_id), text: "Open run record" }));
  } else if (plan.status === "rolled_back") {
    actions.push(el("button", { class: "btn secondary", onclick: () => openRunRecord(plan.batch_id), text: "Open run record" }));
  } else if (plan.status === "declined") {
    actions.push(el("button", { class: "btn primary", onclick: reopenPlan, text: "Reopen plan" }));
  }
  actions.push(el("button", { class: "btn ghost icon-only", title: "Reload plan", onclick: () => fetchPlan(plan.batch_id) }, iconSvg("refresh", 15)));
  return actions;
}

function renderPlanWarnings(box, plan) {
  if (!(plan.warnings || []).length) return;
  const wrap = el("div", { class: "plan-warnings" });
  for (const warning of plan.warnings) wrap.append(el("div", { class: "warning", text: warning }));
  box.append(el("details", { class: "plan-notes" },
    el("summary", null,
      el("span", { text: `${plan.warnings.length} analysis note${plan.warnings.length === 1 ? "" : "s"}` }),
      el("span", { class: "muted tiny", text: "scan/settling/index details" }),
    ),
    wrap,
  ));
}

function filterSelect(id, label, options, value, onChange) {
  const select = el("select", { id, title: label });
  for (const [optionValue, optionLabel] of options) {
    select.append(el("option", { value: optionValue, text: optionLabel, selected: optionValue === value }));
  }
  select.addEventListener("change", () => onChange(select.value));
  return el("label", { class: "row gap small muted" }, `${label}:`, select);
}

function filterToggle(label, checked, onChange) {
  const input = el("input", { type: "checkbox", checked });
  input.addEventListener("change", () => onChange(input.checked));
  return el("label", { class: "check" }, input, label);
}

function filtersActive() {
  return state.filters.status !== "all" || state.filters.low || state.filters.dupes || state.filters.inferred || state.search !== "";
}

function itemPassesFilters(item, cluster) {
  if (state.filters.status !== "all" && item.decision !== state.filters.status) return false;
  if (state.filters.low && !cluster?.low_confidence && !(item.flags || []).includes("low_confidence_activity")) return false;
  if (state.filters.dupes && (!item.duplicate || item.duplicate.kind === "none")) return false;
  if (state.filters.inferred && !(item.flags || []).some((flag) => flag.startsWith("inferred") || flag.includes("fallback"))) return false;
  if (state.search && !itemMatchesSearch(item, cluster)) return false;
  return true;
}

function itemMatchesSearch(item, cluster) {
  const q = state.search.toLowerCase();
  const hay = [
    item.relative_source, item.source_path, item.target_path, item.target_dir, item.target_name,
    item.overrides?.activity, item.inferred?.activity?.value, cluster?.label?.value,
    item.inferred?.city?.value, item.inferred?.country?.value, item.inferred?.make?.value,
    item.inferred?.model?.value, item.duplicate?.of_path, item.duplicate?.path,
    ...(item.flags || []), ...(item.warnings || []),
  ].filter(Boolean).join(" ").toLowerCase();
  return hay.includes(q);
}

function orderedClusters(plan) {
  const clusters = [...(plan.clusters || [])];
  if (state.clusterSort === "size") clusters.sort((a, b) => (b.item_ids?.length || 0) - (a.item_ids?.length || 0));
  else if (state.clusterSort === "name") clusters.sort((a, b) => String(a.label?.value || "").localeCompare(String(b.label?.value || "")));
  else if (state.clusterSort === "confidence") clusters.sort((a, b) =>
    (b.label?.confidence || 0) - (a.label?.confidence || 0)
    || ((b.item_ids?.length || 0) - (a.item_ids?.length || 0)));
  else clusters.sort((a, b) =>
    (Number(b.low_confidence) - Number(a.low_confidence))
    || ((a.confidence || 0) - (b.confidence || 0))
    || ((b.item_ids?.length || 0) - (a.item_ids?.length || 0)));
  return clusters;
}

function groupItemsByUnknownCluster(plan) {
  const map = new Map();
  const known = new Set((plan.clusters || []).map((c) => c.id));
  for (const item of plan.items || []) {
    if (known.has(item.cluster_id)) continue;
    if (!map.has(item.cluster_id)) map.set(item.cluster_id, []);
    map.get(item.cluster_id).push(item);
  }
  return map;
}

function selectAllVisible() {
  const plan = state.plan;
  if (!plan) return;
  const visible = [];
  for (const cluster of plan.clusters || []) {
    const items = (plan.items || []).filter((item) => item.cluster_id === cluster.id && itemPassesFilters(item, cluster));
    visible.push(...items.map((i) => i.id));
  }
  for (const [clusterId, items] of groupItemsByUnknownCluster(plan)) {
    if ((plan.clusters || []).some((c) => c.id === clusterId)) continue;
    visible.push(...items.filter((i) => itemPassesFilters(i, null)).map((i) => i.id));
  }
  state.selectedItems = new Set(visible);
  renderReview();
}

function renderBulkBar() {
  const count = state.selectedItems.size;
  return el("div", { class: "bulk-bar", id: "bulk-bar" },
    el("strong", { text: `${count} selected` }),
    el("span", { class: "small muted", text: "Bulk decisions apply to each selected item and recompute target paths." }),
    el("span", { class: "spacer" }),
    el("button", { class: "btn ok tiny", onclick: () => bulkDecision("approved"), text: "Approve selected" }),
    el("button", { class: "btn danger tiny", onclick: () => bulkDecision("denied"), text: "Deny selected" }),
    el("button", { class: "btn ghost tiny", onclick: () => { state.selectedItems.clear(); renderReview(); }, text: "Clear" }),
  );
}

async function bulkDecision(decision) {
  const ids = [...state.selectedItems];
  if (!ids.length || state.busy) return;
  if (!confirm(`${decision === "approved" ? "Approve" : "Deny"} ${ids.length} selected item(s)?`)) return;
  state.busy = true;
  const plan = state.plan;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/items/bulk`, {
      method: "POST",
      body: { item_ids: ids, decision },
    });
    applyPlanUpdate(updated);
    state.selectedItems.clear();
    toast(`${ids.length} item(s) ${decision === "approved" ? "approved" : "denied"}.`);
    await loadPlans();
    renderCurrentView();
  } catch (err) {
    toast(`Bulk decision failed: ${err.message}`, true);
  } finally {
    state.busy = false;
  }
}

function thumbnailUrl(item, _width = 320) {
  // Reuse the original preview stream and let the browser scale it in CSS:
  // no extra thumbnail asset pipeline is needed for the admin contact sheets.
  return appUrl(`api/preview?path=${encodeURIComponent(item.source_path)}`);
}

function renderMini(item, cls, width = 160) {
  const button = el("button", { class: cls, title: `${basename(item.source_path)} · open preview`, onclick: () => openPreview(item) });
  if (isPhoto(item)) {
    const img = el("img", { src: thumbnailUrl(item, width), loading: "lazy", alt: basename(item.source_path) });
    img.addEventListener("error", () => button.replaceChildren(el("span", { class: "fallback", text: "no preview" })));
    button.append(img);
  } else if (isVideo(item)) {
    button.append(el("span", { class: "fallback", text: "▶ video" }));
  } else {
    button.append(el("span", { class: "fallback", text: "file" }));
  }
  return button;
}

function renderPlanContactSheet(plan) {
  const items = (plan.items || []).slice(0, 6);
  if (!items.length) return el("div");
  const strip = el("div", { class: "plan-contact" },
    el("span", { class: "plan-contact-label", text: "contact sheet" }),
    el("div", { class: "plan-minis" }, ...items.map((item) => renderMini(item, "plan-mini", 320))),
    el("span", { class: "muted tiny", text: `first ${items.length} of ${plan.items.length}` }),
  );
  return strip;
}

function renderClusterMinis(items, cluster) {
  const visible = items.slice(0, 3);
  if (!visible.length) return null;
  const more = items.length - visible.length;
  return el("div", { class: "cluster-minis" },
    ...visible.map((item) => renderMini(item, "cluster-mini", 320)),
    more > 0 ? el("span", { class: "cluster-more", text: `+${more}` }) : null,
  );
}

function renderCluster(plan, cluster, items) {
  const draft = plan.status === "draft";
  const collapsed = state.collapsedClusters.has(cluster.id) && !filtersActive();
  const allItems = (plan.items || []).filter((i) => i.cluster_id === cluster.id);
  const selectedInCluster = allItems.length > 0 && allItems.every((i) => state.selectedItems.has(i.id));

  const modeSelect = el("select", { title: "Cluster transfer mode" },
    el("option", { value: "", text: "mode: inherit", selected: !cluster.transfer_mode }),
    el("option", { value: "copy", text: "copy", selected: cluster.transfer_mode === "copy" }),
    el("option", { value: "move", text: "move", selected: cluster.transfer_mode === "move" }),
  );
  modeSelect.disabled = !draft;
  modeSelect.addEventListener("change", () => {
    patchCluster(cluster.id, { transfer_mode: modeSelect.value || null });
  });

  const labelInput = el("input", { type: "text", value: cluster.label?.value || "", placeholder: "activity label", "aria-label": "Cluster activity label", title: cluster.label?.note || "Activity label" });
  labelInput.disabled = !draft;

  const selectAll = el("input", { type: "checkbox", checked: selectedInCluster, "aria-label": "Select all items in group" });
  selectAll.disabled = !allItems.length;
  selectAll.addEventListener("change", () => {
    if (selectAll.checked) allItems.forEach((i) => state.selectedItems.add(i.id));
    else allItems.forEach((i) => state.selectedItems.delete(i.id));
    renderReview();
  });

  const metaBits = [
    `${items.length} visible / ${allItems.length} item(s)`,
  ];
  if (cluster.photo_count !== undefined) metaBits.push(`${cluster.photo_count} photos · ${cluster.video_count} videos`);
  if (cluster.start || cluster.end) metaBits.push(`${fmtDate(cluster.start)} to ${fmtDate(cluster.end)}`);
  const place = cluster.place;
  const shortPlace = place ? (place.feature || place.city || place.neighbourhood || "") : "";
  if (shortPlace) metaBits.push(shortPlace);
  if (plan.kind === "archive_dedup") {
    const keeper = allItems.find((i) => i.duplicate?.of_path)?.duplicate?.of_path;
    if (keeper) metaBits.push(`keeper: ${basename(keeper)}`);
  }

  const evidence = [];
  if (cluster.label?.confidence !== undefined) {
    evidence.push(`Confidence: group ${pct(cluster.confidence)} · activity ${pct(cluster.label.confidence)} (${cluster.label.source || "unknown"})`);
  }
  if (place) {
    const placeText = [place.feature, place.city, place.country]
      .filter((value, index, all) => value && all.indexOf(value) === index)
      .join(", ");
    if (placeText) evidence.push(`Place: ${placeText}`);
  }
  if (cluster.grouping_note) evidence.push(`Grouping: ${cluster.grouping_note}`);
  if (cluster.label?.note) evidence.push(`Evidence: ${cluster.label.note}`);
  const details = evidence.length
    ? el("details", { class: "cluster-details" },
        el("summary", { text: "Why this group?" }),
        ...evidence.map((text) => el("div", { class: "cluster-evidence", text, title: text })),
      )
    : null;

  const warnings = el("div", { class: "cluster-warnings" });
  for (const warning of cluster.warnings || []) warnings.append(el("div", { text: warning }));

  const head = el("div", { class: "cluster-head" },
    el("div", { class: "cluster-title" },
      el("button", {
        class: "chevron",
        title: collapsed ? "Expand group" : "Collapse group",
        "aria-expanded": collapsed ? "false" : "true",
        onclick: () => {
          if (collapsed) state.collapsedClusters.delete(cluster.id);
          else state.collapsedClusters.add(cluster.id);
          renderReview();
        },
      }, iconSvg("chevron", 14)),
      selectAll,
      labelInput,
      el("button", { class: "btn tiny secondary", disabled: !draft, onclick: () => patchCluster(cluster.id, { label: labelInput.value }), text: "Save label" }),
      cluster.low_confidence ? el("span", { class: "pill low", text: "low confidence" }) : null,
      (allItems.some((i) => (i.flags || []).includes("duplicate_in_plan"))) ? el("span", { class: "pill dupe", text: "duplicates" }) : null,
    ),
    el("div", { class: "cluster-meta" }, ...metaBits.map((text) => el("span", { text }))),
    renderClusterMinis(allItems, cluster),
    details,
    warnings,
    el("div", { class: "cluster-actions" },
      el("button", { class: "btn ok tiny", disabled: !draft, onclick: () => patchCluster(cluster.id, { decision: "approved" }), text: "Approve group" }),
      el("button", { class: "btn danger tiny", disabled: !draft, onclick: () => patchCluster(cluster.id, { decision: "denied" }), text: "Deny group" }),
      modeSelect,
    ),
  );

  const body = el("div", { class: "cluster-body" });
  if (!collapsed) {
    for (const item of items) body.append(renderItem(plan, item, cluster));
  }
  return el("section", { class: `cluster ${cluster.low_confidence ? "low" : ""} ${collapsed ? "collapsed" : ""}`, id: `cluster-${cluster.id}` }, head, body);
}

function decisionPill(decision) {
  return el("span", { class: `pill ${decision}`, text: decision });
}

function duplicateText(item) {
  const dup = item.duplicate || { kind: "none" };
  if (dup.kind === "none") return null;
  if (dup.kind === "exact_hash") return `exact duplicate of ${basename(dup.of_path)} (${dup.scope})`;
  if (dup.kind === "perceptual") return `visually similar (distance ${dup.distance}) to ${basename(dup.of_path)} (${dup.scope})`;
  if (dup.kind === "already_archived") return `already archived at ${dup.path}`;
  return dup.kind;
}

function thumbnail(item, size = "normal") {
  const url = thumbnailUrl(item);
  const thumb = el("div", { class: "thumb", title: "Open preview", onclick: () => openPreview(item) });
  if (isPhoto(item)) {
    const img = el("img", { src: url, loading: "lazy", alt: basename(item.source_path) });
    img.addEventListener("error", () => { thumb.replaceChildren(el("span", { class: "muted tiny", text: "preview unavailable" })); });
    thumb.append(img);
  } else if (isVideo(item)) {
    thumb.append(el("span", { class: "video-icon", text: "▶ video" }));
  } else {
    thumb.append(el("span", { class: "muted tiny", text: "file" }));
  }
  return thumb;
}

function renderItem(plan, item, cluster) {
  const draft = plan.status === "draft";
  const flags = item.flags || [];
  const dup = duplicateText(item);
  const timeSource = item.inferred?.capture_time?.source;
  const activity = item.overrides?.activity || cluster?.label?.value || item.inferred?.activity?.value || "—";
  const selected = state.selectedItems.has(item.id);
  const checkbox = el("input", { type: "checkbox", checked: selected, "aria-label": `Select ${basename(item.source_path)}` });
  checkbox.addEventListener("change", () => {
    if (checkbox.checked) state.selectedItems.add(item.id);
    else state.selectedItems.delete(item.id);
    updateSelectionUi();
  });

  return el("article", { class: `item-row ${item.decision}`, id: `item-${item.id}`, dataset: { item: item.id } },
    el("div", { class: "item-check" }, checkbox),
    thumbnail(item),
    el("div", { class: "item-core" },
      el("div", { class: "item-top" },
        el("div", { style: "min-width:0" },
          el("div", { class: "item-name", text: basename(item.source_path) }),
          el("div", { class: "item-path", text: item.source_path, title: item.source_path }),
        ),
        el("div", { class: "item-badges" },
          dup ? el("span", { class: "pill dupe", text: item.duplicate.kind.replaceAll("_", " ") }) : null,
          isInferred(timeSource) ? el("span", { class: "pill inferred", text: "inferred time" }) : null,
          flags.includes("inferred_gps") ? el("span", { class: "pill inferred", text: "inferred gps" }) : null,
          flags.includes("inferred_timezone") ? el("span", { class: "pill inferred", text: "inferred tz" }) : null,
          flags.includes("low_confidence_activity") || cluster?.low_confidence ? el("span", { class: "pill low", text: "low confidence" }) : null,
        ),
      ),
      el("div", { class: "meta-chips" },
        el("span", { class: "chip" }, "time ", el("strong", { text: `${fmtDate(item.inferred?.capture_time?.value)}${isInferred(timeSource) ? ` (${timeSource})` : ""}` })),
        el("span", { class: "chip" }, "activity ", el("strong", { text: activity })),
        el("span", { class: "chip", text: fmtBytes(item.size_bytes) }),
        el("span", { class: "chip", text: item.transfer_mode }),
      ),
      el("div", { class: "target-line" }, el("span", { class: "arrow", text: "->" }), el("span", { text: item.target_path || "—", title: item.target_path })),
      dup ? el("div", { class: "dup-box", text: dup }) : null,
      (item.warnings || []).length ? el("div", { class: "item-warnings", text: item.warnings.map((w) => `• ${w}`).join("\n") }) : null,
    ),
    el("div", { class: "item-side" },
      el("span", { class: `pill ${item.decision}`, text: item.decision }),
      el("div", { class: "actions" },
        el("button", { class: "btn ok tiny", disabled: !draft || item.decision === "approved", onclick: () => patchItem(plan, item, { decision: "approved" }), text: "Approve" }),
        el("button", { class: "btn danger tiny", disabled: !draft || item.decision === "denied", onclick: () => patchItem(plan, item, { decision: "denied" }), text: "Deny" }),
        el("button", { class: "btn secondary tiny", disabled: !draft, onclick: () => openItemDetail(item.id), text: "Details" }),
      ),
    ),
  );
}

function updateSelectionUi() {
  const bar = document.getElementById("bulk-bar");
  if (bar) bar.replaceWith(renderBulkBar());
  else if (state.selectedItems.size) {
    const toolbar = document.querySelector(".review-toolbar");
    if (toolbar) toolbar.insertAdjacentElement("afterend", renderBulkBar());
  }
  if (!state.selectedItems.size) document.getElementById("bulk-bar")?.remove();
  const count = document.getElementById("bulk-bar")?.querySelector("strong");
  if (count) count.textContent = `${state.selectedItems.size} selected`;
  document.querySelectorAll(".item-row[data-item]").forEach((row) => {
    row.classList.toggle("selected", state.selectedItems.has(row.dataset.item));
  });
}

function renderTargetTree(plan) {
  const items = (plan.items || []).filter((item) => item.decision !== "denied");
  if (!items.length) return el("div", { class: "empty-state compact", text: "No destinations yet." });
  const box = el("div", { class: "tree" });
  const root = { dirs: new Map(), count: 0 };
  for (const item of items) {
    const parts = relativeTarget(item.target_path).split(/[\\/]/).filter(Boolean);
    if (!parts.length) continue;
    let node = root;
    node.count++;
    for (let i = 0; i < parts.length; i++) {
      const file = i === parts.length - 1;
      const key = parts[i] + (file ? "\u0000" : "");
      if (!node.dirs.has(key)) {
        node.dirs.set(key, {
          name: parts[i],
          dirs: new Map(),
          count: 0,
          file,
          path: file ? item.target_path : null,
        });
      }
      node = node.dirs.get(key);
      node.count++;
    }
  }
  const rootPath = plan.archive_root || "";
  const rootName = basename(rootPath) || "archive root";
  box.append(el("div", { class: "tree-root", title: rootPath },
    iconSvg("folder", 14),
    el("span", { class: "tree-root-name", text: rootName }),
    el("span", { class: "tree-root-path mono", text: rootPath }),
    el("span", { class: "tree-root-count", text: `${items.length} file${items.length === 1 ? "" : "s"}` }),
  ));
  const ul = el("ul", { class: "tree-list" });
  const walk = (node, parent) => {
    const entries = [...node.dirs.values()].sort((a, b) => (a.file - b.file) || a.name.localeCompare(b.name));
    for (const entry of entries) {
      if (entry.file) {
        parent.append(el("li", { class: "tree-file", title: entry.path || entry.name },
          el("span", { class: "tree-file-icon", "aria-hidden": "true", text: "▤" }),
          el("span", { class: "node", text: entry.name }),
        ));
        continue;
      }
      const child = el("ul");
      walk(entry, child);
      parent.append(el("details", { open: true },
        el("summary", { title: `${entry.count} file${entry.count === 1 ? "" : "s"} in ${entry.name}` },
          el("span", { class: "node", text: entry.name }),
          el("span", { class: "count", text: String(entry.count) }),
        ),
        child,
      ));
    }
  };
  walk(root, ul);
  box.append(ul);
  return box;
}

function setupPlannedTreeAutoExpand() {
  const tree = document.querySelector(".planned-tree-panel .tree");
  if (!tree || tree.dataset.autoExpand === "1") return;
  tree.dataset.autoExpand = "1";
  // On phones the tree shows at full height and scrolls with the page.
  if (window.innerWidth <= 760) return;
  const base = 420;
  tree.style.maxHeight = `${base}px`;
  const fullHeight = Math.min(Math.max(tree.scrollHeight, base), 2000);
  if (fullHeight <= base + 2) return;

  const meta = tree.closest(".planned-tree-panel")?.querySelector(".planned-tree-meta");
  const btn = el("button", {
    class: "tree-expand-btn",
    type: "button",
    title: "Expand or collapse the folder tree",
    "aria-expanded": "false",
    text: "Expand tree",
  });
  if (meta) meta.append(btn);

  let current = base;
  let growLockedUntil = 0;
  const applyHeight = (next) => {
    current = Math.max(base, Math.min(next, fullHeight));
    tree.style.maxHeight = `${current}px`;
    const expanded = current >= fullHeight - 2;
    tree.classList.toggle("is-expanded", expanded);
    btn.textContent = expanded ? "Collapse tree" : "Expand tree";
    btn.setAttribute("aria-expanded", expanded ? "true" : "false");
  };
  const growStep = () => {
    if (current >= fullHeight - 2 || performance.now() < growLockedUntil) return false;
    growLockedUntil = performance.now() + 240;
    applyHeight(current + (window.innerWidth <= 760 ? 160 : 220));
    return true;
  };

  btn.addEventListener("click", () => {
    if (current >= fullHeight - 2) {
      applyHeight(base);
      tree.scrollTop = 0;
    } else {
      applyHeight(fullHeight);
    }
  });

  tree.addEventListener("wheel", (event) => {
    if (event.deltaY <= 0) return;
    const atBottom = tree.scrollTop + tree.clientHeight >= tree.scrollHeight - 6;
    if (atBottom && current < fullHeight - 2) {
      event.preventDefault();
      growStep();
    }
  }, { passive: false });
}

function relativeTarget(path) {
  const root = String(state.plan?.archive_root || "").replace(/[\\/]+$/, "");
  let rel = String(path || "");
  if (root && rel.startsWith(root)) rel = rel.slice(root.length);
  return rel.replace(/^[\\/]+/, "");
}

function renderFocus(plan) {
  const box = el("div", { class: "focus-list" });
  const low = (plan.clusters || []).filter((c) => c.low_confidence);
  const dupes = (plan.items || []).filter((i) => i.duplicate?.kind && i.duplicate.kind !== "none");
  const inferred = (plan.items || []).filter((i) => (i.flags || []).some((f) => f.startsWith("inferred") || f.includes("fallback")));
  for (const [label, value] of [
    ["Low-confidence groups", low.length],
    ["Duplicate / archived items", dupes.length],
    ["Inferred metadata items", inferred.length],
    ["Pending decisions", plan.summary?.pending || 0],
  ]) {
    box.append(el("div", { class: "focus-row" }, el("span", { text: label }), el("strong", { text: String(value) })));
  }
  if (low.length) {
    box.append(el("div", { class: "focus-row", style: "margin-top:.35rem" }, el("strong", { text: "Review these groups first" })));
    for (const cluster of low.slice(0, 10)) {
      box.append(el("div", { class: "focus-row" },
        el("button", { class: "focus-button", onclick: () => scrollToCluster(cluster.id), text: cluster.label?.value || cluster.id }),
        el("span", { class: "pill low", text: pct(cluster.confidence) }),
      ));
    }
  }
  if (plan.kind === "archive_dedup" && (plan.items || []).length) {
    const keepers = new Set((plan.items || []).map((i) => i.duplicate?.of_path).filter(Boolean));
    box.append(el("div", { class: "focus-row", style: "margin-top:.35rem" }, el("strong", { text: "Keepers (not moved)" })));
    for (const keeper of [...keepers].slice(0, 8)) {
      box.append(el("div", { class: "focus-row" }, el("span", { class: "mono", style: "font-size:.68rem", title: keeper, text: basename(keeper) })));
    }
    box.append(el("p", { class: "muted tiny", style: "margin-top:.4rem", text: "Approved duplicates move into archive/.media-sorterr/quarantine/<batch>; nothing is deleted." }));
  }
  return box;
}

function scrollToCluster(clusterId) {
  state.collapsedClusters.delete(clusterId);
  renderReview();
  requestAnimationFrame(() => document.getElementById(`cluster-${clusterId}`)?.scrollIntoView({ behavior: "smooth", block: "start" }));
}

/* ------------------------------------------------------------------ */
/* Plan actions                                                        */
/* ------------------------------------------------------------------ */

function applyPlanUpdate(updated) {
  state.plan = updated;
  const index = state.plans.findIndex((p) => p.batch_id === updated.batch_id);
  if (index >= 0) {
    state.plans[index] = {
      ...state.plans[index],
      kind: updated.kind,
      status: updated.status,
      created_at: updated.created_at || state.plans[index].created_at,
      updated_at: updated.updated_at || state.plans[index].updated_at,
      landing_zone: updated.landing_zone,
      archive_root: updated.archive_root,
      summary: updated.summary || state.plans[index].summary,
    };
  }
  updateBadges();
}

function afterPlanStateChange() {
  if (state.selectedBatch) updateHashForView("runs");
  renderCurrentView();
}

async function approvePlan() {
  const plan = state.plan;
  if (!plan) return;
  if ((plan.summary?.pending || 0) > 0) {
    if (!confirm(`${plan.summary.pending} item(s) are still pending. Approve the remaining items and commit the plan?`)) return;
    return approveAll();
  }
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/approve`, { method: "POST", body: { approve_pending: false } });
    applyPlanUpdate(updated);
    toast("Plan approved. Commit 2 is now available.");
    await loadPlans();
    afterPlanStateChange();
  } catch (err) { toast(err.message, true); }
}

async function approveAll() {
  const plan = state.plan;
  if (!plan) return;
  const low = plan.summary?.low_confidence_clusters || 0;
  const message = low > 0
    ? `${low} low-confidence group(s) still need attention.\n\nApprove ALL pending items and commit the plan?`
    : "Approve all pending items and commit the plan?";
  if (!confirm(message)) return;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/approve`, { method: "POST", body: { approve_pending: true } });
    applyPlanUpdate(updated);
    toast("All pending items approved; the plan is ready for Commit 2.");
    await loadPlans();
    afterPlanStateChange();
  } catch (err) { toast(err.message, true); }
}

async function declineRun() {
  const plan = state.plan;
  if (!plan) return;
  const count = plan.summary?.items || 0;
  if (!confirm(`Decline this entire run?\n\nThis marks all ${count} item(s) as denied. Nothing will be transferred, and the plan leaves the review queue.`)) return;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/decline`, { method: "POST", body: {} });
    applyPlanUpdate(updated);
    toast("Run declined. Nothing will be transferred.");
    await loadPlans();
    afterPlanStateChange();
  } catch (err) { toast(err.message, true); }
}

async function reopenPlan() {
  const plan = state.plan;
  if (!plan) return;
  if (!confirm("Reopen this declined plan?\n\nAll items return to pending so you can review them again. Nothing has been transferred.")) return;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/reopen`, { method: "POST", body: {} });
    applyPlanUpdate(updated);
    toast("Plan reopened. Review the groups again.");
    await loadPlans();
    afterPlanStateChange();
  } catch (err) { toast(err.message, true); }
}

async function executePlan() {
  const plan = state.plan;
  if (!plan) return;
  const mode = $("exec-mode")?.value || null;
  const dryRun = !!$("dry-run")?.checked;
  const verb = plan.kind === "archive_dedup" ? "move duplicate files into quarantine" : "transfer approved files";
  if (!confirm(`${dryRun ? "DRY RUN: validate only" : "Commit 2"}\n\nWill ${verb}.\nEvery transfer is verified and recorded; rollback is available.\n\nContinue?`)) return;
  try {
    const job = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/execute`, { method: "POST", body: { mode, dry_run: dryRun } });
    toast(`${dryRun ? "Dry run" : "Execution"} started (${job.id}).`);
    await loadJobs({ render: false });
    await loadPlans();
    renderCurrentView();
    requestAnimationFrame(() => $("active-jobs-region")?.scrollIntoView({ behavior: "smooth", block: "start" }));
  } catch (err) { toast(err.message, true); }
}

async function rollbackCurrent() {
  const plan = state.plan;
  if (!plan) return;
  if (!confirm(`Rollback batch ${plan.batch_id}?\n\nCopies are deleted and moved files restored, each hash-verified before any change.`)) return;
  await rollbackBatch(plan.batch_id);
}

async function rollbackBatch(batchId) {
  try {
    const job = await api(`/api/runs/${encodeURIComponent(batchId)}/rollback`, { method: "POST", body: {} });
    toast(`Rollback started (${job.id}).`);
    await loadJobs({ render: false });
    renderCurrentView();
    requestAnimationFrame(() => $("active-jobs-region")?.scrollIntoView({ behavior: "smooth", block: "start" }));
  } catch (err) { toast(err.message, true); }
}

async function patchItem(plan, item, body) {
  if (state.busy) return;
  state.busy = true;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/items/${encodeURIComponent(item.id)}`, { method: "PATCH", body });
    applyPlanUpdate(updated);
    renderReview();
    toast("Item updated.");
    closeDetail();
  } catch (err) {
    toast(err.message, true);
  } finally {
    state.busy = false;
  }
}

async function patchCluster(clusterId, body) {
  const plan = state.plan;
  if (!plan || state.busy) return;
  state.busy = true;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/clusters/${encodeURIComponent(clusterId)}`, { method: "PATCH", body });
    applyPlanUpdate(updated);
    renderReview();
    toast("Group updated.");
  } catch (err) {
    toast(err.message, true);
  } finally {
    state.busy = false;
  }
}

/* ------------------------------------------------------------------ */
/* Item detail                                                         */
/* ------------------------------------------------------------------ */

function openItemDetail(itemId) {
  const plan = state.plan;
  const item = plan?.items?.find((i) => i.id === itemId);
  if (!item) return;
  const cluster = plan.clusters?.find((c) => c.id === item.cluster_id);
  const draft = plan.status === "draft";
  $("detail-head").replaceChildren(
    el("div", { class: "detail-title" },
      el("div", { style: "min-width:0" },
        el("div", { class: "row gap wrap" }, decisionPill(item.decision), el("span", { class: `pill ${plan.kind}`, text: planKindLabel(plan.kind) })),
        el("h3", { text: basename(item.source_path) }),
        el("div", { class: "item-path", text: item.source_path }),
      ),
      el("button", { class: "icon-btn", onclick: closeDetail, title: "Close" }, iconSvg("close", 15)),
    ),
  );
  $("detail-body").replaceChildren(buildItemDetail(plan, item, cluster, draft));
  $("detail").classList.remove("hidden");
}

function buildItemDetail(plan, item, cluster, draft) {
  const ov = item.overrides || {};
  const gps = ov.gps || item.inferred?.gps?.value || null;
  const fields = {
    activity: ov.activity ?? cluster?.label?.value ?? item.inferred?.activity?.value ?? "",
    capture_time: isoLocal(ov.capture_time ?? item.inferred?.capture_time?.value),
    city: ov.city ?? item.inferred?.city?.value ?? "",
    country: ov.country ?? item.inferred?.country?.value ?? "",
    utc_offset_minutes: ov.utc_offset_minutes ?? item.inferred?.utc_offset_minutes?.value ?? "",
    lat: gps?.lat ?? "",
    lon: gps?.lon ?? "",
    alt: gps?.altitude_m ?? "",
    target_dir: ov.target_dir ?? "",
    target_name: ov.target_name ?? "",
    transfer_mode: ov.transfer_mode ?? item.transfer_mode ?? "copy",
  };
  const inputs = {};
  const field = (key, label, type = "text", attrs = {}) => {
    const input = el("input", { type, value: fields[key], ...attrs });
    inputs[key] = input;
    return el("label", { class: "field" }, label, input);
  };
  const mode = el("select");
  for (const value of ["copy", "move"]) mode.append(el("option", { value, text: value, selected: fields.transfer_mode === value }));
  if (plan.kind === "archive_dedup") mode.value = "move";
  mode.disabled = !draft || plan.kind === "archive_dedup";
  inputs.transfer_mode = mode;

  const targetDirField = field("target_dir", "Target directory (relative)", "text", { placeholder: item.target_dir || "" });
  targetDirField.classList.add("field-wide");
  const targetNameField = field("target_name", "Target filename", "text", { placeholder: item.target_name || "" });
  const form = el("div", { class: "form-grid" },
    field("activity", "Activity override"),
    field("capture_time", "Capture time (local)", "datetime-local"),
    field("city", "City"),
    field("country", "Country"),
    field("utc_offset_minutes", "UTC offset (minutes)", "number", { step: "15", min: "-840", max: "840" }),
    field("lat", "GPS latitude", "number", { step: "0.000001", min: "-90", max: "90" }),
    field("lon", "GPS longitude", "number", { step: "0.000001", min: "-180", max: "180" }),
    field("alt", "Altitude (m)", "number", { step: "0.1" }),
    targetDirField,
    targetNameField,
    el("label", { class: "field" }, "Transfer mode", mode),
  );

  const meta = el("div", { class: "metadata-grid" },
    metaRow("Capture time", `${fmtDate(item.inferred?.capture_time?.value)} (${item.inferred?.capture_time?.source || "unknown"})`),
    metaRow("Group", `${cluster?.label?.value || cluster?.id || "—"} · ${pct(cluster?.confidence)}`),
    metaRow("Place", cluster?.place?.display_name || cluster?.place?.city || "—"),
    metaRow("Device", [item.inferred?.make?.value, item.inferred?.model?.value].filter(Boolean).join(" ") || "—"),
    metaRow("GPS", gps ? `${gps.lat.toFixed(6)}, ${gps.lon.toFixed(6)}${gps.altitude_m != null ? ` · ${gps.altitude_m.toFixed(1)}m` : ""}` : "—"),
    metaRow("Dimensions", item.metadata?.width ? `${item.metadata.width}×${item.metadata.height}` : "—"),
    metaRow("Duration", item.metadata?.duration_ms ? `${Math.round(item.metadata.duration_ms / 1000)}s` : "—"),
    metaRow("Codec", item.metadata?.codec || item.metadata?.container || "—"),
    metaRow("Size", fmtBytes(item.size_bytes)),
    metaRow("SHA-256", shortHash(item.sha256)),
    metaRow("Perceptual hash", item.perceptual_hash || "—"),
    metaRow("Duplicate", duplicateText(item) || "unique"),
    metaRow("Confidence", `${pct(item.inferred?.confidence)}${item.inferred?.low_confidence ? " · low" : ""}`),
  );

  const save = async (decision) => {
    const lat = inputs.lat.value.trim();
    const lon = inputs.lon.value.trim();
    const alt = inputs.alt.value.trim();
    const overrides = {
      activity: inputs.activity.value.trim() || null,
      capture_time: parseLocal(inputs.capture_time.value),
      city: inputs.city.value.trim() || null,
      country: inputs.country.value.trim() || null,
      utc_offset_minutes: inputs.utc_offset_minutes.value.trim() === "" ? null : Number(inputs.utc_offset_minutes.value),
      gps: lat && lon ? { lat: Number(lat), lon: Number(lon), altitude_m: alt ? Number(alt) : null } : null,
      target_dir: inputs.target_dir.value.trim() || null,
      target_name: inputs.target_name.value.trim() || null,
      transfer_mode: inputs.transfer_mode.value || null,
    };
    await patchItem(plan, item, { decision, overrides, transfer_mode: inputs.transfer_mode.value || null });
  };

  return el("div", null,
    el("section", { class: "detail-section" }, el("h4", { text: "Inferred metadata" }), meta),
    el("section", { class: "detail-section" },
      el("h4", { text: "Review overrides" }),
      form,
      el("p", { class: "muted tiny", text: "Overrides replace inferred values. Empty fields clear the override and fall back to inference/templates. Saving recalculates the target path." }),
      el("div", { class: "detail-actions" },
        el("button", { class: "btn primary", disabled: !draft, onclick: () => save(), text: "Save overrides" }),
        el("button", { class: "btn ok", disabled: !draft, onclick: () => save("approved"), text: "Save + approve" }),
        el("button", { class: "btn danger", disabled: !draft, onclick: () => save("denied"), text: "Save + deny" }),
        el("button", { class: "btn ghost", onclick: closeDetail, text: "Close" }),
      ),
    ),
    (item.warnings || []).length ? el("section", { class: "detail-section" }, el("h4", { text: "Warnings" }), el("div", { class: "item-warnings", text: item.warnings.map((w) => `• ${w}`).join("\n") })) : null,
    el("section", { class: "detail-section" },
      el("details", null,
        el("summary", { class: "muted small", text: "Raw item JSON" }),
        el("pre", { class: "raw-json", text: JSON.stringify(item, null, 2) }),
      ),
    ),
  );
}

function metaRow(k, v) { return el("div", { class: "row gap" }, el("span", { class: "meta-k", text: k }), el("span", { class: "meta-v", text: v })); }
function shortHash(value) { return value ? `${String(value).slice(0, 20)}…` : "—"; }
function isoLocal(value) { return value ? String(value).slice(0, 16) : ""; }
function parseLocal(value) { if (!value) return null; return value.length === 16 ? `${value}:00` : value; }
function closeDetail() { $("detail").classList.add("hidden"); $("detail-body").replaceChildren(); $("detail-head").replaceChildren(); }

/* ------------------------------------------------------------------ */
/* Jobs                                                               */
/* ------------------------------------------------------------------ */

function renderJobCard(job, active) {
  const total = Math.max(1, Number(job.total || 0));
  const done = Math.min(Number(job.done || 0), total);
  const value = job.status === "succeeded" ? 100 : Math.min(100, Math.round((done / total) * 100));
  const cls = job.status === "succeeded" ? "done" : job.status === "failed" ? "failed" : "";
  return el("article", { class: "job-card" },
    el("div", { class: "job-top" },
      el("div", { class: "job-title" },
        el("strong", { text: job.kind.replaceAll("_", " ") }),
        el("span", { class: `pill ${statusClass(job.status)}`, text: job.status }),
        job.plan_id ? el("button", { class: "btn tiny ghost", onclick: () => selectPlan(job.plan_id), text: shortId(job.plan_id) }) : null,
        active ? el("span", { class: "status-dot ok" }) : null,
        active ? el("button", { class: "btn tiny secondary", onclick: () => cancelJob(job), text: "Cancel run" }) : null,
      ),
      el("span", { class: "job-time", text: `${relativeDate(job.created_at)} · ${job.id}` }),
    ),
    el("div", { class: `progress ${cls}` }, el("div", { style: `width:${value}%` })),
    el("div", { class: "job-meta" },
      el("span", { text: job.stage || "queued" }),
      el("span", { text: `${job.done || 0}/${job.total || 0}` }),
      el("span", { text: job.message || "" }),
      job.finished_at ? el("span", { text: `finished ${relativeDate(job.finished_at)}` }) : null,
    ),
    job.error ? el("div", { class: "warning error", text: job.error }) : null,
    (job.discovered || []).length ? el("div", { class: "job-discovered" }, ...job.discovered.slice(0, 12).map((p) => el("span", { class: "mono", text: p }))) : null,
    (job.events || []).length ? el("details", { class: "events" },
      el("summary", { text: `event log (${job.events.length})` }),
      el("div", { class: "events-body" }, ...job.events.slice(-30).map((e) => el("span", { text: `${fmtDate(e.at)} · ${e.stage} ${e.done}/${e.total} · ${e.message}` }))),
    ) : null,
  );
}

/* ------------------------------------------------------------------ */
/* Run detail                                                         */
/* ------------------------------------------------------------------ */

function renderRunDetail(run) {
  const failures = (run.items || []).filter((entry) => entry.status === "failed").length;
  const wrapper = el("section", { class: "run-detail-panel", id: "run-detail" },
    el("div", { class: "panel-head run-detail-head" },
      el("div", { style: "min-width:0" },
        el("div", { class: "row gap wrap" },
          el("span", { class: "pill neutral", text: "run record" }),
          el("span", { class: `pill ${statusClass(run.status)}`, text: statusLabel(run.status) }),
        ),
        el("h3", { text: run.batch_id }),
        el("p", { text: `${run.mode} · ${(run.items || []).length} item(s) · ${failures} failure(s) · archive ${run.archive_root}` }),
      ),
      el("div", { class: "row gap wrap" },
        ["completed", "partially_completed", "failed", "executing"].includes(run.status)
          ? el("button", { class: "btn danger tiny", type: "button", onclick: () => { if (confirm(`Rollback ${run.batch_id}?\n\nCopies are deleted and moved files restored, each hash-verified before any change.`)) rollbackBatch(run.batch_id); }, text: "Rollback" })
          : null,
        el("button", { class: "btn ghost tiny", type: "button", onclick: () => { state.run = null; renderPastRunsRegion(); }, text: "Close" }),
      ),
    ),
  );
  wrapper.append(el("div", { class: "table-wrap" },
    el("table", { class: "data" },
      el("thead", null, el("tr", null, ...["Item", "Source", "Destination", "Mode", "Status", "Checksum", "Error"].map((h) => el("th", { text: h })))),
      el("tbody", null, ...(run.items || []).map((entry) => el("tr", null,
        el("td", { class: "mono", text: entry.item_id }),
        el("td", { class: "mono", title: entry.source_path, text: entry.source_path }),
        el("td", { class: "mono", title: entry.destination_path, text: entry.destination_path }),
        el("td", { text: entry.transfer_mode }),
        el("td", { class: entry.status === "failed" ? "bad-text" : entry.status === "rolled_back" ? "warn-text" : "ok-text", text: statusLabel(entry.status) }),
        el("td", { class: "mono", title: entry.destination_sha256 || entry.source_sha256 || "", text: shortHash(entry.destination_sha256 || entry.source_sha256) }),
        el("td", { class: "bad-text", text: entry.error || "" }),
      ))),
    ),
  ));
  if (run.rollback) {
    wrapper.append(el("div", { class: "rollback-box" },
      el("strong", { text: `Rollback record · ${run.rollback.entries.length} entries` }),
      el("div", { class: "events-body", style: "max-height:160px;margin-top:.35rem" }, ...run.rollback.entries.map((e) => el("div", { text: `${e.item_id} · ${e.status}${e.error ? ` · ${e.error}` : ""}` }))),
    ));
  }
  return wrapper;
}

/* ------------------------------------------------------------------ */
/* System                                                             */
/* ------------------------------------------------------------------ */

async function loadSettings() {
  try {
    const data = await api("/api/settings");
    state.settings = data.settings || null;
    state.settingsMeta = data;
    state.settingsError = null;
  } catch (err) {
    state.settingsError = err.message;
  }
}

const SETTINGS_SECTIONS = {
  paths: ["Folders", "Where new files arrive and where your sorted archive lives."],
  scan: ["Import rules", "Which files are picked up, and when they are ready to process."],
  clustering: ["Grouping", "How files are grouped into events, and when the app fills in details it could not read."],
  folders: ["Folders & names", "How destination folders and file names are built. You can also scan an existing archive and copy its layout."],
  transfer: ["Transfers", "What happens to approved files when you run a batch."],
  dedupe: ["Duplicates on import", "Skip files that already exist in your archive."],
  archive_dedup: ["Duplicates in the archive", "Find repeated files already in the archive and move the extras to quarantine. Nothing is deleted."],
  archive_learning: ["Learn from your archive", "Reuse folder names you already gave events, by matching new photos to similar archived scenes."],
  localization: ["Language & labels", "Choose the language used for generated group names. Manual and archive labels are kept as written."],
  inference: ["Image analysis", "How the app looks at the pictures themselves. The built-in option is basic; a remote worker can do more."],
  geocoding: ["Place names", "Turn GPS coordinates into place names so labels read like “Walk - Marienplatz”."],
  metadata: ["Sidecar metadata", "Optionally save the details the app worked out in a small .xmp file next to each photo. Your original photos are never rewritten."],
  "notifications.ntfy": ["Phone notifications", "Send a push message when a plan needs approval, a job finishes, or something fails."],
};

/// Friendly field names. Keys are dotted paths; missing keys fall back to a readable version.
const SETTING_LABELS = {
  "paths.landing_zone": "Incoming folder",
  "paths.archive_root": "Archive folder",
  "paths.create_archive_root": "Create the archive folder if it is missing",
  "scan.recursive": "Include subfolders",
  "scan.follow_symlinks": "Follow symlinks and shortcuts",
  "scan.ignore_hidden": "Skip hidden files and folders",
  "scan.settle_window_secs": "Wait for files to stop changing (seconds)",
  "scan.settle_max_wait_secs": "Maximum wait for unsettled files (seconds)",
  "scan.max_probe_concurrency": "Files inspected at the same time",
  "scan.extension_filter": "Which files to import",
  "scan.include_extensions": "Only import these file types",
  "scan.exclude_extensions": "Skip these file types",
  "clustering.gap_hours": "Absolute session cap (hours)",
  "clustering.spatial_split_km": "Start a new event after moving this far (km)",
  "clustering.event_gap_minutes": "Start a new event after this gap (minutes)",
  "clustering.visual_grouping": "Split events when the scene changes",
  "clustering.visual_split_threshold": "How different a scene must look to split",
  "clustering.visual_min_gap_seconds": "Ignore scene changes within a burst (seconds)",
  "clustering.visual_bridge_threshold": "Keep a longer gap when the scene is unchanged",
  "clustering.semantic_split_threshold": "Semantic-change split threshold",
  "clustering.semantic_bridge_threshold": "Semantic bridge threshold",
  "clustering.extrapolate_time": "Fill in missing times from nearby files",
  "clustering.extrapolate_gps": "Fill in missing locations from nearby files",
  "clustering.extrapolate_device": "Fill in a missing camera from nearby files",
  "clustering.neighbor_max_gap_minutes": "Borrow details only within (minutes)",
  "clustering.low_confidence_threshold": "Flag plans below this score",
  "clustering.activity_confidence_threshold": "Flag activity guesses below this score",
  "clustering.min_cluster_size_for_confidence": "Minimum event size to trust a label",
  "clustering.default_utc_offset_minutes": "Assume this UTC offset when missing (minutes)",
  "folders.folder_template": "Folder name pattern",
  "folders.filename_template": "File name pattern",
  "folders.auto_detect_from_archive": "Learn folder patterns from an existing archive",
  "folders.on_collision": "If a file with that name already exists",
  "folders.collision_suffix": "Suffix used when renaming",
  "folders.sanitize_max_segment_len": "Maximum folder or file name length",
  "transfer.default_mode": "Default way to handle approved files",
  "transfer.preserve_mtime": "Keep the original modified time",
  "transfer.require_all_items_decided": "Require every file to be approved or denied",
  "transfer.verify_source_unchanged": "Re-check that a file has not changed before moving it",
  "dedupe.mode": "Duplicate detection",
  "dedupe.check_archive": "Compare against the archive",
  "dedupe.index_archive_on_first_run": "Index the archive on the first run",
  "dedupe.perceptual_threshold": "How similar images must look to count as duplicates",
  "dedupe.reimport_already_archived": "Import files that are already in the archive",
  "archive_dedup.mode": "Duplicate detection",
  "archive_dedup.keeper": "Which copy to keep",
  "archive_dedup.perceptual_threshold": "How similar images must look to count as duplicates",
  "archive_dedup.max_perceptual_compare": "Comparison safety limit",
  "archive_dedup.ignore_hidden": "Skip hidden files and folders",
  "archive_dedup.quarantine_dir": "Quarantine folder",
  "archive_learning.enabled": "Learn event names from archive folders",
  "archive_learning.max_samples_per_folder": "Example photos per folder",
  "archive_learning.max_index_per_run": "Maximum archive photos analyzed per run",
  "archive_learning.min_similarity": "How similar a scene must be (0–1)",
  "archive_learning.min_embedding_similarity": "Semantic match strength (0–1)",
  "archive_learning.allow_scene_signature_fallback": "Allow scene-only matches when no semantic model is configured",
  "archive_learning.min_votes": "Minimum matching photos",
  "archive_learning.min_coverage": "Minimum share of the group that must match",
  "archive_learning.override_geocoded": "Let archive names replace place-name labels",
  "localization.language": "Language for generated group labels",
  "inference.backend": "Where image analysis runs",
  "inference.device": "Hardware to use",
  "inference.visual_analysis": "Look at image content",
  "inference.video_frames": "Sample frames from each video",
  "inference.max_image_pixels": "Largest image to analyze (pixels)",
  "inference.onnx_model_path": "Local model file",
  "inference.onnx_labels_path": "Classification labels file",
  "inference.semantic_prompts_path": "Semantic prompt embeddings",
  "inference.onnx_mean": "Pixel mean",
  "inference.onnx_std": "Pixel standard deviation",
  "inference.onnx_resize_shortest": "Resize shortest edge (px)",
  "inference.onnx_top_k": "Maximum semantic labels",
  "inference.onnx_output_size": "Fallback output size",
  "inference.semantic_min_similarity": "Minimum prompt similarity (0–1)",
  "inference.semantic_logit_scale": "Prompt ranking scale",
  "inference.remote_url": "Remote worker URL",
  "inference.remote_api_key_env": "Remote token variable name",
  "inference.remote_timeout_secs": "Remote timeout (seconds)",
  "geocoding.enabled": "Look up place names",
  "geocoding.provider": "Place lookup service",
  "geocoding.endpoint": "Service URL",
  "geocoding.user_agent": "Request identifier",
  "geocoding.cache_ttl_days": "Remember place names for (days)",
  "geocoding.min_interval_ms": "Wait between lookups (ms)",
  "metadata.write_back": "Write sidecar metadata files",
  "metadata.sidecar_xmp": "Use XMP sidecar files",
  "metadata.write_back_fields": "Details to write",
  "notifications.ntfy.enabled": "Send phone notifications",
  "notifications.ntfy.server": "Notification server URL",
  "notifications.ntfy.topic": "Topic",
  "notifications.ntfy.priority": "Priority",
  "notifications.ntfy.token_env": "Token variable name",
  "notifications.ntfy.notify_on_approval_required": "Notify when a plan needs approval",
  "notifications.ntfy.notify_on_job_complete": "Notify when a job finishes",
  "notifications.ntfy.notify_on_failure": "Notify when something fails",
};

/// Extra explanation shown under fields where the label alone may still be unclear.
const SETTING_HINTS = {
  "paths.landing_zone": "New photos and videos are picked up from here. Created if the folder does not exist.",
  "paths.archive_root": "Sorted files are copied or moved into this folder.",
  "scan.settle_window_secs": "Files that are still being copied are skipped until they stop changing.",
  "scan.settle_max_wait_secs": "After this long, unfinished files are left for the next run.",
  "scan.max_probe_concurrency": "Higher is faster but uses more CPU and disk.",
  "scan.include_extensions": "Comma-separated, for example: jpg, heic, mp4.",
  "scan.exclude_extensions": "Comma-separated. Everything else that is a photo or video is imported.",
  "clustering.gap_hours": "Hard upper limit for one event. Shorter gaps are controlled by the event gap and scene changes.",
  "clustering.spatial_split_km": "Files taken further apart than this become separate events.",
  "clustering.event_gap_minutes": "A longer pause starts a new event unless the scene is almost unchanged.",
  "clustering.visual_split_threshold": "Between 0 and 1. Lower splits more often. 0.05 is a good start.",
  "clustering.visual_min_gap_seconds": "Rapid bursts stay together even if the subject changes.",
  "clustering.visual_bridge_threshold": "Between 0 and 1. Set 0 to always split after the event gap.",
  "clustering.low_confidence_threshold": "Between 0 and 1. Higher means more plans get flagged for review.",
  "clustering.activity_confidence_threshold": "Between 0 and 1. Higher means more guesses are flagged.",
  "clustering.min_cluster_size_for_confidence": "Labels from small groups are treated as less certain.",
  "clustering.default_utc_offset_minutes": "For example 60 for CET. Only used when a file has no timezone.",
  "folders.auto_detect_from_archive": "When you point the archive folder at an existing library, scan its folders and update the patterns to match.",
  "folders.collision_suffix": "For example -{n} turns photo.jpg into photo-1.jpg.",
  "folders.sanitize_max_segment_len": "Longer names are shortened before writing.",
  "transfer.default_mode": "Copy keeps the original in the landing zone; move removes it after verification.",
  "dedupe.perceptual_threshold": "0 means pixel-identical; higher allows more difference. 8 is a good start.",
  "dedupe.reimport_already_archived": "Turn this on only if you want duplicates imported again.",
  "archive_dedup.keeper": "Other copies are moved to quarantine and can be restored.",
  "archive_dedup.perceptual_threshold": "0 means pixel-identical; higher allows more difference.",
  "archive_dedup.max_perceptual_compare": "Caps how many image pairs are compared. Lower is faster.",
  "archive_dedup.quarantine_dir": "Relative to the archive folder. Files are never deleted.",
  "archive_learning.max_samples_per_folder": "A few representative photos are enough; more examples improve matching.",
  "archive_learning.max_index_per_run": "Bounds the first-run cost. Remaining folders are sampled on later runs.",
  "archive_learning.min_similarity": "Higher is stricter. 0.92 is a good start.",
  "archive_learning.min_embedding_similarity": "Used when an ONNX or remote semantic model supplies embeddings.",
  "archive_learning.allow_scene_signature_fallback": "Off by default; coarse scene signatures can confuse similar-looking places.",
  "archive_learning.min_coverage": "Between 0 and 1. Prevents one lucky match from renaming a group.",
  "archive_learning.override_geocoded": "Off by default so a restaurant or museum name from OpenStreetMap wins.",
  "localization.language": "Translates generated labels like Park visit, At home, and Morning photos. User labels are not changed.",
  "inference.remote_url": "Only used when analysis runs on a remote worker.",
  "inference.onnx_model_path": "Requires a build with the onnx feature. The backend reads the model input/output shapes.",
  "inference.onnx_labels_path": "One label per line. Its length must equal the model output size.",
  "inference.semantic_prompts_path": "Empty uses bundled MobileCLIP2 S0 prompts for 512-d models. Use off to disable.",
  "inference.onnx_mean": "Comma-separated R,G,B. MobileCLIP2 uses 0,0,0; MobileNet uses 0.5,0.5,0.5.",
  "inference.onnx_std": "Comma-separated R,G,B. Usually 1,1,1 or 0.5,0.5,0.5.",
  "inference.onnx_top_k": "Higher values show more candidate labels.",
  "inference.video_frames": "Requires ffmpeg on PATH. 0 keeps videos metadata-only. Videos are never modified.",
  "inference.remote_api_key_env": "The name of the environment variable that holds the token, not the token itself.",
  "geocoding.endpoint": "Nominatim-compatible service used to translate coordinates into place names.",
  "geocoding.cache_ttl_days": "Lookups are cached so repeat runs stay fast.",
  "metadata.write_back": "Adds a small .xmp file next to sorted photos. Originals are never modified.",
  "metadata.write_back_fields": "Comma-separated, for example: gps, capture_time, city.",
  "notifications.ntfy.server": "Your ntfy server, for example https://ntfy.sh.",
  "notifications.ntfy.token_env": "The name of the environment variable that holds the token.",
};

const SETTING_ENUMS = {
  "transfer.default_mode": ["copy", "move"],
  "folders.on_collision": ["rename", "skip"],
  "dedupe.mode": ["off", "exact", "perceptual"],
  "archive_dedup.mode": ["exact", "perceptual"],
  "archive_dedup.keeper": ["oldest", "newest", "largest", "shortest_path"],
  "inference.backend": ["local", "onnx", "remote"],
  "inference.device": ["auto", "cpu", "gpu"],
  "localization.language": ["en", "nl", "es", "de"],
  "geocoding.provider": ["nominatim"],
  "notifications.ntfy.priority": ["min", "low", "default", "high", "urgent"],
  "scan.extension_filter": ["include", "exclude"],
};

const SETTING_ENUM_LABELS = {
  "scan.extension_filter": {
    include: "Only import the file types listed below",
    exclude: "Import every photo/video type except those listed below",
  },
  "transfer.default_mode": { copy: "Copy (keep the original)", move: "Move (remove the original)" },
  "folders.on_collision": { rename: "Add a number to the new file", skip: "Leave the existing file alone" },
  "dedupe.mode": { off: "Off", exact: "Identical files only", perceptual: "Identical and visually similar" },
  "archive_dedup.mode": { exact: "Identical files only", perceptual: "Identical and visually similar" },
  "archive_dedup.keeper": {
    oldest: "Oldest file",
    newest: "Newest file",
    largest: "Largest file",
    shortest_path: "Shallowest location",
  },
  "inference.backend": { local: "On this machine (heuristics)", onnx: "On this machine (ONNX model)", remote: "On a remote worker" },
  "inference.device": { auto: "Automatic", cpu: "CPU", gpu: "GPU" },
  "localization.language": { en: "English", nl: "Dutch", es: "Spanish", de: "German" },
};

const SETTINGS_FIELD_ORDER = {
  paths: ["landing_zone", "archive_root", "create_archive_root"],
  scan: ["extension_filter", "include_extensions", "exclude_extensions", "recursive", "ignore_hidden", "follow_symlinks", "settle_window_secs", "settle_max_wait_secs", "max_probe_concurrency"],
  clustering: ["event_gap_minutes", "visual_grouping", "visual_split_threshold", "visual_min_gap_seconds", "visual_bridge_threshold", "semantic_split_threshold", "semantic_bridge_threshold", "gap_hours", "spatial_split_km", "default_utc_offset_minutes", "extrapolate_time", "extrapolate_gps", "extrapolate_device", "neighbor_max_gap_minutes", "activity_confidence_threshold", "low_confidence_threshold", "min_cluster_size_for_confidence"],
  folders: ["folder_template", "filename_template", "auto_detect_from_archive", "on_collision", "collision_suffix", "sanitize_max_segment_len"],
  transfer: ["default_mode", "preserve_mtime", "require_all_items_decided", "verify_source_unchanged"],
  dedupe: ["mode", "reimport_already_archived", "check_archive", "index_archive_on_first_run", "perceptual_threshold"],
  archive_dedup: ["mode", "keeper", "perceptual_threshold", "max_perceptual_compare", "ignore_hidden", "quarantine_dir"],
  geocoding: ["enabled", "provider", "endpoint", "user_agent", "cache_ttl_days", "min_interval_ms"],
  localization: ["language"],
  archive_learning: ["enabled", "max_samples_per_folder", "max_index_per_run", "min_similarity", "min_embedding_similarity", "allow_scene_signature_fallback", "min_votes", "min_coverage", "override_geocoded"],
  inference: ["backend", "visual_analysis", "device", "video_frames", "max_image_pixels", "onnx_model_path", "onnx_labels_path", "semantic_prompts_path", "onnx_mean", "onnx_std", "onnx_resize_shortest", "onnx_top_k", "onnx_output_size", "semantic_min_similarity", "semantic_logit_scale", "remote_url", "remote_api_key_env", "remote_timeout_secs"],
  metadata: ["write_back", "sidecar_xmp", "write_back_fields"],
  "notifications.ntfy": ["enabled", "server", "topic", "priority", "token_env", "notify_on_approval_required", "notify_on_job_complete", "notify_on_failure"],
};

const SETTING_UNITS = {
  _secs: "seconds", _hours: "hours", _days: "days", _minutes: "minutes", _ms: "ms",
  _km: "km", _bytes: "bytes",
};

function humanizeSetting(key) {
  const unit = Object.entries(SETTING_UNITS).find(([suffix]) => key.endsWith(suffix));
  const stem = unit ? key.slice(0, -unit[0].length) : key;
  const base = stem.replaceAll("_", " ");
  return (base.charAt(0).toUpperCase() + base.slice(1)) + (unit ? ` (${unit[1]})` : "");
}

function settingLabel(path) {
  return SETTING_LABELS[path] || humanizeSetting(path.split(".").pop());
}

function settingHint(path) {
  return SETTING_HINTS[path] || "";
}

function optionLabel(path, option) {
  return SETTING_ENUM_LABELS[path]?.[option] || option.replaceAll("_", " ");
}

const SETTING_DEPENDENCIES = [
  { watcher: "scan.extension_filter", enabled: (v) => v === "include", targets: ["include_extensions"] },
  { watcher: "scan.extension_filter", enabled: (v) => v === "exclude", targets: ["exclude_extensions"] },
  { watcher: "geocoding.enabled", enabled: (v) => v === true, targets: ["provider", "endpoint", "user_agent", "cache_ttl_days", "min_interval_ms"] },
  { watcher: "inference.backend", enabled: (v) => v === "remote", targets: ["remote_url", "remote_api_key_env", "remote_timeout_secs"] },
  { watcher: "inference.visual_analysis", enabled: (v) => v === true, targets: ["max_image_pixels", "onnx_model_path"] },
  { watcher: "archive_learning.enabled", enabled: (v) => v === true, targets: ["max_samples_per_folder", "max_index_per_run", "min_similarity", "min_embedding_similarity", "allow_scene_signature_fallback", "min_votes", "min_coverage", "override_geocoded"] },
  { watcher: "metadata.write_back", enabled: (v) => v === true, targets: ["sidecar_xmp", "write_back_fields"] },
  { watcher: "notifications.ntfy.enabled", enabled: (v) => v === true, targets: ["server", "topic", "priority", "token_env", "notify_on_approval_required", "notify_on_job_complete", "notify_on_failure"] },
];

function settingValue(path) {
  const input = document.querySelector(`[data-setting-path="${path}"]`);
  if (!input) return undefined;
  if (input.type === "checkbox") return input.checked;
  return input.value;
}

function applySettingDependencies() {
  const prefixOf = (path) => path.slice(0, path.lastIndexOf("."));
  for (const rule of SETTING_DEPENDENCIES) {
    const prefix = prefixOf(rule.watcher);
    const enabled = rule.enabled(settingValue(rule.watcher));
    for (const target of rule.targets) {
      const input = document.querySelector(`[data-setting-path="${prefix}.${target}"]`);
      if (!input) continue;
      input.disabled = !enabled;
      input.closest(".settings-field, .settings-bool")?.classList.toggle("is-disabled", !enabled);
    }
  }
}

const BASIC_FOLDER_PATHS = ["paths.landing_zone", "paths.archive_root", "folders.auto_detect_from_archive"];
const BASIC_EVERYDAY_PATHS = [
  "transfer.default_mode",
  "dedupe.mode",
  "dedupe.reimport_already_archived",
  "folders.folder_template",
  "folders.filename_template",
  "folders.on_collision",
  "localization.language",
  "inference.backend",
  "inference.visual_analysis",
  "geocoding.enabled",
  "archive_learning.enabled",
  "notifications.ntfy.enabled",
  "notifications.ntfy.server",
  "notifications.ntfy.topic",
];
const BASIC_SETTING_PATHS = new Set([...BASIC_FOLDER_PATHS, "paths.create_archive_root", ...BASIC_EVERYDAY_PATHS]);

function readSettingPath(object, path) {
  return String(path).split(".").reduce((node, key) => (node && typeof node === "object" ? node[key] : undefined), object);
}

function humanizeSection(section) {
  const base = section.split(".").pop().replaceAll("_", " ");
  return base.charAt(0).toUpperCase() + base.slice(1);
}

function settingField(path, value, { browseTarget = null } = {}) {
  const enumValues = SETTING_ENUMS[path];
  const inputId = `setting-${path.replaceAll(".", "-")}`;
  const isWide = !!browseTarget
    || /(_template|remote_url|endpoint|user_agent|quarantine_dir|landing_zone|archive_root|work_dir|onnx_model_path)$/.test(path)
    || Array.isArray(value)
    || (typeof value === "string" && value.length > 42);
  let control;
  let type;
  if (enumValues) {
    type = "enum";
    control = el("select", { id: inputId });
    for (const option of enumValues) control.append(el("option", { value: option, text: optionLabel(path, option), selected: value === option }));
  } else if (typeof value === "boolean") {
    type = "boolean";
    control = el("input", { type: "checkbox", id: inputId, checked: value });
    control.dataset.settingPath = path;
    control.dataset.settingType = type;
    const hint = settingHint(path);
    return el("label", { class: `settings-bool ${hint ? "has-hint" : ""}`, for: inputId },
      control,
      el("span", { class: "settings-bool-text" },
        settingLabel(path),
        hint ? el("span", { class: "settings-hint", text: hint }) : null,
      ),
    );
  } else if (typeof value === "number") {
    type = "number";
    const display = Number.isInteger(value) ? value : Number(value.toFixed(4));
    control = el("input", { type: "number", id: inputId, value: display, step: Number.isInteger(value) ? "1" : "0.01" });
  } else if (Array.isArray(value)) {
    const numeric = value.every((part) => typeof part === "number")
      || /\.onnx_(mean|std)$/.test(path);
    type = numeric ? "numbers" : "array";
    control = el("input", { type: "text", id: inputId, value: value.join(", "), spellcheck: "false" });
  } else {
    type = value === null ? "nullable" : "string";
    control = el("input", {
      type: "text",
      id: inputId,
      value: value === null || value === undefined ? "" : value,
      placeholder: value === null ? "unset" : "",
      spellcheck: "false",
    });
  }
  control.dataset.settingPath = path;
  control.dataset.settingType = type;
  const hint = settingHint(path);
  if (browseTarget) {
    const inputWrap = el("div", { class: "path-input-wrap" }, control);
    attachPathAutocomplete(control);
    return el("div", { class: `settings-field settings-folder-field ${isWide ? "wide" : ""}` },
      el("label", { class: "settings-field-label", for: inputId, text: settingLabel(path) }),
      el("div", { class: "settings-input-row" },
        inputWrap,
        el("button", {
          class: "btn tiny secondary settings-browse",
          type: "button",
          onclick: () => openFolderPicker({
            target: browseTarget,
            mode: "field",
            fieldInputId: inputId,
            currentPath: control.value,
            reason: browseTarget === "archive"
              ? "Choose the folder where sorted files are stored."
              : "Choose the folder where new photos and videos arrive.",
          }),
          text: "Browse…",
        }),
      ),
      hint ? el("span", { class: "settings-hint", text: hint }) : null,
    );
  }
  return el("label", { class: `settings-field ${isWide ? "wide" : ""}`, for: inputId },
    settingLabel(path),
    control,
    hint ? el("span", { class: "settings-hint", text: hint }) : null,
  );
}

function orderedSectionEntries(section, value) {
  const order = SETTINGS_FIELD_ORDER[section] || [];
  return Object.entries(value).sort((a, b) => {
    const ia = order.indexOf(a[0]);
    const ib = order.indexOf(b[0]);
    if (ia === -1 && ib === -1) return 0;
    if (ia === -1) return 1;
    if (ib === -1) return -1;
    return ia - ib;
  });
}

async function scanArchiveStructure() {
  if (state.archiveStructureLoading) return;
  state.archiveStructureLoading = true;
  state.archiveStructureError = null;
  if (state.view === "settings") renderSettings();
  try {
    state.archiveStructure = await api("/api/archive-structure/scan", { method: "POST" });
  } catch (err) {
    state.archiveStructureError = err.message;
    toast(`Archive layout scan failed: ${err.message}`, true);
  } finally {
    state.archiveStructureLoading = false;
    if (state.view === "settings") renderSettings();
  }
}

async function applyArchiveStructure() {
  if (state.archiveStructureLoading) return;
  state.archiveStructureLoading = true;
  state.archiveStructureError = null;
  if (state.view === "settings") renderSettings();
  try {
    const data = await api("/api/archive-structure/apply", { method: "POST" });
    if (data?.settings) state.settings = data.settings;
    if (data?.archive_structure) state.archiveStructure = data.archive_structure;
    await Promise.allSettled([loadConfig(), loadStorage(), loadSettings()]);
    toast(data?.applied
      ? "Archive layout applied to folder patterns."
      : "Folder patterns already match the archive layout.");
  } catch (err) {
    state.archiveStructureError = err.message;
    toast(`Archive layout not applied: ${err.message}`, true);
  } finally {
    state.archiveStructureLoading = false;
    if (state.view === "settings") renderSettings();
  }
}

function renderArchiveStructureCard() {
  const report = state.archiveStructure;
  const card = el("div", { class: "archive-layout" },
    el("div", { class: "archive-layout-head" },
      el("div", null,
        el("strong", { text: "Detect layout from existing archive" }),
        el("p", {
          class: "muted tiny",
          text: "Scan the archive folder already configured above and copy its directory pattern into the templates.",
        }),
      ),
      el("button", {
        class: "btn tiny secondary",
        type: "button",
        disabled: state.archiveStructureLoading,
        onclick: scanArchiveStructure,
        text: state.archiveStructureLoading ? "Scanning…" : "Scan archive",
      }),
    ),
  );
  if (state.archiveStructureError) {
    card.append(el("div", { class: "warning error", text: state.archiveStructureError }));
  }
  if (!report) return card;
  if (!report.total_files) {
    card.append(el("div", { class: "muted small", text: "No media files were found in the archive yet, so there is no layout to learn." }));
  } else if (!report.folder_template) {
    card.append(el("div", { class: "muted small", text: "No folder pattern was detected." }));
  } else {
    const rows = el("div", { class: "kv" },
      kv("Folder pattern", report.folder_template),
      kv("File name pattern", `${report.filename_template}${report.filename_detected ? " (detected)" : " (kept current)"}`),
      kv("Matches", `${report.matched_files} of ${report.total_files} files (${Math.round(report.coverage * 100)}%)`),
      kv("Confidence", `${Math.round((report.confidence || 0) * 100)}%`),
    );
    if (report.examples?.length) {
      rows.append(el("div", { class: "kv-row" },
        el("span", { class: "k", text: "Examples" }),
        el("span", { class: "v archive-layout-examples", text: report.examples.slice(0, 3).join("\n") }),
      ));
    }
    card.append(rows);
    if (report.changes_needed) {
      card.append(el("div", { class: "row gap wrap archive-layout-actions" },
        el("button", {
          class: "btn tiny primary",
          type: "button",
          disabled: state.archiveStructureLoading,
          onclick: applyArchiveStructure,
          text: "Apply detected layout",
        }),
        el("span", { class: "muted tiny", text: "Saves the detected patterns to settings." }),
      ));
    } else {
      card.append(el("div", { class: "muted small", text: "Current folder templates already match this layout." }));
    }
  }
  for (const warning of report.warnings || []) {
    card.append(el("div", { class: "muted tiny", text: `Note: ${warning}` }));
  }
  return card;
}

function renderFoldersPanel(settings) {
  const landing = readSettingPath(settings, "paths.landing_zone")
    ?? state.config?.paths?.landing_zone
    ?? state.health?.landing_zone
    ?? "";
  const archive = readSettingPath(settings, "paths.archive_root")
    ?? state.config?.paths?.archive_root
    ?? state.health?.archive_root
    ?? "";
  const createArchive = readSettingPath(settings, "paths.create_archive_root")
    ?? state.config?.paths?.create_archive_root
    ?? false;
  return el("section", { class: "panel settings-panel settings-basic-panel" },
    el("div", { class: "panel-head" },
      el("div", null,
        el("h3", { text: "Folders" }),
        el("p", { text: "Where new files arrive and where your sorted archive lives." }),
      ),
    ),
    el("div", { class: "settings-fields settings-fields-single" },
      settingField("paths.landing_zone", landing, { browseTarget: "landing" }),
      settingField("paths.archive_root", archive, { browseTarget: "archive" }),
      settingField("paths.create_archive_root", createArchive),
    ),
    renderArchiveStructureCard(),
  );
}

function renderEverydayPanel(settings) {
  const grid = el("div", { class: "settings-fields" });
  for (const path of BASIC_EVERYDAY_PATHS) {
    const value = readSettingPath(settings, path);
    if (value === undefined) continue;
    grid.append(settingField(path, value));
  }
  return el("section", { class: "panel settings-panel settings-basic-panel" },
    el("div", { class: "panel-head" },
      el("div", null,
        el("h3", { text: "Everyday behavior" }),
        el("p", { text: "The handful of options that matter most for importing, grouping, and notifications." }),
      ),
    ),
    grid,
  );
}

function orderedSettingSections(settings) {
  const keys = Object.keys(SETTINGS_SECTIONS);
  for (const key of Object.keys(settings || {})) {
    if (key === "notifications" && settings[key] && typeof settings[key] === "object" && !Array.isArray(settings[key])) {
      for (const sub of Object.keys(settings[key])) {
        const dotted = `notifications.${sub}`;
        if (!keys.includes(dotted)) keys.push(dotted);
      }
      continue;
    }
    if (!keys.includes(key)) keys.push(key);
  }
  return keys;
}

function renderAdvancedSettings(settings) {
  const details = el("details", { class: "advanced-settings" },
    el("summary", null,
      el("span", { class: "advanced-settings-title", text: "Advanced settings" }),
      el("span", { class: "muted tiny", text: "Scanning, grouping, inference, metadata, archive cleanup, and notification details." }),
    ),
  );
  const body = el("div", { class: "advanced-settings-body" });
  let count = 0;
  for (const section of orderedSettingSections(settings)) {
    const value = readSettingPath(settings, section);
    if (!value || typeof value !== "object" || Array.isArray(value)) continue;
    const entries = orderedSectionEntries(section, value)
      .filter(([key]) => !BASIC_SETTING_PATHS.has(`${section}.${key}`));
    if (!entries.length) continue;
    const [title, description] = SETTINGS_SECTIONS[section] || [humanizeSection(section), "Additional advanced options."];
    const sectionDetails = el("details", { class: "settings-section-details settings-panel", open: true, dataset: { section } },
      el("summary", { class: "settings-section-summary" },
        el("span", { class: "settings-section-title", text: title }),
        el("span", { class: "settings-section-desc", text: description }),
      ),
    );
    const grid = el("div", { class: "settings-fields" });
    for (const [key, fieldValue] of entries) grid.append(settingField(`${section}.${key}`, fieldValue));
    sectionDetails.append(grid);
    body.append(sectionDetails);
    count += 1;
  }
  if (!count) body.append(el("div", { class: "empty-state compact", text: "No advanced settings available." }));
  details.append(body);
  return details;
}

function renderSettingsForm(settings) {
  const root = el("div", { id: "settings-form" });
  root.append(el("div", { class: "settings-wrap" },
    renderFoldersPanel(settings),
    renderEverydayPanel(settings),
  ));
  root.append(renderAdvancedSettings(settings));
  root.append(el("div", { class: "settings-footer sticky" },
    el("button", { class: "btn primary", id: "settings-save", type: "button", onclick: saveSettings, text: "Save settings" }),
    el("button", { class: "btn secondary", type: "button", onclick: discardSettings, text: "Discard changes" }),
    el("span", { class: "muted small", text: "Saved to disk · applied to new jobs immediately" }),
  ));
  queueMicrotask(() => {
    for (const input of root.querySelectorAll("[data-setting-path]")) {
      input.addEventListener("change", applySettingDependencies);
    }
    applySettingDependencies();
  });
  return root;
}

function collectSettings() {
  const copy = structuredClone(state.settings || {});
  for (const input of document.querySelectorAll("[data-setting-path]")) {
    const path = input.dataset.settingPath.split(".");
    const type = input.dataset.settingType;
    let value;
    if (type === "boolean") value = input.checked;
    else if (type === "number") value = input.value.trim() === "" ? null : Number(input.value);
    else if (type === "array") value = input.value.split(",").map((part) => part.trim()).filter(Boolean);
    else if (type === "numbers") value = input.value.split(",").map((part) => part.trim()).filter(Boolean).map(Number);
    else if (type === "nullable") value = input.value.trim() === "" ? null : Number(input.value);
    else value = input.value;
    let node = copy;
    for (const key of path.slice(0, -1)) {
      if (!node[key] || typeof node[key] !== "object") node[key] = {};
      node = node[key];
    }
    node[path[path.length - 1]] = value;
  }
  return copy;
}

async function discardSettings() {
  state.settingsError = null;
  await loadSettings();
  if (state.view === "settings") renderSettings();
}

async function saveSettings() {
  const button = document.getElementById("settings-save");
  if (button) { button.disabled = true; button.textContent = "Applying…"; }
  state.settingsError = null;
  const previousArchive = state.settings?.paths?.archive_root ?? state.config?.paths?.archive_root ?? "";
  try {
    const payload = collectSettings();
    const data = await api("/api/settings", { method: "PUT", body: payload });
    state.settings = data.settings || payload;
    if (data.saved_to) state.settingsMeta = { ...(state.settingsMeta || {}), saved_to: data.saved_to };
    if (data.archive_structure) state.archiveStructure = data.archive_structure;
    const nextArchive = state.settings?.paths?.archive_root ?? payload?.paths?.archive_root ?? "";
    const archiveChanged = String(previousArchive) !== String(nextArchive);
    await loadConfig();
    await loadStorage();
    if (archiveChanged) {
      await Promise.allSettled([loadPlans(), loadJobs({ render: false }), refreshHistory({ render: false })]);
    }
    await loadSettings();
    if (data.archive_structure_applied && data.archive_structure?.folder_template) {
      toast(`Settings saved. Detected archive layout ${data.archive_structure.folder_template} and updated folder patterns.`);
    } else {
      toast("Settings saved and applied to new jobs.");
    }
  } catch (err) {
    state.settingsError = err.message;
    toast(`Settings not applied: ${err.message}`, true);
  } finally {
    if (button) { button.disabled = false; button.textContent = "Save settings"; }
    if (state.view === "settings") renderCurrentView();
    else if (state.view === "runs") renderRuns();
  }
}

function renderDiagnostics() {
  const c = state.config || {};
  const h = state.health || {};
  const user = state.user;
  const startup = el("section", { class: "diagnostics-section" },
    el("h3", { text: "Startup-only settings" }),
    el("p", { class: "muted small", text: "Set in TOML/env; changing these requires a restart." }),
    el("div", { class: "kv" },
      kv("Work directory", state.settingsMeta?.work_dir || "—"),
      kv("Server bind", c.server?.bind || "—"),
      kv("Auth mode", c.auth?.mode || h.auth_mode || "—"),
      kv("Public URL", c.server?.public_url || "not set"),
    ),
  );
  const service = el("section", { class: "diagnostics-section" },
    el("h3", { text: "Service" }),
    el("p", { class: "muted small", text: "Runtime and authentication identity." }),
    el("div", { class: "kv" },
      kv("Status", h.status || "unknown"),
      kv("Version", h.version || "—"),
      kv("User", user?.username || "—"),
      kv("Groups", (user?.groups || []).join(", ") || "—"),
      kv("Started", fmtDate(h.started_at)),
      kv("Jobs tracked", String(state.jobs.length)),
    ),
  );
  const safety = el("section", { class: "diagnostics-section" },
    el("h3", { text: "Safety model" }),
    el("p", { class: "muted small", text: "What protects the archive." }),
    el("div", { class: "kv" },
      kv("Commit 1", "read-only analysis, draft plan"),
      kv("Commit 2", "approved plan + source re-hash + verified transfer"),
      kv("Moves", "atomic rename; EXDEV copy -> verify -> delete"),
      kv("Rollback", "hash-verified; run record required"),
      kv("Archive dedup", "quarantine only; never deletes"),
      kv("Write-back", c.metadata?.write_back ? "enabled (XMP sidecars)" : "disabled"),
    ),
  );
  const details = el("details", { class: "settings-diagnostics panel" },
    el("summary", null,
      el("span", { text: "Diagnostics & service info" }),
      el("span", { class: "muted tiny", text: "Startup-only settings, service, safety model, effective configuration" }),
    ),
    el("div", { class: "diagnostics-body" },
      el("div", { class: "diagnostics-grid" }, startup, service, safety),
      el("section", { class: "diagnostics-section diagnostics-config" },
        el("div", { class: "panel-head" },
          el("div", null,
            el("h3", { text: "Effective configuration" }),
            el("p", { text: "Redacted values currently active in the process." }),
          ),
          el("button", { class: "btn tiny secondary", type: "button", onclick: copyConfig, text: "Copy JSON" }),
        ),
        el("details", { class: "config-details" },
          el("summary", { class: "muted small", text: "Show full active config" }),
          el("pre", { class: "json-pre", text: JSON.stringify(c, null, 2) }),
        ),
      ),
    ),
  );
  return details;
}

function renderSettings() {
  const box = $("view-settings");
  clear(box);
  const settings = state.settings;

  box.append(el("div", { class: "page-head settings-page-head" },
    el("div", null,
      el("h1", { text: "Settings" }),
      el("p", { text: "Change how media-sorterr imports, groups, and moves files. Changes are saved to disk and apply to the next scan or batch. Running jobs keep their current settings." }),
    ),
    el("div", { class: "row gap wrap" },
      el("button", { class: "btn primary", type: "button", onclick: saveSettings, text: "Save settings" }),
      el("button", { class: "btn secondary", type: "button", onclick: discardSettings, text: "Reload" }),
      el("button", { class: "btn ghost icon-only", type: "button", onclick: refreshAll, title: "Refresh all" }, iconSvg("refresh", 15)),
    ),
  ));

  if (state.settingsError) {
    box.append(el("div", { class: "warning error", text: state.settingsError }));
  }
  if (!settings) {
    box.append(el("div", { class: "panel" }, el("div", { class: "empty-state", text: state.settingsLoading ? "Loading settings…" : "Settings unavailable. Check the server logs." })));
    if (!state.settingsLoading) {
      state.settingsLoading = true;
      loadSettings().finally(() => {
        state.settingsLoading = false;
        if (state.view === "settings") renderSettings();
      });
    }
    return;
  }

  box.append(renderSettingsForm(settings));
  box.append(renderDiagnostics());
}

function kv(k, v) { return el("div", { class: "kv-row" }, el("span", { class: "k", text: k }), el("span", { class: "v", text: String(v ?? "—") })); }

async function copyConfig() {
  try {
    await navigator.clipboard.writeText(JSON.stringify(state.config || {}, null, 2));
    toast("Configuration copied to clipboard.");
  } catch { toast("Clipboard unavailable; select the JSON manually.", true); }
}

/* ------------------------------------------------------------------ */
/* Command palette                                                    */
/* ------------------------------------------------------------------ */

function commands() {
  const cmds = [
    { icon: "runs", label: "Go to Runs", hint: "Analyze, review, execute", run: () => setView("runs") },
    { icon: "settings", label: "Go to Settings", hint: "Folders and configuration", run: () => setView("settings") },
    { icon: "plus", label: "Analyze landing zone", hint: "Read-only analysis", run: () => startAnalysis("landing") },
    { icon: "scan", label: "Scan archive for duplicates", hint: "Read-only quarantine plan", run: () => startAnalysis("archive") },
    { icon: "refresh", label: "Refresh data", hint: "Reload plans, jobs, runs", run: refreshAll },
    { icon: "settings", label: "Open options menu", hint: "Ctrl/Cmd+B", run: toggleOptionsMenu },
  ];
  const recent = [];
  const seen = new Set();
  for (const plan of state.plans) {
    recent.push({
      type: "plan",
      batchId: plan.batch_id,
      date: Date.parse(plan.updated_at || plan.created_at || 0) || 0,
      plan,
    });
  }
  for (const run of state.runs) {
    if (seen.has(run.batch_id)) continue;
    recent.push({
      type: "run",
      batchId: run.batch_id,
      date: Date.parse(run.updated_at || run.created_at || 0) || 0,
      run,
    });
  }
  recent.sort((a, b) => b.date - a.date);
  for (const entry of recent.slice(0, 10)) {
    if (seen.has(entry.batchId)) continue;
    seen.add(entry.batchId);
    if (entry.type === "plan") {
      const plan = entry.plan;
      cmds.push({
        icon: plan.kind === "archive_dedup" ? "archive" : "plus",
        label: `Open run ${shortId(plan.batch_id)}`,
        hint: `${planKindLabel(plan.kind)} · ${plan.summary?.items || 0} items · ${statusLabel(plan.status)}`,
        run: () => selectPlan(plan.batch_id),
      });
    } else {
      const run = entry.run;
      cmds.push({
        icon: "history",
        label: `Open run record ${shortId(run.batch_id)}`,
        hint: `${run.mode} · ${run.items} items · ${statusLabel(run.status)}`,
        run: () => openRunRecord(run.batch_id),
      });
    }
  }
  return cmds;
}

function openCommand() {
  closeDetail();
  closePreview();
  $("command").classList.remove("hidden");
  $("command-input").value = "";
  state.palette.index = 0;
  renderCommand();
  setTimeout(() => $("command-input").focus(), 20);
  $("command-input").onkeydown = handleCommandKey;
}
function closeCommand() { $("command").classList.add("hidden"); }
function renderCommand() {
  const query = ($("command-input").value || "").toLowerCase().trim();
  const items = commands().filter((cmd) => !query || `${cmd.label} ${cmd.hint}`.toLowerCase().includes(query));
  state.palette.items = items;
  if (state.palette.index >= items.length) state.palette.index = Math.max(0, items.length - 1);
  const list = $("command-list");
  clear(list);
  if (!items.length) { list.append(el("div", { class: "command-empty", text: "No matching commands." })); return; }
  items.forEach((cmd, index) => {
    list.append(el("button", {
      class: `command-item ${index === state.palette.index ? "active" : ""}`,
      onmouseenter: () => { state.palette.index = index; renderCommand(); },
      onclick: () => { closeCommand(); cmd.run(); },
    },
      el("span", { class: "cmd-icon" }, iconSvg(cmd.icon || "overview", 15)),
      el("span", { class: "cmd-copy" }, el("span", { class: "cmd-label", text: cmd.label }), el("span", { class: "cmd-hint", text: cmd.hint })),
      el("kbd", { text: "↵" }),
    ));
  });
  list.querySelector(".active")?.scrollIntoView({ block: "nearest" });
}
function handleCommandKey(event) {
  if (event.key === "ArrowDown") { event.preventDefault(); state.palette.index = Math.min(state.palette.items.length - 1, state.palette.index + 1); renderCommand(); }
  else if (event.key === "ArrowUp") { event.preventDefault(); state.palette.index = Math.max(0, state.palette.index - 1); renderCommand(); }
  else if (event.key === "Enter") { event.preventDefault(); const cmd = state.palette.items[state.palette.index]; if (cmd) { closeCommand(); cmd.run(); } }
  else if (event.key === "Escape") { event.preventDefault(); closeCommand(); }
}

/* ------------------------------------------------------------------ */
/* Preview                                                            */
/* ------------------------------------------------------------------ */

function openPreview(item) {
  const url = appUrl(`api/preview?path=${encodeURIComponent(item.source_path)}`);
  const content = $("preview-content");
  content.replaceChildren();
  if (isPhoto(item)) content.append(el("img", { src: url, alt: basename(item.source_path) }));
  else if (isVideo(item)) content.append(el("video", { src: url, controls: true, autoplay: false }));
  else content.append(el("p", { class: "muted", text: "No inline preview for this file type." }));
  content.append(el("div", { class: "preview-meta", text: item.source_path }));
  $("preview").classList.remove("hidden");
}
function closePreview() { $("preview").classList.add("hidden"); $("preview-content").replaceChildren(); }
