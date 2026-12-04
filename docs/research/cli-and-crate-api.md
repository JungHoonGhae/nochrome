# `nochrome` v0.1 워크스페이스 구조 · Rust 코어 API · CLI 계약 · 에러 및 컴플라이언스 명세

- **이슈**: [JungHoonGhae/nochrome#6](https://github.com/JungHoonGhae/nochrome/issues/6) (`wayfinder:research`)
- **기준일**: 2026-12-03
- **갱신 (2026-12-04)**: `cargo install nochrome`으로 설치되도록 CLI 패키지 이름을 `nochrome-cli`에서 `nochrome`으로 바꿨다. 디렉터리 `crates/nochrome-cli`와 바이너리 이름 `nochrome`은 그대로다. 본문의 `nochrome-cli`는 조사 당시의 패키지 이름이며, 지금 명령에서는 `-p nochrome`을 쓴다.
- **선행 결정**:
  - 코어 렌더링 스택 (`#2`): [`docs/research/core-rendering-stack.md`](core-rendering-stack.md) (`blitz-dom 0.3.0-beta.6` + `blitz-html 0.3.0-beta.6` + 자체 `@page`/Fragmentation + 직접 `krilla 0.8.2` / `krilla-svg 0.8.1`)
  - 검증 하네스 및 벤치마크 (`#3`): [`docs/research/verification-harness-and-benchmarks.md`](verification-harness-and-benchmarks.md) (`xtask` + `hayro 0.9.0` + Poppler 교차검증 + 7종 코퍼스)
- **대상 버전 · 라이선스 · MSRV**: `nochrome` v0.1 (`MIT OR Apache-2.0`, Rust `edition = "2024"`, MSRV **`1.92`** — `krilla 0.8.2` 기준; 로컬 `rustc 1.94.1` 검증 완료)
- **조사 원칙**: 모든 크레이트 버전·feature·구조체·스레드 안전성·기본값 판단은 `crates.io` tarballs(`blitz-dom 0.3.0-beta.6`, `blitz-html 0.3.0-beta.6`, `blitz-traits 0.3.0-beta.6`, `stylo 0.24.0`, `fontique 0.13.0`, `parley 0.13.0`, `krilla 0.8.2`, `krilla-svg 0.8.1`, `ureq 3.5.2`, `cargo-deny 0.22.3`, `cargo-about 0.9.3`) 및 `Playwright`/`blitz`/`fulgur` 1차 원문 소스에서 직접 검증했다.

---

## 1. Executive Summary & 핵심 설계 결정 요약

| 설계 축 | 확정안 | 핵심 근거 (1차 소스) |
|---|---|---|
| **1. Cargo 워크스페이스 (7개 크레이트)** | `nochrome-ir` · `nochrome-layout` · `nochrome-paginate` · `nochrome-pdf` · `nochrome-core` · `nochrome-cli`(`nochrome`) · `xtask` | `blitz-dom 0.3.0-beta.6`(`skrifa 0.49`)과 `krilla 0.8.2`(`skrifa 0.42`)의 베타 API·버전 차이를 내부 어댑터 크레이트(`nochrome-layout`/`nochrome-pdf`) 뒤에 격리하고, `nochrome-paginate`는 `nochrome-ir`만 의존해 초고속 단위 테스트가 가능하다. `nochrome-core` 공개 표면에는 업스트림 엔진 타입이 0개 노출된다. |
| **2. 깊은 `nochrome-core` 파사드 API** | `Renderer` (`Send + Sync`, 폰트 캐시 재사용) + 원샷 `render_html`/`render_file` + `#[non_exhaustive]` 빌더 옵션 + `ResourceLoader` seam + `RenderOutput`/`RenderError` | `FontContext`를 `CollectionOptions { shared: false }` + `SourceCache::new_shared()` + 명시적 `BULLET_FONT` 등록으로 초기화 후 렌더당 `clone()`하면 O(1) 폰트 재사용과 문서별 `@font-face` 격리를 동시에 달성한다. |
| **3. `BaseDocument` 0.3.0-beta.6 스레드 안전성** | **정적 타입은 `!Send + !Sync`**, 그러나 **`StyleThreading::Sequential` 기본값 + `println!` 0건으로 프로세스 내 진정한 스레드 병렬 안전** | `0.3.0-beta.6` 소스 감사 결과 `!Send`/`!Sync` 원인은 정확히 3곳(`HtmlParserProvider`, `stylo::FontMetricsProvider`, `mpsc::Sender/Receiver`)뿐이다. 전역 락(`BLITZ_LOCK`)이나 `dup2` stdout 리다이렉트(`fulgur` race 원인) 없이, 호출 스레드/블로킹 풀에서 문서당 `BaseDocument`를 생성·파기하면 경합 없이 병렬 실행된다. |
| **4. Unix + Agent 친화 `nochrome` CLI** | 단일 플랫 명령 `nochrome <INPUT> [OUTPUT \| -o <OUTPUT>]`, `-` stdin/stdout 파이프(TTY 가드), `--json`, `--strict`, 종료 코드 `0`/`1`/`2`/`3` | 웹→PDF 기대에 맞춰 `--print-background`와 `--prefer-css-page-size`의 기본값은 `true`, 페이지 여백은 `0`으로 확정한다(Playwright와 차이 명시). `-o -`일 때 `--json`과 경고 로그는 `stderr`로 자동 라우팅되어 `%PDF-` 바이너리 스트림을 절대 오염시키지 않는다. |
| **5. 컴플라이언스 및 릴리스 게이트** | 전역 퍼미시브 allowlist + 15개 Stylo/CSS 크레이트 한정 `MPL-2.0` 예외(`deny.toml`) + `cargo xtask notices` (`THIRD_PARTY_NOTICES.md` + `nochrome --notices`) | `blitz-dom/assets/` 내 `default.css` (`MPL-2.0`) 및 `moz-bullet-font.otf` (`SIL OFL 1.1`, `blitz-dom/src/lib.rs:34` 확인) 등 비-Cargo 에셋까지 포함해 CI에서 자동 검증한다. |

---

## 2. Cargo 워크스페이스 구조 · 모듈 경계(Seams) · Feature & Profile 전략

### 2.1 디렉토리 배치 및 의존성 DAG

```text
nochrome/
├── Cargo.toml                  # workspace + [workspace.dependencies] + [workspace.lints] + profiles
├── deny.toml                   # cargo-deny 0.22+ 라이선스/금지 크레이트 게이트
├── about.toml                  # cargo-about 0.9+ 고지 생성 설정
├── about.hbs                   # THIRD_PARTY_NOTICES.md Handlebars 템플릿
├── THIRD_PARTY_NOTICES.md      # cargo xtask notices로 생성·CI 검증되는 고지 파일
├── LICENSE-MIT
├── LICENSE-APACHE
├── LICENSE-MPL-2.0             # Stylo/CSS 크레이트 배포 의무 대응용 원문 동봉
├── crates/
│   ├── nochrome-ir/            # 내부 전용 순수 Rust IR (blitz/stylo/krilla 의존성 0개)
│   ├── nochrome-layout/        # 내부 어댑터 seam (blitz-dom/html/traits + parley/fontique/cssparser)
│   ├── nochrome-paginate/      # 내부 전용 @page · CSS Fragmentation · <thead> 반복 엔진
│   ├── nochrome-pdf/           # 내부 어댑터 seam (krilla + krilla-svg)
│   ├── nochrome-core/          # 공개 Rust 라이브러리 파사드 (v0.2 FFI/MCP의 유일한 진입점)
│   └── nochrome-cli/           # 공개 바이너리 크레이트 ([[bin]] name = "nochrome")
├── xtask/                      # publish = false (hayro/Poppler 검증, 폰트 페치, notices, bench)
└── (v0.2 예약 경로)
    ├── bindings/node/          # napi-rs 3.x (nochrome-core만 의존)
    ├── bindings/python/        # PyO3 0.30.x (nochrome-core만 의존)
    └── crates/nochrome-mcp/    # rmcp 3.x MCP 서버 (nochrome-core만 의존)
```

```mermaid
flowchart TD
  CLI["nochrome-cli (bin: nochrome)"] --> CORE["nochrome-core (public facade)"]
  NAPI["[v0.2] bindings/node (napi-rs)"] -.-> CORE
  PYO3["[v0.2] bindings/python (PyO3)"] -.-> CORE
  MCP["[v0.2] nochrome-mcp (rmcp)"] -.-> CORE

  CORE --> IR["nochrome-ir (pure IR)"]
  CORE --> LAYOUT["nochrome-layout (seam)"]
  CORE --> PAGINATE["nochrome-paginate"]
  CORE --> PDF["nochrome-pdf (seam)"]

  LAYOUT --> IR
  LAYOUT --> BLITZ["blitz-dom / blitz-html 0.3.0-beta.6 + parley + fontique + cssparser"]
  PAGINATE --> IR
  PDF --> IR
  PDF --> KRILLA["krilla 0.8.2 + krilla-svg 0.8.1"]

  XTASK["xtask (publish=false)"] --> CORE
  XTASK --> HAYRO["hayro 0.9.0 + image-compare + pdf-extract + lopdf"]
```

### 2.2 크레이트별 책임과 엄격한 경계(Seam) 규칙

| 크레이트 | 공개 여부 (`crates.io`) | 직접 의존 가능 대상 | 금지 의존성 | 핵심 책임 및 경계 불변식 |
|---|---|---|---|---|
| **`nochrome-ir`** | `publish = false` *(또는 내부 버전 관리)* | `serde`(optional) 등 순수 데이터 타입 | `blitz-*`, `stylo*`, `taffy`, `parley`, `fontique`, `krilla*`, `ureq` | 레이아웃 트리(`LayoutDocument`, `LayoutBox`), 인라인 셰이핑 런(`InlineRun`, `ShapedGlyph`), 폰트 블롭 핸들(`FontBlobRef { id, bytes: Arc<[u8]>, face_index: u32, normalized_coords }`), sRGB RGBA(`ColorRgba`), `@page` 규칙 IR(`PageRuleSet`), 페이지 분할 트리(`PaginatedDocument`), `InternalWarning` 정의. |
| **`nochrome-layout`** | `publish = false` | `nochrome-ir`, `blitz-dom = "=0.3.0-beta.6"`, `blitz-html = "=0.3.0-beta.6"`, `blitz-traits = "=0.3.0-beta.6"`, `parley 0.13`, `fontique 0.13`, `cssparser 0.38`, `url 2.5` | `krilla*`, `blitz-paint`, `anyrender`, `clap` | **유일한 Blitz/Stylo/Parley 접촉면.** 4가지 불변식 강제: (1) `MediaType::print()` + `StyleThreading::Sequential` 고정, (2) `AbsoluteColor::into_srgb_legacy()`로 sRGB 변환 완료 후 IR 적재, (3) `font_size <= 0.0` 또는 비정상 글리프 advance의 `NaN`/`Inf` 차단, (4) `BULLET_FONT` 등록 + 커스텀 `NetProvider` 어댑터를 통해 모든 리소스 요청을 상위 `ResourceLoader`로 위임. |
| **`nochrome-paginate`** | `publish = false` | `nochrome-ir` | `blitz-*`, `stylo*`, `krilla*` | CSS `@page` 크기·여백·margin boxes(`@top-*`, `@bottom-*`), `break-before/after/inside`, `orphans`/`widows`, `<thead>` 반복 및 고아 헤더 방지, Flex/Grid 행 co-split 계산. **업스트림 엔진 의존성이 없어 <1초 단위 테스트가 가능하다.** |
| **`nochrome-pdf`** | `publish = false` | `nochrome-ir`, `krilla = "0.8.2"`, `krilla-svg = { version = "0.8.1", optional = true }` | `blitz-*`, `stylo*`, `taffy`, `parley` | **유일한 Krilla 접촉면.** `PaginatedDocument`와 `FontBlobRef`(`Arc<[u8]>` + `face_index`)만 입력받아 `krilla::Document`에 페이지·텍스트·벡터·이미지·SVG·링크·메타데이터를 방출한다. `blitz-dom`의 `skrifa 0.49`와 `krilla`의 `skrifa 0.42` 타입 불일치를 바이트 슬라이스 경계에서 완전히 분리한다. |
| **`nochrome-core`** | **공개 (`MIT OR Apache-2.0`)** | `nochrome-ir`, `nochrome-layout`, `nochrome-paginate`, `nochrome-pdf`, `thiserror 2`, `url 2.5`, `ureq 3.5`(optional), `serde 1`(optional) | `clap`, `blitz-*` 직접 재노출, `krilla*` 직접 재노출 | **유일한 공개 Rust 라이브러리 파사드.** `Renderer`, `RenderOptions`, `ResourcePolicy`, `ResourceLoader`, `RenderOutput`, `RenderError` 소유 및 파이프라인(`layout -> paginate -> pdf`) 오케스트레이션, SSRF/경로탈출 방어 구현. |
| **`nochrome-cli`** | **공개 (`[[bin]] name = "nochrome"`)** | `nochrome-core`, `clap 4.6`, `serde_json 1.0` | `blitz-*`, `stylo*`, `krilla*`, `hayro*` | CLI 플래그 파싱, stdin/stdout `-` 및 TTY 안전 가드, 원자적 파일 쓰기, `--json` 직렬화, `--notices` 출력, 종료 코드 `0..=3` 매핑. |
| **`xtask`** | `publish = false` | `nochrome-core`, `hayro 0.9.0`, `image 0.25.10`, `image-compare 0.5.0`, `pdf-extract 0.12.1`, `lopdf 0.47.0`, `cargo_metadata 0.23.1`, `serde_json` | 런타임 바이너리에 링크 금지 | `#3`에서 확정한 `cargo xtask verify`, `fetch-fonts`, `notices`, `bench` 실행기. |

> **crates.io 네임 가용성 확인**: 2026-12-03 crates.io API 조회 결과 `nochrome`, `nochrome-core`, `nochrome-cli` 모두 HTTP 404(미선점)임을 확인했다. `nochrome-core`가 라이브러리 크레이트(`lib.rs`), `nochrome-cli`가 `[[bin]] name = "nochrome"` 바이너리 크레이트(또는 향후 `nochrome` 메타 크레이트) 역할을 맡는다.

### 2.3 컴파일 타임 가드레일 (`[workspace.lints]`)

라이브러리 계층이 stdout/stderr를 오염시키거나 안전하지 않은 우회를 넣지 못하도록 루트 `Cargo.toml`에서 정적으로 차단한다.

```toml
[workspace]
resolver = "2"
members = [
    "crates/nochrome-ir",
    "crates/nochrome-layout",
    "crates/nochrome-paginate",
    "crates/nochrome-pdf",
    "crates/nochrome-core",
    "crates/nochrome-cli",
    "xtask",
]

[workspace.package]
edition = "2024"
rust-version = "1.92"
license = "MIT OR Apache-2.0"
repository = "https://github.com/JungHoonGhae/nochrome"

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
print_stdout = "deny"
print_stderr = "deny"
dbg_macro = "deny"
```

- `crates/nochrome-cli`와 `xtask`는 CLI 출력 및 디버그/리포트 출력이 목적이므로, 필요한 모듈에 한정해 `#[allow(clippy::print_stdout, clippy::print_stderr)]` 또는 자체 lint override를 적용하고, 나머지 5개 코어 크레이트(`ir`, `layout`, `paginate`, `pdf`, `core`)에는 `print_stdout`/`print_stderr` 금지를 예외 없이 유지한다.

### 2.4 Feature Flags 및 바이너리 크기 최소화 전략

1차 소스(`blitz-dom-0.3.0-beta.6/Cargo.toml.orig`, `krilla-0.8.2/Cargo.toml`, `krilla-svg-0.8.1/Cargo.toml`, `ureq-3.5.2/Cargo.toml`) 검증 기준 Feature 구성은 다음과 같다.

```toml
# workspace.dependencies 핵심 핀
blitz-dom = { version = "=0.3.0-beta.6", default-features = false, features = ["woff", "text-transform-icu", "floats"] }
blitz-html = { version = "=0.3.0-beta.6", default-features = false }
blitz-traits = { version = "=0.3.0-beta.6", default-features = false }
krilla = { version = "0.8.2", default-features = false, features = ["raster-images"] }
krilla-svg = { version = "0.8.1" }
ureq = { version = "3.5.2", default-features = false, features = ["rustls", "gzip"] }
```

| 크레이트 | Feature | 기본 활성 (`nochrome-core`) | 기본 활성 (`nochrome-cli`) | 비고 및 바이너리/의존성 영향 |
|---|---|---|---|---|
| `nochrome-core` | `system-fonts` | **ON** | **ON** | `blitz-dom/system-fonts` (`parley/system` → `fontique` OS 폰트 탐색). `FROM scratch` 전용 초소형 빌드에서 끌 수 있음. |
| `nochrome-core` | `svg` | **ON** | **ON** | `nochrome-pdf/svg` (`krilla-svg 0.8.1`, `usvg 0.47`, `resvg 0.47`). 주의: `krilla-svg 0.8.1`은 내부적으로 `krilla`에 `default-features = false`를 지정하지 않아 Cargo feature unification으로 `krilla/simple-text`(`rustybuzz 0.20.1`)가 함께 활성화된다. `blitz-dom/svg`(`usvg 0.50`)는 꺼서 `usvg` 이중 버전을 방지한다(인라인 `<svg>` 크기 전달은 `#4` 스파이크에서 검증). |
| `nochrome-core` | `raster-images` | **ON** | **ON** | `krilla/raster-images` (`png`, `zune-jpeg`, `gif`, `image-webp`, `imagesize`). |
| `nochrome-core` | `remote-fetch` | OFF *(opt-in)* | **ON** | `dep:ureq` (`rustls` + `_ring` + `webpki-roots` + `gzip`). OS `/etc/ssl/certs` 없는 `FROM scratch` 컨테이너에서도 HTTPS 동작, `openssl-sys`/`cmake` 미사용. 라이브러리 소비자가 순수 오프라인 빌드를 원하면 `--no-default-features` 또는 `remote-fetch` 미포함으로 HTTP 클라이언트 의존성을 완전히 제거 가능. |
| `nochrome-core` | `complex-scripts` | OFF | OFF *(선택)* | `blitz-dom/complex-scripts` (`parley/complex-scripts` → `icu_segmenter` 사전). 한국어 공백/`keep-all` 동작과 바이너리 크기 증가량은 `#5` 실측 후 CLI 기본 활성 여부 최종 결정. |
| `nochrome-core` | `writing-mode` | OFF | OFF | `blitz-dom/writing-mode` (`stylo_taffy/writing-mode`, 세로쓰기). |
| `nochrome-core` | `serde` | OFF | **ON** *(via CLI)* | `RenderOptions`, `RenderReport`, `RenderWarning`, `ErrorCode`에 `Serialize`/`Deserialize` 파생. |

> **의도적으로 비활성화하는 `blitz-dom` 기본 features**: `accessibility`(`accesskit`), `custom-widget`(`anyrender`), `file-input`, `scrollbars`, `autofocus`, `devtools`, `parallel-construct`, `svg`(`usvg 0.50` 중복 제거).

### 2.5 Cargo Profiles (`dev`, `release`, `tiny`)

**중요 FFI 불변식**: `DioxusLabs/blitz`의 `[profile.small]`/`[profile.tiny]`는 `panic = "abort"`를 사용하지만, Rust 라이브러리 및 v0.2 `napi-rs`/`PyO3` `cdylib` 빌드에서 `panic = "abort"`는 C ABI/호스트 프로세스(`node`, `python`)를 즉시 `SIGABRT`로 추락시킨다. 따라서 **`[profile.release]`는 반드시 `panic = "unwind"`를 유지**하고, `panic = "abort"`는 **CLI 바이너리 전용 `[profile.tiny]`**에만 배치한다.

```toml
# 의존성 크레이트(stylo, parley, icu 등)는 dev에서도 최적화해 테스트/스파이크 속도 확보
[profile.dev.package."*"]
opt-level = 2
debug = false

# 라이브러리 · FFI(cdylib) · 표준 배포용 릴리스 프로파일 (안정적 unwind 유지)
[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 1
strip = "symbols"
panic = "unwind"
incremental = false

# CLI 단일 바이너리 / FROM scratch 초경량 Docker 이미지(~15MB) 전용 프로파일
[profile.tiny]
inherits = "release"
opt-level = "s"
lto = "fat"
codegen-units = 1
strip = true
panic = "abort"
incremental = false

# 렌더링 핫패스 크레이트는 tiny 프로파일에서도 속도 우선(opt-level = 3) 유지
[profile.tiny.package.taffy]
opt-level = 3
[profile.tiny.package.harfrust]
opt-level = 3
[profile.tiny.package.skrifa]
opt-level = 3
```

- CLI 릴리스 빌드 명령: `cargo build --profile tiny -p nochrome-cli --bin nochrome --locked` (산출물 경로: `target/tiny/nochrome`).

---

## 3. Public Rust Library API (`nochrome-core`)

`nochrome-core`는 **깊은 모듈(deep module)** 원칙을 따른다. 호출자는 `Renderer`와 `RenderOptions`만 알면 되며, 내부의 HTML 파싱·Stylo 스타일 계산·Taffy 레이아웃·Parley 텍스트 셰이핑·페이지 분할·Krilla PDF 직렬화 복잡도는 모두 크레이트 내부에 감춘다.

### 3.1 진입점: `Renderer` 및 원샷 함수

```rust
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

/// 재사용 가능한 HTML+CSS → PDF 렌더 엔진.
///
/// 내부에 시스템/사용자 폰트 컬렉션(`FontContext`)과 공유 소스 캐시,
/// 기본 리소스 로더를 보관한다. `Send + Sync`를 구현하므로 웹 서버,
/// Tokio `spawn_blocking`, `napi-rs`, `PyO3`, MCP 서버에서 `Arc<Renderer>`로
/// 안전하게 공유해 다중 스레드 병렬 렌더링을 수행할 수 있다.
#[derive(Clone)]
pub struct Renderer { /* private fields */ }

impl Renderer {
    /// 기본 설정(시스템 폰트 활성화, 오프라인 기본 정책)으로 엔진을 초기화한다.
    pub fn new() -> Result<Self, RenderError>;

    /// 명시적 폰트·리소스 설정으로 엔진을 초기화한다.
    pub fn with_config(config: RendererConfig) -> Result<Self, RenderError>;

    /// 메모리 내 HTML 문자열을 PDF 바이트 및 진단 리포트로 렌더링한다.
    ///
    /// 주의: `options.base_dir`가 `None`이면 모든 로컬 `file://` 및 상대 경로
    /// 파일 접근이 차단된다. 로컬 에셋이 필요하면 `RenderOptions::with_base_dir`
    /// 또는 `render_file`을 사용한다.
    pub fn render_html(
        &self,
        html: &str,
        options: &RenderOptions,
    ) -> Result<RenderOutput, RenderError>;

    /// 디스크의 HTML 파일을 읽어 PDF로 렌더링한다.
    ///
    /// `options.base_dir`가 `None`이면 입력 파일의 부모 디렉토리를 `base_dir`로,
    /// 정규화된 입력 파일 디렉토리 URL을 기본 `base_url`로 자동 설정한다.
    pub fn render_file(
        &self,
        path: impl AsRef<Path>,
        options: &RenderOptions,
    ) -> Result<RenderOutput, RenderError>;

    /// 스트리밍 목적지(`File`, `Stdout`, 버퍼 등)로 PDF를 기록하고 리포트만 반환한다.
    ///
    /// 참고: `krilla`가 PDF xref 테이블을 문서 끝에 한 번에 조립하므로 내부 PDF
    /// 생성 후 단일 `write_all` + `flush`를 수행한다.
    pub fn render_html_to_writer(
        &self,
        html: &str,
        options: &RenderOptions,
        writer: &mut impl Write,
    ) -> Result<RenderReport, RenderError>;

    /// 현재 `Renderer`의 폰트 컬렉션에 등록된 패밀리 이름 목록(정렬·중복 제거)을 반환한다.
    pub fn font_families(&self) -> Vec<String>;
}

