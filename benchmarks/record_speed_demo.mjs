import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);
const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, "..");

const TMP_DIR = "/tmp/nochrome-speed-demo";
const FRAMES_DIR = path.join(TMP_DIR, "frames");
const PAGES_DIR = path.join(TMP_DIR, "pages");
const VERIFY_DIR = "/tmp/nochrome-gif-verify";
const METRICS_PATH = path.join(TMP_DIR, "metrics.json");

const HTML_PATH = path.join(ROOT_DIR, "benchmarks", "demo-report.html");
const NOCHROME_BIN = path.join(ROOT_DIR, "target", "tiny", "nochrome");
const PW_BENCH_SCRIPT = path.join(ROOT_DIR, "benchmarks", "bench-playwright.mjs");
const WEASYPRINT_DOCKERFILE_DIR = path.join(ROOT_DIR, "benchmarks", "docker", "weasyprint");
const WEASYPRINT_IMAGE = "nochrome-bench-weasyprint:local";
const OUT_GIF = path.join(ROOT_DIR, "assets", "speed-comparison.gif");

const WIDTH = 1080;
const HEIGHT = 580;
const FPS = 20;
const FLIP_STEP_SEC = 0.10;
const HOLD_SECONDS = 1.6;
const EXPECTED_PAGES = 30;
const MAX_GIF_BYTES = 2_500_000;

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
  throw new Error("Could not resolve playwright-core / playwright / @playwright/test");
}

function assertToolExists(cmd) {
  const res = spawnSync("which", [cmd], { encoding: "utf8" });
  if (res.status !== 0) {
    throw new Error(`Required tool '${cmd}' was not found on PATH`);
  }
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  if (sorted.length % 2 === 1) return sorted[mid];
  return (sorted[mid - 1] + sorted[mid]) / 2;
}

function readPdfPageCount(pdfPath) {
  const out = execFileSync("pdfinfo", [pdfPath], { encoding: "utf8" });
  const line = out.split("\n").find((l) => l.startsWith("Pages:"));
  if (!line) throw new Error(`pdfinfo did not report Pages for ${pdfPath}`);
  return Number(line.split(/\s+/)[1]);
}

function ensureWeasyPrintImage() {
  const check = spawnSync("docker", ["image", "inspect", WEASYPRINT_IMAGE], { stdio: "ignore" });
  if (check.status === 0) return;
  console.log(`Building ${WEASYPRINT_IMAGE} from ${WEASYPRINT_DOCKERFILE_DIR}...`);
  execFileSync("docker", ["build", "-t", WEASYPRINT_IMAGE, WEASYPRINT_DOCKERFILE_DIR], {
    stdio: "inherit",
  });
}

function runTimedColdRuns(label, fn, warmup = 1, runs = 3) {
  for (let i = 0; i < warmup; i++) {
    fn();
  }
  const samplesMs = [];
  for (let i = 0; i < runs; i++) {
    const t0 = performance.now();
    fn();
    const elapsed = performance.now() - t0;
    samplesMs.push(Number(elapsed.toFixed(2)));
  }
  const p50Ms = Number(median(samplesMs).toFixed(2));
  console.log(`${label}: cold median = ${p50Ms} ms (samples: ${samplesMs.join(", ")} ms)`);
  return { p50Ms, samplesMs };
}

function rasterizeAllPages(pdfPath, outDir, expectedPages) {
  fs.rmSync(outDir, { recursive: true, force: true });
  fs.mkdirSync(outDir, { recursive: true });
  execFileSync("pdftoppm", ["-png", "-r", "96", pdfPath, path.join(outDir, "page")], {
    stdio: "pipe",
  });

  const files = fs
    .readdirSync(outDir)
    .filter((f) => /^page-\d+\.png$/.test(f))
    .sort((a, b) => {
      const na = Number(a.match(/-(\d+)\.png$/)[1]);
      const nb = Number(b.match(/-(\d+)\.png$/)[1]);
      return na - nb;
    });

  if (files.length !== expectedPages) {
    throw new Error(
      `Expected ${expectedPages} rasterized PNGs in ${outDir}, got ${files.length}`
    );
  }
  return files.map((f) => path.relative(TMP_DIR, path.join(outDir, f)));
}

