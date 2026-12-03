import fs from "node:fs";
import path from "node:path";
import { execSync } from "node:child_process";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);

async function loadPlaywright() {
  if (process.env.PLAYWRIGHT_MODULE && fs.existsSync(process.env.PLAYWRIGHT_MODULE)) {
    return require(process.env.PLAYWRIGHT_MODULE);
  }
  try {
    return await import("playwright");
  } catch {
    const candidates = [
      path.resolve(path.dirname(process.execPath), "../lib/node_modules/playwright/index.js"),
      path.resolve(path.dirname(process.execPath), "../node_modules/playwright/index.js"),
    ];
    try {
      const globalRoot = execSync("npm root -g", { encoding: "utf8" }).trim();
      candidates.push(path.join(globalRoot, "playwright/index.js"));
    } catch {}
    for (const candidate of candidates) {
      if (fs.existsSync(candidate)) {
        return require(candidate);
      }
    }
    throw new Error("Playwright package not found. Set PLAYWRIGHT_MODULE or install playwright.");
  }
}

const { chromium } = await loadPlaywright();

const [, , htmlArg, pdfArg] = process.argv;
if (!htmlArg || !pdfArg) {
  console.error("Usage: node chrome-baseline.mjs <input.html> <output.pdf>");
  process.exit(1);
}

const htmlPath = path.resolve(htmlArg);
const pdfPath = path.resolve(pdfArg);

const t0 = performance.now();
const browser = await chromium.launch({
  headless: true,
  args: [
    "--font-render-hinting=none",
    "--disable-gpu",
    "--disable-lcd-text",
    "--force-color-profile=srgb",
  ],
});

try {
  const page = await browser.newPage();
  await page.emulateMedia({ media: "print" });
  await page.goto(`file://${htmlPath}`, { waitUntil: "load" });
  await page.evaluate(() => document.fonts.ready);

  const probe = await page.evaluate(() => {
    const pick = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const cs = getComputedStyle(el);
      const rect = el.getBoundingClientRect();
      return {
        display: cs.display,
        color: cs.color,
        backgroundColor: cs.backgroundColor,
        borderColor: cs.borderTopColor,
        fontFamily: cs.fontFamily,
        fontSize: cs.fontSize,
        width: rect.width,
        height: rect.height,
      };
    };
    return {
      screenOnly: pick(".print\\:hidden"),
      printOnly: pick(".print\\:flex"),
      headerBanner: pick(".hero-banner"),
      emeraldBadge: pick(".badge-emerald"),
      amberCallout: pick(".callout-avoid"),
      tableHeaderRow: pick("thead tr"),
      svgBrand: pick("#svg-brand"),
      svgWide: pick("#svg-wide"),
    };
  });

  const tRender0 = performance.now();
  await page.pdf({
    path: pdfPath,
    printBackground: true,
    preferCSSPageSize: true,
    scale: 1.0,
    margin: { top: "0", right: "0", bottom: "0", left: "0" },
  });
  const renderMs = performance.now() - tRender0;
  const totalMs = performance.now() - t0;

  console.log(
    JSON.stringify(
      {
        htmlPath,
        pdfPath,
        pdfBytes: fs.statSync(pdfPath).size,
        renderMs: Number(renderMs.toFixed(2)),
        totalMs: Number(totalMs.toFixed(2)),
        probe,
      },
      null,
      2
    )
  );
} finally {
  await browser.close();
}