/// 단발성 렌더링 편의 함수(호출마다 시스템 폰트 스캔 비용이 발생하므로
/// 2회 이상 렌더링 시 `Renderer::new()` 재사용을 권장한다).
pub fn render_html(html: &str, options: &RenderOptions) -> Result<RenderOutput, RenderError> {
    Renderer::new()?.render_html(html, options)
}

pub fn render_file(
    path: impl AsRef<Path>,
    options: &RenderOptions,
) -> Result<RenderOutput, RenderError> {
    Renderer::new()?.render_file(path, options)
}
```

### 3.2 엔진 설정: `RendererConfig` · `FontConfig`

모든 공개 설정 구조체는 하위 호환성(`#[non_exhaustive]` 또는 private 필드 + `Default` + 빌더 메서드 + 게터)을 지켜 v0.2에서 새 필드를 추가해도 기존 호출 코드가 깨지지 않는다.

```rust
#[non_exhaustive]
#[derive(Clone, Default)]
pub struct RendererConfig {
    pub fonts: FontConfig,
    pub default_resource_policy: ResourcePolicy,
    pub resource_loader: Option<Arc<dyn ResourceLoader>>,
}

impl RendererConfig {
    pub fn new() -> Self { Self::default() }
    pub fn with_fonts(mut self, fonts: FontConfig) -> Self { self.fonts = fonts; self }
    pub fn with_resource_policy(mut self, policy: ResourcePolicy) -> Self {
        self.default_resource_policy = policy;
        self
    }
    pub fn with_resource_loader(mut self, loader: Arc<dyn ResourceLoader>) -> Self {
        self.resource_loader = Some(loader);
        self
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontConfig {
    /// OS 시스템 폰트 탐색 여부. 기본값: `true`.
    /// 결정론적 테스트나 `FROM scratch` 환경에서는 `false`로 끄고 `font_dirs`만 지정한다.
    pub use_system_fonts: bool,
    /// 재귀 탐색할 로컬 폰트 디렉토리 목록(`.ttf`, `.otf`, `.ttc`, `.otc`, `.woff`, `.woff2`, 최대 깊이 4).
    pub font_dirs: Vec<PathBuf>,
    /// 메모리 바이트 또는 단일 파일로 직접 주입할 추가 폰트 목록.
    pub extra_fonts: Vec<FontSource>,
    /// 목록 불릿(`<ul>`/`<li>`) 폴백용 Blitz 내장 불릿 폰트(`moz-bullet-font.otf`) 등록 여부.
    /// 기본값: `true`. (`DocumentConfig::font_ctx`를 직접 주입할 때 자동 등록이 생략되는
    /// blitz-dom 동작을 보정하기 위해 `nochrome-layout`에서 명시적으로 등록한다.)
    pub include_bullet_font: bool,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            use_system_fonts: true,
            font_dirs: Vec::new(),
            extra_fonts: Vec::new(),
            include_bullet_font: true,
        }
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontSource {
    /// 인메모리 폰트 바이트(예: `include_bytes!`). `family_override` 지정 시 폰트 `name` 테이블 대신 해당 패밀리명으로 별칭 등록.
    Bytes {
        data: Arc<[u8]>,
        family_override: Option<String>,
    },
    /// 단일 폰트 파일 경로.
    Path(PathBuf),
}
```

