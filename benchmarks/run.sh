#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK_DIR="${ROOT_DIR}/target/bench-workloads"
OUT_DIR="${ROOT_DIR}/target/bench-out"
FONT_DIR="${ROOT_DIR}/target/bench-fonts"
SKIP_DOCKER_BUILD="${NOCHROME_BENCH_SKIP_DOCKER_BUILD:-0}"

mkdir -p "${WORK_DIR}/fonts" "${OUT_DIR}"

echo "[1/6] Fetching pinned SIL OFL 1.1 benchmark fonts..."
"${ROOT_DIR}/benchmarks/fetch-fonts.sh" "${FONT_DIR}"
cp "${FONT_DIR}/Pretendard-Regular.ttf" \
   "${FONT_DIR}/Pretendard-Bold.ttf" \
   "${FONT_DIR}/JetBrainsMono-Regular.ttf" \
   "${FONT_DIR}/JetBrainsMono-Bold.ttf" \
   "${WORK_DIR}/fonts/"
cp "${ROOT_DIR}/benchmarks/workloads/"*.html "${WORK_DIR}/"

echo "[2/6] Building nochrome [profile.tiny] and release warm_bench example..."
cargo build --profile tiny -p nochrome-cli --bin nochrome --manifest-path "${ROOT_DIR}/Cargo.toml"
cargo build --release -p nochrome-cli --example warm_bench --manifest-path "${ROOT_DIR}/Cargo.toml"

NOCHROME_BIN="${ROOT_DIR}/target/tiny/nochrome"
WARM_BENCH_BIN="${ROOT_DIR}/target/release/examples/warm_bench"

echo "[3/6] Measuring binary & Docker image sizes..."
if [ "${SKIP_DOCKER_BUILD}" != "1" ] && command -v docker >/dev/null 2>&1; then
    if ! docker image inspect nochrome:slim >/dev/null 2>&1; then
        docker build -f "${ROOT_DIR}/docker/Dockerfile.slim" -t nochrome:slim "${ROOT_DIR}" >/dev/null
    fi
    if ! docker image inspect nochrome:kr >/dev/null 2>&1; then
        docker build -f "${ROOT_DIR}/docker/Dockerfile.kr" -t nochrome:kr "${ROOT_DIR}" >/dev/null
    fi
    docker build -f "${ROOT_DIR}/benchmarks/docker/nochrome-mem/Dockerfile" -t nochrome-bench-mem:local "${ROOT_DIR}/benchmarks/docker/nochrome-mem" >/dev/null
fi

echo "[4/6] Running benchmarks (1p, 5p, 20p) & aggregating results..."
python3 - "${ROOT_DIR}" "${WORK_DIR}" "${OUT_DIR}" "${WORK_DIR}/fonts" "${NOCHROME_BIN}" "${WARM_BENCH_BIN}" <<'PY'
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

root_dir, work_dir, out_dir, font_dir, nochrome_bin, warm_bench_bin = sys.argv[1:7]

workloads = [
    ("1p", "01-invoice-1p.html", 1, 1),
    ("5p", "02-korean-report-5p.html", 5, 5),
    ("20p", "03-ledger-table-20p.html", 18, 22),
]

def percentile(vals, pct):
    s = sorted(vals)
    if len(s) == 1:
        return s[0]
    rank = math.ceil((pct / 100.0) * len(s))
    return s[min(max(rank - 1, 0), len(s) - 1)]

def summarize(vals):
    s = sorted(vals)
    return {
        "runs": len(s),
        "min_ms": round(s[0], 3),
        "p50_ms": round(percentile(s, 50), 3),
        "p95_ms": round(percentile(s, 95), 3),
        "max_ms": round(s[-1], 3),
        "mean_ms": round(statistics.mean(s), 3),
    }

def pdf_page_count(pdf_path):
    if not shutil.which("pdfinfo"):
        return None
    out = subprocess.check_output(["pdfinfo", pdf_path], text=True)
    for line in out.splitlines():
        if line.startswith("Pages:"):
            return int(line.split()[1])
    return None

