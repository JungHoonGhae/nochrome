import fs from "node:fs";
import path from "node:path";
import { execSync } from "node:child_process";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);

async function loadPlaywright() {
  if (process.env.PLAYWRIGHT_MODULE && fs.existsSync(process.env.PLAYWRIGHT_MODULE)) {
    const resolved = path.resolve(process.env.PLAYWRIGHT_MODULE);
    return { pw: require(resolved), version: readPackageVersion(resolved) };
  }

  try {
    const pw = await import("playwright");
    let version = "unknown";
    try {
      const pkgPath = require.resolve("playwright/package.json");
      version = JSON.parse(fs.readFileSync(pkgPath, "utf8")).version ?? "unknown";
    } catch {}
    return { pw, version };
  } catch {
    const candidates = [
      path.resolve(path.dirname(process.execPath), "../lib/node_modules/playwright/index.js"),
      path.resolve(path.dirname(process.execPath), "../node_modules/playwright/index.js"),
      path.resolve(
        path.dirname(process.execPath),
        "../lib/node_modules/@playwright/test/node_modules/playwright-core/index.js"
      ),
    ];

    try {
      const globalRoot = execSync("npm root -g", { encoding: "utf8" }).trim();
      candidates.push(
        path.join(globalRoot, "playwright/index.js"),
        path.join(globalRoot, "playwright-core/index.js"),
        path.join(globalRoot, "@playwright/test/node_modules/playwright-core/index.js")
      );
    } catch {}

    for (const candidate of candidates) {
      if (fs.existsSync(candidate)) {
        return { pw: require(candidate), version: readPackageVersion(candidate) };
      }
    }

    throw new Error(
      "Playwright package not found. Set PLAYWRIGHT_MODULE or install playwright globally."
    );
  }
}

function readPackageVersion(entryPath) {
  let dir = path.dirname(entryPath);
  for (let i = 0; i < 4; i++) {
    const pkgFile = path.join(dir, "package.json");
    if (fs.existsSync(pkgFile)) {
      try {
        const pkg = JSON.parse(fs.readFileSync(pkgFile, "utf8"));
        if (pkg.version) return pkg.version;
      } catch {}
    }
    dir = path.dirname(dir);
  }
  return "unknown";
}

function parseCliArgs(argv) {
  if (argv[0] === "--batch") {
    if (!argv[1]) {
      throw new Error("Missing path after --batch");
    }
    const jobs = JSON.parse(fs.readFileSync(path.resolve(argv[1]), "utf8"));
    if (!Array.isArray(jobs)) {
      throw new Error("Batch manifest must be a JSON array");
    }
    return jobs;
  }

  if (argv.length >= 2) {
    return [
      {
        fixture_id: path.basename(path.dirname(path.resolve(argv[0]))),
        html_path: argv[0],
        pdf_path: argv[1],
      },
    ];
  }

  throw new Error(
    "Usage: node generate-baselines.mjs [--batch <jobs.json> | <input.html> <output.pdf>]"
  );
}

const jobs = parseCliArgs(process.argv.slice(2));
const { pw, version: playwrightVersion } = await loadPlaywright();
const { chromium } = pw;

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
  const chromiumVersion = browser.version();
  const results = [];

  for (const job of jobs) {
    const htmlPath = path.resolve(job.html_path);
    const pdfPath = path.resolve(job.pdf_path);
    fs.mkdirSync(path.dirname(pdfPath), { recursive: true });

    const page = await browser.newPage();
    try {
      await page.emulateMedia({ media: "print" });
      await page.goto(pathToFileURL(htmlPath).href, { waitUntil: "load" });
      const fontStates = await page.evaluate(async () => {
        await document.fonts.ready;
        return Array.from(document.fonts).map((f) => ({
          family: f.family.replace(/^["']|["']$/g, ""),
          weight: String(f.weight),
          style: String(f.style),
          status: f.status,
        }));
      });

      const failedFonts = fontStates.filter((f) => f.status === "error");
      if (failedFonts.length > 0) {
        throw new Error(
          `Failed to load @font-face font(s) in ${htmlPath}: ${JSON.stringify(failedFonts)}`
        );
      }

      const t0 = performance.now();
      await page.pdf({
        path: pdfPath,
        printBackground: true,
        preferCSSPageSize: true,
        scale: 1.0,
        margin: { top: "0", right: "0", bottom: "0", left: "0" },
      });
      const renderMs = performance.now() - t0;

      results.push({
        fixture_id: job.fixture_id,
        html_path: htmlPath,
        pdf_path: pdfPath,
        pdf_bytes: fs.statSync(pdfPath).size,
        render_ms: Number(renderMs.toFixed(2)),
        loaded_fonts: fontStates,
      });
    } finally {
      await page.close();
    }
  }

  const output = {
    engine: {
      tool: `playwright-${playwrightVersion}`,
      chromium_version: chromiumVersion,
      host_os: `${process.platform}-${process.arch}`,
    },
    results,
  };
  process.stdout.write(`${JSON.stringify(output, null, 2)}\n`);
} finally {
  await browser.close();
}
