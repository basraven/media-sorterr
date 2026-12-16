/* media-sorterr admin console — dependency-free. */
"use strict";

const state = {
  config: null,
  health: null,
  user: null,
  plans: [],
  plan: null,
  selectedBatch: null,
  jobs: [],
  runs: [],
  run: null,
  settings: null,
  settingsMeta: null,
  settingsLoading: false,
  settingsError: null,
  view: "overview",
  search: "",
  filters: { status: "all", low: false, dupes: false, inferred: false },
  clusterSort: "confidence",
  planInitFor: null,
  jobFilter: "all",
  selectedItems: new Set(),
  collapsedClusters: new Set(),
  jobStatus: new Map(),
  palette: { items: [], index: 0, seq: "" },
  busy: false,
};

const $ = (id) => document.getElementById(id);
const isMobile = () => window.innerWidth <= 980;
const isTyping = (target) => {
  const tag = target?.tagName?.toLowerCase();
  return tag === "input" || tag === "textarea" || tag === "select" || target?.isContentEditable;
};

const VIEWS = {
  overview: { title: "Overview", sub: "Operational snapshot of the review queue, jobs, and media paths.", placeholder: "Search plans, activity, paths…" },
  review: { title: "Review queue", sub: "Approve, deny, or correct inferred metadata before anything moves.", placeholder: "Search files, activity, target paths…" },
  jobs: { title: "Jobs", sub: "Long-running scans, executions, and rollbacks.", placeholder: "Search jobs, stages, errors…" },
  history: { title: "History", sub: "Transfer audit records and reversible batch history.", placeholder: "Search batch ids, paths, checksums…" },
  system: { title: "Settings", sub: "Edit service, storage, analysis, and notification behavior.", placeholder: "Search settings…" },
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
  $("sidebar-close").replaceChildren(iconSvg("close", 14));
  $("preview-close").replaceChildren(iconSvg("close", 16));
  $("search-icon").replaceChildren(iconSvg("scan", 15));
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
  const res = await fetch(path, opts);
  const text = await res.text();
  let data = null;
  if (text) { try { data = JSON.parse(text); } catch { data = text; } }
  if (!res.ok) {
    const msg = data?.error?.message || (typeof data === "string" ? data : "") || res.statusText;
    if (res.status === 401) banner(`Authentication required: ${msg}`, true);
    throw new Error(msg || `HTTP ${res.status}`);
  }
  return data;
}

/* ------------------------------------------------------------------ */
/* Boot                                                                */
/* ------------------------------------------------------------------ */

document.addEventListener("DOMContentLoaded", init);

async function init() {
  restoreSidebar();
  installIcons();
  bindChrome();
  bindKeyboard();
  hideBanner();

  const hash = parseHash();
  state.view = hash.view;
  state.selectedBatch = hash.plan;
  if (hash.plan) state.view = "review";

  try {
    await loadConfig();
  } catch (err) { banner(err.message, true); }

  await refreshAll();
  if (state.selectedBatch) {
    const exists = state.plans.some((p) => p.batch_id === state.selectedBatch);
    if (exists) await selectPlan(state.selectedBatch, { switchView: true });
    else if (state.view === "review") setView("review", { updateHash: false });
  } else {
    setView(state.view, { updateHash: false });
  }

  setInterval(pollJobs, 1500);
  setInterval(refreshHistory, 15000);
  window.addEventListener("resize", () => {
    if (!isMobile()) {
      $("app").classList.remove("sidebar-open");
      $("drawer-backdrop").classList.remove("show");
    }
    updateMenuButton();
  });
}

function parseHash() {
  const raw = location.hash.replace(/^#/, "");
  if (raw.startsWith("plan=")) return { view: "review", plan: decodeURIComponent(raw.slice(5)) };
  if (raw.startsWith("view=")) {
    const view = raw.slice(5);
    if (VIEWS[view]) return { view, plan: null };
  }
  return { view: "overview", plan: null };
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
  $("menu-toggle").addEventListener("click", toggleSidebar);
  $("sidebar-close").addEventListener("click", closeMobileDrawer);
  $("drawer-backdrop").addEventListener("click", closeMobileDrawer);
  $("sidebar-system").addEventListener("click", () => setView("system"));
  document.querySelectorAll(".nav-item").forEach((button) => {
    button.addEventListener("click", () => {
      setView(button.dataset.view);
      closeMobileDrawer();
    });
  });
  $("analyze-landing").addEventListener("click", () => startAnalysis("landing"));
  $("analyze-archive").addEventListener("click", () => startAnalysis("archive"));
  $("refresh").addEventListener("click", refreshAll);
  $("command-open").addEventListener("click", openCommand);
  $("command-input").addEventListener("input", () => { state.palette.index = 0; renderCommand(); });
  $("command").addEventListener("click", (event) => { if (event.target === $("command")) closeCommand(); });
  $("preview-close").addEventListener("click", closePreview);
  $("preview").addEventListener("click", (event) => { if (event.target === $("preview")) closePreview(); });
  $("detail").addEventListener("click", (event) => { if (event.target === $("detail")) closeDetail(); });

  let searchTimer = null;
  $("global-search").addEventListener("input", (event) => {
    state.search = event.target.value.trim();
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      renderPlanList();
      if (state.view === "review" || state.view === "overview" || state.view === "jobs" || state.view === "history") renderCurrentView();
    }, 120);
  });
  $("global-search").addEventListener("keydown", (event) => {
    if (event.key === "Escape") { event.target.value = ""; state.search = ""; event.target.blur(); renderCurrentView(); }
  });
  window.addEventListener("hashchange", async () => {
    const hash = parseHash();
    if (hash.plan) {
      if (state.selectedBatch !== hash.plan) await selectPlan(hash.plan, { switchView: true, updateHash: false });
    } else if (VIEWS[hash.view]) {
      setView(hash.view, { updateHash: false });
    }
  });
}

function restoreSidebar() {
  const collapsed = localStorage.getItem("media-sorterr.sidebar") === "collapsed";
  $("app").classList.toggle("sidebar-collapsed", collapsed && !isMobile());
  updateMenuButton();
}
function toggleSidebar() {
  const app = $("app");
  if (isMobile()) {
    app.classList.toggle("sidebar-open");
    $("drawer-backdrop").classList.toggle("show", app.classList.contains("sidebar-open"));
  } else {
    app.classList.toggle("sidebar-collapsed");
    localStorage.setItem("media-sorterr.sidebar", app.classList.contains("sidebar-collapsed") ? "collapsed" : "open");
  }
  updateMenuButton();
}
function closeMobileDrawer() {
  $("app").classList.remove("sidebar-open");
  $("drawer-backdrop").classList.remove("show");
  updateMenuButton();
}
function updateMenuButton() {
  const open = isMobile()
    ? $("app").classList.contains("sidebar-open")
    : !$("app").classList.contains("sidebar-collapsed");
  $("menu-toggle").setAttribute("aria-expanded", open ? "true" : "false");
}