def measure_process_rss_bytes(cmd):
    system = platform.system()
    if system == "Darwin":
        proc = subprocess.run(["/usr/bin/time", "-l", *cmd], capture_output=True, text=True, check=True)
        for line in proc.stderr.splitlines():
            if "maximum resident set size" in line:
                return int(line.strip().split()[0])
    elif system == "Linux" and shutil.which("time"):
        proc = subprocess.run(["/usr/bin/time", "-v", *cmd], capture_output=True, text=True, check=True)
        for line in proc.stderr.splitlines():
            if "Maximum resident set size" in line:
                return int(line.split(":")[-1].strip()) * 1024
    return None

def measure_nochrome_cold(html_path, out_pdf, warmup=2, runs=10):
    cmd = [
        nochrome_bin,
        html_path,
        "-o", out_pdf,
        "--no-system-fonts",
        "--font-dir", font_dir,
    ]
    for _ in range(warmup):
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    samples = []
    for _ in range(runs):
        t0 = time.perf_counter()
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        samples.append((time.perf_counter() - t0) * 1000.0)
    rss_bytes = measure_process_rss_bytes(cmd)
    pages = pdf_page_count(out_pdf)
    res = summarize(samples)
    res["warmup"] = warmup
    res["rss_mb"] = round(rss_bytes / (1024 * 1024), 2) if rss_bytes else None
    res["page_count"] = pages
    res["pdf_bytes"] = os.path.getsize(out_pdf)
    return res

def measure_nochrome_warm(html_path, out_pdf, warmup=5, runs=50):
    out = subprocess.check_output(
        [
            warm_bench_bin,
            "--font-dir", font_dir,
            "--warmup", str(warmup),
            "--runs", str(runs),
            "--out-pdf", out_pdf,
            html_path,
        ],
        text=True,
    )
    data = json.loads(out.strip().splitlines()[-1])
    pages = pdf_page_count(out_pdf)
    return {
        "warmup": data["warmup"],
        "runs": data["runs"],
        "min_ms": round(data["min_ms"], 3),
        "p50_ms": round(data["p50_ms"], 3),
        "p95_ms": round(data["p95_ms"], 3),
        "max_ms": round(data["max_ms"], 3),
        "mean_ms": round(data["mean_ms"], 3),
        "init_ms": round(data["init_ms"], 3),
        "page_count": pages if pages is not None else data["page_count"],
        "pdf_bytes": data["pdf_bytes"],
    }

def measure_cgroup_peak_mb(html_file, out_pdf_name):
    if not shutil.which("docker"):
        return None
    check = subprocess.run(["docker", "image", "inspect", "nochrome-bench-mem:local"], capture_output=True)
    if check.returncode != 0:
        return None
    cmd = [
        "docker", "run", "--rm", "--network=none",
        "-v", f"{work_dir}:/work:ro",
        "-v", f"{out_dir}:/out",
        "nochrome-bench-mem:local",
        f"/nochrome /work/{html_file} -o /out/{out_pdf_name} && cat /sys/fs/cgroup/memory.peak",
    ]
    out = subprocess.check_output(cmd, text=True).strip()
    peak_bytes = int(out.splitlines()[-1].strip())
    return round(peak_bytes / (1024 * 1024), 2)

# Binary & Docker image sizes
raw_bin_bytes = os.path.getsize(nochrome_bin)
gz_path = os.path.join(out_dir, "nochrome.tar.gz")
subprocess.run(["tar", "-czf", gz_path, "-C", os.path.dirname(nochrome_bin), os.path.basename(nochrome_bin)], check=True)
gz_bin_bytes = os.path.getsize(gz_path)

