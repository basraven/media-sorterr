/**
 * End-to-end visual/UI check using Playwright.
 *
 * Requires a running media-sorterr server and a Chromium executable:
 *   MEDIA_SORTER_URL=http://127.0.0.1:8888 \
 *   CHROMIUM_EXECUTABLE=/usr/bin/chromium npm test
 *
 * Screenshots are written to .local/visual for human review.
 */
import { chromium } from "playwright-core";
import { mkdir } from "node:fs/promises";
import { resolve, join } from "node:path";
import { fileURLToPath } from "node:url";

const base = process.env.MEDIA_SORTER_URL || "http://127.0.0.1:8888";
const executablePath =
  process.env.CHROMIUM_EXECUTABLE ||
  ["/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/google-chrome"].find(Boolean);
const repoRoot = resolve(fileURLToPath(new URL("../..", import.meta.url)));
const output = resolve(process.env.VISUAL_OUTPUT || join(repoRoot, ".local/visual"));

const assert = (condition, message) => {
  if (!condition) throw new Error(message);
};

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const plans = await (await fetch(`${base}/api/plans`)).json();
assert(plans.plans?.length, "no plans available; run a landing analysis first");
const batch = plans.plans[0].batch_id;

// Cancellation: start a scan and cancel it immediately. With the single-run
// guard an active draft plan may reject the request with 409 instead; accept
// that guard path without mutating existing plans.
const analyzeResponse = await fetch(`${base}/api/analyze`, {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: "{}",
});
if (analyzeResponse.status === 409) {
  const body = await analyzeResponse.json();
  assert(
    /in progress|already running|empty/i.test(body?.error?.message || ""),
    `unexpected 409 from analyze: ${JSON.stringify(body)}`,
  );
} else {
  assert(analyzeResponse.ok, `analyze request failed: ${analyzeResponse.status}`);
  const cancellable = await analyzeResponse.json();
  const cancelResponse = await fetch(`${base}/api/jobs/${cancellable.id}/cancel`, { method: "POST" });
  assert(cancelResponse.ok, `cancel request failed: ${cancelResponse.status}`);
  let cancelledJob = null;
  for (let i = 0; i < 120; i += 1) {
    const job = await (await fetch(`${base}/api/jobs/${cancellable.id}`)).json();
    if (["cancelled", "succeeded", "failed"].includes(job.status)) {
      cancelledJob = job;
      break;
    }
    await sleep(100);
  }
  assert(cancelledJob, "cancelled job did not reach a terminal state");
  if (cancelledJob.status !== "succeeded") {
    assert(
      cancelledJob.status === "cancelled",
      `expected cancelled, got ${cancelledJob.status}: ${cancelledJob.message}`,
    );
    const secondCancel = await fetch(`${base}/api/jobs/${cancellable.id}/cancel`, { method: "POST" });
    assert(secondCancel.status === 409, `finished job cancel should be 409, got ${secondCancel.status}`);
  }
}

const storage = await (await fetch(`${base}/api/storage`)).json();
assert(typeof storage.landing_zone === "string", "storage API missing landing_zone");
assert(typeof storage.archive_root === "string", "storage API missing archive_root");

await mkdir(output, { recursive: true });
const browser = await chromium.launch({
  executablePath,
  args: ["--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage"],
});

const errors = [];
const watch = (page, label) => {
  page.on("pageerror", (error) => errors.push(`${label} pageerror: ${error.message}`));
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(`${label} console: ${message.text()}`);
  });
  page.on("requestfailed", (request) =>
    errors.push(`${label} requestfailed: ${request.url()} ${request.failure()?.errorText || ""}`),
  );
};