function runBenchmarks() {
  if (!fs.existsSync(NOCHROME_BIN)) {
    throw new Error(`Missing nochrome binary at ${NOCHROME_BIN}. Run: cargo build --profile tiny`);
  }
  if (!fs.existsSync(HTML_PATH)) {
    throw new Error(`Missing HTML report at ${HTML_PATH}`);
  }
  assertToolExists("pdfinfo");
  assertToolExists("pdftoppm");
  assertToolExists("docker");
  assertToolExists("ffmpeg");
  ensureWeasyPrintImage();

  fs.rmSync(TMP_DIR, { recursive: true, force: true });
  fs.mkdirSync(FRAMES_DIR, { recursive: true });
  fs.mkdirSync(PAGES_DIR, { recursive: true });

  const ncPdf = path.join(TMP_DIR, "out-nochrome.pdf");
  const pwPdf = path.join(TMP_DIR, "out-playwright.pdf");
  const wpPdf = path.join(TMP_DIR, "out-weasyprint.pdf");

  const runNochrome = () => {
    execFileSync(NOCHROME_BIN, [HTML_PATH, ncPdf], { stdio: "pipe" });
  };

  const runPlaywright = () => {
    execFileSync(
      process.execPath,
      [PW_BENCH_SCRIPT, "--mode", "single", "--out-pdf", pwPdf, HTML_PATH],
      { stdio: "pipe" }
    );
  };

  const benchmarksDir = path.join(ROOT_DIR, "benchmarks");
  const runWeasyPrint = () => {
    execFileSync(
      "docker",
      [
        "run",
        "--rm",
        "--network=none",
        "-v",
        `${benchmarksDir}:/work:ro`,
        "-v",
        `${TMP_DIR}:/out`,
        WEASYPRINT_IMAGE,
        "/work/demo-report.html",
        "/out/out-weasyprint.pdf",
      ],
      { stdio: "pipe" }
    );
  };

  console.log("Running cold benchmarks (1 warmup + 3 timed cold runs per engine)...");
  const ncTiming = runTimedColdRuns("nochrome", runNochrome);
  const pwTiming = runTimedColdRuns("Playwright (Chromium)", runPlaywright);
  const wpTiming = runTimedColdRuns("WeasyPrint", runWeasyPrint);

  const engineOutputs = [
    { key: "nochrome", pdf: ncPdf, timing: ncTiming },
    { key: "playwright", pdf: pwPdf, timing: pwTiming },
    { key: "weasyprint", pdf: wpPdf, timing: wpTiming },
  ];

  const engines = {};
  for (const item of engineOutputs) {
    if (!fs.existsSync(item.pdf) || fs.statSync(item.pdf).size === 0) {
      throw new Error(`Missing or empty PDF for ${item.key}: ${item.pdf}`);
    }
    const pages = readPdfPageCount(item.pdf);
    if (pages !== EXPECTED_PAGES) {
      throw new Error(
        `Page count mismatch for ${item.key}: expected ${EXPECTED_PAGES}, got ${pages} (${item.pdf})`
      );
    }
    const pdfBytes = fs.statSync(item.pdf).size;
    const pagePngPaths = rasterizeAllPages(
      item.pdf,
      path.join(PAGES_DIR, item.key),
      EXPECTED_PAGES
    );
    engines[item.key] = {
      p50Ms: item.timing.p50Ms,
      samplesMs: item.timing.samplesMs,
      pages,
      pdfBytes,
      pdfPath: item.pdf,
      pagePngPaths,
    };
  }

  const maxMs = Math.max(engines.nochrome.p50Ms, engines.playwright.p50Ms, engines.weasyprint.p50Ms);
  const speedFactor = 1;
  const playbackLabel = "1x real-time";
  if (maxMs > 6000) {
    console.warn(`Warning: slowest engine took ${maxMs} ms (> 6000 ms) at 1x real-time.`);
  }

  const metrics = {
    generatedAt: new Date().toISOString(),
    htmlPath: path.relative(ROOT_DIR, HTML_PATH),
    expectedPages: EXPECTED_PAGES,
    maxMs,
    speedFactor,
    playbackLabel,
    fps: FPS,
    flipStepSec: FLIP_STEP_SEC,
    holdSeconds: HOLD_SECONDS,
    engines,
  };

  fs.writeFileSync(METRICS_PATH, JSON.stringify(metrics, null, 2));
  console.log(`Saved metrics to ${METRICS_PATH}`);
  return metrics;
}