### 3.3 문서별 옵션: `RenderOptions` 및 값 타입

```rust
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct RenderOptions {
    /// 기본 용지 크기. 기본값: `PageSize::A4` (595.28 x 841.89 pt).
    pub page_size: PageSize,
    /// 용지 방향. 기본값: `Orientation::Portrait`.
    pub orientation: Orientation,
    /// 기본 페이지 여백(CSS `@page` margin이 없을 때 또는 `prefer_css_page_size = false`일 때 적용).
    /// 기본값: `Margins::ZERO` (0pt).
    pub margins: Margins,
    /// CSS `@media` 평가 타입. 기본값: `MediaType::Print`.
    pub media: MediaType,
    /// 웹페이지 확대/축소 배율 (`0.1 ..= 2.0`). 기본값: `1.0`.
    pub scale: f32,
    /// CSS 배경색 및 배경 이미지/그라디언트 인쇄 여부. 기본값: `true`.
    pub print_background: bool,
    /// CSS `@page { size; margin; }` 규칙이 옵션(`page_size`/`margins`)보다 우선할지 여부.
    /// 기본값: `true`.
    pub prefer_css_page_size: bool,
    /// 로컬 `file://` 및 상대 경로 에셋 접근이 허용되는 샌드박스 루트 디렉토리.
    /// `render_html` 기본값: `None` (로컬 파일 접근 전면 거부).
    /// `render_file` 기본값: 입력 파일의 부모 디렉토리.
    pub base_dir: Option<PathBuf>,
    /// CSS/HTML 내 상대 URL 해석을 위한 기준 URL(예: `"https://cdn.example.com/invoices/"`).
    pub base_url: Option<String>,
    /// 문서 단위 리소스 보안/타임아웃 정책 오버라이드 (`None`이면 `RendererConfig::default_resource_policy` 사용).
    pub resource_policy: Option<ResourcePolicy>,
    /// PDF 문서 메타데이터 및 결정론적 타임스탬프 설정.
    pub metadata: PdfMetadata,
    /// PDF 직렬화 옵션(압축, XMP, 가독성 포맷).
    pub pdf: PdfOptions,
    /// 엄격 모드: 누락된 에셋·차단된 리소스·폰트 폴백 등 경고가 1건이라도 발생하면 `Err(RenderError::StrictModeFailed)` 반환.
    /// 기본값: `false`.
    pub strict: bool,
    /// 무한 페이지네이션 루프 방지 상한선. 기본값: `10_000`.
    pub max_pages: u32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            page_size: PageSize::A4,
            orientation: Orientation::Portrait,
            margins: Margins::ZERO,
            media: MediaType::Print,
            scale: 1.0,
            print_background: true,
            prefer_css_page_size: true,
            base_dir: None,
            base_url: None,
            resource_policy: None,
            metadata: PdfMetadata::default(),
            pdf: PdfOptions::default(),
            strict: false,
            max_pages: 10_000,
        }
    }
}
```

> **빌더 편의 메서드**: `RenderOptions::new()` 외에 `with_page_size`, `with_orientation`, `with_margins`, `with_media`, `with_scale`, `with_print_background`, `with_prefer_css_page_size`, `with_base_dir`, `with_base_url`, `with_resource_policy`, `with_metadata`, `with_pdf_options`, `with_strict`, `with_max_pages` 체이닝 메서드를 함께 제공한다.

#### 값 타입 정의 및 단위 변환 규약

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PageSize {
    A3,       // 297 x 420 mm  (841.89 x 1190.55 pt)
    A4,       // 210 x 297 mm  (595.28 x 841.89 pt) — Default
    A5,       // 148 x 210 mm  (419.53 x 595.28 pt)
    B4,       // 250 x 353 mm  (ISO B4)
    B5,       // 176 x 250 mm  (ISO B5)
    Letter,   // 8.5 x 11 in   (612.0 x 792.0 pt)
    Legal,    // 8.5 x 14 in   (612.0 x 1008.0 pt)
    Tabloid,  // 11 x 17 in    (792.0 x 1224.0 pt)
    Ledger,   // 17 x 11 in    (1224.0 x 792.0 pt)
    Custom { width_pt: f32, height_pt: f32 },
}

impl PageSize {
    pub const fn from_pt(width_pt: f32, height_pt: f32) -> Self { ... }
    pub const fn from_mm(width_mm: f32, height_mm: f32) -> Self { ... } // * (72.0 / 25.4)
    pub const fn from_in(width_in: f32, height_in: f32) -> Self { ... } // * 72.0
    pub const fn from_px(width_px: f32, height_px: f32) -> Self { ... } // * 0.75 (96 DPI CSS px)
    pub fn dimensions_pt(self, orientation: Orientation) -> (f32, f32) { ... }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Margins {
    pub top_pt: f32,
    pub right_pt: f32,
    pub bottom_pt: f32,
    pub left_pt: f32,
}

impl Margins {
    pub const ZERO: Self = Self { top_pt: 0.0, right_pt: 0.0, bottom_pt: 0.0, left_pt: 0.0 };
    pub const fn uniform_pt(pt: f32) -> Self { ... }
    pub const fn uniform_mm(mm: f32) -> Self { ... }
    pub const fn symmetric_mm(vertical_mm: f32, horizontal_mm: f32) -> Self { ... }
    /// `"15mm"`, `"10mm 20mm"`, `"12mm 16mm 12mm 16mm"`, `"0.5in"` 형식 파싱
    pub fn from_css_shorthand(spec: &str) -> Result<Self, RenderError> { ... }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum MediaType {
    #[default]
    Print,
    Screen,
}
```