function bindKeyboard() {
  document.addEventListener("keydown", (event) => {
    const typing = isTyping(event.target);
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
      event.preventDefault(); openCommand(); return;
    }
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "b") {
      event.preventDefault(); toggleSidebar(); return;
    }
    if (event.key === "Escape") {
      if (!$("preview").classList.contains("hidden")) { closePreview(); return; }
      if (!$("detail").classList.contains("hidden")) { closeDetail(); return; }
      if (!$("command").classList.contains("hidden")) { closeCommand(); return; }
    }
    if (typing) return;
    if (event.key === "/") { event.preventDefault(); $("global-search").focus(); return; }
    if (event.key === "?") {
      toast("Shortcuts: Ctrl/Cmd+K command palette · Ctrl/Cmd+B sidebar · / search · g then o/r/j/l/s · Esc closes panels");
      return;
    }
    if (event.key === "g") {
      state.palette.seq = "g";
      clearTimeout(bindKeyboard._seqTimer);
      bindKeyboard._seqTimer = setTimeout(() => { state.palette.seq = ""; }, 900);
      return;
    }
    if (state.palette.seq === "g") {
      const map = { o: "overview", r: "review", j: "jobs", h: "history", s: "system" };
      const target = map[event.key.toLowerCase()];
      state.palette.seq = "";
      if (target) { event.preventDefault(); setView(target); }
    }
  });
}

function setView(view, { updateHash = true } = {}) {
  if (!VIEWS[view]) view = "overview";
  state.view = view;
  document.querySelectorAll(".nav-item").forEach((button) => button.classList.toggle("active", button.dataset.view === view));
  document.querySelectorAll(".view").forEach((section) => section.classList.toggle("hidden", section.id !== `view-${view}`));
  updateHeader();
  if (updateHash) {
    if (view === "review" && state.selectedBatch) window.history.replaceState(null, "", `#plan=${encodeURIComponent(state.selectedBatch)}`);
    else window.history.replaceState(null, "", `#view=${view}`);
  }
  renderCurrentView();
  window.scrollTo({ top: 0, behavior: "instant" });
  closeMobileDrawer();
}

function updateHeader() {
  const meta = VIEWS[state.view] || VIEWS.overview;
  $("crumb-current").textContent = meta.title;
  $("view-title").textContent = meta.title;
  $("global-search").placeholder = meta.placeholder;
  if ($("global-search").value !== state.search) $("global-search").value = state.search;
}

function renderCurrentView() {
  if (state.view === "overview") renderOverview();
  else if (state.view === "review") renderReview();
  else if (state.view === "jobs") renderJobs();
  else if (state.view === "history") renderHistory();
  else if (state.view === "system") renderSystem();
}

/* ------------------------------------------------------------------ */
/* Data refresh                                                        */
/* ------------------------------------------------------------------ */

async function refreshAll() {
  await Promise.allSettled([loadPlans(), loadJobs(), refreshHistory(), loadSettings()]);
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
    renderPlanList();
    updateBadges();
    if (state.selectedBatch && state.plans.some((p) => p.batch_id === state.selectedBatch)) {
      await fetchPlan(state.selectedBatch, { render: state.view === "review" });
    }
  } catch (err) { banner(err.message, true); }
}

async function fetchPlan(batchId, { render = true } = {}) {
  try {
    state.plan = await api(`/api/plans/${encodeURIComponent(batchId)}`);
    state.selectedBatch = batchId;
    if (state.planInitFor !== state.plan.batch_id) {
      state.planInitFor = state.plan.batch_id;
      state.collapsedClusters = new Set((state.plan.clusters || []).map((c) => c.id));
      const firstLow = (state.plan.clusters || []).find((c) => c.low_confidence);
      if (firstLow) state.collapsedClusters.delete(firstLow.id);
    }
    state.selectedItems = new Set([...state.selectedItems].filter((id) => state.plan.items?.some((i) => i.id === id)));
    renderPlanList();
    updateBadges();
    if (render && state.view === "review") renderReview();
  } catch (err) { toast(err.message, true); }
}

async function selectPlan(batchId, { switchView = true, updateHash = true } = {}) {
  await fetchPlan(batchId, { render: false });
  if (!state.plan) return;
  state.selectedItems.clear();
  if (switchView) state.view = "review";
  if (switchView) {
    document.querySelectorAll(".nav-item").forEach((button) => button.classList.toggle("active", button.dataset.view === "review"));
    document.querySelectorAll(".view").forEach((section) => section.classList.toggle("hidden", section.id !== "view-review"));
    updateHeader();
  }
  if (updateHash) window.history.replaceState(null, "", `#plan=${encodeURIComponent(batchId)}`);
  if (switchView) {
    renderReview();
    window.scrollTo({ top: 0, behavior: "instant" });
  }
  closeMobileDrawer();
}

async function loadJobs() {
  try {
    state.jobs = await api("/api/jobs");
    updateBadges();
    if (state.view === "jobs") renderJobs();
    if (state.view === "overview") renderOverview();
  } catch { /* polling is best-effort */ }
}

async function pollJobs() {
  const previous = state.jobStatus;
  const before = state.jobs.map((j) => `${j.id}:${j.status}`).join("|");
  await loadJobs();
  const after = state.jobs.map((j) => `${j.id}:${j.status}`).join("|");
  let changed = false;
  for (const job of state.jobs) {
    const was = previous.get(job.id);
    if (was && was !== job.status && ["succeeded", "failed", "cancelled"].includes(job.status)) {
      changed = true;
      if (job.status === "succeeded") toast(`${job.kind.replaceAll("_", " ")} completed${job.plan_id ? ` — ${shortId(job.plan_id)}` : ""}.`);
      else if (job.status === "cancelled") toast(`${job.kind.replaceAll("_", " ")} cancelled.`);
      else toast(`${job.kind.replaceAll("_", " ")} failed: ${job.error || job.message}`, true);
    }
    previous.set(job.id, job.status);
  }
  if (changed || before !== after) {
    await Promise.allSettled([loadPlans(), refreshHistory()]);
    if (state.selectedBatch && state.plans.some((p) => p.batch_id === state.selectedBatch)) {
      await fetchPlan(state.selectedBatch, { render: state.view === "review" });
    }
    renderCurrentView();
  }
}

async function refreshHistory() {
  try {
    const data = await api("/api/runs");
    state.runs = data.runs || [];
    updateBadges();
    if (state.view === "history") renderHistory();
    if (state.view === "overview") renderOverview();
  } catch { /* best-effort */ }
}

function updateBadges() {
  const drafts = state.plans.filter((p) => p.status === "draft");
  const pending = drafts.reduce((n, p) => n + (p.summary?.pending || 0), 0);
  const low = drafts.reduce((n, p) => n + (p.summary?.low_confidence_clusters || 0), 0);
  const running = state.jobs.filter(isActiveJob).length;
  const failures = state.runs.filter((l) => l.failures > 0 || ["partially_completed", "failed"].includes(l.status)).length;
  const reviewBadge = $("nav-review-badge");
  reviewBadge.textContent = drafts.length ? String(drafts.length) : "";
  reviewBadge.classList.toggle("hidden", drafts.length === 0);
  reviewBadge.classList.toggle("warn", pending > 0 || low > 0);
  const jobsBadge = $("nav-jobs-badge");
  jobsBadge.textContent = running ? String(running) : "";
  jobsBadge.classList.toggle("hidden", !running);
  const runBadge = $("nav-history-badge");
  runBadge.textContent = failures ? String(failures) : "";
  runBadge.classList.toggle("hidden", !failures);
  runBadge.classList.toggle("bad", failures > 0);
}

