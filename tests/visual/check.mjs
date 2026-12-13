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

// Cancellation: start a scan and cancel it immediately. The engine checks the
// flag between files/stages, so the job must end as `cancelled`, not `failed`.
const cancellable = await (
  await fetch(`${base}/api/analyze`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: "{}",
  })
).json();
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
assert(
  cancelledJob.status === "cancelled",
  `expected cancelled, got ${cancelledJob.status}: ${cancelledJob.message}`,
);
const secondCancel = await fetch(`${base}/api/jobs/${cancellable.id}/cancel`, { method: "POST" });
assert(secondCancel.status === 409, `finished job cancel should be 409, got ${secondCancel.status}`);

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
  await page.screenshot({ path: `${output}/overview-1440.png` });
  assert(await page.locator(".plan-item").count() > 0, "plan list did not render");
  assert(await page.locator(".nav-icon svg").count() >= 5, "navigation icons did not render");
  assert(
    await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
    "overview has horizontal overflow",
  );

  // Real hamburger interaction: desktop collapse + restore.
  await page.click("#menu-toggle");
  await sleep(180);
  assert(
    await page.evaluate(() => document.getElementById("app").classList.contains("sidebar-collapsed")),
    "desktop hamburger did not collapse the sidebar",
  );
  await page.screenshot({ path: `${output}/overview-collapsed.png` });
  await page.click("#menu-toggle");

  // Review page: place-aware labels, images, no horizontal overflow.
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
  assert(await page.locator("#view-system").isVisible(), "command palette did not navigate to Settings");
  await page.waitForTimeout(150);
  assert(await page.evaluate(() => window.scrollY < 5), "view navigation did not reset scroll");
  await page.waitForSelector("#settings-form");
  assert(
    (await page.locator("#settings-form .settings-panel").count()) >= 8,
    "editable settings form did not render",
  );
  assert(
    (await page.locator('[data-setting-path="scan.extension_filter"]').count()) === 1,
    "include/exclude extension selector missing",
  );
  assert(
    (await page.locator("#settings-form .settings-hint").count()) >= 10,
    "plain-English settings hints missing",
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
  await page.screenshot({ path: `${output}/system-1440.png` });

  for (const view of ["jobs", "history"]) {
    await page.goto(`${base}/#view=${view}`, { waitUntil: "networkidle" });
    await page.waitForTimeout(250);
    assert(await page.locator(`#view-${view}`).isVisible(), `${view} view did not render`);
    assert(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
      `${view} view has horizontal overflow`,
    );
    await page.screenshot({ path: `${output}/${view}-1440.png` });
  }

  await desktop.close();

  const wide = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const widePage = await wide.newPage();
  watch(widePage, "wide");
  await widePage.goto(`${base}/`, { waitUntil: "networkidle" });
  assert(
    await widePage.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
    "1920 overview has horizontal overflow",
  );
  await widePage.screenshot({ path: `${output}/overview-1920.png` });
  await wide.close();

  // Mobile drawer and responsive layout.
  const mobile = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const phone = await mobile.newPage();
  watch(phone, "mobile");
  await phone.goto(`${base}/`, { waitUntil: "networkidle" });
  await phone.screenshot({ path: `${output}/overview-390.png` });
  assert(
    await phone.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
    "mobile overview has horizontal overflow",
  );
  await phone.click("#menu-toggle");
  await sleep(250);
  assert(
    await phone.evaluate(() => document.getElementById("app").classList.contains("sidebar-open")),
    "mobile hamburger did not open the drawer",
  );
  await phone.screenshot({ path: `${output}/drawer-390.png` });

  await phone.goto(`${base}/#view=system`, { waitUntil: "networkidle" });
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