#### `@page` CSS와 `RenderOptions` 우선순위 규칙

| 조건 | 페이지 크기 결정 | 페이지 여백 결정 | 근거 |
|---|---|---|---|
| `prefer_css_page_size = true` *(기본값)* | CSS `@page { size: ... }`가 있으면 CSS 값 사용, 없으면 `options.page_size` + `options.orientation` 적용. (`@page :first` 등 페이지별 크기 변경 허용) | CSS `@page { margin: ... }`가 명시된 변은 CSS 값, 미지정 변은 `options.margins` 폴백 (`0pt`) | Playwright `preferCSSPageSize: true` + WeasyPrint 기대 동작 일치 |
| `prefer_css_page_size = false` | 항상 `options.page_size` + `options.orientation` 강제 | CSS `@page` margin이 있으면 CSS 여백 사용, 없으면 `options.margins` *(단, CLI에서 `--margin`을 명시 지정한 경우는 옵션이 우선하도록 구분 가능)* | 인쇄 서비스/서버 템플릿 강제 규격화 |

#### PDF 메타데이터 및 바이트 결정론 규약 (`PdfMetadata`, `PdfOptions`)

`krilla 0.8.2`(`src/interchange/metadata.rs:313-410`, `src/serialize.rs`)는 `Metadata::creation_date(DateTime)`이 `None`일 때 현재 시각을 자동 삽입하지 않는다. 따라서 기본값을 `CreationDate::Omit`으로 두면 **동일 입력 + 동일 폰트 + 동일 옵션에서 매 실행 SHA-256이 바이트 단위로 동일한 결정론적 PDF**가 생성된다.

```rust
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct PdfMetadata {
    /// `None`이면 HTML `<title>` 요소 텍스트로 자동 채움.
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Vec<String>,
    /// `None`이면 `"nochrome <CARGO_PKG_VERSION>"` 사용.
    pub creator: Option<String>,
    /// `None`이면 `"nochrome <CARGO_PKG_VERSION> (krilla)"` 사용.
    pub producer: Option<String>,
    /// BCP-47 / RFC 3066 언어 태그. `None`이면 `<html lang="...">` 속성에서 자동 추출.
    pub language: Option<String>,
    /// 기본값: `CreationDate::Omit` (재현 가능한 결정론적 빌드/테스트 보장).
    pub creation_date: CreationDate,
    /// `None`이면 결정론적 ID 미설정 또는 `krilla` 기본 동작 사용.
    pub document_id: Option<String>,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CreationDate {
    #[default]
    Omit,
    Now,
    Fixed(PdfDateTime),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PdfDateTime {
    pub year: u16,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
    pub utc_offset_hour: Option<i8>,
    pub utc_offset_minute: u8,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct PdfOptions {
    /// 컨텐츠 스트림 Flate 압축 여부 (`krilla::SerializeSettings::compress_content_streams`). 기본값: `true`.
    pub compress: bool,
    /// XMP 메타데이터 스트림 포함 여부 (`krilla::SerializeSettings::xmp_metadata`). 기본값: `false`.
    pub xmp_metadata: bool,
    /// 사람이 읽기 쉬운 PDF 스트림 출력 여부 (`krilla::SerializeSettings::pretty`). 기본값: `false`.
    pub pretty: bool,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self { compress: true, xmp_metadata: false, pretty: false }
    }
}
```

### 3.4 보안 기본값 · `ResourcePolicy` · `ResourceLoader` Seam

외부 비신뢰 HTML(송장, 리포트, AI 생성 HTML)을 서버·CLI에서 렌더링할 때 SSRF(내부 메타데이터 `169.254.169.254`, `localhost`) 및 임의 파일 유출(`/etc/passwd`)을 원천 차단하기 위해 **기본값은 완전 오프라인 + 샌드박스**로 잠근다.

```rust
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RemoteAccess {
    /// 모든 `http://`, `https://` 요청 차단. (기본값)
    #[default]
    Deny,
    /// 허용 호스트 목록(소문자 정규화, `"*.example.com"` 와일드카드 서브도메인 지원)만 허용.
    AllowHosts(Vec<String>),
    /// 모든 공인(Public) IP 대상 HTTP/HTTPS 요청 허용 (`allow_private_ips` 정책 별도 적용).
    AllowAllPublic,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct ResourcePolicy {
    /// 원격 HTTP/HTTPS 접근 정책. 기본값: `RemoteAccess::Deny`.
    pub remote: RemoteAccess,
    /// 사설/루프백/링크로컬 IP(`127.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`,
    /// `169.254.0.0/16`, `::1`, `fc00::/7`, `fe80::/10`) 허용 여부. 기본값: `false`.
    /// DNS 조회 결과와 **모든 HTTP 리다이렉트 홉**에서 검증한다.
    pub allow_private_ips: bool,
    /// 로컬 `file://` 및 상대 파일 경로 허용 여부 (`base_dir` 설정 시 그 하위만 허용). 기본값: `true`.
    pub allow_local_files: bool,
    /// `data:` URI 허용 여부 (`max_asset_bytes` 제한 동일 적용). 기본값: `true`.
    pub allow_data_uris: bool,
    /// 단일 에셋 요청 타임아웃. 기본값: `5s`.
    pub timeout: std::time::Duration,
    /// 한 문서의 전체 외부 에셋 로딩 합산 타임아웃. 기본값: `15s`.
    pub total_fetch_timeout: std::time::Duration,
    /// 단일 에셋 최대 바이트 크기. 기본값: `16 MiB` (`16 * 1024 * 1024`).
    pub max_asset_bytes: usize,
    /// 한 문서에서 로드하는 모든 외부 에셋 총합 한도. 기본값: `64 MiB` (`64 * 1024 * 1024`).
    pub max_total_asset_bytes: usize,
    /// HTTP 리다이렉트 최대 횟수. 기본값: `5`.
    pub max_redirects: u8,
}

impl Default for ResourcePolicy {
    fn default() -> Self {
        Self {
            remote: RemoteAccess::Deny,
            allow_private_ips: false,
            allow_local_files: true,
            allow_data_uris: true,
            timeout: std::time::Duration::from_secs(5),
            total_fetch_timeout: std::time::Duration::from_secs(15),
            max_asset_bytes: 16 * 1024 * 1024,
            max_total_asset_bytes: 64 * 1024 * 1024,
            max_redirects: 5,
        }
    }
}
```

#### 로컬 파일 샌드박스 & 커스텀 `ResourceLoader` 인터페이스

1. **파일 시스템 샌드박스 불변식**:
   - `options.base_dir`가 `None`이면 모든 `file://` 및 상대 파일 경로를 즉시 `ResourceBlocked`로 거부한다.
   - `options.base_dir`가 `Some(root)`이면 `std::fs::canonicalize(root)`와 대상 파일 경로의 `std::fs::canonicalize(target)`를 비교해 `target.starts_with(canonical_root)`가 참인 경우에만 읽는다. 따라서 `../` 경로 탈출과 **샌드박스 바깥을 가리키는 심볼릭 링크(symlink escape)**를 동시에 차단한다.
2. **플러거블 `ResourceLoader` Seam**:
   - 서버/빌드 시스템(S3, 인메모리 VFS, 인증 프록시, 테스트 mock)이 `nochrome-core`에 커스텀 에셋 로더를 주입할 수 있는 단일 확장 지점이다.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ResourceKind {
    Stylesheet,
    Font,
    Image,
    Svg,
    Other,
}

#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct ResourceRequest {
    /// 정규화된 요청 URL 문자열 (`url::Url` 타입을 공개 API에 직접 노출하지 않아 semver 격리).
    pub url: String,
    pub kind: ResourceKind,
}

#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct ResourceResponse {
    pub bytes: Arc<[u8]>,
    pub content_type: Option<String>,
    pub final_url: Option<String>,
}

pub trait ResourceLoader: Send + Sync + 'static {
    fn load(&self, req: &ResourceRequest) -> Result<ResourceResponse, ResourceError>;
}