function formatTimerDisplay(ms) {
  if (ms < 200) {
    return `${(ms / 1000).toFixed(3)}s`;
  }
  return `${(ms / 1000).toFixed(2)}s`;
}

function formatMultiplier(otherMs, ncMs) {
  const ratio = otherMs / ncMs;
  if (ratio >= 10) {
    return `${Math.round(ratio)}x slower`;
  }
  return `${ratio.toFixed(1)}x slower`;
}

function buildStageHtml(metrics) {
  const nc = metrics.engines.nochrome;
  const pw = metrics.engines.playwright;
  const wp = metrics.engines.weasyprint;

  const payload = {
    maxSec: metrics.maxMs / 1000,
    playbackLabel: metrics.playbackLabel,
    flipStepSec: metrics.flipStepSec,
    expectedPages: metrics.expectedPages,
    engines: [
      {
        id: "nochrome",
        title: "nochrome",
        cmd: "$ nochrome demo-report.html out.pdf",
        durationSec: nc.p50Ms / 1000,
        finalTimer: formatTimerDisplay(nc.p50Ms),
        subMs: `${nc.p50Ms.toFixed(1)} ms`,
        multLabel: "Fastest · 1x",
        accent: true,
        pages: nc.pages,
        kb: Math.round(nc.pdfBytes / 1024).toLocaleString("en-US"),
        pagePngPaths: nc.pagePngPaths,
        stages: [
          [0, `Rendering ${nc.pages} pages...`],
        ],
      },
      {
        id: "playwright",
        title: "Playwright (Chromium)",
        cmd: "$ node bench-playwright.mjs demo-report.html",
        durationSec: pw.p50Ms / 1000,
        finalTimer: formatTimerDisplay(pw.p50Ms),
        subMs: `${Math.round(pw.p50Ms).toLocaleString("en-US")} ms`,
        multLabel: formatMultiplier(pw.p50Ms, nc.p50Ms),
        accent: false,
        pages: pw.pages,
        kb: Math.round(pw.pdfBytes / 1024).toLocaleString("en-US"),
        pagePngPaths: pw.pagePngPaths,
        stages: [
          [0, "Launching Chromium..."],
          [0.40, "Loading HTML & CSS..."],
          [0.70, `Printing ${pw.pages} pages...`],
        ],
      },
      {
        id: "weasyprint",
        title: "WeasyPrint",
        cmd: "$ docker run weasyprint demo-report.html",
        durationSec: wp.p50Ms / 1000,
        finalTimer: formatTimerDisplay(wp.p50Ms),
        subMs: `${Math.round(wp.p50Ms).toLocaleString("en-US")} ms`,
        multLabel: formatMultiplier(wp.p50Ms, nc.p50Ms),
        accent: false,
        pages: wp.pages,
        kb: Math.round(wp.pdfBytes / 1024).toLocaleString("en-US"),
        pagePngPaths: wp.pagePngPaths,
        stages: [
          [0, "Starting Docker + Python..."],
          [0.22, "Running WeasyPrint..."],
          [0.55, `Paginating ${wp.pages} pages...`],
        ],
      },
    ],
  };

  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<style>
  * {
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }
  html, body {
    width: ${WIDTH}px;
    height: ${HEIGHT}px;
    overflow: hidden;
    background: #0D1117;
    color: #F0F6FC;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif;
  }
  .stage {
    width: ${WIDTH}px;
    height: ${HEIGHT}px;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 11px;
    background: #0D1117;
  }
  .header {
    height: 46px;
    flex-shrink: 0;
    background: #161B22;
    border: 1px solid #30363D;
    border-radius: 10px;
    padding: 0 14px;
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .header-left {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .brand-mark {
    width: 14px;
    height: 14px;
    border-radius: 3px;
    background: #FB853B;
    flex-shrink: 0;
  }
  .header-title {
    font-size: 15.5px;
    font-weight: 700;
    color: #F0F6FC;
    letter-spacing: -0.01em;
  }
  .header-sub {
    font-size: 13px;
    font-weight: 500;
    color: #8B949E;
  }
  .header-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .rate-pill {
    font-size: 11.5px;
    font-weight: 700;
    color: #F0F6FC;
    background: #21262D;
    border: 1px solid #30363D;
    border-radius: 9999px;
    padding: 4px 10px;
  }
  .elapsed-pill {
    font-family: "SFMono-Regular", ui-monospace, Menlo, Consolas, monospace;
    font-variant-numeric: tabular-nums;
    font-size: 12px;
    font-weight: 700;
    color: #F0F6FC;
    background: #0D1117;
    border: 1px solid #30363D;
    border-radius: 9999px;
    padding: 4px 12px;
    min-width: 178px;
    text-align: center;
  }
  .elapsed-pill.locked {
    border-color: #238636;
    background: #12261E;
    color: #3FB950;
  }
  .elapsed-label {
    color: #8B949E;
    font-weight: 500;
    margin-right: 5px;
  }
  .elapsed-pill.locked .elapsed-label {
    color: #7EE787;
  }
  .columns {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 12px;
  }
  .col {
    background: #161B22;
    border: 1px solid #30363D;
    border-radius: 10px;
    padding: 11px 12px 9px 12px;
    display: flex;
    flex-direction: column;
    gap: 7px;
    position: relative;
    overflow: hidden;
  }
  .col.accent {
    border: 1.5px solid #FB853B;
  }
  .col.accent::before {
    content: "";
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 3px;
    background: #FB853B;
  }
  .col-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    height: 22px;
    flex-shrink: 0;
  }
  .col-title {
    font-size: 14.5px;
    font-weight: 700;
    color: #F0F6FC;
    white-space: nowrap;
  }
  .col.accent .col-title {
    color: #FB853B;
  }
  .status-badge {
    font-size: 11px;
    font-weight: 700;
    padding: 2px 8px;
    border-radius: 9999px;
    white-space: nowrap;
  }
  .status-badge.running {
    color: #D29922;
    background: #272115;
    border: 1px solid #5B4519;
  }
  .status-badge.done {
    color: #3FB950;
    background: #12261E;
    border: 1px solid #238636;
  }
  .cmd-strip {
    background: #0D1117;
    border: 1px solid #21262D;
    border-radius: 6px;
    padding: 4px 8px;
    font-family: "SFMono-Regular", ui-monospace, Menlo, Consolas, monospace;
    font-size: 10px;
    color: #B1BAC4;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    flex-shrink: 0;
  }
  .timer-row {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    height: 28px;
    flex-shrink: 0;
  }
  .timer-group {
    display: flex;
    align-items: baseline;
    gap: 6px;
  }
  .timer-val {
    font-family: "SFMono-Regular", ui-monospace, Menlo, Consolas, monospace;
    font-variant-numeric: tabular-nums;
    font-size: 22px;
    font-weight: 800;
    line-height: 1;
    color: #F0F6FC;
  }
  .col.accent .timer-val.done {
    color: #FB853B;
  }
  .timer-sub {
    font-family: "SFMono-Regular", ui-monospace, Menlo, Consolas, monospace;
    font-size: 10.5px;
    color: #8B949E;
  }
  .mult-badge {
    font-size: 11px;
    font-weight: 700;
    padding: 3px 8px;
    border-radius: 9999px;
    white-space: nowrap;
    visibility: hidden;
  }
  .mult-badge.visible {
    visibility: visible;
  }
  .mult-badge.fastest {
    color: #FB853B;
    background: #2A1A10;
    border: 1px solid #9A4A18;
  }
  .mult-badge.slower-mid {
    color: #C9D1D9;
    background: #21262D;
    border: 1px solid #30363D;
  }
  .mult-badge.slower-high {
    color: #F0B4A4;
    background: #2B1A19;
    border: 1px solid #6E3630;
  }
  .progress-track {
    height: 6px;
    background: #21262D;
    border-radius: 9999px;
    overflow: hidden;
    position: relative;
    flex-shrink: 0;
  }
  .progress-fill {
    height: 6px;
    border-radius: 9999px;
    position: absolute;
    top: 0;
    left: 0;
    width: 0%;
  }
  .preview-well {
    flex: 1;
    min-height: 0;
    background: #0D1117;
    border: 1px solid #21262D;
    border-radius: 8px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 7px 8px;
    gap: 6px;
  }
  .wireframe {
    width: 202px;
    height: 286px;
    background: #12171F;
    border: 1.5px dashed #30363D;
    border-radius: 3px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 12px;
  }
  .spinner-svg {
    width: 30px;
    height: 30px;
  }
  .stage-label {
    font-size: 11.5px;
    font-weight: 600;
    color: #8B949E;
    text-align: center;
  }
  .pdf-sheet {
    width: 202px;
    height: 286px;
    background: #FFFFFF;
    border-radius: 3px;
    border: 1px solid #30363D;
    box-shadow: 3px 3px 0 #1E242C, 4px 4px 0 #30363D;
    overflow: hidden;
    display: none;
    align-items: center;
    justify-content: center;
    position: relative;
  }
  .pdf-sheet img {
    width: 202px;
    height: 286px;
    display: none;
    object-fit: contain;
  }
  .pdf-sheet img.active {
    display: block;
  }
  .page-strip {
    width: 202px;
    height: 5px;
    display: grid;
    grid-template-columns: repeat(${metrics.expectedPages}, 1fr);
    gap: 1px;
    flex-shrink: 0;
  }
  .page-seg {
    height: 5px;
    background: #21262D;
    border-radius: 1px;
  }
  .page-seg.lit-accent {
    background: #FB853B;
  }
  .page-seg.lit-green {
    background: #3FB950;
  }
  .pdf-meta {
    font-family: "SFMono-Regular", ui-monospace, Menlo, Consolas, monospace;
    font-variant-numeric: tabular-nums;
    font-size: 10.2px;
    color: #8B949E;
    height: 16px;
    line-height: 16px;
    text-align: center;
    white-space: nowrap;
  }
  .pdf-meta .page-counter-accent {
    color: #FB853B;
    font-weight: 700;
  }
  .pdf-meta .page-counter-green {
    color: #3FB950;
    font-weight: 700;
  }
  .pdf-meta .page-complete {
    color: #3FB950;
    font-weight: 700;
  }
</style>
</head>
<body>
  <div class="stage">
    <div class="header">
      <div class="header-left">
        <div class="brand-mark"></div>
        <span class="header-title">Same ${metrics.expectedPages}-page HTML report → PDF</span>
        <span class="header-sub">(cold start)</span>
      </div>
      <div class="header-right">
        <span class="rate-pill" id="rate-pill"></span>
        <span class="elapsed-pill" id="elapsed-pill"><span class="elapsed-label" id="master-label">Elapsed</span><span id="master-timer">0.00s</span></span>
      </div>
    </div>

    <div class="columns" id="columns"></div>
  </div>

<script>
  const CONFIG = ${JSON.stringify(payload)};
  document.getElementById("rate-pill").textContent = CONFIG.playbackLabel;

  const columnsEl = document.getElementById("columns");
  const refs = {};

  for (const eng of CONFIG.engines) {
    const col = document.createElement("div");
    col.className = eng.accent ? "col accent" : "col";

    const multClass = eng.id === "nochrome"
      ? "fastest"
      : (eng.id === "weasyprint" ? "slower-high" : "slower-mid");

    const imgsHtml = eng.pagePngPaths
      .map((src, idx) => \`<img src="\${src}" alt="\${eng.title} page \${idx + 1}">\`)
      .join("");
    const segsHtml = Array.from({ length: eng.pages }, () => '<span class="page-seg"></span>').join("");

    col.innerHTML = \`
      <div class="col-top">
        <span class="col-title">\${eng.title}</span>
        <span class="status-badge running" id="badge-\${eng.id}">Running</span>
      </div>
      <div class="cmd-strip">\${eng.cmd}</div>
      <div class="timer-row">
        <div class="timer-group">
          <span class="timer-val" id="timer-\${eng.id}">0.00s</span>
          <span class="timer-sub" id="sub-\${eng.id}"></span>
        </div>
        <span class="mult-badge \${multClass}" id="mult-\${eng.id}">\${eng.multLabel}</span>
      </div>
      <div class="progress-track">
        <div class="progress-fill" id="bar-\${eng.id}"></div>
      </div>
      <div class="preview-well">
        <div class="wireframe" id="wire-\${eng.id}">
          <svg class="spinner-svg" id="spin-\${eng.id}" viewBox="0 0 28 28">
            <circle cx="14" cy="14" r="11" fill="none" stroke="#21262D" stroke-width="2.5"/>
            <path d="M14 3 A11 11 0 0 1 25 14" fill="none" stroke="\${eng.accent ? "#FB853B" : "#D29922"}" stroke-width="2.5" stroke-linecap="round"/>
          </svg>
          <div class="stage-label" id="stage-\${eng.id}">Starting...</div>
        </div>
        <div class="pdf-sheet" id="sheet-\${eng.id}">
          \${imgsHtml}
        </div>
        <div class="page-strip" id="strip-\${eng.id}">\${segsHtml}</div>
        <div class="pdf-meta" id="meta-\${eng.id}">Waiting for output...</div>
      </div>
    \`;
    columnsEl.appendChild(col);

    const sheetEl = col.querySelector("#sheet-" + eng.id);
    const stripEl = col.querySelector("#strip-" + eng.id);

    refs[eng.id] = {
      eng,
      badge: col.querySelector("#badge-" + eng.id),
      timer: col.querySelector("#timer-" + eng.id),
      sub: col.querySelector("#sub-" + eng.id),
      mult: col.querySelector("#mult-" + eng.id),
      bar: col.querySelector("#bar-" + eng.id),
      wire: col.querySelector("#wire-" + eng.id),
      spin: col.querySelector("#spin-" + eng.id),
      stage: col.querySelector("#stage-" + eng.id),
      sheet: sheetEl,
      imgs: Array.from(sheetEl.querySelectorAll("img")),
      segs: Array.from(stripEl.querySelectorAll(".page-seg")),
      meta: col.querySelector("#meta-" + eng.id),
    };
  }

  const elapsedPillEl = document.getElementById("elapsed-pill");
  const masterLabelEl = document.getElementById("master-label");
  const masterTimerEl = document.getElementById("master-timer");

  window.setFrameTime = function(tSimSec) {
    if (tSimSec >= CONFIG.maxSec) {
      elapsedPillEl.classList.add("locked");
      masterLabelEl.textContent = "All rendered";
      masterTimerEl.textContent = CONFIG.maxSec.toFixed(2) + "s ✓";
    } else {
      elapsedPillEl.classList.remove("locked");
      masterLabelEl.textContent = "Elapsed";
      masterTimerEl.textContent = tSimSec.toFixed(2) + "s";
    }

    for (const eng of CONFIG.engines) {
      const r = refs[eng.id];
      const done = tSimSec >= eng.durationSec;

      if (done) {
        r.badge.textContent = "✓ Done";
        r.badge.className = "status-badge done";
        r.timer.textContent = eng.finalTimer;
        r.timer.className = "timer-val done";
        r.sub.textContent = "(" + eng.subMs + ")";
        r.mult.classList.add("visible");

        r.bar.style.left = "0%";
        r.bar.style.width = "100%";
        r.bar.style.background = eng.accent ? "#FB853B" : "#3FB950";

        r.wire.style.display = "none";
        r.sheet.style.display = "flex";

        const elapsedAfterDone = tSimSec - eng.durationSec;
        const rawIdx = Math.floor((elapsedAfterDone + 1e-6) / CONFIG.flipStepSec);
        const pageIdx = Math.min(eng.pages - 1, Math.max(0, rawIdx));
        const pageNum = pageIdx + 1;
        const flipComplete = rawIdx >= eng.pages - 1;

        for (let i = 0; i < r.imgs.length; i++) {
          if (i === pageIdx) {
            r.imgs[i].classList.add("active");
          } else {
            r.imgs[i].classList.remove("active");
          }
        }

        const segClass = eng.accent ? "page-seg lit-accent" : "page-seg lit-green";
        for (let i = 0; i < r.segs.length; i++) {
          r.segs[i].className = i <= pageIdx ? segClass : "page-seg";
        }

        if (flipComplete) {
          r.meta.innerHTML =
            '<span class="page-complete">All ' + eng.pages + "/" + eng.pages + " pages complete ✓</span> · " + eng.kb + " KB PDF";
        } else {
          const counterCls = eng.accent ? "page-counter-accent" : "page-counter-green";
          const padNum = String(pageNum).padStart(2, "0");
          r.meta.innerHTML =
            '<span class="' + counterCls + '">Page ' + padNum + " / " + eng.pages + "</span> · " + eng.kb + " KB PDF";
        }
      } else {
        r.badge.textContent = "Running";
        r.badge.className = "status-badge running";
        r.timer.textContent = tSimSec.toFixed(2) + "s";
        r.timer.className = "timer-val";
        r.sub.textContent = "";
        r.mult.classList.remove("visible");

        const pct = Math.min(98, Math.max(2, (tSimSec / eng.durationSec) * 100));
        r.bar.style.left = "0%";
        r.bar.style.width = pct.toFixed(1) + "%";
        r.bar.style.background = eng.accent ? "#FB853B" : "#D29922";

        r.wire.style.display = "flex";
        r.sheet.style.display = "none";
        const angle = (tSimSec * 360) % 360;
        r.spin.style.transform = "rotate(" + angle.toFixed(1) + "deg)";

        for (let i = 0; i < r.segs.length; i++) {
          r.segs[i].className = "page-seg";
        }

        const ratio = tSimSec / eng.durationSec;
        let stageText = eng.stages[0][1];
        for (const [threshold, text] of eng.stages) {
          if (ratio >= threshold) stageText = text;
        }
        r.stage.textContent = stageText;
        r.meta.textContent = "Cold start in progress...";
      }
    }
  };
</script>
</body>
</html>`;
}

async function renderFramesAndGif(metrics) {
  assertToolExists("ffmpeg");
  fs.rmSync(FRAMES_DIR, { recursive: true, force: true });
  fs.mkdirSync(FRAMES_DIR, { recursive: true });
  fs.mkdirSync(path.dirname(OUT_GIF), { recursive: true });

  const stageHtml = buildStageHtml(metrics);
  const stagePath = path.join(TMP_DIR, "stage.html");
  fs.writeFileSync(stagePath, stageHtml);

  const { mod } = resolvePlaywright();
  const browser = await mod.chromium.launch({
    headless: true,
    args: ["--disable-gpu", "--force-color-profile=srgb"],
  });

  const maxSec = metrics.maxMs / 1000;
  const flipTotalSec = (metrics.expectedPages - 1) * metrics.flipStepSec;
  const totalActiveSec = maxSec + flipTotalSec;
  const dtSim = metrics.speedFactor / FPS;
  const simTimes = [];
  for (let t = 0; t < totalActiveSec; t += dtSim) {
    simTimes.push(Number(t.toFixed(4)));
  }
  if (simTimes.length === 0 || totalActiveSec - simTimes[simTimes.length - 1] > 1e-6) {
    simTimes.push(Number(totalActiveSec.toFixed(4)));
  }
  const holdFrames = Math.round(HOLD_SECONDS * FPS);

  console.log(
    `Rendering ${simTimes.length} active frames + ${holdFrames} hold frames at ${FPS} fps (${metrics.playbackLabel}, total ${(
      (simTimes.length + holdFrames) / FPS
    ).toFixed(2)}s)...`
  );

  try {
    const page = await browser.newPage({
      viewport: { width: WIDTH, height: HEIGHT },
      deviceScaleFactor: 1,
    });
    await page.goto(pathToFileURL(stagePath).toString(), { waitUntil: "load" });
    await page.evaluate(() =>
      Promise.all([
        document.fonts.ready,
        ...Array.from(document.images).map((img) => img.decode().catch(() => {})),
      ])
    );

    let frameIdx = 0;
    for (const t of simTimes) {
      await page.evaluate((ts) => window.setFrameTime(ts), t);
      const outPath = path.join(FRAMES_DIR, `frame_${String(frameIdx).padStart(4, "0")}.png`);
      await page.screenshot({ path: outPath });
      frameIdx++;
    }

    const finalCompletedFrame = path.join(
      FRAMES_DIR,
      `frame_${String(frameIdx - 1).padStart(4, "0")}.png`
    );
    for (let h = 0; h < holdFrames; h++) {
      const holdPath = path.join(FRAMES_DIR, `frame_${String(frameIdx).padStart(4, "0")}.png`);
      fs.copyFileSync(finalCompletedFrame, holdPath);
      frameIdx++;
    }
  } finally {
    await browser.close();
  }

  let gifBytes = Infinity;
  for (const colors of [224, 160, 128, 96]) {
    encodeGif(colors);
    gifBytes = fs.statSync(OUT_GIF).size;
    console.log(`Encoded GIF with max_colors=${colors}: ${gifBytes} bytes (${(gifBytes / 1024).toFixed(1)} KB)`);
    if (gifBytes <= MAX_GIF_BYTES) break;
  }
  if (gifBytes > MAX_GIF_BYTES) {
    throw new Error(`GIF size ${gifBytes} exceeds budget ${MAX_GIF_BYTES} bytes`);
  }

  extractQaFrames(metrics, totalActiveSec);
}

function encodeGif(maxColors) {
  const palettePath = path.join(TMP_DIR, "palette.png");
  const framePattern = path.join(FRAMES_DIR, "frame_%04d.png");

  execFileSync(
    "ffmpeg",
    [
      "-y",
      "-framerate",
      String(FPS),
      "-i",
      framePattern,
      "-vf",
      `palettegen=max_colors=${maxColors}:stats_mode=diff`,
      palettePath,
    ],
    { stdio: "pipe" }
  );

  execFileSync(
    "ffmpeg",
    [
      "-y",
      "-framerate",
      String(FPS),
      "-i",
      framePattern,
      "-i",
      palettePath,
      "-lavfi",
      "paletteuse=dither=sierra2_4a:diff_mode=rectangle",
      "-loop",
      "0",
      OUT_GIF,
    ],
    { stdio: "pipe" }
  );
}

function extractQaFrames(metrics, totalActiveSec) {
  fs.rmSync(VERIFY_DIR, { recursive: true, force: true });
  fs.mkdirSync(VERIFY_DIR, { recursive: true });

  const ncSec = metrics.engines.nochrome.p50Ms / 1000;
  const pwSec = metrics.engines.playwright.p50Ms / 1000;
  const wpSec = metrics.engines.weasyprint.p50Ms / 1000;
  const flipTotalSec = (metrics.expectedPages - 1) * metrics.flipStepSec;

  const points = [
    { name: "01_start.png", t: 0.0 },
    { name: "02_nochrome_done_flip_early.png", t: ncSec + 0.20 },
    {
      name: "03_nochrome_flip_mid_others_running.png",
      t: Math.max(ncSec + 0.35, Math.min(pwSec - 0.08, (ncSec + pwSec) / 2)),
    },
    { name: "04_playwright_done_flip_early.png", t: pwSec + 0.25 },
    {
      name: "05_nochrome_late_pw_flipping_wp_running.png",
      t: Math.max(pwSec + 0.45, wpSec - 0.15),
    },
    {
      name: "06_weasyprint_done_nc_complete.png",
      t: Math.max(wpSec + 0.25, ncSec + flipTotalSec + 0.05),
    },
    { name: "07_weasyprint_flip_late.png", t: wpSec + flipTotalSec * 0.72 },
    { name: "08_final_hold.png", t: totalActiveSec + 0.60 },
  ];

  for (const pt of points) {
    const outPng = path.join(VERIFY_DIR, pt.name);
    execFileSync(
      "ffmpeg",
      ["-y", "-ss", pt.t.toFixed(3), "-i", OUT_GIF, "-frames:v", "1", outPng],
      { stdio: "pipe" }
    );
  }
  console.log(`Extracted ${points.length} verification frames into ${VERIFY_DIR}`);
}

async function main() {
  const skipBench = process.argv.includes("--skip-bench");
  let metrics;
  if (skipBench) {
    if (!fs.existsSync(METRICS_PATH)) {
      throw new Error(`--skip-bench requested, but ${METRICS_PATH} does not exist`);
    }
    metrics = JSON.parse(fs.readFileSync(METRICS_PATH, "utf8"));
  } else {
    metrics = runBenchmarks();
  }
  await renderFramesAndGif(metrics);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
