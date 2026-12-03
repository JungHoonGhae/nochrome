import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);

function resolvePlaywright() {
  const candidates = [];
  if (process.env.PLAYWRIGHT_MODULE_PATH) {
    candidates.push(process.env.PLAYWRIGHT_MODULE_PATH);
  }
  candidates.push("playwright-core", "playwright", "@playwright/test");

  const miseBase = path.join(os.homedir(), ".local/share/mise/installs/node");
  if (fs.existsSync(miseBase)) {
    for (const ver of fs.readdirSync(miseBase).sort().reverse()) {
      candidates.push(
        path.join(miseBase, ver, "lib/node_modules/@playwright/test"),
        path.join(miseBase, ver, "lib/node_modules/playwright-core"),
        path.join(miseBase, ver, "lib/node_modules/playwright")
      );
    }
  }

  for (const modPath of candidates) {
    try {
      const mod = require(modPath);
      if (mod && mod.chromium) {
        return { mod, resolvedPath: modPath };
      }
    } catch {
      // try next candidate
    }
  }
  throw new Error("Could not resolve playwright-core / @playwright/test");
}

function parseArgs(argv) {
  const out = {
    mode: "warm",
    warmup: 5,
    runs: 30,
    outPdf: null,
    htmlPath: null,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--mode") out.mode = argv[++i];
    else if (a === "--warmup") out.warmup = Number(argv[++i]);
    else if (a === "--runs") out.runs = Number(argv[++i]);
    else if (a === "--out-pdf") out.outPdf = argv[++i];
    else if (!a.startsWith("-")) out.htmlPath = a;
    else throw new Error(`Unknown flag: ${a}`);
  }
  if (!out.htmlPath) throw new Error("Missing HTML input path");
  return out;
}

const LAUNCH_OPTS = {
  headless: true,
  args: [
    "--font-render-hinting=none",
    "--disable-gpu",
    "--disable-lcd-text",
    "--force-color-profile=srgb",
  ],
};

function percentile(sorted, pct) {
  if (sorted.length === 0) return 0;
  if (sorted.length === 1) return sorted[0];
  const rank = Math.ceil((pct / 100) * sorted.length);
  const idx = Math.min(Math.max(rank - 1, 0), sorted.length - 1);
  return sorted[idx];
}

function readPdfPageCount(pdfPath) {
  try {
    const out = execFileSync("pdfinfo", [pdfPath], { encoding: "utf8" });
    const line = out.split("\n").find((l) => l.startsWith("Pages:"));
    return line ? Number(line.split(/\s+/)[1]) : null;
  } catch {
    return null;
  }
}

async function renderOnce(chromium, htmlUrl, outPdf) {
  const browser = await chromium.launch(LAUNCH_OPTS);
  try {
    const page = await browser.newPage();
    await page.emulateMedia({ media: "print" });
    await page.goto(htmlUrl, { waitUntil: "load" });
    await page.evaluate(() => document.fonts.ready);
    await page.pdf({
      path: outPdf,
      printBackground: true,
      preferCSSPageSize: true,
      scale: 1.0,
      margin: { top: "0", right: "0", bottom: "0", left: "0" },
    });
  } finally {
    await browser.close();
  }
}

async function runWarm(chromium, htmlUrl, warmup, runs, outPdf) {
  const browser = await chromium.launch(LAUNCH_OPTS);
  const samples = [];
  try {
    for (let i = 0; i < warmup; i++) {
      const page = await browser.newPage();
      await page.emulateMedia({ media: "print" });
      await page.goto(htmlUrl, { waitUntil: "load" });
      await page.evaluate(() => document.fonts.ready);
      await page.pdf({
        path: outPdf,
        printBackground: true,
        preferCSSPageSize: true,
        scale: 1.0,
        margin: { top: "0", right: "0", bottom: "0", left: "0" },
      });
      await page.close();
    }
    for (let i = 0; i < runs; i++) {
      const t0 = performance.now();
      const page = await browser.newPage();
      await page.emulateMedia({ media: "print" });
      await page.goto(htmlUrl, { waitUntil: "load" });
      await page.evaluate(() => document.fonts.ready);
      await page.pdf({
        path: outPdf,
        printBackground: true,
        preferCSSPageSize: true,
        scale: 1.0,
        margin: { top: "0", right: "0", bottom: "0", left: "0" },
      });
      await page.close();
      samples.push(performance.now() - t0);
    }
  } finally {
    await browser.close();
  }
  return samples;
}

function runCold(scriptPath, htmlPath, warmup, runs, outPdf) {
  const total = warmup + runs;
  const samples = [];
  for (let i = 0; i < total; i++) {
    const t0 = performance.now();
    const res = spawnSync(
      process.execPath,
      [scriptPath, "--mode", "single", "--out-pdf", outPdf, htmlPath],
      { encoding: "utf8" }
    );
    const dt = performance.now() - t0;
    if (res.status !== 0) {
      throw new Error(`Playwright cold child failed: ${res.stderr}`);
    }
    if (i >= warmup) {
      samples.push(dt);
    }
  }
  return samples;
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const { mod, resolvedPath } = resolvePlaywright();
  const chromium = mod.chromium;
  const absHtml = path.resolve(opts.htmlPath);
  const htmlUrl = pathToFileURL(absHtml).toString();
  const outPdf = opts.outPdf
    ? path.resolve(opts.outPdf)
    : path.join(os.tmpdir(), `pw-bench-${process.pid}.pdf`);

  if (opts.mode === "single") {
    await renderOnce(chromium, htmlUrl, outPdf);
    return;
  }

  let samples;
  if (opts.mode === "cold") {
    const selfPath = path.resolve(process.argv[1]);
    samples = runCold(selfPath, absHtml, opts.warmup, opts.runs, outPdf);
  } else if (opts.mode === "warm") {
    samples = await runWarm(chromium, htmlUrl, opts.warmup, opts.runs, outPdf);
  } else {
    throw new Error(`Unsupported mode: ${opts.mode}`);
  }

  const sorted = [...samples].sort((a, b) => a - b);
  const sum = sorted.reduce((acc, v) => acc + v, 0);
  const pdfBytes = fs.existsSync(outPdf) ? fs.statSync(outPdf).size : 0;
  const pageCount = readPdfPageCount(outPdf);

  let chromiumVersion = null;
  const browser = await chromium.launch(LAUNCH_OPTS);
  chromiumVersion = browser.version();
  await browser.close();

  console.log(
    JSON.stringify({
      mode: opts.mode,
      playwright_module: resolvedPath,
      chromium_version: chromiumVersion,
      warmup: opts.warmup,
      runs: opts.runs,
      min_ms: sorted[0],
      p50_ms: percentile(sorted, 50),
      p95_ms: percentile(sorted, 95),
      max_ms: sorted[sorted.length - 1],
      mean_ms: sum / sorted.length,
      page_count: pageCount,
      pdf_bytes: pdfBytes,
    })
  );
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