docker_sizes = {}
if shutil.which("docker"):
    for tag in ["nochrome:slim", "nochrome:kr"]:
        insp = subprocess.run(["docker", "image", "inspect", tag, "--format", "{{.Size}}"], capture_output=True, text=True)
        if insp.returncode == 0:
            unpacked_or_content = int(insp.stdout.strip())
            tar_gz = os.path.join(out_dir, tag.replace(":", "-") + ".tar.gz")
            p1 = subprocess.Popen(["docker", "save", tag], stdout=subprocess.PIPE)
            with open(tar_gz, "wb") as f_out:
                subprocess.run(["gzip", "-c"], stdin=p1.stdout, stdout=f_out, check=True)
            p1.wait()
            ls_out = subprocess.check_output(["docker", "image", "ls", tag, "--format", "{{.Size}}"], text=True).strip()
            docker_sizes[tag] = {
                "docker_size_bytes": unpacked_or_content,
                "docker_size_mb": round(unpacked_or_content / 1_000_000, 2),
                "docker_ls_human": ls_out,
                "oci_tar_gz_bytes": os.path.getsize(tar_gz),
                "oci_tar_gz_mb": round(os.path.getsize(tar_gz) / 1_000_000, 2),
            }

pw_script = os.path.join(root_dir, "benchmarks", "bench-playwright.mjs")
has_node = shutil.which("node") is not None
has_weasy = shutil.which("weasyprint") is not None

results = {
    "environment": {
        "os": platform.platform(),
        "machine": platform.machine(),
        "cpu_count": os.cpu_count(),
        "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "node": subprocess.check_output(["node", "--version"], text=True).strip() if has_node else None,
        "docker": subprocess.check_output(["docker", "--version"], text=True).strip() if shutil.which("docker") else None,
    },
    "artifacts": {
        "nochrome_tiny_binary_bytes": raw_bin_bytes,
        "nochrome_tiny_binary_mb": round(raw_bin_bytes / (1024 * 1024), 2),
        "nochrome_tiny_tar_gz_bytes": gz_bin_bytes,
        "nochrome_tiny_tar_gz_mb": round(gz_bin_bytes / (1024 * 1024), 2),
        "docker": docker_sizes,
    },
    "workloads": {},
    "weasyprint_status": "available" if has_weasy else "skipped_not_installed_on_host",
}

for tier, filename, min_p, max_p in workloads:
    html_path = os.path.join(work_dir, filename)
    nc_cold_pdf = os.path.join(out_dir, f"nochrome-cold-{tier}.pdf")
    nc_warm_pdf = os.path.join(out_dir, f"nochrome-warm-{tier}.pdf")
    pw_cold_pdf = os.path.join(out_dir, f"playwright-cold-{tier}.pdf")
    pw_warm_pdf = os.path.join(out_dir, f"playwright-warm-{tier}.pdf")

    nc_cold = measure_nochrome_cold(html_path, nc_cold_pdf)
    nc_warm = measure_nochrome_warm(html_path, nc_warm_pdf)
    nc_cgroup_mb = measure_cgroup_peak_mb(filename, f"nochrome-cgroup-{tier}.pdf")

    for label, pc in [("nochrome cold", nc_cold["page_count"]), ("nochrome warm", nc_warm["page_count"])]:
        if pc is not None and not (min_p <= pc <= max_p):
            raise RuntimeError(f"INVALID page count for {tier} {label}: got {pc}, expected {min_p}..={max_p}")

    tier_res = {
        "nochrome": {
            "cold": nc_cold,
            "warm": nc_warm,
            "cgroup_memory_peak_mb": nc_cgroup_mb,
            "valid": True,
        }
    }

    if has_node:
        pw_cold_raw = subprocess.check_output(
            ["node", pw_script, "--mode", "cold", "--warmup", "2", "--runs", "5", "--out-pdf", pw_cold_pdf, html_path],
            text=True,
        )
        pw_cold = json.loads(pw_cold_raw.strip().splitlines()[-1])
        pw_warm_raw = subprocess.check_output(
            ["node", pw_script, "--mode", "warm", "--warmup", "5", "--runs", "30", "--out-pdf", pw_warm_pdf, html_path],
            text=True,
        )
        pw_warm = json.loads(pw_warm_raw.strip().splitlines()[-1])
        for label, pc in [("playwright cold", pw_cold["page_count"]), ("playwright warm", pw_warm["page_count"])]:
            if pc is not None and not (min_p <= pc <= max_p):
                raise RuntimeError(f"INVALID page count for {tier} {label}: got {pc}, expected {min_p}..={max_p}")
        tier_res["playwright"] = {
            "cold": pw_cold,
            "warm": pw_warm,
            "valid": True,
        }

    if has_weasy:
        wp_pdf = os.path.join(out_dir, f"weasyprint-{tier}.pdf")
        wp_cmd = ["weasyprint", html_path, wp_pdf]
        for _ in range(2):
            subprocess.run(wp_cmd, check=True)
        wp_samples = []
        for _ in range(5):
            t0 = time.perf_counter()
            subprocess.run(wp_cmd, check=True)
            wp_samples.append((time.perf_counter() - t0) * 1000.0)
        wp_cold = summarize(wp_samples)
        wp_cold["rss_mb"] = round((measure_process_rss_bytes(wp_cmd) or 0) / (1024 * 1024), 2)
        wp_cold["page_count"] = pdf_page_count(wp_pdf)
        tier_res["weasyprint"] = {"cold": wp_cold}

    results["workloads"][tier] = tier_res

