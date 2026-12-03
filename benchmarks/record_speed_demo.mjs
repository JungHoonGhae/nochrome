import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, "..");

const TMP_DIR = "/tmp/nochrome-speed-demo";
const FRAMES_DIR = path.join(TMP_DIR, "frames");
const QA_DIR = path.join(TMP_DIR, "qa");
const METRICS_PATH = path.join(TMP_DIR, "metrics.json");

const HTML_PATH = path.join(ROOT_DIR, "benchmarks", "demo-report.html");
const NOCHROME_BIN = path.join(ROOT_DIR, "target", "tiny", "nochrome");
const PW_BENCH_SCRIPT = path.join(ROOT_DIR, "benchmarks", "bench-playwright.mjs");
const WEASYPRINT_DOCKERFILE_DIR = path.join(ROOT_DIR, "benchmarks", "docker", "weasyprint");
const WEASYPRINT_IMAGE = "nochrome-bench-weasyprint:local";
const OUT_GIF = path.join(ROOT_DIR, "assets", "speed-comparison.gif");

const WIDTH = 1000;
const HEIGHT = 540;
const FPS = 20;
const HOLD_SECONDS = 2.2;
const EXPECTED_PAGES = 5;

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

function rasterizePage1(pdfPath, prefix) {
  execFileSync("pdftoppm", ["-png", "-r", "150", "-f", "1", "-l", "1", pdfPath, prefix], {
    stdio: "pipe",
  });
  const candidates = [`${prefix}-1.png`, `${prefix}-01.png`, `${prefix}-001.png`];
  for (const p of candidates) {
    if (fs.existsSync(p)) return p;
  }
  throw new Error(`Could not find rasterized page 1 PNG with prefix ${prefix}`);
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
  fs.mkdirSync(QA_DIR, { recursive: true });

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
    const pngPath = rasterizePage1(item.pdf, path.join(TMP_DIR, `page1-${item.key}`));
    engines[item.key] = {
      p50Ms: item.timing.p50Ms,
      samplesMs: item.timing.samplesMs,
      pages,
      pdfBytes,
      pdfPath: item.pdf,
      page1PngPath: pngPath,
    };
  }

  const maxMs = Math.max(engines.nochrome.p50Ms, engines.playwright.p50Ms, engines.weasyprint.p50Ms);
  const speedFactor = maxMs <= 5000 ? 1 : Math.ceil(maxMs / 4500);
  const playbackLabel = speedFactor === 1 ? "1x real-time" : `${speedFactor}x speed`;

  const metrics = {
    generatedAt: new Date().toISOString(),
    htmlPath: path.relative(ROOT_DIR, HTML_PATH),
    expectedPages: EXPECTED_PAGES,
    maxMs,
    speedFactor,
    playbackLabel,
    fps: FPS,
    holdSeconds: HOLD_SECONDS,
    engines,
  };

  fs.writeFileSync(METRICS_PATH, JSON.stringify(metrics, null, 2));
  console.log(`Saved metrics to ${METRICS_PATH}`);
  return metrics;
}

function formatTimerDisplay(ms) {
  if (ms < 100) {
    return `${(ms / 1000).toFixed(3)}s`;
  }
  return `${(ms / 1000).toFixed(2)}s`;
}