try {
  const desktop = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await desktop.newPage();
  watch(page, "desktop");

  await page.goto(`${base}/`, { waitUntil: "networkidle" });
  await page.screenshot({ path: `${output}/runs-1440.png` });
  assert((await page.locator(".sidebar").count()) === 0, "the persistent left sidebar should be removed");
  assert(await page.locator("#options-button").count() === 1, "Options button missing from topbar");
  assert((await page.locator("#options-menu .nav-item").count()) === 2, "options menu should have Runs and Settings");
  assert(await page.locator('#options-menu .nav-item[data-view="runs"]').count() === 1, "Runs nav item missing");
  assert(await page.locator('#options-menu .nav-item[data-view="settings"]').count() === 1, "Settings nav item missing");
  assert(await page.locator(".plan-item").count() === 0, "old sidebar plan list should be removed");
  assert((await page.locator(".storage-card").count()) === 2, "storage folder cards did not render");
  assert(
    (await page.locator(".storage-card .storage-change").count()) === 2,
    "storage folder cards are not editable",
  );
  assert(
    (await page.locator('.storage-card[data-folder="landing"]').textContent()).includes("Source folder for new photos and videos."),
    "landing folder description missing",
  );
  assert(await page.locator("#past-runs").count() === 1, "past runs panel missing");
  assert(
    await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
    "runs has horizontal overflow",
  );

  // Options button opens a compact menu instead of a permanent sidebar.
  await page.click("#options-button");
  await page.waitForSelector("#options-menu:not(.hidden)");
  assert(
    await page.locator("#options-button").getAttribute("aria-expanded") === "true",
    "options button aria-expanded not set",
  );
  await page.screenshot({ path: `${output}/options-menu-1440.png` });
  await page.keyboard.press("Escape");
  await page.waitForSelector("#options-menu.hidden", { state: "attached" });

  // Folder picker modal + autocomplete by clicking the displayed landing path.
  await page.click('.storage-card[data-folder="landing"] .storage-path');
  await page.waitForSelector("#folder-picker:not(.hidden)");
  await page.waitForFunction(
    () => {
      const selected = document.getElementById("folder-selected-path")?.textContent || "";
      return selected && selected !== "—";
    },
    null,
    { timeout: 10000 },
  );
  assert(
    await page.locator("#folder-picker-title").textContent().then((t) => t.includes("landing")),
    "folder picker title should mention landing",
  );
  const pickerSelected = (await page.locator("#folder-selected-path").textContent()).trim();
  const pickerNorm = pickerSelected.replace(/\\/g, "/");
  const slash = pickerNorm.lastIndexOf("/");
  const pickerBase = pickerNorm.slice(slash + 1);
  const pickerPrefix = pickerBase.slice(0, Math.max(1, Math.min(3, pickerBase.length)));
  if (slash >= 0 && pickerPrefix) {
    const dir = pickerNorm.slice(0, slash + 1);
    await page.fill("#folder-path-input", `${dir}${pickerPrefix}`);
    await page.waitForSelector("#folder-path-suggestions:not(.hidden) .path-suggestion", { timeout: 10000 });
    const suggestionText = await page.locator("#folder-path-suggestions .path-suggestion").first().textContent();
    assert(suggestionText.includes(pickerPrefix), `autocomplete suggestion mismatch: ${suggestionText}`);
    await page.locator("#folder-path-suggestions .path-suggestion").first().click();
    await page.waitForFunction(
      (expected) => document.getElementById("folder-selected-path")?.textContent?.trim() === expected,
      pickerSelected,
    );
  }
  await page.screenshot({ path: `${output}/folder-picker-1440.png` });
  await page.keyboard.press("Escape");
  await page.waitForSelector("#folder-picker.hidden", { state: "attached" });

  // Review section inside Runs: place-aware labels, images, no horizontal overflow.
  await page.goto(`${base}/#plan=${encodeURIComponent(batch)}`, { waitUntil: "networkidle" });
  await page.waitForSelector(".cluster");
  await page.waitForFunction(
    () => [...document.querySelectorAll(".plan-mini img")].every((img) => img.complete && img.naturalWidth > 0),
    null,
    { timeout: 15000 },
  );
  const labels = await page.locator(".cluster-title input[type=text]").evaluateAll((nodes) =>
    nodes.map((node) => node.value),
  );
  assert(labels.length > 0, "no cluster labels rendered");
  assert(
    labels.some((label) => label.includes(" - ")) || labels.some((label) => label.includes("At home")),
    `labels look generic: ${labels.slice(0, 5).join(" | ")}`,
  );
  assert(await page.locator(".plan-mini img").count() >= 6, "plan contact sheet missing");
  assert(await page.locator(".cluster-mini").count() > 0, "cluster minis missing");
  assert(
    (await page.locator(".planned-tree-panel .tree").count()) === 1,
    "single planned folder tree structure missing",
  );
  assert(
    (await page.locator(".planned-tree-panel .tree-root").count()) === 1,
    "planned folder tree root missing",
  );
  assert(
    (await page.locator(".planned-tree-panel .tree-file").count()) > 0,
    "planned folder tree does not list files",
  );
  assert(
    (await page.locator('.planned-tree-panel .preview-label').textContent()).includes("Planned folder structure"),
    "planned folder structure label missing",
  );
  assert(
    await page.evaluate(() => document.querySelector(".cluster").getBoundingClientRect().top < window.innerHeight),
    "first cluster is below the fold",
  );
  await page.screenshot({ path: `${output}/review-1440.png` });

  // Details drawer and command palette.
  await page.click(".plan-details > summary");
  await sleep(250);
  assert(await page.locator(".plan-details").evaluate((node) => node.open), "plan details did not open");
  await page.screenshot({ path: `${output}/review-details-1440.png` });

  await page.keyboard.press("Control+K");
  await page.waitForSelector("#command:not(.hidden)");
  await page.locator("#command-input").fill("settings");
  await page.waitForTimeout(150);
  await page.locator("#command-input").press("Enter");
  await page.waitForTimeout(400);
  assert(await page.locator("#view-settings").isVisible(), "command palette did not navigate to Settings");
  await page.waitForTimeout(150);
  assert(await page.evaluate(() => window.scrollY < 5), "view navigation did not reset scroll");
  await page.waitForSelector("#settings-form");
  assert(
    (await page.locator("#settings-form .settings-basic-panel").count()) === 2,
    "basic settings panels did not render",
  );
  assert(
    (await page.locator('[data-setting-path="paths.landing_zone"]').count()) === 1,
    "landing folder should be editable in Settings",
  );
  assert(
    (await page.locator('[data-setting-path="paths.archive_root"]').count()) === 1,
    "archive folder should be editable in Settings",
  );
  assert(
    (await page.locator(".settings-input-row .path-input-wrap").count()) === 2,
    "folder settings inputs should be autocomplete-enabled",
  );
  assert(
    await page.locator('[data-setting-path="paths.landing_zone"]').getAttribute("aria-autocomplete") === "list",
    "landing folder input missing autocomplete accessibility attributes",
  );
  const originalLanding = await page.locator('[data-setting-path="paths.landing_zone"]').inputValue();
  if (pickerSelected && pickerPrefix) {
    const pickerNorm = pickerSelected.replace(/\\/g, "/");
    const slashIndex = pickerNorm.lastIndexOf("/");
    if (slashIndex >= 0) {
      await page.fill('[data-setting-path="paths.landing_zone"]', `${pickerNorm.slice(0, slashIndex + 1)}${pickerPrefix}`);
      await page.waitForSelector(".path-suggestions:not(.hidden) .path-suggestion", { timeout: 10000 });
      await page.keyboard.press("Escape");
      await page.fill('[data-setting-path="paths.landing_zone"]', originalLanding);
    }
  }
  const uniquePaths = await page.evaluate(() => {
    const paths = [...document.querySelectorAll("[data-setting-path]")].map((node) => node.dataset.settingPath);
    return { total: paths.length, unique: new Set(paths).size };
  });
  assert(uniquePaths.total === uniquePaths.unique, "settings fields are duplicated across basic/advanced");
  assert(
    await page.locator("#settings-form details.advanced-settings").count() === 1,
    "advanced settings layer missing",
  );
  assert(
    !(await page.locator("details.advanced-settings").evaluate((node) => node.open)),
    "advanced settings should start collapsed",
  );
  assert(
    (await page.locator("#settings-form .settings-hint").count()) >= 10,
    "plain-English settings hints missing",
  );

  await page.click("details.advanced-settings > summary");
  await sleep(150);
  assert(await page.locator("details.advanced-settings").evaluate((node) => node.open), "advanced settings did not open");
  await page.waitForTimeout(150);
  assert(
    (await page.locator("details.advanced-settings .settings-section-details").count()) >= 8,
    "advanced settings sections missing",
  );
  assert(
    (await page.locator('[data-setting-path="scan.extension_filter"]').count()) === 1,
    "include/exclude extension selector missing",
  );
  const extensionState = await page.evaluate(() => ({
    includeDisabled: document.querySelector('[data-setting-path="scan.include_extensions"]').disabled,
    excludeDisabled: document.querySelector('[data-setting-path="scan.exclude_extensions"]').disabled,
  }));
  assert(!extensionState.includeDisabled && extensionState.excludeDisabled, "include mode should enable include list only");
  await page.selectOption('[data-setting-path="scan.extension_filter"]', "exclude");
  const excludeState = await page.evaluate(() => ({
    includeDisabled: document.querySelector('[data-setting-path="scan.include_extensions"]').disabled,
    excludeDisabled: document.querySelector('[data-setting-path="scan.exclude_extensions"]').disabled,
  }));
  assert(excludeState.includeDisabled && !excludeState.excludeDisabled, "exclude mode should enable exclude list only");
  await page.selectOption('[data-setting-path="scan.extension_filter"]', "include");
  await page.locator("#settings-form #settings-save").click();
  await page.waitForFunction(
    () => document.getElementById("toast")?.textContent?.includes("Settings saved"),
    null,
    { timeout: 15000 },
  );
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.waitForTimeout(150);
  await page.screenshot({ path: `${output}/settings-1440.png` });

  // Legacy hashes map onto the unified views.
  for (const [legacy, section] of [["jobs", "runs"], ["history", "runs"], ["system", "settings"]]) {
    await page.goto(`${base}/#view=${legacy}`, { waitUntil: "networkidle" });
    await page.waitForTimeout(250);
    assert(await page.locator(`#view-${section}`).isVisible(), `legacy #view=${legacy} did not map to ${section}`);
    assert(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
      `${legacy} view has horizontal overflow`,
    );
  }

  await desktop.close();

  const wide = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const widePage = await wide.newPage();
  watch(widePage, "wide");
  await widePage.goto(`${base}/`, { waitUntil: "networkidle" });
  assert(
    await widePage.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
    "1920 runs view has horizontal overflow",
  );
  await widePage.screenshot({ path: `${output}/runs-1920.png` });
  await wide.close();

  // Mobile options menu and responsive layout.
  const mobile = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const phone = await mobile.newPage();
  watch(phone, "mobile");
  await phone.goto(`${base}/`, { waitUntil: "networkidle" });
  await phone.screenshot({ path: `${output}/runs-390.png` });
  assert(
    await phone.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
    "mobile runs view has horizontal overflow",
  );
  assert(await phone.locator("#options-button").isVisible(), "mobile Options button is hidden");
  await phone.click("#options-button");
  await phone.waitForSelector("#options-menu:not(.hidden)");
  const menuBox = await phone.locator("#options-menu").boundingBox();
  assert(
    menuBox && menuBox.x >= 0 && menuBox.x + menuBox.width <= 391,
    `mobile options menu overflows viewport: ${JSON.stringify(menuBox)}`,
  );
  await phone.screenshot({ path: `${output}/options-menu-390.png` });
  await phone.keyboard.press("Escape");
  await phone.waitForSelector("#options-menu.hidden", { state: "attached" });

  await phone.goto(`${base}/#view=settings`, { waitUntil: "networkidle" });
  await phone.waitForSelector("#settings-form");
  assert(
    await phone.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
    "mobile settings has horizontal overflow",
  );
  assert(
    await phone.evaluate(
      () => getComputedStyle(document.querySelector(".settings-wrap")).columnCount === "1",
    ),
    "mobile settings should be a single column",
  );
  await phone.screenshot({ path: `${output}/settings-390.png` });

  await phone.goto(`${base}/#plan=${encodeURIComponent(batch)}`, { waitUntil: "networkidle" });
  await phone.waitForSelector(".review-head h2");
  const mobileHead = await phone.evaluate(() => {
    const head = document.querySelector(".review-head");
    const title = head.querySelector("h2");
    return {
      headWidth: head.getBoundingClientRect().width,
      titleWidth: title.getBoundingClientRect().width,
      titleHeight: title.getBoundingClientRect().height,
    };
  });
  assert(mobileHead.titleWidth > 220, `mobile review title collapsed: ${mobileHead.titleWidth}px`);
  assert(mobileHead.titleHeight < 90, `mobile review title wrapped too far: ${mobileHead.titleHeight}px`);
  await phone.screenshot({ path: `${output}/review-390.png` });
  await mobile.close();

  assert(errors.length === 0, `browser errors:\n${errors.join("\n")}`);
  console.log(`OK — plan ${batch}; screenshots in ${output}`);
} finally {
  await browser.close();
}
