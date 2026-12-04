<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/banner-dark.svg">
  <img src="assets/banner-light.svg" alt="nochrome：无需 Chrome 的纯 Rust HTML 与 CSS 转 PDF 引擎" width="100%">
</picture>

[English](README.md) · [한국어](README.ko.md) · **简体中文**

# 将 HTML 与现代 CSS 渲染为 PDF<br>速度比无头 Chrome 快 69 倍

`nochrome` 无需无头 Chromium 或 Node.js，即可将静态 HTML5 与现代 CSS（Flexbox、CSS Grid、Tailwind 风格工具类、CSS 变量、`@page` 分页、`@font-face` Web 字体、SVG 以及位图）直接渲染为矢量 PDF。它可编译为单个 `9.91 MiB` 二进制文件与 `14.8 MB`（`linux/arm64`）或 `17.4 MB`（`linux/amd64`）的 `FROM scratch` Docker 镜像，既可作为 Rust 库嵌入，也可作为独立 CLI 运行。

[基准测试](#基准测试) · [安装](#安装) · [快速开始](#快速开始) · [Chrome 一致性](#chrome-一致性) · [技术栈](#技术栈) · [参与贡献](#参与贡献) · [许可证](#许可证)

</div>

## 基准测试

<p align="center">
  <img src="assets/speed-comparison.gif" alt="同一份 30 页 HTML 报告的 1 倍速实时冷启动 PDF 渲染速度与 30 页快速翻页并排对比：nochrome 对比 Playwright (Chromium) 对比 WeasyPrint" width="100%">
</p>

<p align="center">
  <sub><i>1 倍速实时 · 同一份 30 页英文 HTML 报告（<a href="benchmarks/demo-report.html"><code>benchmarks/demo-report.html</code></a>） · 冷启动：<code>nochrome</code> 0.12s（123 ms，333 KB PDF，1x）对比 Playwright (Chromium) 0.82s（822 ms，慢 6.7x，1,369 KB PDF）对比 WeasyPrint 2.77s（2,766 ms，慢 23x，246 KB PDF） · 可通过 <a href="benchmarks/record_speed_demo.mjs"><code>benchmarks/record_speed_demo.mjs</code></a> 复现</i></sub>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/benchmarks-dark.svg">
  <img src="assets/benchmarks-light.svg" alt="nochrome 基准测试：相比 Playwright 冷启动快 69 倍、热渲染快 23 倍；相比 WeasyPrint，5 页报告热渲染快 614 倍、内存占用低 18 倍、容器镜像小 36 倍" width="100%">
</picture>

| 场景 | `nochrome` | 对比 Playwright (Chromium) | 对比 WeasyPrint |
|---|---:|---:|---:|
| 冷启动（1 页发票） | `7.30 ms` | **快 69 倍**（`501.44 ms`） | **快 77 倍**（`559.72 ms`） |
| 热渲染（1 页发票） | `2.24 ms` | **快 23 倍**（`50.54 ms`） | **快 177 倍**（`396.00 ms`） |
| 5 页报告（热渲染） | `4.57 ms` | **快 13 倍**（`59.94 ms`） | **快 614 倍**（`2,808.31 ms`） |
| 5 页报告峰值内存（cgroup v2） | `15.93 MiB` | - | **内存低 18 倍**（`284.64 MiB`） |
| 容器镜像体积（`nochrome:slim`） | `14.8 MB` | - | **体积小 36 倍**（`538 MB`） |

<details>
<summary><b>完整基准测试明细与测试环境</b></summary>

测试在 macOS `26.5.2`（`arm64`，16 核，`rustc 1.94.1`，Node `v22.22.1`，Docker `29.9.3`）上使用 [`benchmarks/run.sh`](benchmarks/run.sh) 执行，对比对象为 `nochrome`（`[profile.tiny]` 宿主机二进制 + Linux cgroup 容器 `nochrome-bench-mem:local`）、Playwright `1.58.2`（`Chromium 145.0.7632.6` headless shell，`waitUntil: "load"` + `document.fonts.ready`）以及 Docker 中的 WeasyPrint `63.1`（[`benchmarks/docker/weasyprint/Dockerfile`](benchmarks/docker/weasyprint/Dockerfile)）。固定测试负载使用静态 `Pretendard` v1.3.9 与 `JetBrains Mono` v2.304 字体，完整测试方案见 [`benchmarks/README.md`](benchmarks/README.md)。

| 测试负载 | 页数 | `nochrome` 冷启动 p50 / p95 (ms) | `nochrome` 热渲染 p50 / p95 (ms) | Playwright 冷启动 p50 / p95 (ms) | Playwright 热渲染 p50 / p95 (ms) | WeasyPrint Docker 冷启动 / 热渲染 p50 (ms) | `nochrome` RSS / cgroup 峰值 (MiB) | WeasyPrint cgroup 峰值 (MiB) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 页发票（`1p`） | 1 | 7.30 / 7.87 | 2.24 / 2.36 | 501.44 / 516.27 | 50.54 / 53.16 | 559.72 / 396.00 | 24.92 / 16.24 | 135.00 |
| 5 页报告（`5p`） | 5 | 9.80 / 10.16 | 4.57 / 5.21 | 524.49 / 577.47 | 59.94 / 62.85 | 3,072.97 / 2,808.31 | 25.55 / 15.93 | 284.64 |
| 20 页账本（`20p`） | 19（`nochrome`）/ 20（Chromium、WeasyPrint） | 64.11 / 65.98 | 47.91 / 52.65 | 548.78 / 638.18 | 91.79 / 99.60 | 4,892.42 / 4,787.89 | 61.09 / 53.43 | 399.08 |

5 页报告说明：WeasyPrint 会输出 `WARNING: Ignored word-break: keep-all` 警告（不支持该属性值）。

| 构建产物 | 未压缩体积 | 压缩体积（`.tar.gz`） | 说明 |
|---|---:|---:|---|
| 宿主机 `[profile.tiny]` 二进制（`target/tiny/nochrome`） | 9.91 MiB (`10,388,608 B`) | 4.91 MiB (`5,144,186 B`) | LTO + `opt-level = "s"` + strip |
| Docker `nochrome:slim` | 14.8 MB (`14,836,876 B`) | 5.4 MB (`5,396,426 B`) | 基于 `scratch` 的静态 musl 二进制 + 许可证声明 |
| Docker `nochrome:kr` | 21 MB (`21,024,361 B`) | 7.81 MB (`7,810,553 B`) | 可选预置字体镜像（`Pretendard` Regular/Bold + `JetBrains Mono`） |
| Docker `weasyprint`（`benchmarks/docker/weasyprint/Dockerfile`） | 538 MB (`538,336,748 B`) | - | `python:3.12-slim` + Pango/Cairo + `fonts-noto-cjk` |

</details>

## 为什么选择 nochrome

- **无浏览器依赖的极致速度与体积。** 冷启动仅需 `7.30 ms`，热渲染单页发票仅需 `2.24 ms`，无需 Chromium 或 Node.js 运行时，即可打包为 `9.91 MiB` 单个二进制文件或 `14.8 MB`（`linux/arm64`）至 `17.4 MB`（`linux/amd64`）的 `FROM scratch` 容器镜像。
- **现代 CSS 支持与 Chrome 渲染一致性。** 支持 Flexbox、CSS Grid、Tailwind 风格工具类、CSS 变量、`@page` 页边距框、跨页重复 `<thead>`/`<tfoot>` 以及 `@font-face` UTF-8 字体子集化，经验证与 Chromium 145 的平均 MSSIM 达 `0.9865`。
- **默认离线 SSRF 沙箱。** 除非显式开启，否则默认阻止所有远程网络请求，将本地资源严格限制在 `--base-dir` 目录内，并在主动启用远程请求时拒绝私网、回环、链路本地及 CGNAT IP 地址。
- **可嵌入的 Rust 库与独立 CLI。** 可在 Rust 服务中直接链接 `nochrome-core`，也可通过独立 CLI 将 `stdin` 流式输出到 `stdout`，支持 `--json` 诊断输出与 `--strict` 警告门禁，工作区零 `unsafe` 代码。

## 安装

```sh
curl -fsSL https://raw.githubusercontent.com/JungHoonGhae/nochrome/main/install.sh | sh
```

[`install.sh`](install.sh) 会下载与你的操作系统和 CPU（macOS 或 Linux，arm64 或 x86_64）匹配的发布归档，校验其 SHA-256 校验和，并在不使用 sudo 的情况下将 `nochrome` 安装到 `~/.local/bin`；你可以在运行前先阅读它。

也可以使用 Homebrew 或 Docker：

```sh
# Homebrew：macOS（Apple Silicon、Intel）与 Linux（x86_64、arm64）
brew install JungHoonGhae/nochrome/nochrome

# Docker：适用于 linux/amd64 与 linux/arm64 的 GHCR 镜像
docker pull ghcr.io/junghoonghae/nochrome
```

**crates.io 即将提供：** crate 尚未发布，因此该命令目前会执行失败。

```sh
# crates.io：从源码构建 `nochrome` 二进制文件
cargo install nochrome --locked
```

**从源码构建：** 使用 Rust 工具链构建最新的 `main` 分支。

```sh
cargo install --git https://github.com/JungHoonGhae/nochrome nochrome
```

## 快速开始

### CLI

```sh
# 将本地 HTML 文件渲染为 report.pdf
nochrome report.html

# 指定输出路径与本地自定义字体目录，并禁用系统字体自动发现
nochrome invoice.html out/invoice.pdf --font-dir ./fonts --no-system-fonts

# 开启严格警告门禁并在 stderr 输出 JSON 诊断信息，从 stdin 流式输出到 stdout
cat invoice.html | nochrome - -o - --strict --json > invoice.pdf
```

退出码：`0` 成功，`1` 渲染或 I/O 失败，`2` CLI 参数错误 / 无效选项 / 拒绝向 TTY 输出二进制内容，`3` 触发 `--strict` 警告门禁。

### Docker（`--network=none`）

```sh
docker build -f docker/Dockerfile.slim -t nochrome:slim .

cat invoice.html | docker run --rm -i --network=none nochrome:slim - -o - --strict > invoice.pdf
```

[`docker/Dockerfile.slim`](docker/Dockerfile.slim)（`linux/arm64` 为 `14.8 MB`，`linux/amd64` 为 `17.4 MB`）在 `FROM scratch` 镜像中仅包含静态 musl 二进制文件，适合搭配 `@font-face` 或 `--font-dir` 使用。如需预置字体镜像，可使用 [`docker/Dockerfile.kr`](docker/Dockerfile.kr)（`21 MB`）。

### Rust Crate

```rust
use nochrome_core::{Margins, PageSize, RenderOptions, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = Renderer::new()?;
    let options = RenderOptions::new()
        .with_page_size(PageSize::A4)
        .with_margins(Margins::uniform_mm(12.0))
        .with_strict(true);

    let output = renderer.render_html("<h1>Hello</h1>", &options)?;
    std::fs::write("out.pdf", &output.pdf)?;
    println!(
        "Rendered {} page(s) in {:.2} ms",
        output.report.page_count, output.report.stats.total_ms
    );
    Ok(())
}
```

如需配置自定义字体目录或 `ResourcePolicy`，请使用 `Renderer::with_config(RendererConfig::new()...)`；如需将相对路径资源限制在 HTML 所在目录内，请使用 `renderer.render_file(path, &options)`。完整 API 契约请参阅 [`docs/research/cli-and-crate-api.md`](docs/research/cli-and-crate-api.md)。

## Chrome 一致性

通过 `cargo xtask verify --cross-check-poppler --format json`（`final_verify.json`）在 `150 DPI` 下与 Playwright `1.58.2`（`Chromium 145.0.7632.6`）对比验证：7 个测试用例的**平均 MSSIM 为 `0.9865`**（**4/7** 通过 `>= 0.9850` 完整门禁，**7/7** 全部通过精确页数、`MediaBox ±0.5 pt`、抗锯齿容差像素差异 `<= 1.50%`（最高 `1.13%`）以及 `0` 个 UTF-8 文本提取 `U+FFFD` 错误）。

<details>
<summary><b>逐用例一致性报告与已知上游限制</b></summary>

单页门禁标准：精确页数、`MediaBox ±0.5 pt`、`MSSIM >= 0.9850`、抗锯齿容差像素差异 `<= 1.50%`、`0` 个 `U+FFFD` 替换字符（主光栅化器为 `hayro-0.9.0`，交叉验证为 `poppler-26.03.0`，文本验证使用 `pdf-extract-0.12.1` + `pdftotext-26.03.0`）。

| 测试用例 | 页数 | 渲染 (ms) | PDF (B) | Hayro MSSIM（逐页） | Hayro AA 差异 % | Poppler MSSIM（逐页） | Poppler AA 差异 % | UTF-8 `U+FFFD` | 状态 |
|---|---:|---:|---:|---|---|---|---|---:|---|
| `01-tailwind-invoice` | 1 | 11.32 | 32,478 | `0.9937` | `0.24%` | `0.9921` | `0.16%` | 0 | `pass` |
| `02-korean-business-report` | 2 | 8.78 | 62,345 | `0.9566, 0.9780` | `1.13%, 0.54%` | `0.9570, 0.9784` | `1.07%, 0.55%` | 0 | `fail` (`SSIM`) |
| `03-multipage-table` | 3 | 16.33 | 63,996 | `0.9949, 0.9943, 0.9975` | `0.18%, 0.21%, 0.06%` | `0.9800, 0.9749, 0.9911` | `0.64%, 0.72%, 0.27%` | 0 | `pass` |
| `04-two-column-cv` | 1 | 4.36 | 30,963 | `0.9730` | `0.77%` | `0.9794` | `0.50%` | 0 | `fail` (`SSIM`) |
| `05-paged-media` | 3 | 3.60 | 27,494 | `0.9939, 0.9890, 0.9934` | `0.13%, 0.34%, 0.24%` | `0.9954, 0.9911, 0.9958` | `0.07%, 0.27%, 0.15%` | 0 | `pass` |
| `06-visual-styling-stress` | 1 | 4.10 | 70,545 | `0.9769` | `0.53%` | `0.9777` | `0.42%` | 0 | `fail` (`SSIM`) |
| `07-edge-cases-stress` | 2 | 4.31 | 26,374 | `0.9878, 0.9950` | `0.27%, 0.19%` | `0.9884, 0.9936` | `0.25%, 0.21%` | 0 | `pass` |

3 个低于 `0.9850` MSSIM 用例的已确认根因：

- **`hayro-0.9.0` 非对称字体微调（`02`、`04`、`06`）**：当字体包含 `cmap` 和 `OS/2` 表时（Chrome `golden.pdf`），`hayro` 默认开启 TrueType 字体微调（hinting），在 150 DPI 下会使字干偏移约 0.5 px；而 `krilla`/`subsetter 0.2.6` 会剥离 `cmap` 与 `OS/2`，导致 `hayro` 以未微调方式渲染候选文本。在 Poppler（`pdftoppm`）下，`04-two-column-cv` 相同坐标处的字形扫描可逐像素对齐。
- **`blitz-dom 0.3.0-beta.6` 量化行内块高度（`02`、`04`）**：`blitz-dom` 内部的 Parley 布局以 `quantize = true` 运行，会导致 `<li>` 元素偶尔出现 `1 px` 的块高度舍入偏差（见于 `04-two-column-cv` 与 `02-korean-business-report`）。
- **离线用例字体替换与阴影环差异（`06`）**：`xtask verify` 针对 `tests/fixtures/_fonts/` 以 `--no-system-fonts` 运行，因此 `<code>` 会解析为 `JetBrains Mono` 而非 Chromium 的系统字体 `Courier`，同时 `box-shadow` 的多环高斯模糊近似也存在轻微偏差。

</details>

## 技术栈

| 层级 | 组件 |
|---|---|
| DOM 与 CSS | `blitz-dom` / `blitz-html` `0.3.0-beta.6` + `stylo 0.24.0` |
| 布局 | `taffy 0.16`（Flexbox、CSS Grid、block、calc） |
| 文本与字体 | `parley 0.13` + `fontique 0.13` + `wuff 0.2.10` + `skrifa 0.42` |
| 分页 | `nochrome-paginate`（`@page`、页边距框、`break-*`、重复 `<thead>`） |
| PDF 与 SVG | `krilla 0.8.2` + `krilla-svg 0.8.1`（`usvg 0.47`）+ `image 0.25` |
| 校验 | `hayro 0.9.0` + `pdf-extract 0.12.1` + Poppler `26.03.0`（`xtask`） |

<details>
<summary><b>工作区架构（7 个 Crate）</b></summary>

| Crate | 可见性 | 职责 |
|---|---|---|
| `crates/nochrome-ir` | 内部（作为 `nochrome-core` 的依赖发布） | 纯 Rust 布局与分页中间表示（`LayoutDocument`、`PaginatedDocument`、`FontBlobRef`），零上游引擎依赖 |
| `crates/nochrome-layout` | 内部（作为 `nochrome-core` 的依赖发布） | 隔离 `blitz-dom`/`blitz-html` `0.3.0-beta.6`、`stylo 0.24.0`、`taffy 0.16`、`parley 0.13`、`fontique 0.13` 与 `wuff 0.2.10` 的适配层 |
| `crates/nochrome-paginate` | 内部（作为 `nochrome-core` 的依赖发布） | `@page` 纸张尺寸/页边距/页边距框（`@top-*`、`@bottom-*`）、`break-*`/`orphans`/`widows`、重复 `<thead>`、`<tfoot>` 以及折叠边框解析 |
| `crates/nochrome-pdf` | 内部（作为 `nochrome-core` 的依赖发布） | 隔离 `krilla 0.8.2` + `krilla-svg 0.8.1`（`usvg 0.47`）的适配层、零拷贝 `Arc` 字体共享以及 `fvar`/`avar` 可变字体实例化 |
| `crates/nochrome-core` | 公开库 | 暴露 `Renderer`、`RendererConfig`、`RenderOptions`、`ResourcePolicy`、`ResourceLoader`、`RenderOutput`、`RenderError` 的统一门面 |
| `crates/nochrome-cli` | 公开包与二进制（`nochrome`） | 支持 stdin/stdout `-` 流式传输、TTY 保护、`--json` 诊断、`--strict` 模式与 `0..=3` 退出码的 CLI 前端 |
| `xtask` | 开发工具（`publish = false`） | Chromium 基线校验（`hayro` + Poppler 交叉验证）与文本完整性检查 |

</details>

<details>
<summary><b>离线 SSRF 沙箱规则</b></summary>

- **默认离线（`ResourcePolicy::offline()`）**：除非启用 `--allow-remote` 或 `ResourcePolicy::allow_remote()` / `allow_hosts(...)`，否则阻止所有 `http://` 与 `https://` 请求。
- **规范化 `--base-dir` 目录限制**：本地 `file://` 与相对路径资源会先规范化并限制在 `base_dir`（`render_file` 下为 HTML 文件的规范化父目录）内，拦截 `..` 目录穿越、同级前缀绕过和悬空符号链接。标准输入（`-` 或未设置 `base_dir` 的 `render_html`）拒绝所有本地文件读取。
- **启用远程请求时的 SSRF 防护**：在建立连接前即拒绝回环、RFC-1918 私网、链路本地（`169.254.0.0/16`、`fe80::/10`）以及 CGNAT（`100.64.0.0/10`）IP 地址；除非显式指定 `--allow-private-ips`，否则对重定向目标执行相同校验，并强制单资源/总大小上限与超时限制。
- **安全 Lint 与最小运行时攻击面**：工作区所有 Crate 禁止 `unsafe_code`，防止向 `stdout` 误打日志造成输出污染，并移除 `libfontconfig` 动态 C 依赖（`nochrome:slim` 运行于空白 `scratch` 容器中）。

资源加载与字体发现的详细说明见 [`docs/research/font-resolution-and-subsetting.md`](docs/research/font-resolution-and-subsetting.md)。

</details>

<details>
<summary><b>v0.1 支持范围与已知限制</b></summary>

- **仅限静态 HTML + CSS 打印渲染**：不包含 JavaScript 引擎或客户端 DOM 执行；由 JS 渲染的仪表盘或前端图表库需要先预渲染为静态 HTML/SVG。
- **已支持的 CSS 特性**：Flexbox、CSS Grid、CSS 变量、`calc()`、`@font-face`（`TTF`/`OTF`/`TTC`/`WOFF`/`WOFF2` + 可变字轴）、`@page`（`size`、`margin`、`:first`、`@top-*`/`@bottom-*`、`counter(page)`/`counter(pages)`）、`break-before`/`break-after`/`break-inside`、`orphans`/`widows`、`table`（`border-collapse`、重复 `<thead>`、`<tfoot>`）、linear/radial/oklch 渐变、`border-radius`、多层 `box-shadow`、`opacity`、2D `transform`、`overflow: hidden` 裁剪、内联 SVG 以及 PNG/JPEG/GIF/WebP 位图。
- **v0.1 暂不包含**：JavaScript 运行时、CSS 动画/过渡/滤镜（`filter`、`backdrop-filter`）、多栏布局（`column-count`）、交互式 PDF 表单（`AcroForm`）、带标签的 PDF/UA 无障碍树，以及泰语/高棉语默认词典分词（可通过可选的 `--features complex-scripts` 启用）。
- **CFF（`OTF`）文本提取边缘情况**：在 Poppler `pdftotext` 中，位于行内样式边界处的 `OTF` CFF（`CID Type 0C`）字体子集（在使用预置 `Pretendard` `.otf` 的行内 `<code>` 元素附近可复现）在复制或提取文本时可能重复相邻末尾字符；而 TrueType（`TTF`）字体（`Noto Sans KR`、`Inter`、`JetBrains Mono`）在全部 7 个已验证用例中均可干净提取且 `U+FFFD` 为 `0`。

</details>

## 参与贡献

欢迎提交 Issue 和 Pull Request，包括缺陷修复、CSS 特性、基准测试与文档改进。请先阅读 [CONTRIBUTING.md](CONTRIBUTING.md)，加入 [Discussions](https://github.com/JungHoonGhae/nochrome/discussions)，或认领 [good first issue](https://github.com/JungHoonGhae/nochrome/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22)。本项目遵循 [行为准则（Code of Conduct）](CODE_OF_CONDUCT.md)。

<a href="https://github.com/JungHoonGhae/nochrome/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=JungHoonGhae/nochrome&columns=20" alt="贡献者列表" />
</a>

## 安全

发现安全漏洞？请通过 [GitHub Security Advisories](https://github.com/JungHoonGhae/nochrome/security/advisories/new) 私密报告，而非提交公开 Issue，以便我们在公开前完成修复。详情见 [SECURITY.md](SECURITY.md)。

## 许可证

采用 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双重许可，可任选其一使用。

`cargo metadata` 与 [`deny.toml`](deny.toml) 审计验证运行时包含 **0** 个 GPL、AGPL 或 LGPL 依赖；编译后的二进制文件依据 MPL-2.0 第 1.7 节与第 3.3 节静态链接了 **14** 个未经修改的 `MPL-2.0` Servo/Stylo/CSS Crate（`stylo_taffy` 为 `MIT OR Apache-2.0 OR MPL-2.0`）。完整依赖列表与资源署名见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) 与 `nochrome --notices`。