json_out = os.path.join(out_dir, "results.json")
with open(json_out, "w", encoding="utf-8") as f:
    json.dump(results, f, indent=2)

md_lines = [
    "# nochrome Benchmark Results",
    "",
    f"- **Host**: `{results['environment']['os']}` (`{results['environment']['machine']}`, `{results['environment']['cpu_count']}` cores)",
    f"- **Compiler**: `{results['environment']['rustc']}`",
    f"- **Node**: `{results['environment']['node']}`",
    f"- **Host `nochrome` `[profile.tiny]` binary**: `{results['artifacts']['nochrome_tiny_binary_mb']} MiB` (`{results['artifacts']['nochrome_tiny_binary_bytes']} B`), `.tar.gz`: `{results['artifacts']['nochrome_tiny_tar_gz_mb']} MiB`",
]
for tag, info in docker_sizes.items():
    md_lines.append(f"- **Docker `{tag}`**: `{info['docker_ls_human']}` (`{info['docker_size_bytes']} B`), OCI `.tar.gz`: `{info['oci_tar_gz_mb']} MB` (`{info['oci_tar_gz_bytes']} B`)")
md_lines.extend([
    "",
    "| Workload | Pages | `nochrome` Cold p50 / p95 (ms) | `nochrome` Warm p50 / p95 (ms) | Playwright Cold p50 / p95 (ms) | Playwright Warm p50 / p95 (ms) | `nochrome` RSS / cgroup peak (MB) |",
    "|---|---:|---:|---:|---:|---:|---:|",
])
for tier in ["1p", "5p", "20p"]:
    w = results["workloads"][tier]
    nc = w["nochrome"]
    pw = w.get("playwright")
    pw_cold_str = f"{pw['cold']['p50_ms']:.2f} / {pw['cold']['p95_ms']:.2f}" if pw else "N/A"
    pw_warm_str = f"{pw['warm']['p50_ms']:.2f} / {pw['warm']['p95_ms']:.2f}" if pw else "N/A"
    rss_str = f"{nc['cold']['rss_mb']} / {nc['cgroup_memory_peak_mb']}"
    md_lines.append(
        f"| `{tier}` | {nc['warm']['page_count']} | {nc['cold']['p50_ms']:.2f} / {nc['cold']['p95_ms']:.2f} | {nc['warm']['p50_ms']:.2f} / {nc['warm']['p95_ms']:.2f} | {pw_cold_str} | {pw_warm_str} | {rss_str} |"
    )

md_lines.append("")
md_lines.append(f"- **WeasyPrint status**: `{results['weasyprint_status']}` (optional Docker baseline at `benchmarks/docker/weasyprint/Dockerfile`)")

md_text = "\n".join(md_lines) + "\n"
with open(os.path.join(out_dir, "results.md"), "w", encoding="utf-8") as f:
    f.write(md_text)

print(md_text)
PY
