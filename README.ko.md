<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/banner-dark.svg">
  <img src="assets/banner-light.svg" alt="nochrome: Chrome 없이 동작하는 순수 Rust HTML 및 CSS to PDF 엔진" width="100%">
</picture>

[English](README.md) · **한국어** · [简体中文](README.zh-CN.md)

# HTML + 모던 CSS를 PDF로<br>헤드리스 Chrome보다 69배 빠르게

`nochrome`은 헤드리스 Chromium이나 Node.js 없이 정적 HTML5와 모던 CSS(Flexbox, CSS Grid, Tailwind 스타일 유틸리티, CSS 변수, `@page` 페이지네이션, `@font-face` 웹폰트, SVG, 래스터 이미지)를 벡터 PDF로 직접 렌더링합니다. 단일 `9.91 MiB` 바이너리와 `14.8 MB`(`linux/arm64`) 또는 `17.4 MB`(`linux/amd64`) `FROM scratch` Docker 이미지로 빌드되며, Rust 라이브러리로 임베딩하거나 독립 실행형 CLI로 실행할 수 있습니다.

[벤치마크](#벤치마크) · [설치](#설치) · [빠른 시작](#빠른-시작) · [Chrome 일치도](#chrome-일치도) · [기술 스택](#기술-스택) · [기여하기](#기여하기) · [라이선스](#라이선스)

</div>

## 벤치마크

<p align="center">
  <img src="assets/speed-comparison.gif" alt="동일한 30페이지 HTML 리포트를 렌더링하는 1배속 실시간 콜드 스타트 PDF 속도 및 30페이지 고속 플립 비교: nochrome vs Playwright (Chromium) vs WeasyPrint" width="100%">
</p>

<p align="center">
  <sub><i>1배속 실시간 · 동일한 30페이지 영문 HTML 리포트(<a href="benchmarks/demo-report.html"><code>benchmarks/demo-report.html</code></a>) · 콜드 스타트: <code>nochrome</code> 0.12s (123 ms, 333 KB PDF, 1x) vs Playwright (Chromium) 0.82s (822 ms, 6.7x 느림, 1,369 KB PDF) vs WeasyPrint 2.77s (2,766 ms, 23x 느림, 246 KB PDF) · <a href="benchmarks/record_speed_demo.mjs"><code>benchmarks/record_speed_demo.mjs</code></a>로 재현 가능</i></sub>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/benchmarks-dark.svg">
  <img src="assets/benchmarks-light.svg" alt="nochrome 벤치마크: Playwright 대비 콜드 스타트 69배 및 웜 렌더 23배 빠름, WeasyPrint 대비 5페이지 리포트 웜 렌더 614배 빠름, RAM 18배 절감, 컨테이너 크기 36배 축소" width="100%">
</picture>

| 시나리오 | `nochrome` | Playwright (Chromium) 대비 | WeasyPrint 대비 |
|---|---:|---:|---:|
| 콜드 스타트 (1페이지 인보이스) | `7.30 ms` | **69배 빠름** (`501.44 ms`) | **77배 빠름** (`559.72 ms`) |
| 웜 렌더 (1페이지 인보이스) | `2.24 ms` | **23배 빠름** (`50.54 ms`) | **177배 빠름** (`396.00 ms`) |
| 5페이지 리포트 (웜 렌더) | `4.57 ms` | **13배 빠름** (`59.94 ms`) | **614배 빠름** (`2,808.31 ms`) |
| 5페이지 리포트 최대 RAM (cgroup v2) | `15.93 MiB` | - | **RAM 18배 절감** (`284.64 MiB`) |
| 컨테이너 크기 (`nochrome:slim`) | `14.8 MB` | - | **36배 작음** (`538 MB`) |

<details>
<summary><b>전체 벤치마크 상세 및 테스트 환경</b></summary>

macOS `26.5.2`(`arm64`, 16코어, `rustc 1.94.1`, Node `v22.22.1`, Docker `29.9.3`) 환경에서 [`benchmarks/run.sh`](benchmarks/run.sh)로 측정했으며, `nochrome`(`[profile.tiny]` 호스트 바이너리 + Linux cgroup 컨테이너 `nochrome-bench-mem:local`), Playwright `1.58.2`(`Chromium 145.0.7632.6` 헤드리스 셸, `waitUntil: "load"` + `document.fonts.ready`), 그리고 Docker 기반 WeasyPrint `63.1`([`benchmarks/docker/weasyprint/Dockerfile`](benchmarks/docker/weasyprint/Dockerfile))을 비교했습니다. 고정 워크로드는 정적 `Pretendard` v1.3.9 및 `JetBrains Mono` v2.304 폰트를 사용하며, 전체 측정 프로토콜은 [`benchmarks/README.md`](benchmarks/README.md)에 정리되어 있습니다.

| 워크로드 | 페이지 수 | `nochrome` Cold p50 / p95 (ms) | `nochrome` Warm p50 / p95 (ms) | Playwright Cold p50 / p95 (ms) | Playwright Warm p50 / p95 (ms) | WeasyPrint Docker Cold / Warm p50 (ms) | `nochrome` RSS / cgroup peak (MiB) | WeasyPrint cgroup peak (MiB) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1페이지 인보이스 (`1p`) | 1 | 7.30 / 7.87 | 2.24 / 2.36 | 501.44 / 516.27 | 50.54 / 53.16 | 559.72 / 396.00 | 24.92 / 16.24 | 135.00 |
| 5페이지 리포트 (`5p`) | 5 | 9.80 / 10.16 | 4.57 / 5.21 | 524.49 / 577.47 | 59.94 / 62.85 | 3,072.97 / 2,808.31 | 25.55 / 15.93 | 284.64 |
| 20페이지 원장 (`20p`) | 19 (`nochrome`) / 20 (Chromium, WeasyPrint) | 64.11 / 65.98 | 47.91 / 52.65 | 548.78 / 638.18 | 91.79 / 99.60 | 4,892.42 / 4,787.89 | 61.09 / 53.43 | 399.08 |

5페이지 리포트 참고: WeasyPrint는 `WARNING: Ignored word-break: keep-all` 경고(미지원 값)를 출력합니다.

| 아티팩트 | 비압축 크기 | 압축 크기 (`.tar.gz`) | 비고 |
|---|---:|---:|---|
| 호스트 `[profile.tiny]` 바이너리 (`target/tiny/nochrome`) | 9.91 MiB (`10,388,608 B`) | 4.91 MiB (`5,144,186 B`) | LTO + `opt-level = "s"` + strip |
| Docker `nochrome:slim` | 14.8 MB (`14,836,876 B`) | 5.4 MB (`5,396,426 B`) | `scratch` 기반 정적 musl 바이너리 + 라이선스 고지 |
| Docker `nochrome:kr` | 21 MB (`21,024,361 B`) | 7.81 MB (`7,810,553 B`) | 선택형 번들 폰트 이미지 (`Pretendard` Regular/Bold + `JetBrains Mono`) |
| Docker `weasyprint` (`benchmarks/docker/weasyprint/Dockerfile`) | 538 MB (`538,336,748 B`) | - | `python:3.12-slim` + Pango/Cairo + `fonts-noto-cjk` |

</details>

## 왜 nochrome인가

- **브라우저 없는 속도와 경량 크기.** `7.30 ms` 만에 콜드 스타트하고 `2.24 ms` 만에 인보이스를 웜 렌더하며, Chromium이나 Node.js 런타임 없이 `9.91 MiB` 단일 바이너리 또는 `14.8 MB`(`linux/arm64`)에서 `17.4 MB`(`linux/amd64`) 크기의 `FROM scratch` 컨테이너로 패키징됩니다.
- **모던 CSS 및 Chrome 일치도.** Flexbox, CSS Grid, Tailwind 스타일 유틸리티, CSS 변수, `@page` 여백 박스, 반복되는 `<thead>`/`<tfoot>`, `@font-face` UTF-8 폰트 서브세팅을 지원하며, Chromium 145 대비 평균 MSSIM `0.9865`로 검증되었습니다.
- **기본 오프라인 SSRF 샌드박스.** 명시적으로 허용하지 않으면 원격 네트워크 요청을 차단하고, 로컬 리소스를 `--base-dir` 내부로 제한하며, 원격 요청을 opt-in으로 켠 경우에도 사설(private), 루프백, 링크 로컬, CGNAT IP를 거부합니다.
- **임베딩 가능한 Rust 라이브러리와 CLI.** Rust 서비스에 `nochrome-core`를 직접 링크하거나, `--json` 진단 출력과 `--strict` 경고 게이트를 지원하는 독립 실행형 CLI로 `stdin`에서 `stdout`으로 스트리밍할 수 있습니다. 워크스페이스 전체에 `unsafe` 코드는 없습니다.

## 설치

```sh
curl -fsSL https://raw.githubusercontent.com/JungHoonGhae/nochrome/main/install.sh | sh
```

[`install.sh`](install.sh)는 OS와 CPU(macOS 또는 Linux, arm64 또는 x86_64)에 맞는 릴리스 아카이브를 내려받아 SHA-256 체크섬을 확인한 뒤 sudo 없이 `nochrome`을 `~/.local/bin`에 설치하며, 실행하기 전에 먼저 읽어 볼 수 있습니다.

또는 Homebrew나 Docker를 사용하세요:

```sh
# Homebrew: macOS(Apple Silicon, Intel), Linux(x86_64, arm64)
brew install JungHoonGhae/nochrome/nochrome

# Docker: linux/amd64, linux/arm64용 GHCR 이미지
docker pull ghcr.io/junghoonghae/nochrome
```

**crates.io 곧 제공:** 크레이트가 아직 게시되지 않아 지금은 이 명령이 실패합니다.

```sh
# crates.io: 소스에서 `nochrome` 바이너리를 빌드
cargo install nochrome --locked
```

**소스에서 빌드:** Rust 툴체인으로 최신 `main`을 빌드합니다.

```sh
cargo install --git https://github.com/JungHoonGhae/nochrome nochrome
```

## 빠른 시작

### CLI

```sh
# 로컬 HTML 파일을 report.pdf로 렌더링
nochrome report.html

# 출력 경로와 로컬 커스텀 폰트 디렉터리를 지정하고 OS 시스템 폰트 탐색 비활성화
nochrome invoice.html out/invoice.pdf --font-dir ./fonts --no-system-fonts

# strict 경고 게이트와 stderr JSON 진단을 켜고 stdin -> stdout 스트리밍
cat invoice.html | nochrome - -o - --strict --json > invoice.pdf
```

종료 코드: `0` 성공, `1` 렌더링 또는 I/O 오류, `2` CLI 사용법 오류 / 잘못된 옵션 / TTY 바이너리 출력 거부, `3` `--strict` 경고 게이트 트리거.

### Docker (`--network=none`)

```sh
docker build -f docker/Dockerfile.slim -t nochrome:slim .

cat invoice.html | docker run --rm -i --network=none nochrome:slim - -o - --strict > invoice.pdf
```

[`docker/Dockerfile.slim`](docker/Dockerfile.slim)(`linux/arm64` `14.8 MB`, `linux/amd64` `17.4 MB`)은 `@font-face` 또는 `--font-dir`과 함께 사용할 수 있도록 `FROM scratch` 위에 정적 musl 바이너리만 담아 제공합니다. 폰트가 미리 포함된 선택형 이미지도 [`docker/Dockerfile.kr`](docker/Dockerfile.kr)(`21 MB`)로 제공됩니다.

### Rust 크레이트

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

커스텀 폰트 디렉터리나 `ResourcePolicy` 설정에는 `Renderer::with_config(RendererConfig::new()...)`를 사용하고, 상대 경로 리소스를 HTML 디렉터리 내부로 제한하려면 `renderer.render_file(path, &options)`를 사용하세요. 전체 API 계약은 [`docs/research/cli-and-crate-api.md`](docs/research/cli-and-crate-api.md)에서 확인할 수 있습니다.

## Chrome 일치도

`cargo xtask verify --cross-check-poppler --format json`(`final_verify.json`)으로 `150 DPI`에서 Playwright `1.58.2`(`Chromium 145.0.7632.6`)와 비교 검증한 결과, 7개 픽스처 전체에서 **평균 MSSIM `0.9865`**를 기록했습니다(**4/7**이 `>= 0.9850` 전체 게이트 통과, **7/7** 모두 정확한 페이지 수, `MediaBox ±0.5 pt`, 최대 `1.13%`로 `<= 1.50%` 기준을 충족하는 AA 허용 픽셀 차이, UTF-8 텍스트 추출 시 `U+FFFD` 오류 `0`건 통과).

<details>
<summary><b>픽스처별 일치도 리포트 및 알려진 업스트림 제약</b></summary>

페이지별 게이트 기준: 정확한 페이지 수, `MediaBox ±0.5 pt`, `MSSIM >= 0.9850`, AA 허용 픽셀 차이 `<= 1.50%`, `U+FFFD` 대체 문자 `0`건(`hayro-0.9.0` 기본 래스터라이저, `poppler-26.03.0` 교차 검증, `pdf-extract-0.12.1` + `pdftotext-26.03.0` 텍스트 검증).

| 픽스처 | 페이지 수 | 렌더 (ms) | PDF (B) | Hayro MSSIM (페이지별) | Hayro AA Diff % | Poppler MSSIM (페이지별) | Poppler AA Diff % | UTF-8 `U+FFFD` | 상태 |
|---|---:|---:|---:|---|---|---|---|---:|---|
| `01-tailwind-invoice` | 1 | 11.32 | 32,478 | `0.9937` | `0.24%` | `0.9921` | `0.16%` | 0 | `pass` |
| `02-korean-business-report` | 2 | 8.78 | 62,345 | `0.9566, 0.9780` | `1.13%, 0.54%` | `0.9570, 0.9784` | `1.07%, 0.55%` | 0 | `fail` (`SSIM`) |
| `03-multipage-table` | 3 | 16.33 | 63,996 | `0.9949, 0.9943, 0.9975` | `0.18%, 0.21%, 0.06%` | `0.9800, 0.9749, 0.9911` | `0.64%, 0.72%, 0.27%` | 0 | `pass` |
| `04-two-column-cv` | 1 | 4.36 | 30,963 | `0.9730` | `0.77%` | `0.9794` | `0.50%` | 0 | `fail` (`SSIM`) |
| `05-paged-media` | 3 | 3.60 | 27,494 | `0.9939, 0.9890, 0.9934` | `0.13%, 0.34%, 0.24%` | `0.9954, 0.9911, 0.9958` | `0.07%, 0.27%, 0.15%` | 0 | `pass` |
| `06-visual-styling-stress` | 1 | 4.10 | 70,545 | `0.9769` | `0.53%` | `0.9777` | `0.42%` | 0 | `fail` (`SSIM`) |
| `07-edge-cases-stress` | 2 | 4.31 | 26,374 | `0.9878, 0.9950` | `0.27%, 0.19%` | `0.9884, 0.9936` | `0.25%, 0.21%` | 0 | `pass` |

MSSIM `0.9850` 미만인 3개 픽스처에서 확인된 원인:

- **`hayro-0.9.0` 비대칭 힌팅 (`02`, `04`, `06`)**: `hayro`는 폰트에 `cmap`과 `OS/2` 테이블이 있으면 기본적으로 TrueType 힌팅을 활성화해(Chrome `golden.pdf`) 150 DPI에서 글자 줄기가 약 0.5 px 이동하는 반면, `krilla`/`subsetter 0.2.6`은 `cmap`과 `OS/2`를 제거하므로 `hayro`가 후보 PDF 텍스트를 힌팅 없이 렌더링합니다. Poppler(`pdftoppm`) 기준으로는 `04-two-column-cv`의 동일 좌표 글리프 스캔이 픽셀 단위로 정확히 일치합니다.
- **`blitz-dom 0.3.0-beta.6` 양자화된 인라인 블록 높이 (`02`, `04`)**: `blitz-dom` 내부의 Parley 레이아웃이 `quantize = true`로 동작해 `<li>` 항목에서 간헐적으로 `1 px` 블록 높이 반올림 차이가 발생합니다(`04-two-column-cv`, `02-korean-business-report`).
- **오프라인 픽스처 폰트 대체 및 그림자 링 (`06`)**: `xtask verify`는 `tests/fixtures/_fonts/`를 대상으로 `--no-system-fonts`로 실행되므로 `<code>`가 Chromium의 시스템 `Courier` 대신 `JetBrains Mono`로 매핑되며, `box-shadow`의 다중 링 가우시안 블러 근사에서 미세한 차이가 함께 나타납니다.

</details>

## 기술 스택

| 계층 | 스택 |
|---|---|
| DOM & CSS | `blitz-dom` / `blitz-html` `0.3.0-beta.6` + `stylo 0.24.0` |
| 레이아웃 | `taffy 0.16` (Flexbox, CSS Grid, block, calc) |
| 텍스트 & 폰트 | `parley 0.13` + `fontique 0.13` + `wuff 0.2.10` + `skrifa 0.42` |
| 페이지네이션 | `nochrome-paginate` (`@page`, 여백 박스, `break-*`, 반복 `<thead>`) |
| PDF & SVG | `krilla 0.8.2` + `krilla-svg 0.8.1` (`usvg 0.47`) + `image 0.25` |
| 검증 | `hayro 0.9.0` + `pdf-extract 0.12.1` + Poppler `26.03.0` (`xtask`) |

<details>
<summary><b>워크스페이스 아키텍처 (7개 크레이트)</b></summary>

| 크레이트 | 공개 범위 | 역할 |
|---|---|---|
| `crates/nochrome-ir` | 내부 (`nochrome-core` 의존성으로 배포) | 업스트림 엔진 의존성이 없는 순수 Rust 레이아웃 및 페이지네이션 IR (`LayoutDocument`, `PaginatedDocument`, `FontBlobRef`) |
| `crates/nochrome-layout` | 내부 (`nochrome-core` 의존성으로 배포) | `blitz-dom`/`blitz-html` `0.3.0-beta.6`, `stylo 0.24.0`, `taffy 0.16`, `parley 0.13`, `fontique 0.13`, `wuff 0.2.10` 어댑터 경계 |
| `crates/nochrome-paginate` | 내부 (`nochrome-core` 의존성으로 배포) | `@page` 크기/여백/여백 박스(`@top-*`, `@bottom-*`), `break-*`/`orphans`/`widows`, 반복 `<thead>`, `<tfoot>`, collapsed border 처리 |
| `crates/nochrome-pdf` | 내부 (`nochrome-core` 의존성으로 배포) | `krilla 0.8.2` + `krilla-svg 0.8.1`(`usvg 0.47`) 어댑터 경계, 제로 카피 `Arc` 폰트 공유, `fvar`/`avar` 가변 폰트 인스턴스화 |
| `crates/nochrome-core` | 공개 라이브러리 | `Renderer`, `RendererConfig`, `RenderOptions`, `ResourcePolicy`, `ResourceLoader`, `RenderOutput`, `RenderError`를 노출하는 딥 퍼사드 |
| `crates/nochrome-cli` | 공개 패키지·바이너리 (`nochrome`) | stdin/stdout `-` 스트리밍, TTY 가드, `--json` 진단, `--strict` 모드, 종료 코드 `0..=3`을 제공하는 CLI 프론트엔드 |
| `xtask` | 개발 도구 (`publish = false`) | Chromium 기준선 검증(`hayro` + Poppler 교차 검증) 및 텍스트 무결성 검증 |

</details>

<details>
<summary><b>오프라인 SSRF 샌드박스 규칙</b></summary>

- **기본 오프라인 정책 (`ResourcePolicy::offline()`)**: `--allow-remote` 또는 `ResourcePolicy::allow_remote()` / `allow_hosts(...)`를 명시적으로 활성화하지 않으면 모든 `http://` 및 `https://` 요청을 차단합니다.
- **정규화된 `--base-dir` 격리**: 로컬 `file://` 및 상대 경로 리소스는 경로를 정규화해 `base_dir`(`render_file`에서는 HTML 파일의 정규화된 상위 디렉터리) 내부로 제한하며, `..` 경로 탈출, 형제 경로 접두사 우회, 끊어진 심볼릭 링크를 차단합니다. 표준 입력(`-` 또는 `base_dir` 없는 `render_html`)에서는 모든 로컬 파일 읽기를 거부합니다.
- **opt-in 원격 요청에 대한 SSRF 방어**: 루프백, RFC-1918 사설 대역, 링크 로컬(`169.254.0.0/16`, `fe80::/10`), CGNAT(`100.64.0.0/10`) IP 주소에는 연결 자체를 시도하지 않고 거부하며, `--allow-private-ips`가 설정되지 않은 한 리다이렉트 대상도 동일한 규칙으로 검증하고 리소스별/전체 크기 상한과 타임아웃을 강제합니다.
- **안전성 린트 및 최소 런타임 공격 표면**: 워크스페이스 크레이트에서 `unsafe_code`를 금지하고, `stdout` 로그 오염을 방지하며, `libfontconfig` 동적 C 의존성을 제거했습니다(`nochrome:slim`은 빈 `scratch` 컨테이너에서 실행됩니다).

리소스 로딩과 폰트 탐색 상세 내용은 [`docs/research/font-resolution-and-subsetting.md`](docs/research/font-resolution-and-subsetting.md)를 참고하세요.

</details>

<details>
<summary><b>v0.1 지원 범위 및 제한 사항</b></summary>

- **정적 HTML + CSS 인쇄 범위 전용**: JavaScript 엔진이나 클라이언트 측 DOM 실행을 포함하지 않습니다. JS로 렌더링되는 대시보드나 클라이언트 측 차트 라이브러리는 먼저 정적 HTML/SVG로 사전 렌더링해야 합니다.
- **지원하는 CSS 기능**: Flexbox, CSS Grid, CSS 변수, `calc()`, `@font-face`(`TTF`/`OTF`/`TTC`/`WOFF`/`WOFF2` + 가변 축), `@page`(`size`, `margin`, `:first`, `@top-*`/`@bottom-*`, `counter(page)`/`counter(pages)`), `break-before`/`break-after`/`break-inside`, `orphans`/`widows`, `table`(`border-collapse`, 반복 `<thead>`, `<tfoot>`), linear/radial/oklch 그라데이션, `border-radius`, 다중 `box-shadow`, `opacity`, 2D `transform`, `overflow: hidden` 클리핑, 인라인 SVG, 래스터 PNG/JPEG/GIF/WebP 이미지.
- **v0.1 제외 범위**: JavaScript 런타임, CSS 애니메이션/트랜지션/필터(`filter`, `backdrop-filter`), 다단 레이아웃(`column-count`), 대화형 PDF 폼(`AcroForm`), 태그된 PDF/UA 접근성 트리, 태국어/크메르어 기본 사전 분절(선택적 `--features complex-scripts`로 활성화 가능).
- **CFF (`OTF`) 텍스트 추출 예외 케이스**: Poppler `pdftotext`에서 인라인 스타일 경계에 위치한 `OTF` CFF(`CID Type 0C`) 서브셋(번들된 `Pretendard` `.otf`의 인라인 `<code>` 요소 주변에서 관찰됨)은 복사/추출 시 인접한 끝 문자가 반복될 수 있습니다. 반면 TrueType(`TTF`) 폰트(`Noto Sans KR`, `Inter`, `JetBrains Mono`)는 검증된 7개 픽스처 모두에서 `U+FFFD` `0`건으로 깔끔하게 추출됩니다.

</details>

## 기여하기

버그 수정, CSS 기능, 벤치마크, 문서 등 모든 이슈와 풀 리퀘스트를 환영합니다. 먼저 [CONTRIBUTING.md](CONTRIBUTING.md)를 읽어보시고, [Discussions](https://github.com/JungHoonGhae/nochrome/discussions)에 참여하거나 [good first issue](https://github.com/JungHoonGhae/nochrome/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22)에서 시작해 보세요. 본 프로젝트는 [행동 강령(Code of Conduct)](CODE_OF_CONDUCT.md)을 따릅니다.

<a href="https://github.com/JungHoonGhae/nochrome/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=JungHoonGhae/nochrome&columns=20" alt="기여자 목록" />
</a>

## 보안

보안 취약점을 발견하셨다면 먼저 수정할 수 있도록 공개 이슈 대신 [GitHub Security Advisories](https://github.com/JungHoonGhae/nochrome/security/advisories/new)로 비공개 제보해 주세요. 자세한 절차는 [SECURITY.md](SECURITY.md)를 참고하세요.

## 라이선스

[MIT](LICENSE-MIT) 또는 [Apache-2.0](LICENSE-APACHE) 듀얼 라이선스 중 원하는 라이선스를 선택해 사용할 수 있습니다.

`cargo metadata`와 [`deny.toml`](deny.toml) 감사 결과 GPL, AGPL, LGPL 런타임 의존성은 **0**개이며, 컴파일된 바이너리는 MPL-2.0 섹션 1.7 및 3.3에 따라 수정되지 않은 `MPL-2.0` Servo/Stylo/CSS 크레이트 **14**개를 정적 링크합니다(`stylo_taffy`는 `MIT OR Apache-2.0 OR MPL-2.0`). 전체 의존성 표와 리소스 저작권 고지는 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)와 `nochrome --notices`에서 확인할 수 있습니다.