async function cancelJob(job) {
  try {
    await api(`/api/jobs/${encodeURIComponent(job.id)}/cancel`, { method: "POST", body: {} });
    toast(`Cancelling ${job.kind.replaceAll("_", " ")} — it will stop after the current step.`);
    await loadJobs();
    renderCurrentView();
  } catch (err) {
    toast(err.message, true);
  }
}

async function startAnalysis(kind) {
  try {
    const path = kind === "archive" ? "/api/analyze-archive" : "/api/analyze";
    const label = kind === "archive" ? "archive dedup scan" : "landing analysis";
    const job = await api(path, { method: "POST", body: {} });
    toast(`${label} started (${job.id}). Commit 1 is read-only.`);
    setView("jobs");
    await loadJobs();
  } catch (err) { toast(err.message, true); }
}

/* ------------------------------------------------------------------ */
/* Overview                                                           */
/* ------------------------------------------------------------------ */

function renderOverview() {
  const box = $("view-overview");
  clear(box);
  const plans = state.plans;
  const query = state.search.toLowerCase();
  const filteredPlans = query
    ? plans.filter((p) => `${p.batch_id} ${p.kind} ${p.status} ${p.landing_zone} ${p.archive_root}`.toLowerCase().includes(query))
    : plans;
  const filteredJobs = query
    ? state.jobs.filter((j) => `${j.kind} ${j.status} ${j.stage} ${j.message} ${j.error || ""} ${j.plan_id || ""}`.toLowerCase().includes(query))
    : state.jobs;
  const drafts = plans.filter((p) => p.status === "draft");
  const approved = plans.filter((p) => p.status === "approved");
  const pending = drafts.reduce((n, p) => n + (p.summary?.pending || 0), 0);
  const low = drafts.reduce((n, p) => n + (p.summary?.low_confidence_clusters || 0), 0);
  const duplicates = drafts.reduce((n, p) => n + (p.summary?.duplicates || 0), 0);
  const running = state.jobs.filter(isActiveJob).length;
  const completed = plans.filter((p) => p.status === "completed").length;
  const attention = [];
  for (const plan of drafts) {
    if ((plan.summary?.pending || 0) > 0 || (plan.summary?.low_confidence_clusters || 0) > 0) attention.push({ kind: "review", plan });
  }
  for (const plan of approved) attention.push({ kind: "execute", plan });
  for (const job of state.jobs.filter((j) => j.status === "failed").slice(0, 4)) attention.push({ kind: "job", job });
  for (const run of state.runs.filter((l) => ["partially_completed", "failed"].includes(l.status)).slice(0, 3)) attention.push({ kind: "run", run });

  box.append(el("div", { class: "page-head" },
    el("div", null,
      el("h1", { text: "Operations overview" }),
      el("p", { text: "Review pending plans, monitor background work, and inspect the storage boundaries. Analysis is read-only; nothing moves until a plan is approved." }),
      el("div", { class: "row gap wrap", style: "margin-top:.8rem" },
        el("button", { class: "btn primary", onclick: () => startAnalysis("landing"), text: "Analyze landing" }),
        el("button", { class: "btn secondary", onclick: () => startAnalysis("archive"), text: "Scan archive" }),
      ),
    ),
    el("div", { class: "hero-stat" },
      el("span", { class: "hero-stat-kicker", text: "Awaiting review" }),
      el("strong", { text: String(pending) }),
      el("span", { class: "hero-stat-sub", text: `pending item${pending === 1 ? "" : "s"} · ${low} low-confidence group${low === 1 ? "" : "s"}` }),
    ),
  ));

  const metrics = el("div", { class: "metrics" },
    metric("Review queue", drafts.length, "plans awaiting decisions", drafts.length ? "warn" : ""),
    metric("Pending items", pending, "across draft plans", pending ? "warn" : "ok"),
    metric("Low confidence", low, "groups to inspect", low ? "warn" : "ok"),
    metric("Duplicate candidates", duplicates, "in draft plans", duplicates ? "bad" : ""),
    metric("Running jobs", running, running ? "in progress" : "idle", running ? "warn" : ""),
    metric("Completed batches", completed, "recorded executions", "ok"),
  );
  box.append(metrics);

  const attentionPanel = el("section", { class: "panel" },
    el("div", { class: "panel-head" },
      el("div", null, el("h3", { text: "Needs attention" }), el("p", { text: "The shortest path to a clean queue." })),
      el("button", { class: "panel-link", onclick: () => setView("review"), text: "Open review" }),
    ),
    renderAttention(attention),
  );
  const quickPanel = el("section", { class: "panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: "Quick actions" }), el("p", { text: "Common operator workflows." }))),
    el("div", { class: "quick-actions" },
      quickAction("review", "Review pending plans", `${drafts.length} draft plan(s)`, () => setView("review")),
      quickAction("jobs", "Inspect running jobs", `${running} active job(s)`, () => setView("jobs")),
      quickAction("history", "Open run history", `${state.runs.length} run(s)`, () => setView("history")),
      quickAction("system", "Configuration & paths", "Auth, storage, inference", () => setView("system")),
    ),
  );
  box.append(el("div", { class: "grid-2" }, attentionPanel, quickPanel));

  const recentPlans = el("section", { class: "panel" },
    el("div", { class: "panel-head" },
      el("div", null, el("h3", { text: "Recent plans" }), el("p", { text: "Landing imports and archive dedup plans." })),
      el("button", { class: "panel-link", onclick: () => setView("review"), text: "All plans" }),
    ),
    renderPlanRows(filteredPlans.slice(0, 7)),
  );
  const recentActivity = el("section", { class: "panel" },
    el("div", { class: "panel-head" },
      el("div", null, el("h3", { text: "Recent activity" }), el("p", { text: "Latest jobs in this server session." })),
      el("button", { class: "panel-link", onclick: () => setView("jobs"), text: "All jobs" }),
    ),
    renderActivityRows(filteredJobs.slice(0, 7)),
  );
  box.append(el("div", { class: "grid-2" }, recentPlans, recentActivity));

  const storage = el("section", { class: "panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: "Storage & service" }), el("p", { text: "Configured roots and identity." }))),
    renderStorageRows(),
  );
  const queue = el("section", { class: "panel" },
    el("div", { class: "panel-head" },
      el("div", null, el("h3", { text: "Review queue" }), el("p", { text: "Draft plans by pending work." })),
      el("button", { class: "panel-link", onclick: () => setView("review"), text: "Open" }),
    ),
    renderQueueRows(filteredPlans.filter((p) => p.status === "draft")),
  );
  box.append(el("div", { class: "grid-2" }, storage, queue));
}

function metric(label, value, hint, cls = "") {
  return el("div", { class: `metric ${cls}` },
    el("div", { class: "metric-value", text: String(value ?? 0) }),
    el("div", { class: "metric-label", text: label }),
    hint ? el("div", { class: "metric-hint", text: hint }) : null,
  );
}

function quickAction(icon, title, sub, onclick) {
  return el("button", { class: "quick-action", onclick },
    el("span", { class: "quick-icon" }, iconSvg(icon, 15)),
    el("span", { class: "quick-copy" }, el("strong", { text: title }), el("span", { text: sub })),
    el("span", { class: "quick-arrow" }, iconSvg("arrow", 14)),
  );
}

function renderAttention(items) {
  const box = el("div", { class: "attention-list" });
  if (!items.length) {
    box.append(el("div", { class: "empty-state" }, el("strong", { text: "All clear." }), " No pending review, failed jobs, or incomplete runs."));
    return box;
  }
  for (const item of items.slice(0, 8)) {
    if (item.kind === "review") {
      const p = item.plan;
      box.append(el("div", { class: "attention-item" },
        el("span", { class: "mark" }),
        el("div", { class: "attention-copy" },
          el("div", { class: "attention-title", text: `${planKindLabel(p.kind)} · ${shortId(p.batch_id)}` }),
          el("div", { class: "attention-sub", text: `${p.summary?.pending || 0} pending · ${p.summary?.low_confidence_clusters || 0} low-confidence groups` }),
        ),
        el("button", { class: "btn tiny secondary attention-action", onclick: () => selectPlan(p.batch_id), text: "Review" }),
      ));
    } else if (item.kind === "execute") {
      const p = item.plan;
      box.append(el("div", { class: "attention-item" },
        el("span", { class: "mark", style: "background:var(--accent);box-shadow:0 0 0 3px rgba(99,168,255,.08)" }),
        el("div", { class: "attention-copy" },
          el("div", { class: "attention-title", text: `Approved and ready to execute · ${shortId(p.batch_id)}` }),
          el("div", { class: "attention-sub", text: `${p.summary?.approved || 0} approved item(s), ${p.summary?.denied || 0} denied` }),
        ),
        el("button", { class: "btn tiny primary attention-action", onclick: () => selectPlan(p.batch_id), text: "Execute" }),
      ));
    } else if (item.kind === "job") {
      const job = item.job;
      box.append(el("div", { class: "attention-item bad" },
        el("span", { class: "mark" }),
        el("div", { class: "attention-copy" },
          el("div", { class: "attention-title", text: `${job.kind.replaceAll("_", " ")} failed` }),
          el("div", { class: "attention-sub", text: job.error || job.message }),
        ),
        el("button", { class: "btn tiny secondary attention-action", onclick: () => setView("jobs"), text: "Inspect" }),
      ));
    } else if (item.kind === "run") {
      const l = item.run;
      box.append(el("div", { class: "attention-item bad" },
        el("span", { class: "mark" }),
        el("div", { class: "attention-copy" },
          el("div", { class: "attention-title", text: `Run record ${shortId(l.batch_id)} · ${statusLabel(l.status)}` }),
          el("div", { class: "attention-sub", text: `${l.failures} failed entry(ies)` }),
        ),
        el("button", { class: "btn tiny secondary attention-action", onclick: () => { setView("history"); loadRun(l.batch_id); }, text: "Inspect" }),
      ));
    }
  }
  return box;
}

function renderPlanRows(plans) {
  const box = el("div", { class: "activity-list" });
  if (!plans.length) return el("div", { class: "empty-state", text: "No plans yet. Run an analysis to create one." });
  for (const plan of plans) {
    const progress = plan.summary?.items ? Math.round(((plan.summary.approved + plan.summary.denied) / plan.summary.items) * 100) : 0;
    box.append(el("button", { class: "queue-item", onclick: () => selectPlan(plan.batch_id) },
      el("div", { class: "queue-top" },
        el("span", { class: "queue-name", text: shortId(plan.batch_id) }),
        el("span", { class: `pill ${plan.kind}`, text: planKindLabel(plan.kind) }),
        el("span", { class: `pill ${statusClass(plan.status)}`, text: statusLabel(plan.status) }),
      ),
      el("div", { class: "queue-bar" }, el("span", { style: `width:${progress}%` })),
      el("div", { class: "queue-meta" },
        el("span", { text: `${plan.summary?.items || 0} items` }),
        el("span", { text: `${plan.summary?.pending || 0} pending` }),
        el("span", { text: `${plan.summary?.low_confidence_clusters || 0} low confidence` }),
        el("span", { class: "right", text: relativeDate(plan.created_at) }),
      ),
    ));
  }
  return box;
}

function renderActivityRows(jobs) {
  const box = el("div", { class: "activity-list" });
  if (!jobs.length) return el("div", { class: "empty-state", text: "No jobs in this server session yet." });
  for (const job of jobs) {
    box.append(el("div", { class: "activity-row" },
      el("span", { class: `status-dot ${job.status === "succeeded" ? "ok" : job.status === "failed" ? "bad" : ""}` }),
      el("div", { class: "activity-copy" },
        el("div", { class: "activity-title", text: `${job.kind.replaceAll("_", " ")} · ${statusLabel(job.status)}` }),
        el("div", { class: "activity-sub", text: job.message || job.stage }),
      ),
      el("span", { class: "muted tiny", text: relativeDate(job.created_at) }),
    ));
  }
  return box;
}

function renderStorageRows() {
  const c = state.config || {};
  const rows = [
    ["Landing zone", c.paths?.landing_zone || "—"],
    ["Archive root", c.paths?.archive_root || "—"],
    ["Run history", c.paths?.archive_root ? `${c.paths.archive_root}/.media-sorterr/runs` : "—"],
    ["Work directory", state.settingsMeta?.work_dir || "—"],
    ["Auth mode", c.auth?.mode || "—"],
    ["Transfer default", c.transfer?.default_mode || "—"],
    ["Inference", `${c.inference?.backend || "—"} / ${c.inference?.device || "—"}`],
  ];
  return el("div", { class: "storage-list" }, ...rows.map(([k, v]) =>
    el("div", { class: "storage-row" }, el("span", { class: "k", text: k }), el("span", { class: "v", text: v }))
  ));
}

function renderQueueRows(drafts) {
  const box = el("div", { class: "queue-list" });
  if (!drafts.length) return el("div", { class: "empty-state", text: "The review queue is empty." });
  for (const plan of drafts) {
    const decided = (plan.summary?.approved || 0) + (plan.summary?.denied || 0);
    const total = plan.summary?.items || 0;
    const progress = total ? Math.round((decided / total) * 100) : 0;
    box.append(el("div", { class: "queue-item", onclick: () => selectPlan(plan.batch_id) },
      el("div", { class: "queue-top" },
        el("span", { class: "queue-name", text: shortId(plan.batch_id) }),
        el("span", { class: `pill ${plan.kind}`, text: planKindLabel(plan.kind) }),
      ),
      el("div", { class: "queue-bar" }, el("span", { style: `width:${progress}%` })),
      el("div", { class: "queue-meta" },
        el("span", { text: `${decided}/${total} decided` }),
        el("span", { text: `${plan.summary?.low_confidence_clusters || 0} low confidence` }),
      ),
    ));
  }
  return box;
}

/* ------------------------------------------------------------------ */
/* Plan list                                                           */
/* ------------------------------------------------------------------ */

function renderPlanList() {
  const list = $("plan-list");
  clear(list);
  $("plan-count").textContent = String(state.plans.length);
  const query = state.search.toLowerCase();
  const plans = query
    ? state.plans.filter((p) => `${p.batch_id} ${p.kind} ${p.status} ${p.landing_zone} ${p.archive_root}`.toLowerCase().includes(query))
    : state.plans;
  if (!plans.length) {
    list.append(el("div", { class: "plan-list-empty", text: state.plans.length ? "No plans match the search." : "No plans yet. Analyze the landing zone to create one." }));
    return;
  }
  for (const plan of plans) {
    const active = state.selectedBatch === plan.batch_id;
    list.append(el("button", { class: `plan-item ${active ? "selected" : ""}`, onclick: () => selectPlan(plan.batch_id), title: plan.batch_id },
      el("div", { class: "plan-line" },
        el("span", { class: `plan-dot ${statusClass(plan.status)}` }),
        el("span", { class: "plan-name", text: shortId(plan.batch_id) }),
        el("span", { class: `plan-kind ${plan.kind === "archive_dedup" ? "archive" : ""}`, text: plan.kind === "archive_dedup" ? "archive" : "landing" }),
      ),
      el("div", { class: "plan-meta" },
        el("span", { text: statusLabel(plan.status) }),
        el("span", { text: `${plan.summary?.items || 0} items` }),
        (plan.summary?.pending || 0) > 0 ? el("span", { class: "warn-text", text: `${plan.summary.pending} pending` }) : null,
        el("span", { class: "right", text: relativeDate(plan.updated_at || plan.created_at) }),
      ),
    ));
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
  const folders = new Map();
  for (const item of actionable) {
    const cluster = clusterById.get(item.cluster_id);
    const mode = item.overrides?.transfer_mode || cluster?.transfer_mode || item.transfer_mode || plan.default_transfer_mode || "copy";
    if (mode === "move") moveCount++;
    else copyCount++;
    bytes += item.size_bytes || 0;
    const parts = relativeTarget(item.target_path).split(/[\\/]/).filter(Boolean);
    const folder = parts.slice(0, -1).join("/") || "(archive root)";
    folders.set(folder, (folders.get(folder) || 0) + 1);
  }
  const folderRows = [...folders.entries()].sort((a, b) => b[1] - a[1]);
  const actionBits = [];
  if (copyCount) actionBits.push(`copy ${copyCount}`);
  if (moveCount) actionBits.push(`move ${moveCount}`);
  const action = plan.kind === "archive_dedup"
    ? `Move ${actionable.length} duplicate file(s) into quarantine`
    : actionable.length
      ? `${actionBits.join(" + ")} ${actionable.length} file(s) (${fmtBytes(bytes)})`
      : "Nothing will be transferred";
  const examples = actionable.slice(0, 3).map((item) => el("div", { class: "preview-row" },
    el("span", { class: "mono", text: item.relative_source || item.source_path }),
    el("span", { class: "arrow", text: "→" }),
    el("span", { class: "mono", title: item.target_path, text: relativeTarget(item.target_path) }),
  ));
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
    el("div", { class: "action-preview-body" },
      el("div", { class: "kv" },
        kv("Action", action),
        kv("Source", plan.landing_zone || "—"),
        kv("Destination", plan.archive_root || "—"),
        kv("Items affected", `${actionable.length} of ${items.length}`),
        kv("Rollback", "Per-item ledger written; can be rolled back"),
      ),
      el("div", null,
        el("div", { class: "preview-label", text: `Destination folders (${folderRows.length})` }),
        el("div", { class: "preview-folders" },
          ...folderRows.slice(0, 6).map(([folder, count]) => el("div", { class: "preview-folder" },
            el("span", { class: "mono", text: folder }), el("span", { class: "muted", text: `${count}` }),
          )),
          folderRows.length > 6 ? el("div", { class: "muted tiny", text: `+${folderRows.length - 6} more in the destination tree` }) : null,
        ),
        examples.length ? el("div", { class: "preview-examples" },
          el("div", { class: "preview-label", text: "Example file changes" }),
          ...examples,
        ) : null,
      ),
    ),
  );
}

function renderReview() {
  const box = $("view-review");
  clear(box);
  if (!state.plan) {
    box.append(el("div", { class: "empty-state" },
      el("h2", { text: "No plan selected" }),
      el("p", { text: "Choose a plan from the sidebar, or run an analysis. Commit 1 is read-only; nothing is moved until you approve the plan and execute it." }),
      el("div", { class: "row gap", style: "justify-content:center;margin-top:1rem" },
        el("button", { class: "btn primary", onclick: () => startAnalysis("landing"), text: "Analyze landing zone" }),
        el("button", { class: "btn secondary", onclick: () => startAnalysis("archive"), text: "Scan archive for duplicates" }),
      ),
    ));
    return;
  }
  const plan = state.plan;
  const draft = plan.status === "draft";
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
    el("span", { id: "visible-count", class: "muted small" }),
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
  $("visible-count").textContent = `${visibleCount} of ${plan.items?.length || 0} items visible`;

  const treePanel = el("section", { class: "panel" },
    el("div", { class: "panel-head" },
      el("div", null, el("h3", { text: "Destination tree" }), el("p", { text: plan.kind === "archive_dedup" ? "Approved duplicates move into quarantine; keepers stay in place." : "Proposed archive layout for non-denied items." })),
      el("span", { class: "small muted", text: `${plan.items.filter((i) => i.decision !== "denied").length} destinations` }),
    ),
    renderTargetTree(plan),
  );
  const focusPanel = el("section", { class: "panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: "Review focus" }), el("p", { text: "Low-confidence groups and inferred evidence first." }))),
    renderFocus(plan),
  );
  box.append(el("details", { class: "plan-details" },
    el("summary", null,
      el("span", { text: "Destination tree & review focus" }),
      el("span", { class: "muted tiny", text: `${summary.clusters || 0} groups · ${summary.items || 0} items` }),
    ),
    el("div", { class: "review-grid" }, treePanel, focusPanel),
  ));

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
    actions.push(el("button", { class: "btn secondary", onclick: () => setView("jobs"), text: "View running job" }));
  } else if (["completed", "partially_completed", "failed"].includes(plan.status)) {
    actions.push(el("button", { class: "btn danger", onclick: rollbackCurrent, text: "Rollback batch" }));
    actions.push(el("button", { class: "btn secondary", onclick: () => { setView("history"); loadRun(plan.batch_id); }, text: "Open run record" }));
  } else if (plan.status === "rolled_back") {
    actions.push(el("button", { class: "btn secondary", onclick: () => { setView("history"); loadRun(plan.batch_id); }, text: "Open run record" }));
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
    state.plan = updated;
    state.selectedItems.clear();
    toast(`${ids.length} item(s) ${decision === "approved" ? "approved" : "denied"}.`);
    await loadPlans();
    renderReview();
  } catch (err) {
    toast(`Bulk decision failed: ${err.message}`, true);
  } finally {
    state.busy = false;
  }
}

function thumbnailUrl(item, _width = 320) {
  // Reuse the original preview stream and let the browser scale it in CSS:
  // no extra thumbnail asset pipeline is needed for the admin contact sheets.
  return `/api/preview?path=${encodeURIComponent(item.source_path)}`;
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
    if (modeSelect.value) patchCluster(cluster.id, { transfer_mode: modeSelect.value });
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
  const box = el("div", { class: "tree" });
  const items = (plan.items || []).filter((item) => item.decision !== "denied");
  if (!items.length) return el("div", { class: "empty-state", text: "No destinations yet." });
  const root = { dirs: new Map(), count: 0 };
  for (const item of items) {
    const parts = relativeTarget(item.target_path).split(/[\\/]/).filter(Boolean);
    if (!parts.length) continue;
    let node = root;
    node.count++;
    for (let i = 0; i < parts.length; i++) {
      const file = i === parts.length - 1;
      const key = parts[i] + (file ? "\u0000" : "");
      if (!node.dirs.has(key)) node.dirs.set(key, { name: parts[i], dirs: new Map(), count: 0, file });
      node = node.dirs.get(key);
      node.count++;
    }
  }
  const ul = el("ul");
  const walk = (node, parent, depth) => {
    const entries = [...node.dirs.values()].sort((a, b) => (a.file - b.file) || a.name.localeCompare(b.name));
    for (const entry of entries) {
      if (entry.file) {
        parent.append(el("li", { class: "tree-file" },
          el("span", { class: "node", text: "▤ " + entry.name }),
          el("span", { class: "count", text: String(entry.count) }),
        ));
        continue;
      }
      const child = el("ul");
      walk(entry, child, depth + 1);
      parent.append(el("details", { open: depth < 1 },
        el("summary", null,
          el("span", { class: "node", text: entry.name }),
          el("span", { class: "count", text: String(entry.count) }),
        ),
        child,
      ));
    }
  };
  walk(root, ul, 0);
  box.append(ul);
  return box;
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

async function approvePlan() {
  const plan = state.plan;
  if (!plan) return;
  if ((plan.summary?.pending || 0) > 0) {
    if (!confirm(`${plan.summary.pending} item(s) are still pending. Approve the remaining items and commit the plan?`)) return;
    return approveAll();
  }
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/approve`, { method: "POST", body: { approve_pending: false } });
    state.plan = updated;
    toast("Plan approved. Commit 2 is now available.");
    await loadPlans();
    renderReview();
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
    state.plan = updated;
    toast("All pending items approved; the plan is ready for Commit 2.");
    await loadPlans();
    renderReview();
  } catch (err) { toast(err.message, true); }
}

async function declineRun() {
  const plan = state.plan;
  if (!plan) return;
  const count = plan.summary?.items || 0;
  if (!confirm(`Decline this entire run?\n\nThis marks all ${count} item(s) as denied. Nothing will be transferred, and the plan leaves the review queue.`)) return;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/decline`, { method: "POST", body: {} });
    state.plan = updated;
    toast("Run declined. Nothing will be transferred.");
    await loadPlans();
    renderReview();
  } catch (err) { toast(err.message, true); }
}

async function reopenPlan() {
  const plan = state.plan;
  if (!plan) return;
  if (!confirm("Reopen this declined plan?\n\nAll items return to pending so you can review them again. Nothing has been transferred.")) return;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/reopen`, { method: "POST", body: {} });
    state.plan = updated;
    toast("Plan reopened. Review the groups again.");
    await loadPlans();
    renderReview();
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
    setView("jobs");
    await loadJobs();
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
    setView("jobs");
    await loadJobs();
  } catch (err) { toast(err.message, true); }
}

async function patchItem(plan, item, body) {
  if (state.busy) return;
  state.busy = true;
  try {
    const updated = await api(`/api/plans/${encodeURIComponent(plan.batch_id)}/items/${encodeURIComponent(item.id)}`, { method: "PATCH", body });
    state.plan = updated;
    state.selectedBatch = updated.batch_id;
    renderPlanList();
    updateBadges();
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
    state.plan = updated;
    renderPlanList();
    updateBadges();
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

function renderJobs() {
  const box = $("view-jobs");
  clear(box);
  const running = state.jobs.filter(isActiveJob);
  const failed = state.jobs.filter((j) => j.status === "failed");
  const succeeded = state.jobs.filter((j) => j.status === "succeeded");
  const query = state.search.toLowerCase();
  const jobs = state.jobs.filter((job) => {
    if (state.jobFilter === "running" && !running.includes(job)) return false;
    if (state.jobFilter === "failed" && job.status !== "failed") return false;
    if (state.jobFilter === "succeeded" && job.status !== "succeeded") return false;
    if (state.jobFilter === "cancelled" && job.status !== "cancelled") return false;
    if (!query) return true;
    return `${job.kind} ${job.status} ${job.stage} ${job.message} ${job.error || ""} ${job.plan_id || ""}`.toLowerCase().includes(query);
  });

  box.append(el("div", { class: "page-head" },
    el("div", null, el("h1", { text: "Jobs" }), el("p", { text: "Analysis, approved executions, and rollbacks for this server session. Job progress is in-memory; completed runs are durable under History." })),
    el("div", { class: "row gap wrap" },
      el("button", { class: "btn secondary", onclick: () => setView("overview"), text: "Overview" }),
      el("button", { class: "btn ghost icon-only", onclick: loadJobs, title: "Refresh jobs" }, iconSvg("refresh", 15)),
    ),
  ));
  box.append(el("div", { class: "metrics" },
    metric("Running", running.length, "active jobs", running.length ? "warn" : "ok"),
    metric("Succeeded", succeeded.length, "completed", "ok"),
    metric("Failed", failed.length, "needs inspection", failed.length ? "bad" : ""),
    metric("Total", state.jobs.length, "in this process", ""),
  ));
  const toolbar = el("div", { class: "section-toolbar" },
    filterSelect("job-filter", "Filter", [["all", "All jobs"], ["running", "Running"], ["succeeded", "Succeeded"], ["failed", "Failed"], ["cancelled", "Cancelled"]], state.jobFilter, (value) => { state.jobFilter = value; renderJobs(); }),
    el("span", { class: "spacer" }),
    el("span", { class: "muted small", text: `${jobs.length} shown` }),
  );
  box.append(toolbar);
  const list = el("div", { class: "jobs-list" });
  if (!jobs.length) list.append(el("div", { class: "empty-state" }, el("h2", { text: state.jobs.length ? "No matching jobs" : "No jobs yet" }), el("p", { text: state.jobs.length ? "Adjust the filter or search." : "Start a landing analysis, archive scan, or approved execution." })));
  for (const job of jobs) list.append(renderJobCard(job, running.includes(job)));
  box.append(list);
}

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
/* History                                                            */
/* ------------------------------------------------------------------ */

function renderHistory() {
  const box = $("view-history");
  clear(box);
  const query = state.search.toLowerCase();
  const runs = state.runs.filter((l) => !query || `${l.batch_id} ${l.status} ${l.mode} ${l.archive_root}`.toLowerCase().includes(query));
  const failures = state.runs.filter((l) => l.failures > 0 || ["partially_completed", "failed"].includes(l.status)).length;
  box.append(el("div", { class: "page-head" },
    el("div", null, el("h1", { text: "Run history" }), el("p", { text: "Every approved execution writes a per-item manifest with source/destination paths, checksums, and status. Rollback verifies hashes before changing anything." })),
    el("div", { class: "row gap wrap" },
      el("button", { class: "btn ghost icon-only", onclick: refreshHistory, title: "Refresh runs" }, iconSvg("refresh", 15)),
    ),
  ));
  box.append(el("div", { class: "metrics" },
    metric("History", state.runs.length, "recorded batches", ""),
    metric("Failures", failures, "failed/partial batches", failures ? "bad" : "ok"),
    metric("Completed", state.runs.filter((l) => l.status === "completed").length, "clean executions", "ok"),
    metric("Rolled back", state.runs.filter((l) => l.status === "rolled_back").length, "restored batches", ""),
  ));
  const layout = el("div", { class: "history-layout" });
  const left = el("section", { class: "panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: "Batches" }), el("p", { text: `${runs.length} matching run(s).` }))),
  );
  const list = el("div", { class: "history-list" });
  if (!runs.length) list.append(el("div", { class: "empty-state", text: state.runs.length ? "No runs match the search." : "No runs yet. A run record is written only after approved execution." }));
  for (const run of runs) {
    list.append(el("button", { class: `history-item ${state.run?.batch_id === run.batch_id ? "selected" : ""}`, onclick: () => loadRun(run.batch_id) },
      el("div", { class: "row gap wrap" }, el("span", { class: "history-name", text: shortId(run.batch_id) }), el("span", { class: `pill ${statusClass(run.status)}`, text: statusLabel(run.status) })),
      el("div", { class: "history-meta" },
        el("span", { text: `${run.items} items` }),
        el("span", { text: run.mode }),
        el("span", { text: `${run.failures} failures` }),
        el("span", { class: "right", text: relativeDate(run.created_at) }),
      ),
    ));
  }
  left.append(list);
  const right = el("section", { class: "panel" }, state.run ? renderRunDetail(state.run) : el("div", { class: "empty-state" }, el("h2", { text: "Select a run record" }), el("p", { text: "Inspect item-level checksums and rollback status." })));
  layout.append(left, right);
  box.append(layout);
}

async function loadRun(batchId) {
  try {
    state.run = await api(`/api/runs/${encodeURIComponent(batchId)}`);
    if (state.view !== "history") setView("history");
    else renderHistory();
  } catch (err) { toast(err.message, true); }
}

function renderRunDetail(run) {
  const wrapper = el("div");
  wrapper.append(
    el("div", { class: "panel-head" },
      el("div", null,
        el("h3", { text: run.batch_id }),
        el("p", { text: `${run.mode} · ${run.status} · archive ${run.archive_root}` }),
      ),
      el("div", { class: "row gap wrap" },
        ["completed", "partially_completed", "failed", "executing"].includes(run.status)
          ? el("button", { class: "btn danger tiny", onclick: () => { if (confirm(`Rollback ${run.batch_id}?`)) rollbackBatch(run.batch_id); }, text: "Rollback" })
          : null,
        el("button", { class: "btn ghost tiny", onclick: () => { state.run = null; renderHistory(); }, text: "Close" }),
      ),
    ),
  );
  wrapper.append(el("div", { class: "table-wrap" },
    el("table", { class: "data" },
      el("thead", null, el("tr", null, ...["Item", "Source", "Destination", "Mode", "Status", "Checksum", "Error"].map((h) => el("th", { text: h })))),
      el("tbody", null, ...run.items.map((entry) => el("tr", null,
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
  folders: ["Folders & names", "How destination folders and file names are built."],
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
  paths: ["landing_zone", "create_archive_root"],
  scan: ["extension_filter", "include_extensions", "exclude_extensions", "recursive", "ignore_hidden", "follow_symlinks", "settle_window_secs", "settle_max_wait_secs", "max_probe_concurrency"],
  clustering: ["event_gap_minutes", "visual_grouping", "visual_split_threshold", "visual_min_gap_seconds", "visual_bridge_threshold", "semantic_split_threshold", "semantic_bridge_threshold", "gap_hours", "spatial_split_km", "default_utc_offset_minutes", "extrapolate_time", "extrapolate_gps", "extrapolate_device", "neighbor_max_gap_minutes", "activity_confidence_threshold", "low_confidence_threshold", "min_cluster_size_for_confidence"],
  geocoding: ["enabled", "provider", "endpoint", "user_agent", "cache_ttl_days", "min_interval_ms"],
  localization: ["language"],
  archive_learning: ["enabled", "max_samples_per_folder", "max_index_per_run", "min_similarity", "min_embedding_similarity", "allow_scene_signature_fallback", "min_votes", "min_coverage", "override_geocoded"],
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

function settingField(path, value) {
  const enumValues = SETTING_ENUMS[path];
  const inputId = `setting-${path.replaceAll(".", "-")}`;
  const isWide = /(_template|remote_url|endpoint|user_agent|quarantine_dir|landing_zone|archive_root|work_dir|onnx_model_path)$/.test(path)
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
    type = "array";
    control = el("input", { type: "text", id: inputId, value: value.join(", "), spellcheck: "false" });
  } else {
    type = value === null ? "nullable" : "string";
    control = el("input", { type: "text", id: inputId, value: value === null ? "" : value, placeholder: value === null ? "unset" : "", spellcheck: "false" });
  }
  control.dataset.settingPath = path;
  control.dataset.settingType = type;
  const hint = settingHint(path);
  return el("label", { class: `settings-field ${isWide ? "wide" : ""}`, for: inputId },
    settingLabel(path),
    control,
    hint ? el("span", { class: "settings-hint", text: hint }) : null,
  );
}

function settingsSection(path, value, title, description) {
  const panel = el("section", { class: "panel settings-panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: title }), el("p", { text: description }))),
  );
  const grid = el("div", { class: "settings-fields" });
  const order = SETTINGS_FIELD_ORDER[path] || [];
  const entries = Object.entries(value).sort((a, b) => {
    const ia = order.indexOf(a[0]);
    const ib = order.indexOf(b[0]);
    if (ia === -1 && ib === -1) return 0;
    if (ia === -1) return 1;
    if (ib === -1) return -1;
    return ia - ib;
  });
  for (const [key, fieldValue] of entries) {
    grid.append(settingField(`${path}.${key}`, fieldValue));
  }
  panel.append(grid);
  return panel;
}

function renderSettingsForm(settings) {
  const root = el("div", { id: "settings-form" });
  const columns = el("div", { class: "settings-wrap" });
  for (const [section, [title, description]] of Object.entries(SETTINGS_SECTIONS)) {
    const value = section.includes(".")
      ? section.split(".").reduce((node, key) => node?.[key], settings)
      : settings?.[section];
    if (!value) continue;
    columns.append(settingsSection(section, value, title, description));
  }
  root.append(columns,
    el("div", { class: "settings-footer" },
      el("button", { class: "btn primary", id: "settings-save", onclick: saveSettings, text: "Save settings" }),
      el("button", { class: "btn secondary", onclick: () => loadSettings().then(renderSystem), text: "Discard changes" }),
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
  const copy = structuredClone(state.settings);
  for (const input of document.querySelectorAll("[data-setting-path]")) {
    const path = input.dataset.settingPath.split(".");
    const type = input.dataset.settingType;
    let value;
    if (type === "boolean") value = input.checked;
    else if (type === "number") value = input.value.trim() === "" ? null : Number(input.value);
    else if (type === "array") value = input.value.split(",").map((part) => part.trim()).filter(Boolean);
    else if (type === "nullable") value = input.value.trim() === "" ? null : Number(input.value);
    else value = input.value;
    let node = copy;
    for (const key of path.slice(0, -1)) node = node[key];
    node[path[path.length - 1]] = value;
  }
  return copy;
}

async function saveSettings() {
  const button = document.getElementById("settings-save");
  if (button) { button.disabled = true; button.textContent = "Applying…"; }
  state.settingsError = null;
  try {
    const payload = collectSettings();
    const data = await api("/api/settings", { method: "PUT", body: payload });
    state.settings = data.settings || payload;
    await loadConfig();
    toast("Settings saved and applied to new jobs.");
  } catch (err) {
    state.settingsError = err.message;
    toast(`Settings not applied: ${err.message}`, true);
  } finally {
    if (state.view === "system") renderSystem();
  }
}

function renderSystem() {
  const box = $("view-system");
  clear(box);
  const c = state.config || {};
  const h = state.health || {};
  const user = state.user;
  const settings = state.settings;

  box.append(el("div", { class: "page-head" },
    el("div", null,
      el("h1", { text: "Settings" }),
      el("p", { text: "Change how media-sorterr imports, groups, and moves files. Changes are saved to disk and apply to the next scan or batch. Running jobs keep their current settings." }),
    ),
    el("div", { class: "row gap wrap" },
      el("button", { class: "btn primary", onclick: saveSettings, text: "Save settings" }),
      el("button", { class: "btn secondary", onclick: () => loadSettings().then(renderSystem), text: "Reload" }),
      el("button", { class: "btn ghost icon-only", onclick: refreshAll, title: "Refresh all" }, iconSvg("refresh", 15)),
    ),
  ));

  if (state.settingsError) {
    box.append(el("div", { class: "warning error", text: state.settingsError }));
  }
  if (!settings) {
    box.append(el("div", { class: "panel" }, el("div", { class: "empty-state", text: state.settingsLoading ? "Loading settings…" : "Settings unavailable. Check the server logs." })));
    if (!state.settingsLoading) {
      state.settingsLoading = true;
      loadSettings().finally(() => { state.settingsLoading = false; if (state.view === "system") renderSystem(); });
    }
    return;
  }

  box.append(renderSettingsForm(settings));

  const startup = el("section", { class: "panel startup-panel" },
    el("div", { class: "panel-head" },
      el("div", null, el("h3", { text: "Startup-only settings" }), el("p", { text: "These are intentionally not editable from the browser; change the TOML/env and restart." })),
    ),
    el("div", { class: "kv" },
      kv("Archive root", c.paths?.archive_root || "—"),
      kv("Work directory", state.settingsMeta?.work_dir || "—"),
      kv("Server bind", c.server?.bind || "—"),
      kv("Auth mode", c.auth?.mode || h.auth_mode || "—"),
      kv("Public URL", c.server?.public_url || "not set"),
    ),
  );
  const service = el("section", { class: "panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: "Service" }), el("p", { text: "Runtime and authentication identity." }))),
    el("div", { class: "kv" },
      kv("Status", h.status || "unknown"),
      kv("Version", h.version || "—"),
      kv("User", user?.username || "—"),
      kv("Groups", (user?.groups || []).join(", ") || "—"),
      kv("Started", fmtDate(h.started_at)),
      kv("Jobs tracked", String(state.jobs.length)),
    ),
  );
  const safety = el("section", { class: "panel" },
    el("div", { class: "panel-head" }, el("div", null, el("h3", { text: "Safety model" }), el("p", { text: "What protects the archive." }))),
    el("div", { class: "kv" },
      kv("Commit 1", "read-only analysis, draft plan"),
      kv("Commit 2", "approved plan + source re-hash + verified transfer"),
      kv("Moves", "atomic rename; EXDEV copy -> verify -> delete"),
      kv("Rollback", "hash-verified; run record required"),
      kv("Archive dedup", "quarantine only; never deletes"),
      kv("Write-back", c.metadata?.write_back ? "enabled (XMP sidecars)" : "disabled"),
    ),
  );
  const effective = el("section", { class: "panel" },
    el("div", { class: "panel-head" },
      el("div", null, el("h3", { text: "Effective configuration" }), el("p", { text: "Redacted values currently active in the process." })),
      el("button", { class: "btn tiny secondary", onclick: copyConfig, text: "Copy JSON" }),
    ),
    el("details", { class: "config-details" },
      el("summary", { class: "muted small", text: "Show full active config" }),
      el("pre", { class: "json-pre", text: JSON.stringify(c, null, 2) }),
    ),
  );
  box.append(el("div", { class: "grid-2" }, startup, service));
  box.append(el("div", { class: "grid-2" }, safety, effective));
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
    { icon: "overview", label: "Go to Overview", hint: "Dashboard and attention queue", run: () => setView("overview") },
    { icon: "review", label: "Go to Review", hint: "Plans, groups, items", run: () => setView("review") },
    { icon: "jobs", label: "Go to Jobs", hint: "Scans, executions, rollbacks", run: () => setView("jobs") },
    { icon: "history", label: "Go to History", hint: "Run records and rollback", run: () => setView("history") },
    { icon: "system", label: "Go to Settings", hint: "Edit configuration", run: () => setView("system") },
    { icon: "plus", label: "Analyze landing zone", hint: "Commit 1 · read-only", run: () => startAnalysis("landing") },
    { icon: "scan", label: "Scan archive for duplicates", hint: "Commit 1 · quarantine plan", run: () => startAnalysis("archive") },
    { icon: "refresh", label: "Refresh data", hint: "Reload plans, jobs, runs", run: refreshAll },
    { icon: "palette", label: "Toggle navigation", hint: "Ctrl/Cmd+B", run: toggleSidebar },
  ];
  for (const plan of state.plans.slice(0, 10)) {
    cmds.push({
      icon: plan.kind === "archive_dedup" ? "archive" : "plus",
      label: `Open plan ${shortId(plan.batch_id)}`,
      hint: `${planKindLabel(plan.kind)} · ${plan.summary?.items || 0} items · ${statusLabel(plan.status)}`,
      run: () => selectPlan(plan.batch_id),
    });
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
  const url = `/api/preview?path=${encodeURIComponent(item.source_path)}`;
  const content = $("preview-content");
  content.replaceChildren();
  if (isPhoto(item)) content.append(el("img", { src: url, alt: basename(item.source_path) }));
  else if (isVideo(item)) content.append(el("video", { src: url, controls: true, autoplay: false }));
  else content.append(el("p", { class: "muted", text: "No inline preview for this file type." }));
  content.append(el("div", { class: "preview-meta", text: item.source_path }));
  $("preview").classList.remove("hidden");
}
function closePreview() { $("preview").classList.add("hidden"); $("preview-content").replaceChildren(); }