function buildStageHtml(metrics) {
  const nc = metrics.engines.nochrome;
  const pw = metrics.engines.playwright;
  const wp = metrics.engines.weasyprint;

  const ncDataUri = `data:image/png;base64,${fs.readFileSync(nc.page1PngPath).toString("base64")}`;
  const pwDataUri = `data:image/png;base64,${fs.readFileSync(pw.page1PngPath).toString("base64")}`;
  const wpDataUri = `data:image/png;base64,${fs.readFileSync(wp.page1PngPath).toString("base64")}`;

  const pwMult = Math.round(pw.p50Ms / nc.p50Ms);
  const wpMult = Math.round(wp.p50Ms / nc.p50Ms);

  const payload = {
    maxSec: metrics.maxMs / 1000,
    playbackLabel: metrics.playbackLabel,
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
        kb: Math.round(nc.pdfBytes / 1024),
        imgSrc: ncDataUri,
        stages: [
          [0, "Rendering PDF..."],
        ],
      },
      {
        id: "playwright",
        title: "Playwright (Chromium)",
        cmd: "$ node bench-playwright.mjs demo-report.html",
        durationSec: pw.p50Ms / 1000,
        finalTimer: formatTimerDisplay(pw.p50Ms),
        subMs: `${Math.round(pw.p50Ms)} ms`,
        multLabel: `${pwMult}x slower`,
        accent: false,
        pages: pw.pages,
        kb: Math.round(pw.pdfBytes / 1024),
        imgSrc: pwDataUri,
        stages: [
          [0, "Launching Chromium..."],
          [0.62, "Printing 5 pages..."],
        ],
      },
      {
        id: "weasyprint",
        title: "WeasyPrint",
        cmd: "$ docker run weasyprint demo-report.html",
        durationSec: wp.p50Ms / 1000,
        finalTimer: formatTimerDisplay(wp.p50Ms),
        subMs: `${Math.round(wp.p50Ms)} ms`,
        multLabel: `${wpMult}x slower`,
        accent: false,
        pages: wp.pages,
        kb: Math.round(wp.pdfBytes / 1024),
        imgSrc: wpDataUri,
        stages: [
          [0, "Starting Docker + Python..."],
          [0.32, "Laying out 5 pages..."],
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
    gap: 12px;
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
    padding: 4px 11px;
    min-width: 132px;
    text-align: center;
  }
  .elapsed-label {
    color: #8B949E;
    font-weight: 500;
    margin-right: 4px;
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
    padding: 12px 12px 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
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
    height: 24px;
    flex-shrink: 0;
  }
  .col-title {
    font-size: 14px;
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
    padding: 5px 8px;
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
    height: 30px;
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
    color: #B1BAC4;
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
    padding: 8px;
    gap: 5px;
  }
  .wireframe {
    width: 178px;
    height: 252px;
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
    width: 28px;
    height: 28px;
  }
  .stage-label {
    font-size: 11.5px;
    font-weight: 600;
    color: #8B949E;
    text-align: center;
  }
  .pdf-sheet {
    width: 178px;
    height: 252px;
    background: #FFFFFF;
    border-radius: 3px;
    border: 1px solid #30363D;
    overflow: hidden;
    display: none;
    align-items: center;
    justify-content: center;
  }
  .pdf-sheet img {
    width: 178px;
    height: 252px;
    display: block;
    object-fit: contain;
  }
  .pdf-meta {
    font-family: "SFMono-Regular", ui-monospace, Menlo, Consolas, monospace;
    font-size: 10.5px;
    color: #8B949E;
    height: 14px;
    line-height: 14px;
  }
</style>
</head>
<body>
  <div class="stage">
    <div class="header">
      <div class="header-left">
        <div class="brand-mark"></div>
        <span class="header-title">Same 5-page HTML report → PDF</span>
        <span class="header-sub">(cold start)</span>
      </div>
      <div class="header-right">
        <span class="rate-pill" id="rate-pill"></span>
        <span class="elapsed-pill"><span class="elapsed-label">Elapsed</span><span id="master-timer">0.00s</span></span>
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
          <img src="\${eng.imgSrc}" alt="\${eng.title} page 1">
        </div>
        <div class="pdf-meta" id="meta-\${eng.id}">Waiting for output...</div>
      </div>
    \`;
    columnsEl.appendChild(col);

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
      sheet: col.querySelector("#sheet-" + eng.id),
      meta: col.querySelector("#meta-" + eng.id),
    };
  }

  const masterTimerEl = document.getElementById("master-timer");

  window.setFrameTime = function(tSimSec) {
    const clampedMaster = Math.min(tSimSec, CONFIG.maxSec);
    masterTimerEl.textContent = clampedMaster.toFixed(2) + "s";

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
        r.meta.textContent = "Page 1 of " + eng.pages + " · " + eng.kb + " KB PDF";
      } else {
        r.badge.textContent = "Running";
        r.badge.className = "status-badge running";
        r.timer.textContent = tSimSec.toFixed(2) + "s";
        r.timer.className = "timer-val";
        r.sub.textContent = "";
        r.mult.classList.remove("visible");

        const cycle = (tSimSec * 0.85) % 1;
        const leftPct = Math.round((-28 + cycle * 128) * 10) / 10;
        r.bar.style.left = leftPct + "%";
        r.bar.style.width = "28%";
        r.bar.style.background = eng.accent ? "#FB853B" : "#D29922";

        r.wire.style.display = "flex";
        r.sheet.style.display = "none";
        const angle = (tSimSec * 360) % 360;
        r.spin.style.transform = "rotate(" + angle.toFixed(1) + "deg)";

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
  fs.mkdirSync(QA_DIR, { recursive: true });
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
  const dtSim = metrics.speedFactor / FPS;
  const simTimes = [];
  for (let t = 0; t < maxSec; t += dtSim) {
    simTimes.push(t);
  }
  // Ensure an exact frame at completion if the last step wasn't right on maxSec
  if (simTimes.length === 0 || maxSec - simTimes[simTimes.length - 1] > 1e-6) {
    simTimes.push(maxSec);
  }
  // If t=0 happened to finish nochrome immediately only if duration == 0, impossible; still ensure clean start.
  const holdFrames = Math.round(HOLD_SECONDS * FPS);

  console.log(
    `Rendering ${simTimes.length} active frames + ${holdFrames} hold frames at ${FPS} fps (${metrics.playbackLabel})...`
  );

  try {
    const page = await browser.newPage({
      viewport: { width: WIDTH, height: HEIGHT },
      deviceScaleFactor: 1,
    });
    await page.setContent(stageHtml, { waitUntil: "load" });
    await page.evaluate(() => document.fonts.ready);

    let frameIdx = 0;
    for (const t of simTimes) {
      await page.evaluate((ts) => window.setFrameTime(ts), t);
      const outPath = path.join(FRAMES_DIR, `frame_${String(frameIdx).padStart(4, "0")}.png`);
      await page.screenshot({ path: outPath });
      frameIdx++;
    }

    // Hold completed frame for HOLD_SECONDS by copying the final completed frame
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

  encodeGif(192);
  let gifBytes = fs.statSync(OUT_GIF).size;
  if (gifBytes > 1_900_000) {
    console.log(`GIF size ${gifBytes} bytes > 1.9 MB; retrying with max_colors=128...`);
    encodeGif(128);
    gifBytes = fs.statSync(OUT_GIF).size;
  }
  console.log(`Generated ${OUT_GIF} (${gifBytes} bytes, ${(gifBytes / 1024).toFixed(1)} KB)`);
  extractQaFrames(metrics);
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
      `palettegen=max_colors=${maxColors}:stats_mode=full`,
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
      "paletteuse=dither=sierra2_4a",
      "-loop",
      "0",
      OUT_GIF,
    ],
    { stdio: "pipe" }
  );
}

function extractQaFrames(metrics) {
  fs.rmSync(QA_DIR, { recursive: true, force: true });
  fs.mkdirSync(QA_DIR, { recursive: true });

  const ncRealSec = (metrics.engines.nochrome.p50Ms / 1000) / metrics.speedFactor;
  const pwRealSec = (metrics.engines.playwright.p50Ms / 1000) / metrics.speedFactor;
  const wpRealSec = (metrics.engines.weasyprint.p50Ms / 1000) / metrics.speedFactor;
  const maxRealSec = (metrics.maxMs / 1000) / metrics.speedFactor;

  const pwOrMid = wpRealSec - pwRealSec >= 0.06
    ? { name: "qa_3_playwright_done.png", t: pwRealSec + 0.02 }
    : { name: "qa_3_pre_finish.png", t: Math.max(0.05, maxRealSec - 0.05) };

  const points = [
    { name: "qa_1_nochrome_done.png", t: Math.max(0.05, ncRealSec + 0.05) },
    { name: "qa_2_mid_race.png", t: Math.max(0.10, (ncRealSec + pwRealSec) / 2) },
    pwOrMid,
    { name: "qa_4_final_hold.png", t: maxRealSec + 0.5 },
  ];

  for (const pt of points) {
    const outPng = path.join(QA_DIR, pt.name);
    execFileSync(
      "ffmpeg",
      ["-y", "-ss", pt.t.toFixed(3), "-i", OUT_GIF, "-frames:v", "1", outPng],
      { stdio: "pipe" }
    );
  }
  console.log(`Extracted ${points.length} QA frames into ${QA_DIR}`);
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