#[non_exhaustive]
#[derive(Debug, Clone, thiserror::Error)]
pub enum ResourceError {
    #[error("blocked by policy: {reason}")]
    Blocked { reason: String },
    #[error("resource size {actual_bytes} exceeds limit {limit_bytes}")]
    LimitExceeded { actual_bytes: usize, limit_bytes: usize },
    #[error("timed out after {timeout_ms} ms")]
    Timeout { timeout_ms: u64 },
    #[error("failed to load resource: {reason}")]
    LoadFailed { reason: String },
}
```

> **URL 타입 격리 근거**: 외부 크레이트 `url`의 메이저 버전 변경(2.x → 3.x)이 `nochrome-core`의 공개 semver 호환성을 깨지 않도록 `ResourceRequest::url`은 `String`으로 선언하고, 내부 구현(`nochrome-core`/`nochrome-layout`)에서만 `url::Url`로 파싱·검증한다.

### 3.5 출력 및 진단 구조체: `RenderOutput` · `RenderReport` · `RenderWarning`

```rust
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct RenderOutput {
    /// 생성된 PDF 바이너리(`%PDF-` 헤더로 시작).
    pub pdf: Vec<u8>,
    /// 페이지 메타데이터, 경고 목록, 성능/리소스 통계.
    pub report: RenderReport,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderReport {
    pub page_count: u32,
    pub pdf_bytes: usize,
    pub pages: Vec<PageInfo>,
    pub warnings: Vec<RenderWarning>,
    pub stats: RenderStats,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PageInfo {
    /// 1부터 시작하는 페이지 번호.
    pub index: u32,
    pub width_pt: f32,
    pub height_pt: f32,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderWarning {
    pub code: WarningCode,
    pub message: String,
    pub resource: Option<String>,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum WarningCode {
    ResourceBlocked,
    ResourceLimitExceeded,
    ResourceTimeout,
    AssetLoadFailed,
    FontFallback,
    FontDecodeFailed,
    UnsupportedCssRule,
    InvalidPageRule,
    MissingTitle,
}

#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderStats {
    pub total_ms: f64,
    pub parse_ms: f64,
    pub layout_ms: f64,
    pub paginate_ms: f64,
    pub pdf_emit_ms: f64,
    /// 실제 PDF에 서브셋·임베딩된 폰트 패밀리/이름 목록.
    pub fonts_used: Vec<String>,
    pub assets_loaded: u32,
    pub assets_blocked: u32,
    pub assets_failed: u32,
}
```

### 3.6 결정론적 에러 모델: `RenderError` & `ErrorCode`

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ErrorCode {
    InvalidOption,
    IoError,
    ResourceBlocked,
    ResourceLimitExceeded,
    ResourceTimeout,
    AssetLoadFailed,
    FontLoadFailed,
    LayoutFailed,
    PaginationFailed,
    PdfEncodeFailed,
    StrictModeFailed,
}

#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("invalid render option `{field}`: {reason}")]
    InvalidOption { field: &'static str, reason: String },

    #[error("I/O error ({context}): {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("resource blocked by policy: {url} ({reason})")]
    ResourceBlocked { url: String, reason: String },

    #[error("resource limit exceeded for {url}: {actual_bytes} bytes > {limit_bytes} bytes")]
    ResourceLimitExceeded {
        url: String,
        actual_bytes: usize,
        limit_bytes: usize,
    },

    #[error("resource request timed out after {timeout_ms} ms: {url}")]
    ResourceTimeout { url: String, timeout_ms: u64 },

    #[error("failed to load asset `{url}`: {reason}")]
    AssetLoad { url: String, reason: String },

    #[error("font initialization or loading failed: {reason}")]
    FontLoad { reason: String },

    #[error("HTML/CSS layout failed: {reason}")]
    Layout { reason: String },

    #[error("pagination failed: {reason}")]
    Pagination { reason: String },

    #[error("PDF encoding failed: {reason}")]
    PdfEncode { reason: String },

    #[error("strict mode failed with {count} warning(s): first = [{first_code:?}] {first_message}")]
    StrictModeFailed {
        count: usize,
        first_code: WarningCode,
        first_message: String,
        warnings: Vec<RenderWarning>,
    },
}

impl RenderError {
    pub fn code(&self) -> ErrorCode { ... }

    /// CLI 및 자동화 게이트용 결정론적 종료 코드 매핑:
    /// - `2`: CLI/옵션/파일 I/O 오류 (`InvalidOption`, `Io`)
    /// - `3`: 보안·네트워크 정책 차단 및 Strict 모드에서 정책 차단 경고가 포함된 경우
    /// - `1`: 파싱·레이아웃·폰트·페이지네이션·PDF 인코딩·일반 Strict 경고 실패
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::InvalidOption { .. } | Self::Io { .. } => 2,
            Self::ResourceBlocked { .. } | Self::ResourceLimitExceeded { .. } => 3,
            Self::StrictModeFailed { warnings, .. }
                if warnings.iter().any(|w| {
                    matches!(
                        w.code,
                        WarningCode::ResourceBlocked | WarningCode::ResourceLimitExceeded
                    )
                }) =>
            {
                3
            }
            _ => 1,
        }
    }
}
```

- **기본(Non-strict) 모드 vs Strict 모드 동작**: 외부 리소스(`<img>`, `@font-face`, `@import`)가 정책으로 차단되거나 404/타임아웃이 발생했을 때, 기본 모드(`strict = false`)에서는 브라우저의 `page.pdf()`처럼 대체 폴백으로 PDF 생성을 완료하되 `report.warnings`에 해당 `WarningCode`와 `resource` URL을 빠짐없이 기록한다. 단, `strict = true`이면 반환 직전에 `RenderError::StrictModeFailed`로 승격시켜 즉시 실패(`exit_code` 1 또는 3)한다. 입력 HTML 파일 자체를 못 읽거나 출력 파일 쓰기에 실패한 경우는 항상 즉시 `Err(RenderError::Io)`(`exit_code = 2`)다.

---

## 4. 스레드 세이프티 감사 (`blitz-dom 0.3.0-beta.6`) 및 v0.2 FFI 확장 계약

`fulgur`의 [2026-04-11 `blitz-dom 0.2.4` 스레드 세이프티 조사](https://github.com/fulgur-rs/fulgur/blob/main/docs/plans/2026-04-11-blitz-thread-safety-investigation.md)에서 드러난 문제들이 `blitz-dom 0.3.0-beta.6`에서 어떻게 변했는지 원문 크레이트 소스를 전수 검증했다.

### 4.1 `BaseDocument` (`0.3.0-beta.6`) `Send`/`Sync` 정적 감사 결과

| 구성 요소 | `0.2.4` 상태 | `0.3.0-beta.6` 실측 소스 근거 | `Send` | `Sync` | 비고 |
|---|---|---|---|---|---|
| `ShellProvider` | `!Send + !Sync` | `blitz-traits-0.3.0-beta.6/src/shell.rs:11` (`pub trait ShellProvider: Send + Sync + 'static`) | **Yes** | **Yes** | 수정 완료됨 |
| `NetProvider`, `NavigationProvider`, `DevtoolsProvider` | 일부 누락 | `blitz-traits/src/{net.rs:19, navigation.rs:10, devtools.rs:85}` 모두 `: Send + Sync + 'static` | **Yes** | **Yes** | 수정 완료됨 |
| `Node` | `unsafe impl Send + Sync` | `blitz-dom-0.3.0-beta.6/src/node/node.rs:145-146` (`unsafe impl Send/Sync for Node {}`) | **Yes** | **Yes** | DOM 트리 자체는 `Send+Sync` |
| **`HtmlParserProvider`** | `!Send + !Sync` | `blitz-dom-0.3.0-beta.6/src/html.rs:4` (`pub trait HtmlParserProvider`) + `document.rs:425` (`Arc<dyn HtmlParserProvider>`) | **No** | **No** | **`Send + Sync` bound 여전히 누락** |
| **`FontMetricsProvider`** | `!Send` | `stylo-0.24.0/device/servo.rs:44,63` (`pub trait FontMetricsProvider: Debug + Sync`, `Box<dyn FontMetricsProvider>`) | **No** | Yes | **`+ Send` bound 누락** |
| **`mpsc::Sender` / `Receiver<DocumentEvent>`** | `!Sync` | `blitz-dom-0.3.0-beta.6/src/document.rs:281-283` (`std::sync::mpsc`) | Yes | **No** | `Receiver`가 `!Sync` |
| `LAYOUT_CTX` / `thread_font_contexts` TLS | `parallel-construct` | `document.rs:306-308`, `resolve.rs:15-16` 모두 `#[cfg(feature = "parallel-construct")]` | — | — | 기본 비활성화로 TLS 미사용 |
| **`krilla::Document` (`0.8.2`)** | — | `krilla-0.8.2/src/serialize.rs:412-416` (`Rc`, `RefCell` 사용) | **No** | **No** | 단, `krilla::text::Font`는 `Arc` 기반 `Send + Sync` (`src/text/font.rs:25`) |

> **결론**: `BaseDocument`(및 `HtmlDocument`)와 `krilla::Document`는 **둘 다 정적 타입 레벨에서 `!Send + !Sync`**다. 따라서 **`Renderer` 구조체 안에 `BaseDocument`나 `krilla::Document`를 필드로 절대 저장하지 않으며**, 각 `render_html` 호출 스택 내부에서 생성하고 `resolve()` → `nochrome-ir` 추출 → `krilla` PDF 방출 → 즉시 drop하는 **무상태(stateless) 스레드별 문서 수명**을 강제한다. `unsafe impl Send`/`unsafe impl Sync`는 절대 작성하지 않는다 (`unsafe_code = "forbid"`).

### 4.2 런타임 동시성 돌파구 & `dup2` Stdout 트랩 완전 제거

1. **전역 스타일 락 없는 진정한 병렬성**:
   `blitz-dom-0.3.0-beta.6/src/config.rs:19-28`에서 `DocumentConfig::style_threading`의 기본값이 **`StyleThreading::Sequential`**로 바뀌었다. 공식 주석(`config.rs:15-20`)이 명시하듯 `Parallel`은 Stylo 전역 rayon 풀 락으로 프로세스 전체를 직렬화하지만, **`Sequential`은 전역 풀과 락을 완전히 우회하므로 N개 스레드가 각각 독립 `BaseDocument`를 동시에 파싱·스타일·레이아웃해도 서로 블로킹하지 않는다.**
2. **백그라운드/워커 스레드에서도 안전한 0-`dup2` 아키텍처**:
   `fulgur`가 한때 겪었던 프로세스 silent exit의 진짜 원인은 `blitz`의 버그가 아니라, `fulgur`가 `blitz-html 0.2.0`의 `println!("ERROR: {msg}")`를 가리려고 프로세스 전역 파일 디스크립터 `1`을 `dup2(2, 1)`로 덮어썼던 `suppress_stdout` 레이스였다.
   `blitz-html 0.3.0-beta.6`과 `blitz-dom 0.3.0-beta.6` 전체 소스를 감사한 결과:
   - `blitz-html 0.3.0-beta.6`: `println!`/`eprintln!`/`print!`/`dbg!` **0건**.
   - `blitz-dom 0.3.0-beta.6`: `#[cfg(test)]` 테스트 함수(`src/document.rs:3359,3384`)와 명시적 디버그 덤프 메서드(`src/debug.rs`, `src/util.rs`, `Node::print_tree`) 외에는 일반 파싱/스타일/레이아웃 경로에 stdout/stderr 출력이 **0건**이다.
   - **결정**: `nochrome`은 **`dup2` / `StdoutIsolator`를 절대 사용하지 않는다.** 대신 CI에 *"문법 오류가 다수 포함된 손상 HTML을 `nochrome - -o -`로 파이프했을 때 출력 첫 5바이트가 반드시 `b"%PDF-"`여야 한다"*는 회귀 테스트를 필수 탑재한다.

### 4.3 `FontContext` 재사용 및 `@font-face` 격리 아키텍처 (`fontique 0.13.0`)

`fontique-0.13.0/src/collection/mod.rs:246-280, 665-686`, `backend/fontconfig.rs:601`, `source_cache.rs:37-87`을 직접 감사해 다음 패턴을 확정했다.

1. **`parley::FontContext`는 `Send + Sync + Clone`이다**:
   - `CollectionOptions { shared: false, system_fonts }`로 생성하면 `System` 백엔드는 `Arc<Mutex<SystemFonts>>` + `Arc<FamilyNameMap>` + `Arc<GenericFamilyMap>`으로 공유되고, 커스텀/문서 등록 폰트 저장소인 `CommonData`는 값 복제(isolated)된다.
   - `SourceCache::new_shared()`는 내부에 `Arc<Mutex<Shared>>`를 들고 있어, 디스크에서 한 번 읽은 폰트 `Blob<u8>`을 모든 클론과 워커 스레드가 메모리 중복 없이 재사용한다.
2. **`Renderer` 내부 초기화 불변식**:
   - `Renderer::with_config` 시 단 1회 `base_font_ctx`를 구축한다:
     - `SourceCache::new_shared()`
     - `Collection::new(CollectionOptions { shared: false, system_fonts: config.fonts.use_system_fonts })`
     - **`include_bullet_font == true`이면 `blitz_dom::BULLET_FONT`를 반드시 직접 등록한다!** *(핵심 함정: `blitz-dom-0.3.0-beta.6/src/document.rs:472-495`에서 `DocumentConfig::font_ctx`가 `Some(...)`일 때는 `BULLET_FONT` 등록 분기를 건너뛴다!)*
     - `config.fonts.font_dirs` 및 `extra_fonts`를 사전 등록한다.
   - `Renderer::render_html` 호출마다 **`let doc_font_ctx = self.base_font_ctx.clone();`** 를 만들어 `DocumentConfig { font_ctx: Some(doc_font_ctx), media_type: Some(MediaType::print()), style_threading: StyleThreading::Sequential, .. }`로 넘긴다.
   - 이 패턴으로 얻는 3가지 이점:
     1. 시스템 폰트 재스캔 0회 (O(1) Arc 클론).
     2. 디스크 폰트 파일 바이트는 `SourceCache`를 통해 스레드 간 공유.
     3. 문서 A의 `<style>@font-face { font-family: "Brand"; ... }</style>`가 `CommonData`를 오염시키지 않으므로 동시 실행 중인 문서 B에 절대 새지 않는다.

### 4.4 v0.2 FFI & 비동기 통합 패턴 (`tokio` · `napi-rs` · `PyO3` · `MCP`)

| 대상 런타임 | 권장 실행 모델 | 핵심 계약 |
|---|---|---|
| **Tokio / HTTP 서버 / `nochrome-mcp` (`rmcp 3.12`)** | `let renderer: Arc<Renderer> = ...; tokio::task::spawn_blocking(move || renderer.render_html(&html, &opts)).await?` | 비동기 executor 스레드를 CPU-bound 레이아웃으로 막지 않으면서, `spawn_blocking` 워커 풀 내에서는 전역 락 없이 완전 병렬 실행. |
| **Node.js (`napi-rs 3.16`)** | `#[napi] pub struct AsyncRenderTask { renderer: Arc<Renderer>, html: String, options: RenderOptions }` (`Task` trait → libuv 스레드풀에서 `render_html` 실행, `Uint8Array` / `Buffer` 반환) | `[profile.release]`의 `panic = "unwind"` 필수. JS Promise 반환으로 메인 이벤트 루프 블로킹 없음. |
| **Python (`PyO3 0.30`)** | `py.detach(\|\| self.renderer.render_html(&html, &opts))` (PyO3 0.26+ GIL 해제 API) | GIL을 즉시 해제하므로 Python 멀티스레드 서버에서도 Rust 코어 수만큼 병렬 렌더링 가능. `RenderError`는 커스텀 Python 예외(`NochromeError`, `ResourceBlockedError`)로 매핑. |

> **필수 검증 테스트**: `nochrome-core` 단위 테스트에 컴파일 타임 `fn assert_send_sync<T: Send + Sync>() {}` 검사(`assert_send_sync::<Renderer>()`)와 **8스레드 동시 서로 다른 `@font-face` + Tailwind + 한글 문서 200회 병렬 렌더링 스트레스 테스트**를 포함한다.

---

## 5. `nochrome` CLI 인터페이스 명세

### 5.1 명령 형태 및 입출력(I/O) 규칙

v0.1 CLI는 `weasyprint`·`wkhtmltopdf`·`typst compile`의 직관성을 따라 **서브커맨드 없는 플랫 구조**를 기본 채택한다.

```text
nochrome [OPTIONS] <INPUT> [OUTPUT]
nochrome [OPTIONS] <INPUT> -o <OUTPUT>
```

1. **`INPUT` 규약**:
   - 로컬 HTML 파일 경로 또는 `-` (표준 입력 `stdin`에서 UTF-8 HTML 읽기).
   - `-` 입력 시 별도 `--base-dir`가 없으면 `base_dir = None`이 되어 모든 로컬 파일 접근이 차단된다.
2. **`OUTPUT` 및 `-o/--output` 규약**:
   - 위치 인자 `[OUTPUT]`과 `-o/--output <OUTPUT>`은 동시 지정 불가(`clap` `conflicts_with`).
   - 둘 다 생략한 경우:
     - `INPUT`이 파일(`foo.html`, `foo.htm`, `foo.xhtml`)이면 동일 디렉토리 `foo.pdf`로 자동 유도; 기타 확장자(`foo.txt`, `foo`)는 `foo.pdf`로 유도.
     - `INPUT`이 `-`이고 `stdout`이 **비-TTY(파이프/리다이렉트)**이면 자동으로 `stdout`으로 PDF를 출력한다(`cat doc.html | nochrome - > doc.pdf`).
     - `INPUT`이 `-`이고 `stdout`이 **TTY(대화형 터미널)**이면 바이너리 PDF가 터미널을 깨뜨리는 것을 막기 위해 **종료 코드 `2`**와 함께 `error: refusing to write binary PDF to a terminal; pass -o <FILE> or redirect stdout`를 `stderr`에 출력하고 즉시 종료한다.
   - `-o -`가 명시되었는데 `stdout`이 TTY인 경우도 동일하게 종료 코드 `2`로 거부한다(파이프/리다이렉트 강제).
   - 유도 또는 지정된 `OUTPUT` 경로가 `INPUT`과 동일한 파일을 가리키면(canonical path 비교) 원본 손실 방지를 위해 종료 코드 `2`로 거부한다.
3. **원자적 파일 쓰기 (Atomic Write)**:
   - 출력 대상이 일반 파일 경로인 경우, 대상 디렉토리 내 임시 파일(`.nochrome-<pid>-<rand>.tmp`)에 쓰고 `flush()` 후 `rename`으로 원자 교체한다(중간 크래시 시 0바이트/손상 PDF 잔존 방지).
   - 출력 대상이 특수 파일(`/dev/null`, FIFO, char device)인 경우 `symlink_metadata`/`file_type().is_file()` 분기로 직접 스트림 쓰기해 `rename` 실패를 방지한다.

### 5.2 CLI 전체 플래그 명세표

| 카테고리 | 플래그 | 단축 | 환경변수 | 기본값 | Playwright 대응 / 비고 |
|---|---|---|---|---|---|
| **입력/출력** | `<INPUT>` | — | — | *(필수, `--notices`·`--list-fonts` 제외)* | HTML 파일 경로 또는 `-` (stdin) |
| | `-o, --output <PATH>` | `-o` | — | 자동 유도 / `-`(stdin→pipe) | `[OUTPUT]` 위치 인자와 상호 배타; `-`는 stdout |
| **페이지/레이아웃** | `--page-size <SIZE>` *(별칭 `--format`)* | `-p` | — | `a4` | `a3`, `a4`, `a5`, `b4`, `b5`, `letter`, `legal`, `tabloid`, `ledger`, `WxH`(예: `210mmx297mm`, `8.5inx11in`) |
| | `--margin <SPEC>` | `-m` | — | `0` | CSS 단축 구문 1~4값(`15mm`, `"10mm 15mm"`, `"12mm 16mm 12mm 16mm"`). Playwright `margin` 대응 |
| | `--margin-top/right/bottom/left <LEN>` | — | — | `0` | 개별 변 오버라이드 (`mm`, `cm`, `in`, `pt`, `px`) |
| | `--landscape` | — | — | `false` | 가로 방향 (`Orientation::Landscape`) |
| | `--scale <FLOAT>` | — | — | `1.0` | `0.1 ..= 2.0` 범위 검증 |
| | `--print-background` / `--no-print-background` | — | — | **`true`** | **의도적 차이**: Playwright 기본값은 `false`이나 인쇄/Tailwind 배경은 사용자가 99% 기대하므로 `true` 기본 |
| | `--prefer-css-page-size` / `--no-prefer-css-page-size` | — | — | **`true`** | **의도적 차이**: Playwright 기본값은 `false`이나 `@page` CSS 지원의 핵심이므로 `true` 기본 |
| | `--media <print\|screen>` | — | — | `print` | `@media print` vs `@media screen` |
| **보안/리소스** | `--base-dir <DIR>` | — | — | `<INPUT>` 부모 / `None`(stdin) | 로컬 에셋 샌드박스 루트 지정 |
| | `--base-url <URL>` | — | — | `None` | 상대 URL 해석 기준 URL |
| | `--allow-remote` | — | — | `false` | 모든 공인 IP 원격 HTTP/HTTPS 허용 (`RemoteAccess::AllowAllPublic`) |
| | `--allow-host <HOST>` | — | — | *(빈 목록)* | 반복 가능. 지정 호스트만 허용 (`RemoteAccess::AllowHosts`), 콤마 구분 지원 |
| | `--allow-private-ips` | — | — | `false` | 사설/루프백 IP(`127.0.0.1`, `169.254.169.254` 등) 차단 해제(로컬 개발 서버 테스트 전용) |
| | `--timeout-ms <U64>` | — | — | `5000` | 단일 에셋 요청 타임아웃(ms) |
| | `--max-asset-mb <USIZE>` | — | — | `16` | 단일 에셋 최대 크기(MiB); 전체 한도는 `4x`(기본 64 MiB) |
| **폰트** | `--font-dir <DIR>` | `-f` | `NOCHROME_FONT_DIR` | *(빈 목록)* | 반복 가능 (env는 OS 경로 구분자 `:`/`;` 지원) |
| | `--no-system-fonts` | — | — | `false` | OS 시스템 폰트 비활성화 (결정론/컨테이너 재현용) |
| | `--list-fonts` | — | — | `false` | 사용 가능한 폰트 패밀리 목록 출력 후 종료 (`--json` 지원) |
| **메타/출력** | `--title <STR>` | — | — | `<title>` | PDF 제목 오버라이드 |
| | `--author <STR>` | — | — | `None` | PDF 저자 |
| | `--subject <STR>` | — | — | `None` | PDF 주제 |
| | `--keywords <CSV>` | — | — | `None` | 콤마 구분 키워드 |
| | `--lang <TAG>` | — | — | `<html lang>` | 문서 기본 언어 태그 |
| | `--creation-date <SPEC>` | — | `SOURCE_DATE_EPOCH` | `omit` | `omit`(결정론) \| `now` \| RFC3339/ISO8601 (`SOURCE_DATE_EPOCH` 설정 시 기본 `omit` 대신 epoch Unix timestamp 사용 가능) |
| | `--no-compress` | — | — | `false` | PDF 스트림 비압축 (`PdfOptions::compress = false`) |
| **Agent DX / 컴플라이언스** | `--json` | — | — | `false` | 기계 판독 JSON 진단 출력 (`schema_version: "1.0"`) |
| | `--strict` | — | — | `false` | 경고(`RenderWarning`) 1건 이상 시 실패 종료 |
| | `--quiet` | `-q` | — | `false` | `stderr` 비-에러 경고 출력 억제 (`--json`에는 계속 포함) |
| | `--notices` | — | — | `false` | 내장된 `THIRD_PARTY_NOTICES.md` 전문 출력 후 종료(오프라인 컴플라이언스) |
| | `--version` / `--help` | `-V` / `-h` | — | — | 버전 및 도움말 |

> **하네스/벤치마크 문서(`#3`)와의 정합 메모**: [`docs/research/verification-harness-and-benchmarks.md`](verification-harness-and-benchmarks.md) §5.1 표의 임시 표기(`nochrome render in.html out.pdf`)는 아직 CLI 확정 전 가칭이었으므로, 실제 `benchmarks/` 구현 시 확정된 플랫 문법 `nochrome in.html -o out.pdf`로 맞춘다.

### 5.3 `--json` 기계 판독 진단 출력 계약 및 스트림 분리 규칙

| 출력 대상 | `--json` 미지정 | `--json` 지정 |
|---|---|---|
| **파일 출력 (`out.pdf`)** | `stdout`: 비어 있음 / `stderr`: 경고·오류 메시지 | **`stdout`: 단일 JSON 객체** / `stderr`: 없음(또는 fatal clap parse 오류) |
| **표준 출력 파이프 (`-o -` 또는 stdin→pipe)** | `stdout`: `%PDF-...` 바이너리 / `stderr`: 경고·오류 | `stdout`: `%PDF-...` 바이너리 / **`stderr`: 단일 JSON 객체** *(stdout 바이너리 손상 방지)* |

#### 성공 시 JSON 스키마 (`schema_version: "1.0"`)

```json
{
  "schema_version": "1.0",
  "ok": true,
  "exit_code": 0,
  "output": "invoice.pdf",
  "page_count": 2,
  "pdf_bytes": 41280,
  "pages": [
    { "index": 1, "width_pt": 595.28, "height_pt": 841.89 },
    { "index": 2, "width_pt": 595.28, "height_pt": 841.89 }
  ],
  "warnings": [
    {
      "code": "resource_blocked",
      "message": "remote fetch denied by default offline policy; pass --allow-remote or --allow-host",
      "resource": "https://cdn.example.com/logo.png"
    }
  ],
  "stats": {
    "total_ms": 18.4,
    "parse_ms": 2.1,
    "layout_ms": 9.3,
    "paginate_ms": 2.6,
    "pdf_emit_ms": 4.4,
    "fonts_used": ["Inter-Regular", "NotoSansKR-Regular"],
    "assets_loaded": 2,
    "assets_blocked": 1,
    "assets_failed": 0
  }
}
```

#### 실패 시 JSON 스키마 (`exit_code`: `1` | `2` | `3`)

```json
{
  "schema_version": "1.0",
  "ok": false,
  "exit_code": 3,
  "output": "invoice.pdf",
  "error": {
    "code": "strict_mode_failed",
    "message": "strict mode failed with 1 warning(s): first = [ResourceBlocked] remote fetch denied by default offline policy",
    "resource": "https://cdn.example.com/logo.png"
  },
  "warnings": [
    {
      "code": "resource_blocked",
      "message": "remote fetch denied by default offline policy; pass --allow-remote or --allow-host",
      "resource": "https://cdn.example.com/logo.png"
    }
  ]
}
```

### 5.4 결정론적 종료 코드 (Exit Codes)

| 종료 코드 | 의미 | 해당하는 조건 |
|---|---|---|
| **`0`** | 성공 | PDF 생성 및 기록 완료 (`strict == false`이면 비치명적 경고가 있어도 `0`) |
| **`1`** | 렌더링 / 파싱 / 엄격 모드 일반 실패 | `Layout`, `Pagination`, `PdfEncode`, `FontLoad`, `AssetLoad`, `ResourceTimeout`, 또는 `--strict` 모드에서 일반 경고(`font_fallback`, `asset_load_failed` 등)로 중단 |
| **`2`** | CLI 인자 또는 파일 시스템 I/O 오류 | 잘못된 플래그(`clap` parse error 시 종료 코드 `2` 강제), `InvalidOption` (`--scale 5.0`), 입력/출력 파일 열기/쓰기 실패(`Io`), TTY stdout 거부 |
| **`3`** | 보안 정책 차단 실패 | `ResourceBlocked`, `ResourceLimitExceeded`, 또는 `--strict` 모드에서 `resource_blocked`/`resource_limit_exceeded` 경고가 1건 이상 포함된 경우 |

---

## 6. 릴리스 컴플라이언스 및 라이선스 게이트 (`deny.toml` + `THIRD_PARTY_NOTICES.md`)

`#2` 조사에서 확인한 핵심 원칙은 *"소스 파일 단위는 `MIT OR Apache-2.0`을 유지하되, 수정 없는 `stylo`/`cssparser`/`selectors`(`MPL-2.0`) 정적 링크만 허용하고 비인가 파일 단위 카피레프트나 GPL/AGPL/LGPL 유입은 CI에서 즉시 차단한다"*는 것이다.

이를 **전역 `allow = ["MPL-2.0"]` 대신 per-crate `[[licenses.exceptions]]` 스코프 제한**으로 구현하면, 향후 우연히 `MPL-2.0`인 무관한 유틸리티 크레이트가 전이 의존성으로 들어와도 CI가 즉시 경보를 울린다.

### 6.1 즉시 적용 가능한 `deny.toml` (`cargo-deny 0.22.x` 스키마 기준)

> **참고**: `cargo-deny 0.22.3`의 자체 MSRV는 `1.95.0`이므로, MSRV `1.92` 환경의 로컬/CI에서는 `EmbarkStudios/cargo-deny-action` 또는 사전 빌드 바이너리(`cargo-binstall cargo-deny`)로 실행한다.

```toml
# cargo-deny v2 schema (tested against cargo-deny 0.22.3 template)
[graph]
all-features = true
targets = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
]

[output]
feature-depth = 1

[advisories]
unmaintained = "workspace"
yanked = "deny"
ignore = []

[licenses]
confidence-threshold = 0.85
# 전역 허용은 순수 퍼미시브 라이선스만 등재 (GPL/AGPL/LGPL/MPL 전역 금지)
allow = [
    "MIT",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "Zlib",
]

# MPL-2.0은 #2에서 법적·기술적으로 감사된 Servo/Stylo/CSS 크레이트 15종에만 핀포인트 예외 허용
exceptions = [
    { allow = ["MPL-2.0"], crate = "app_units" },
    { allow = ["MPL-2.0"], crate = "cssparser" },
    { allow = ["MPL-2.0"], crate = "cssparser-color" },
    { allow = ["MPL-2.0"], crate = "cssparser-macros" },
    { allow = ["MPL-2.0"], crate = "dtoa-short" },
    { allow = ["MPL-2.0"], crate = "selectors" },
    { allow = ["MPL-2.0"], crate = "stylo" },
    { allow = ["MPL-2.0"], crate = "stylo_atoms" },
    { allow = ["MPL-2.0"], crate = "stylo_derive" },
    { allow = ["MPL-2.0"], crate = "stylo_dom" },
    { allow = ["MPL-2.0"], crate = "stylo_static_prefs" },
    { allow = ["MPL-2.0"], crate = "stylo_traits" },
    { allow = ["MPL-2.0"], crate = "to_shmem" },
    { allow = ["MPL-2.0"], crate = "to_shmem_derive" },
    { allow = ["MPL-2.0"], crate = "uluru" },
    # remote-fetch(ureq + rustls)의 루트 인증서 번들에 한정해 CDLA-Permissive-2.0 허용
    { allow = ["CDLA-Permissive-2.0"], crate = "webpki-roots" },
    { allow = ["CDLA-Permissive-2.0"], crate = "webpki-root-certs" },
]

# 참고: Cargo.lock 생성 시 `ring`의 다중 라이선스(ISC AND MIT AND OpenSSL) 스캔이
# 필요하다면 `[[licenses.clarify]]`로 해시 검증 후 추가한다.

[bans]
multiple-versions = "warn"
wildcards = "deny"
highlight = "all"
deny = [
    # 아키텍처 불변식 위반 차단 (#2 결정)
    { crate = "blitz-paint", reason = "nochrome bypasses blitz-paint/anyrender to preserve PDF ToUnicode & pagination" },
    { crate = "anyrender", reason = "anyrender::Glyph strips UTF-8 text ranges required for PDF" },
    { crate = "accesskit", reason = "disable blitz-dom/accessibility feature to avoid GUI bloat" },
    # AGPL / C-ABI 네이티브 SSL 차단
    { crate = "dssim", reason = "AGPL-3.0 copyleft; use image-compare (MIT) in xtask instead" },
    { crate = "openssl", reason = "use rustls (pure Rust, static musl compatible) instead" },
    { crate = "openssl-sys", reason = "avoid OpenSSL C toolchain dependency in FROM scratch builds" },
]
# blitz-dom 0.3.0-beta.6 (skrifa 0.49) vs krilla 0.8.2 (skrifa 0.42) 공존 예상 목록
skip = [
    # Cargo.lock 확정 후 버전 명시: { crate = "skrifa@0.42.0", reason = "used by krilla 0.8.2 while blitz-dom 0.3.0-beta.6 uses 0.49" }
]

[sources]
unknown-registry = "deny"
unknown-git = "deny"
allow-registry = ["https://github.com/rust-lang/crates.io-index"]
```

- **CI 검증 명령**:
  ```sh
  cargo deny --workspace --locked check licenses bans advisories sources
  ```
- **주의할 전이 크레이트 감사 포인트**: `Cargo.lock`을 처음 생성할 때 `cargo deny`와 `cargo xtask verify`에서 `xtask` 전용 의존성(`hayro`, `pdf-extract`, `lopdf`) 및 `ureq/rustls`(`ring`)에 추가 라이선스 예외나 `[[licenses.clarify]]`가 필요한지 1회 실측 후 확정한다. `blitz-dom 0.3.0-beta.6` 자체 그래프에 새로운 MPL-2.0 크레이트가 추가되지 않는 이상 위 15개 목록 외에는 허용하지 않는다.

### 6.2 `THIRD_PARTY_NOTICES.md` & `nochrome --notices` 자동 생성 파이프라인

1. **생성 도구**: **`cargo-about 0.9.3`** (`MIT OR Apache-2.0`, MSRV `1.88.0`) + `xtask` 래퍼 명령 **`cargo xtask notices`**.
2. **`about.toml` 정책**: `targets`를 `deny.toml`과 일치시키고 `no-workspace = true`로 설정하며, `accepted` 라이선스 목록을 `deny.toml`과 동일하게 유지한다.
3. **`about.hbs` 필수 포함 블록 3가지**:
   - **(a) Cargo 크레이트 라이선스 목록 & 전문**: `cargo-about`이 `Cargo.lock` 기준으로 자동 추출한 모든 제3자 크레이트 이름·버전·라이선스·저작권.
   - **(b) MPL-2.0 Section 3.2(a) 대응 소스 획득 안내 블록**:
     `stylo`, `cssparser`, `selectors` 등 위 15개 `MPL-2.0` 크레이트 각각의 **고정 버전(`Cargo.lock`), crates.io 패키지 URL, 업스트림 Git 저장소 URL(`servo/stylo`, `servo/rust-cssparser`)**, 그리고 `nochrome` 자체 코드(`MIT OR Apache-2.0`)는 `MPL-2.0`에 해당하지 않음을 명시.
   - **(c) 비-Cargo 내장 에셋 고지 (수동 감사 템플릿 고정 섹션)**:
     `blitz-dom-0.3.0-beta.6/src/lib.rs:33-34`에서 직접 확인한 바이너리 포함 에셋 2건은 `cargo-about`이 자동 감지하지 못하므로 `about.hbs` 상단에 영구 고정한다:
     - `blitz-dom/assets/default.css` (`User Agent Stylesheet`, Mozilla/Servo 파생 — **`MPL-2.0`**)
     - `blitz-dom/assets/moz-bullet-font.otf` (`Mozilla Bullet Font`, 목록 기호용 내장 폰트 — **`SIL OFL 1.1`**, `FontConfig::include_bullet_font`가 비활성화되지 않는 한 바이너리에 포함)
4. **바이너리 내장 및 CI 드리프트 차단**:
   - `crates/nochrome-cli`는 `include_str!("../../THIRD_PARTY_NOTICES.md")`(크기가 ~50 KB를 초과하면 `flate2` deflate 압축 `include_bytes!`로 임베딩해 15 MB 목표 예산 유지)로 `nochrome --notices` 명령을 오프라인에서 즉시 출력한다.
   - CI 게이트: `cargo xtask notices --check`가 `Cargo.lock` 기준 새로 생성한 고지 문자열과 저장소 커밋본 `THIRD_PARTY_NOTICES.md`를 바이트 단위 비교해 불일치 시 실패한다.
5. **릴리스 아카이브 및 Docker 이미지 동봉 체크리스트**:
   - GitHub Releases 아카이브(`.tar.gz` / `.zip`) 및 Docker 이미지(`/licenses/` 또는 `/usr/share/doc/nochrome/`)에 반드시 포함할 파일:
     `nochrome` (바이너리) + `LICENSE-MIT` + `LICENSE-APACHE` + `LICENSE-MPL-2.0` + `THIRD_PARTY_NOTICES.md` + `Cargo.lock`.

---

## 7. 미결정 선택지(Open Choices) · 후속 핸드오프 · Primary Sources

### 7.1 오픈 선택지 (구현 전/중 확정 권장 4건)

1. **사전 빌드 CLI 바이너리의 `remote-fetch` 기본 포함 여부**:
   - *권장*: `nochrome-cli` 기본 빌드에 `remote-fetch` (`ureq` + `rustls` + `webpki-roots`) 포함 (런타임에는 `--allow-remote` 없이는 100% 오프라인). `rustls`/`ring`으로 인한 바이너리 증가가 ~1.5–2.5 MB를 넘겨 15 MB 예산을 위협할 경우에만 `nochrome-cli-offline` 변형 분리 검토.
2. **`blitz-dom/complex-scripts` (`parley/complex-scripts`) 기본 활성 여부**:
   - `#5`(폰트·CJK 리서치)와 `#4`(스파이크)에서 `icu_segmenter` 사전 데이터 포함 시 바이너리 크기 증가량과 한국어 `word-break: normal`/`keep-all` 차이를 실측한 뒤 결정.
3. **`nochrome-ir`의 최종 Drawables/Box 구조체 세분화**:
   - `PaginationGeometryTable`, `<thead>` 호이스팅/복제, `box-shadow`/`gradient`/`border-collapse` 표현 방식은 `#4` 스파이크 실증 결과에 맞춰 세부 필드를 확정한다(`nochrome-core` 공개 API에는 영향 없음).
4. **`print_background = true` 및 `Margins::ZERO` 기본값 확인**:
   - Playwright `page.pdf()`(`printBackground: false`, `preferCSSPageSize: false`)와 의도적으로 다르게 `true`/`true`를 채택했으므로, README "Migrating from Playwright/Puppeteer" 섹션에 차이 표를 명시한다.

### 7.2 후속 티켓 핸드오프 체크리스트

- **Ticket `#4` (Pagination Spike)**:
  - [ ] `blitz-dom = "=0.3.0-beta.6"` (`default-features = false`, `svg` OFF) + `krilla = "0.8.2"` 최소 컴파일 및 `[profile.tiny]` 바이너리 크기 1차 실측.
  - [ ] `blitz-dom` `svg` feature를 끈 상태에서 인라인 `<svg>` 고유 크기 측정 및 `krilla-svg` 단일 경로 전달 검증.
- **Ticket `#5` (Font Resolution & Subsetting)**:
  - [ ] `Renderer`의 `FontContext` 캐시(`CollectionOptions { shared: false }` + `SourceCache::new_shared()` + `BULLET_FONT` 등록) 패턴으로 TTC(`AppleSDGothicNeo.ttc`, `NotoSansCJK.ttc`) + 가변 폰트 서브세팅 검증.
  - [ ] `PolicyNetProvider`가 `@font-face` 로컬/데이터 URI/원격 요청을 `ResourcePolicy`에 맞춰 필터링하는 경로 설계.
- **v0.1 워크스페이스 부트스트랩**:
  - [ ] 루트 `Cargo.toml`, `deny.toml`, `about.toml`, `about.hbs`, `crates/nochrome-{ir,layout,paginate,pdf,core,cli}`, `xtask` 생성.
  - [ ] `assert_send_sync::<Renderer>()`, 8스레드 동시 `@font-face` 격리 테스트, 손상 HTML `nochrome - -o -` `%PDF-` 시작 테스트, `cargo deny check` CI 연결.

### 7.3 Primary Sources & References

- **`blitz-dom 0.3.0-beta.6`, `blitz-html 0.3.0-beta.6`, `blitz-traits 0.3.0-beta.6`** (crates.io tarballs, 2026-11-27 배포):
  - `blitz-dom-0.3.0-beta.6/Cargo.toml.orig` (features, `skrifa = "0.49"`, `stylo = "0.24.0"`, `taffy = "0.16.0"`, `parley = "0.13"`)
  - `blitz-dom-0.3.0-beta.6/src/lib.rs:33-34` (`DEFAULT_CSS`, `BULLET_FONT = include_bytes!("../assets/moz-bullet-font.otf")`)
  - `blitz-dom-0.3.0-beta.6/src/config.rs:19-68` (`StyleThreading::Sequential` 기본값, `DocumentConfig`)
  - `blitz-dom-0.3.0-beta.6/src/document.rs:251-440, 465-554` (`BaseDocument` 필드, `font_ctx` 주입 시 `BULLET_FONT` 등록 스킵 동작)
  - `blitz-dom-0.3.0-beta.6/src/html.rs:4` (`HtmlParserProvider` `Send+Sync` 누락)
  - `blitz-dom-0.3.0-beta.6/src/node/node.rs:145-146` (`unsafe impl Send/Sync for Node`), `src/resolve.rs:15-16` (`parallel-construct` 게이트)
  - `blitz-traits-0.3.0-beta.6/src/{net.rs:19, navigation.rs:10, shell.rs:11, devtools.rs:85}`
- **`stylo 0.24.0` & `fontique 0.13.0` & `parley 0.13.0`** (crates.io tarballs):
  - `stylo-0.24.0/device/servo.rs:44,63` (`FontMetricsProvider: Debug + Sync`)
  - `fontique-0.13.0/src/collection/mod.rs:37-92, 246-280, 665-686`, `src/backend/fontconfig.rs:601`, `src/source_cache.rs:37-87`
- **`krilla 0.8.2` & `krilla-svg 0.8.1`** (crates.io tarballs):
  - `krilla-0.8.2/Cargo.toml` (`rust-version = "1.92"`, `skrifa = "0.42.0"`, `subsetter = "0.2.6"` `variable-fonts`)
  - `krilla-0.8.2/src/document.rs:227`, `src/serialize.rs:412-416`, `src/text/font.rs:25`, `src/interchange/metadata.rs:300-410`, `src/error.rs`
  - `krilla-svg-0.8.1/Cargo.toml` (`krilla` `simple-text` unification 확인)
- **CLI · HTTP · 컴플라이언스 · 에코시스템 1차 자료**:
  - `DioxusLabs/blitz`: [`Cargo.toml`](https://github.com/DioxusLabs/blitz/blob/main/Cargo.toml), [`deny.toml`](https://github.com/DioxusLabs/blitz/blob/main/deny.toml), [`docs/licensing.md`](https://github.com/DioxusLabs/blitz/blob/main/docs/licensing.md)
  - `fulgur-rs/fulgur`: [`2026-04-11-blitz-thread-safety-investigation.md`](https://github.com/fulgur-rs/fulgur/blob/main/docs/plans/2026-04-11-blitz-thread-safety-investigation.md), [`fulgur-cli/src/main.rs`](https://github.com/fulgur-rs/fulgur/blob/main/crates/fulgur-cli/src/main.rs)
  - `microsoft/playwright`: [`Page.pdf()` API Docs](https://github.com/microsoft/playwright/blob/main/docs/src/api/class-page.md)
  - `cargo-deny 0.22.3` (`deny.template.toml`, `MIT OR Apache-2.0`, MSRV `1.95.0`), `cargo-about 0.9.3`, `ureq 3.5.2`, `clap 4.6.10`, `thiserror 2.0.21`, `napi 3.16.3`, `pyo3 0.30.1`, `rmcp 3.12.1`
