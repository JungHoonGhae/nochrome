# Rust HTML+CSS→PDF 렌더링 코어 스택 및 라이선스 호환성 비교

- **이슈**: [JungHoonGhae/nochrome#2](https://github.com/JungHoonGhae/nochrome/issues/2) (`wayfinder:research`)
- **기준일**: 2026-12-03
- **조사 원칙**: 모든 크레이트 버전·MSRV·라이선스·기능·바이너리 크기는 crates.io API, GitHub 원문 `Cargo.toml`, 소스 코드, 공식 문서, GitHub Releases 아티팩트 등 1차 출처에서 직접 확인했다.

---

## 1. Executive Summary & 1순위 추천 스택

### 1순위 추천안

> **`blitz-dom 0.3.0-beta.6` + `blitz-html 0.3.0-beta.6` (`stylo 0.24+` · `taffy 0.16` · `parley 0.13+` · `fontique` · `html5ever 0.40`) 위에 자체 CSS Paged Media(`@page`) / Fragmentation 엔진과 직접 `krilla 0.8.2` (`krilla-svg 0.8.1`) PDF 방출기를 구축한다.**
>
> - **`blitz-paint` / `anyrender`는 의도적으로 사용하지 않는다.**
> - **`nochrome` 자체 코드는 `MIT OR Apache-2.0`을 유지**하되, `stylo` 계열의 **`MPL-2.0` 파일 단위 약한 카피레프트**를 공식 수용하고 `cargo-deny` + `THIRD_PARTY_NOTICES` + 릴리스 소스 접근 안내로 컴플라이언스를 자동화한다.

### 핵심 의사결정 근거 4가지

1. **Tailwind v3/v4 및 브라우저 패리티는 `stylo` 없이 현실적으로 불가능하다.**
   Tailwind v4는 `@layer`, `@property`, `oklch()`, `color-mix()`, CSS Nesting, `:is()`/`:where()`/`:has()`, CSS Custom Properties(`var()`)에 전면 의존한다. `stylo 0.24+`는 Firefox/Servo의 실제 CSS 엔진으로 해당 규격 전체를 즉시 제공한다. 반면 `cssparser` + `selectors` 위에 자체 캐스케이드를 작성한 기존 프로젝트(`sghtmltopdf`, `ferropdf`)는 예외 없이 `@layer`·`oklch`·`color-mix`·CSS Nesting·복잡한 스태킹 컨텍스트에서 탈락했다.
2. **“순수 `MIT OR Apache-2.0` (Zero `MPL-2.0`)”은 현실적인 대안이 아니다.**
   1차 검증 결과, `stylo`를 피하더라도 Rust 생태계의 모든 실용 CSS 파서/셀렉터 크레이트(`cssparser 0.38.0`, `selectors 0.43.0`, `lightningcss 1.0.0-alpha.72`)가 **전부 `MPL-2.0`**이다. 실제 조사한 5개 HTML→PDF 프로젝트(`blitz`, `fulgur`, `raikiri`, `sghtmltopdf`, `ironpress`, `ferropdf`) 중 `MPL-2.0` 전이 의존성을 피한 프로젝트는 **단 하나도 없다**. 한편 `MPL-2.0`은 파일 단위 약한 카피레프트(Sections 1.7, 3.1–3.3)로, `nochrome` 자체의 `MIT OR Apache-2.0` 듀얼 라이선스와 정적 바이너리 배포를 모두 허용한다.
3. **`blitz-paint` + `anyrender` 경유(가칭 `anyrender_krilla`)는 PDF 엔진에서 구조적 결함이 있다.**
   `anyrender::Glyph` (`crates/anyrender/src/types.rs:50`)는 `{ id: u32, x: f32, y: f32 }`만 전달하며 원문 UTF-8 문자열 및 바이트 클러스터 범위(`text_range`)를 폐기한다. 이 경로로는 `krilla`가 PDF `/ToUnicode` CMap(텍스트 검색·복사, 특히 한글/합자 클러스터, Tagged PDF)을 생성할 수 없고, 페이지 분할·반복 `<thead>`·`<a href>` 링크 주석·북마크도 표현할 수 없다. 따라서 `BaseDocument`의 레이아웃 결과(`taffy` + `parley::Layout`)를 직접 순회해 페이지네이션 후 `krilla`로 방출해야 한다.
4. **`fulgur` 래핑/포크보다 `blitz-dom 0.3.0-beta.6` 직접 조합이 우월하다.**
   `fulgur 0.41.0`의 기본 백엔드(`fulgur-blitz`)는 구형 `blitz-dom 0.2.4` (`stylo 0.8`, `taffy 0.9`, `parley 0.6`, `krilla 0.7.0`)에 묶여 있어 `border-collapse: collapse`, 네이티브 `MediaType::print()`, 런타임 `@font-face`, `writing-mode`가 빠져 있으며, 업스트림 자체가 `stylo`를 버린 자체 엔진 `raikiri (0.0.6)`로 교체 중이어서 레거시화 리스크가 크다. 반면 `blitz-dom 0.3.0-beta.6` (2026-11-27 배포, MSRV `1.91.0`)은 `MediaType::print()`, `border-collapse`, `writing-mode`, `@font-face` (`wuff` WOFF/WOFF2), `stylo 0.24+`, `taffy 0.16`, `parley 0.13+`를 모두 갖추고 있어 `nochrome`의 v0.1 목표에 정확히 부합한다.

---

## 2. 검증된 의존성 및 라이선스 매트릭스

### 2.1 핵심 크레이트 버전·라이선스 매트릭스 (2026-12-03 crates.io / GitHub 원문 기준)

| 계층 | 크레이트 | 최신 버전 (안정판) | 배포일 | MSRV | SPDX 라이선스 | 카피레프트 여부 | 1차 출처 |
|---|---|---|---|---|---|---|---|
| **DOM / HTML** | `blitz-dom` | `0.3.0-beta.6` (`0.2.4`) | 2026-11-27 | `1.91.0` *(main: `1.96.0`)* | `MIT OR Apache-2.0` | 자체 퍼미시브 *(전이 MPL-2.0 + 에셋 주의)* | [DioxusLabs/blitz](https://github.com/DioxusLabs/blitz/blob/main/packages/blitz-dom/Cargo.toml) |
| **DOM / HTML** | `blitz-html` | `0.3.0-beta.6` (`0.2.0`) | 2026-11-27 | `1.91.0` | `MIT OR Apache-2.0` | 없음 | [DioxusLabs/blitz](https://github.com/DioxusLabs/blitz/blob/main/packages/blitz-html/Cargo.toml) |
| **DOM / HTML** | `blitz-traits` | `0.3.0-beta.6` (`0.2.0`) | 2026-11-27 | `1.91.0` | `MIT OR Apache-2.0` | 없음 | [DioxusLabs/blitz](https://github.com/DioxusLabs/blitz) |
| **DOM / HTML** | `stylo_taffy` | `0.3.0-beta.6` (`0.2.0`) | 2026-11-27 | `1.91.0` | `MIT OR Apache-2.0 OR MPL-2.0` | `OR` 선택으로 퍼미시브 | [DioxusLabs/blitz](https://github.com/DioxusLabs/blitz) |
| **HTML 파서** | `html5ever` / `markup5ever` | `0.40.1` / `0.40.0` | 2026-09-14 | — | `MIT OR Apache-2.0` | 없음 | [servo/html5ever](https://github.com/servo/html5ever) |
| **CSS 엔진** | `stylo` (+ `stylo_dom`, `stylo_traits`, `stylo_atoms`) | `0.25.0` *(blitz beta.6: `^0.24`)* | 2026-11-30 | — | **`MPL-2.0`** | **파일 단위 약한 카피레프트** | [servo/stylo](https://github.com/servo/stylo/blob/main/style/Cargo.toml) |
| **CSS 셀렉터** | `selectors` | `0.43.0` | 2026-11-11 | — | **`MPL-2.0`** | **파일 단위 약한 카피레프트** | [servo/stylo](https://github.com/servo/stylo/blob/main/selectors/Cargo.toml) |
| **CSS 파서** | `cssparser` / `cssparser-color` | `0.38.0` / `0.6.0` | 2026-09-07 | — | **`MPL-2.0`** | **파일 단위 약한 카피레프트** | [servo/rust-cssparser](https://github.com/servo/rust-cssparser) |
| **레이아웃** | `taffy` | `0.16.1` | 2026-11-30 | — | `MIT` | 없음 | [DioxusLabs/taffy](https://github.com/DioxusLabs/taffy) |
| **텍스트/폰트** | `parley` / `fontique` | `0.14.0` *(blitz beta.6: `^0.13`)* | 2026-12-02 | — | `Apache-2.0 OR MIT` | 없음 | [linebender/parley](https://github.com/linebender/parley/blob/main/parley/Cargo.toml) |
| **텍스트/폰트** | `skrifa` / `read-fonts` | `0.50.0` / `0.47.0` | 2026-11-10 | — | `MIT OR Apache-2.0` | 없음 | [googlefonts/fontations](https://github.com/googlefonts/fontations) |
| **셰이핑** | `harfrust` | `0.16.2` | 2026-11-27 | — | `MIT` | 없음 | [harfbuzz/harfrust](https://github.com/harfbuzz/harfrust) |
| **줄바꿈** | `icu_segmenter` | `2.4.0` | 2026-10-22 | — | `Unicode-3.0` | 없음 (퍼미시브) | [unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| **WOFF2** | `wuff` | `0.2.10` | — | — | `MIT` | 없음 | [nicoburns/wuff](https://github.com/nicoburns/wuff) |
| **PDF 방출** | `krilla` / `krilla-svg` | `0.8.2` / `0.8.1` | 2026-06-04 | `1.92` | `MIT OR Apache-2.0` | 없음 | [LaurenzV/krilla](https://github.com/LaurenzV/krilla/blob/main/crates/krilla/Cargo.toml) |
| **PDF 저수준** | `pdf-writer` | `0.15.0` | 2026-05-27 | — | `MIT OR Apache-2.0` | 없음 | [typst/pdf-writer](https://github.com/typst/pdf-writer) |
| **폰트 서브셋** | `subsetter` | `0.2.6` | — | — | `MIT OR Apache-2.0` | 없음 | [typst/subsetter](https://github.com/typst/subsetter) |
| **SVG** | `usvg` / `resvg` | `0.50.0` *(krilla-svg: `0.47.0`)* | 2026-11-11 | — | `Apache-2.0 OR MIT` *(구버전 MPL에서 재라이선스됨)* | 없음 | [linebender/resvg](https://github.com/linebender/resvg) |
| **이미지** | `image` / `png` / `zune-jpeg` | `0.25.10` / `0.18.1` / `0.5.5+` | 2026-03-10 | — | `MIT OR Apache-2.0` *(zune-jpeg: `OR Zlib`)* | 없음 | [image-rs/image](https://github.com/image-rs/image) |
| **비교 대상** | `blitz-paint` / `anyrender` | `0.3.0-beta.6` / `0.15.1` | 2026-11-27 | `1.91.0` | `MIT OR Apache-2.0` | 없음 (`anyrender_krilla`는 crates.io 미존재 404) | [DioxusLabs/anyrender](https://github.com/DioxusLabs/anyrender) |
| **비교 대상** | `fulgur` | `0.41.0` | 2026-11-01 | `1.89.0` | `MIT OR Apache-2.0` | 전이 `MPL-2.0` (`stylo 0.8`, `cssparser 0.37`) | [fulgur-rs/fulgur](https://github.com/fulgur-rs/fulgur/blob/main/crates/fulgur-blitz/Cargo.toml) |
| **비교 대상** | `raikiri-dom` / `raikiri-html` | `0.0.6` *(repo: `0.0.7`)* | 2026-12 | `1.89.0` | `MIT OR Apache-2.0` | 전이 `MPL-2.0` (`cssparser 0.37`, `selectors 0.40`) | [fulgur-rs/raikiri](https://github.com/fulgur-rs/raikiri/blob/main/Cargo.toml) |
| **비교 대상** | `lightningcss` | `1.0.0-alpha.72` *(안정판 없음)* | 2026-07-20 | — | **`MPL-2.0`** | **파일 단위 약한 카피레프트** | [parcel-bundler/lightningcss](https://github.com/parcel-bundler/lightningcss) |
| **비교 대상** | `simplecss` / `css-parse` | `0.2.2` / `0.0.43` | 2025-01 / 2026-11 | — | `Apache-2.0 OR MIT` / `MIT` | 없음 (기능 극도로 제한) | [linebender/simplecss](https://github.com/linebender/simplecss) / [csskit/csskit](https://github.com/csskit/csskit) |

> **참고**: `krilla 0.8.2`의 전이 의존성 중 `tiny-skia-path 0.12.0` (`BSD-3-Clause`), `yoke 0.8.4` (`Unicode-3.0`), `xmlwriter 0.1.0` (`MIT`), `xmp-writer 0.3.3` (`MIT OR Apache-2.0`), `subsetter 0.2.6` (`MIT OR Apache-2.0`), `flate2` (`MIT OR Apache-2.0`) 모두 퍼미시브이며, `krilla` 자체는 `MPL-2.0` 의존성이 전혀 없다. 또한 과거 `MPL-2.0`이었던 `usvg`/`resvg`는 `linebender/resvg` 이관 이후 `Apache-2.0 OR MIT`로 재라이선스되었다.

---

### 2.2 CRITICAL LICENSE AUDIT: `MPL-2.0`이 `MIT OR Apache-2.0` 크레이트·정적 바이너리에 미치는 영향

#### 1) MPL-2.0의 법적 구조 (Mozilla Public License 2.0 1차 원문 & FAQ 기준)

- **파일 단위 약한 카피레프트 (File-Level Copyleft)**: [MPL-2.0 Section 1.7 ("Larger Work")](https://www.mozilla.org/en-US/MPL/2.0/) 및 Section 3.3에 따라, MPL 라이선스 소스 파일("Covered Software")과 별도 파일에 작성된 타 라이선스 코드(`MIT OR Apache-2.0` 또는 상용 독점 코드)를 결합한 결과물은 **"Larger Work"**로 취급된다.
- **Rust 정적 링크 허용**: LGPL과 달리 MPL-2.0은 정적 링크(static linking)와 동적 링크를 구분하지 않는다([Mozilla MPL 2.0 FAQ Q8–Q12](https://www.mozilla.org/en-US/MPL/2.0/FAQ/)). Rust의 `cargo build --release` 정적 단일 바이너리에 `stylo`를 링크해도 `nochrome` 자체의 소스 파일이나 `nochrome`을 사용하는 상용 애플리케이션 코드가 `MPL-2.0`으로 전염되지 않는다.
- **절대 금지 사항**: `stylo`/`cssparser`/`selectors`의 코드를 `nochrome`의 `.rs` 파일로 복사·붙여넣기(vendoring/inlining)하면 해당 파일이 `MPL-2.0` 적용 대상이 된다. 반드시 **수정 없는 외부 Cargo 크레이트 의존성**으로만 링크해야 한다.

#### 2) `DioxusLabs/blitz`의 실제 라이선스 감사 결과 (`docs/licensing.md`, 2026-10-07 리뷰)

`DioxusLabs/blitz`는 자체 코드를 `MIT OR Apache-2.0`으로 배포하면서 [`deny.toml`](https://github.com/DioxusLabs/blitz/blob/main/deny.toml)과 [`docs/licensing.md`](https://github.com/DioxusLabs/blitz/blob/main/docs/licensing.md)에서 `cargo-deny 0.20.2` 기준 전체 그래프(426~676개 크레이트)를 감사해 다음을 명시했다.

- **GPL / AGPL / LGPL 요구 크레이트**: **0건**. (`r-efi` 등은 `OR`로 MIT/Apache 선택 가능.)
- **MPL-2.0 단독(MPL-only) 라이브러리 크레이트 14개**:
  `app_units`, `cssparser`, `cssparser-macros`, `dtoa-short`, `selectors`, `stylo`, `stylo_atoms`, `stylo_derive`, `stylo_dom`, `stylo_static_prefs`, `stylo_traits`, `to_shmem`, `to_shmem_derive`, `uluru`.
- **숨겨진 비-Cargo 에셋 함정 (반드시 감사 필요!)**:
  `blitz/docs/licensing.md`가 지적한 핵심 주의점으로, `blitz-dom/assets/` 내부에 **MPL 라이선스 UA 스타일시트(`default.css` 등)**와 **Mozilla 불릿 폰트(`Mozilla_Bullet.bf`, Firefox 소스 기준 SIL OFL 1.1)**가 포함되어 있다. `cargo-deny`는 크레이트 메타데이터만 검사하므로 이 에셋의 고지는 별도로 챙겨야 한다.

#### 3) 배포 형태별 `nochrome` 의무 비교

| 배포 형태 | `nochrome` 라이선스 | `MPL-2.0` 준수 의무 | 실무 조치 |
|---|---|---|---|
| **소스 저장소 & crates.io 배포** | `MIT OR Apache-2.0` 유지 | `nochrome` 소스 파일은 MPL이 아니므로 추가 전염 없음. `README`/문서에 전이 의존성 중 `MPL-2.0` 크레이트가 포함됨을 명시 권장 | `deny.toml`로 GPL/AGPL/LGPL 차단, `MPL-2.0` 명시적 허용 및 사유 주석 |
| **정적 바이너리 (GitHub Releases / Homebrew) & Docker 이미지** | Larger Work (자체 코드 `MIT OR Apache-2.0` + 의존 크레이트 각 라이선스) | **MPL-2.0 Section 3.2(a)**: 수정하지 않은 MPL 컴포넌트라도 **바이너리 수령자에게 해당 MPL 크레이트의 정확한 대응 소스 코드 획득 방법(버전 고정 URL/저장소 + `Cargo.lock`)과 MPL-2.0 전문·저작권 고지**를 제공해야 함 | 릴리스 아카이브·Docker 이미지에 `THIRD_PARTY_NOTICES.md` (`cargo-about` 등으로 생성), `LICENSE-MPL-2.0`, `Cargo.lock`(고정 버전 소스 위치), `Mozilla_Bullet.bf` SIL OFL 고지 동봉 |
| **만약 `stylo` 등을 포크·수정할 경우** | 수정한 MPL 파일만 `MPL-2.0` | 해당 수정 소스를 `MPL-2.0`으로 공개 의무 발생 | v0.1에서는 `stylo`/`blitz-dom` 포크 없이 업스트림 크레이트만 사용 원칙 |

> **결론**: `fulgur` (`MIT OR Apache-2.0`), `blitz` (`MIT OR Apache-2.0`), `sghtmltopdf` (`MIT`), `ironpress` (`MIT`), `ferropdf` (`MIT`) 모두 동일하게 `MPL-2.0` 크레이트를 정적 링크하면서도 자체 프로젝트는 `MIT` 또는 `MIT OR Apache-2.0`으로 배포한다. 다만 `fulgur`는 현재 리포지토리에 `deny.toml`/`THIRD_PARTY_NOTICES`가 누락되어 있으므로, `nochrome`은 `blitz`의 모범 사례를 따라 **처음부터 `deny.toml` + `THIRD_PARTY_NOTICES` 자동 생성**을 CI에 포함해 컴플라이언스 완성도를 높인다.

---

## 3. 렌더링 코어 아키텍처 옵션 비교

### 3.1 종합 비교표

| 평가 항목 | **Option A (추천)**: `blitz-dom 0.3.0-beta.6` + 자체 `@page`/Fragmentation + 직접 `krilla 0.8.2` | **Option B1**: `fulgur 0.41.0` (`fulgur-blitz`) 래핑/포크 | **Option B2**: `raikiri 0.0.6` (`fulgur-raikiri`) 채택 | **Option C**: 순수 `MIT OR Apache-2.0` 자체 CSS 엔진 (Zero `MPL-2.0`) |
|---|---|---|---|---|
| **HTML5 파서** | `html5ever 0.40.1` (브라우저급) | `html5ever 0.35` (`blitz-html 0.2`) | `html5ever 0.40` | `html5ever 0.40.1` |
| **CSS 캐스케이드 / Tailwind v3·v4** | **최상 (`stylo 0.24+`)**: `@layer`, `@property`, `oklch`, `color-mix`, Nesting, `:has()`/`:where()`, `var()` 완비 | **중상 (`stylo 0.8`)**: Tailwind v3 우수, v4 일부 최신 구문·`border-collapse` 미지원 (`blitz-dom 0.2.4` 한계) | **중 (`cssparser`+`selectors` 자체 캐스케이드)**: Tailwind v4 미검증, 속성별 수동 구현 필요 | **최하**: `simplecss`/`css-parse`로 캐스케이드·셀렉터·`var()`·`calc()`·`@layer` 전면 직접 구현 필요 |
| **Flexbox / Grid / Table** | `taffy 0.16` + `blitz-dom 0.3` (`border-collapse` 지원) | `taffy 0.9` + `blitz-dom 0.2.4` (`border-collapse` 미지원) | `taffy 0.15` + 자체 테이블/페이지 흐름 | `taffy 0.16` (CSS→Taffy 매핑 전면 직접 작성) |
| **`@media print`** | **네이티브 지원** (`BaseDocument::set_media_type(MediaType::print())`) | 우회 구현 (구형 Blitz 어댑터) | 지원 | 직접 구현 |
| **`@page` & 페이지 분할 & 반복 `<thead>`** | **직접 구현 필요** (Ticket #4 스파이크로 검증) | **이미 구현됨** (단, 10,563줄 단일 파일 + `:right`·`running()` 버그 존재) | 구현 진행 중 (1급 페이지 모델, 스트리밍 지원) | 직접 구현 필요 |
| **한글/CJK & `@font-face`** | `parley 0.13+` + `fontique` + `icu_segmenter` + `blitz-dom` `@font-face`/`wuff` WOFF2 + `krilla` `subsetter` (Variable Font 포함) | `parley 0.6` + `krilla 0.7`, **런타임 `@font-face` 미지원** (수동 `-f` 번들링 의존) | `shodo 0.0.44` (초기 0.0.x 자체 텍스트 엔진, CJK 검증 미성숙) | `parley 0.14` + `krilla 0.8.2` 조합 가능 |
| **라이선스 (`MPL-2.0`)** | 자체 `MIT OR Apache-2.0` + 전이 `MPL-2.0` (14개 크레이트, 호환) | 자체 `MIT OR Apache-2.0` + 전이 `MPL-2.0` | 자체 `MIT OR Apache-2.0` + 전이 `MPL-2.0` (`cssparser`/`selectors`) | **유일하게 `MPL-2.0` 0개 가능** (현실성 없음) |
| **단일 바이너리 크기** | **~12–16 MB 비압축 / ~6–8 MB 압축** (목표 ~15MB 부합) | 실측 `.tar.gz` **8.12–9.36 MB** (`minijinja`·`lopdf` 포함) | ~10–15 MB 추정 | ~8–12 MB 추정 |
| **업스트림/유지보수 리스크** | **중** (`0.3.0-beta.6` API 변동 가능성 → 얇은 어댑터 크레이트로 격리) | **높음** (업스트림이 `blitz`에서 `raikiri`로 이관 중, `0.2.4` 고정) | **매우 높음** (`0.0.6` 프리알파, 1인/소수 주도, API 수시 변경) | **치명적** (12~24인월 CSS 엔진 재구현 늪) |
| **v0.1 MVP 달성 적합성** | **1순위 (최적 균형)** | 2순위 (참고 레퍼런스로만 활용) | 부적합 (v0.2+ 관망 대상) | 기각 |

---

### 3.2 `fulgur` (v0.41.0) 심층 해부: 무엇이 되고 무엇이 빠졌는가

`fulgur-rs/fulgur` (GitHub 99 stars, `MIT OR Apache-2.0`, 2026-11-01 `v0.41.0` 배포)는 현재 Rust 생태계에서 `blitz` + `krilla` 조합을 가장 깊게 프로덕션화한 프로젝트다. 원문 코드와 [`docs/css-support.md`](https://github.com/fulgur-rs/fulgur/blob/main/docs/css-support.md)를 분석한 결과는 다음과 같다.

#### 내부 아키텍처
- 워크스페이스 구성: `fulgur` (파사드) → `fulgur-core` (설정/에셋/태깅, `krilla 0.7.0`, `lopdf 0.45`, `minijinja`, `woff2-patched`) + `fulgur-blitz` (기본 백엔드) + **`fulgur-raikiri` (차세대 교체 백엔드, 개발 중)**.
- `fulgur-blitz` 파이프라인:
  1. `gcpm/parser.rs` (`cssparser 0.37` 기반): HTML/외부 CSS에서 `@page`, `position: running()`, `string-set`, `counter-*`, `bookmark-*`를 추출하고 원본 CSS에서 스트립(strip)해 `cleaned_css` 생성.
  2. `blitz-html 0.2` + `blitz-dom 0.2.4` (`stylo 0.8`, `taffy 0.9`, `parley 0.6`): `cleaned_css`로 스타일 해석 및 단일 무한 캔버스 레이아웃 수행.
  3. `pagination_layout.rs` (10,563줄): `BaseDocument`의 `final_layout`과 `parley::Layout` 줄 메트릭(`LineMetrics::min_coord`/`max_coord`)을 후처리 순회해 `PaginationGeometryTable` 생성 (블록·인라인 줄 분할, `break-before/after/inside: avoid`, orphans/widows, 반복 `<thead>`, Flex/Grid 병렬 행 co-split).
  4. `convert/` + `render.rs` (296KB): `Drawables` 추출 후 `krilla 0.7.0` / `krilla-svg 0.7.0`로 페이지별 PDF 방출 (`Parley` → `ShapedGlyph` → `krilla` 브릿지).

#### 현재 동작하는 기능 vs 누락·결함
- **동작함**: `@page` 크기(`A3`/`A4`/`A5`/`B4`/`B5`/`JIS-B4`/`JIS-B5`/`letter`/`legal`/`ledger` + `landscape`)·여백·margin boxes(`@top-*`/`@bottom-*`), `counter(page)`/`counter(pages)`, `target-counter()`/`leader()`, `break-*`, orphans/widows, `<thead>` 반복, `column-count` 다단, Flex/Grid 행 co-split, SVG 벡터, PNG/JPEG/GIF, TTC/WOFF2 폰트 번들링+서브세팅, PDF 북마크, Tagged PDF/PDF/UA-1, 바이트 결정론.
- **누락 및 구조적 한계 (`docs/css-support.md` 및 소스 확인)**:
  - **`border-collapse: collapse` 미지원**: `blitz-dom 0.2.4` 한계(`DioxusLabs/blitz#386`)로 인접 셀 테두리가 이중으로 그려짐 (인보이스·명세서 표에서 치명적).
  - **런타임 `@font-face` 미지원**: `fulgur-blitz`의 `net.rs`는 로컬 CSS(`file://`)만 처리하며, `@font-face` 파싱은 WPT 테스트 러너(`crates/fulgur-wpt/src/fonts.rs`)에만 존재한다. 실사용자는 CLI `-f` 또는 `AssetBundle`로 폰트를 수동 등록해야 한다.
  - **Tailwind 검증 부재**: 코드베이스 전체에서 `tailwind` 테스트/픽스처 0건, 구형 `stylo 0.8` 사용.
  - **알려진 GCPM/페인트 버그**: `position: running()` 요소가 margin box뿐 아니라 본문에도 중복 페인트됨, `@page :right` margin box 좌표 오류, `box-shadow: inset` 및 `text-shadow` 미지원, 인라인 박스 배경/테두리/그림자 미지원, 중첩 테이블 분할 불가, `writing-mode: vertical-*` 미지원.
  - **업스트림의 전략적 이탈**: `fulgur` 메인테이너가 `blitz-dom 0.2`의 스크린 지향 한계와 업그레이드 비용을 넘기 위해 **`fulgur-rs/raikiri` (`0.0.6`/`0.0.7`)**라는 자체 페이징 레이아웃 엔진(`html5ever` + `cssparser` + `selectors` + `taffy` + 자체 텍스트 엔진 `shodo 0.0.44`)을 새로 개발해 `fulgur-blitz`를 대체하려 하고 있다.

#### 래핑 vs 포크 vs 자체 파이프라인 판단
- **래핑 기각**: `fulgur`의 `Engine` API 뒤에 숨으면 `border-collapse`, `@font-face`, Tailwind v4, Chrome 픽셀 diff 수렴을 우리가 제어할 수 없고, `nochrome`만의 차별점도 사라진다.
- **포크 기각**: `fulgur-blitz`는 `blitz-dom 0.2.4`용 우회 코드와 `minijinja`/`lopdf`가 얽힌 30만 바이트급 모듈(`pagination_layout.rs` + `render.rs`)을 포함하며, 이를 `blitz-dom 0.3`으로 업그레이드하는 비용이 새 클린 파이프라인을 작성하는 비용보다 크다.
- **권장 전략**: **`fulgur`는 설계 레퍼런스(특히 `PaginationGeometryTable`, `AbsoluteColor::into_srgb_legacy` 색공간 변환, `ShapedGlyph::normalize_by_font_size` 방어 로직, `blitz` 스레드 세이프티 조사 결과)로만 참고**하고, `nochrome`은 **`blitz-dom 0.3.0-beta.6` + `krilla 0.8.2`** 위에 깨끗한 모듈 경계로 자체 파이프라인을 구축한다.

---

### 3.3 순수 `MIT OR Apache-2.0` 대안 스택(Zero `MPL-2.0`) 검토

`stylo` (`MPL-2.0`)를 배제하고 순수 퍼미시브(`MIT OR Apache-2.0`)만으로 현대 CSS(Tailwind v3/v4, CSS 변수, `@media print`, `@page`, pseudo-elements)를 처리할 수 있는지 1차 소스 기준으로 검증한 결과는 **명확한 "불가(비현실적)"**이다.

1. **대안으로 흔히 거론되는 크레이트들도 모두 `MPL-2.0`이다**:
   - `lightningcss 1.0.0-alpha.72`: **`MPL-2.0`** (또한 2026년 12월 현재까지 안정판 없이 `alpha` 상태이며 `parcel_selectors =0.28.3` 등 정확한 핀이 깨지는 문제가 `ironpress/Cargo.toml` 주석에 실증되어 있다).
   - `cssparser 0.38.0` / `cssparser-color 0.6.0`: **`MPL-2.0`**.
   - `selectors 0.43.0`: **`MPL-2.0`**.
2. **실제로 `MIT`/`Apache-2.0`인 CSS 파서의 현실**:
   - `simplecss 0.2.2` (`Apache-2.0 OR MIT`): CSS2 단순 파서. `@media`, `@layer`, `@page`, `calc()`, `var()`, `oklch()`, 복합 셀렉터(`:has()`, `:where()`, `:is()`, `:nth-child()`), CSS Nesting 전무.
   - `css-parse 0.0.43` (`MIT`, `csskit`): 초기 카나리 단계의 토크나이저/구문 파서일 뿐 셀렉터 매칭·특이도(specificity)·캐스케이드·상속·계산값(computed values) 엔진이 없다.
3. **구현 비용**: `css-parse` 위에 Tailwind v3/v4 호환 CSS 캐스케이드 + 셀렉터 매처 + 값 계산기(500+ 속성, shorthand 확장, `calc()`/`min()`/`max()`/`clamp()`, `var()` 순환 참조 해결, `oklch`/`color-mix` 색공간 연산, `@layer` 우선순위)를 처음부터 구현하면 최소 **12~24인월**이 소요되며, 이는 `nochrome` v0.1의 핵심 가치(빠른 Chrome 패리티 달성)와 정면 충돌한다.

---

## 4. 기존 Rust HTML→PDF 프로젝트 분석 (피해야 할 아키텍처 함정)

| 프로젝트 | 최신 버전 / 스타 / 라이선스 | 내부 스택 | 실무에서 Puppeteer/WeasyPrint를 대체하지 못한 핵심 한계 (1차 소스 근거) |
|---|---|---|---|
| **[gastongouron/ironpress](https://github.com/gastongouron/ironpress)** | `v1.7.0` / 572★ / `MIT` *(전이 `MPL-2.0`)* | `html5ever 0.40` + `lightningcss =1.0.0-alpha.72` + `parcel_selectors =0.28.3` + **자체 레이아웃(Block/Flex/Grid/Table)** + `harfrust 0.14` + `skrifa 0.48` + **자체 PDF 1.4 라이터** (`taffy`/`parley`/`krilla` 미사용) | 1. **의존성 취약성**: `Cargo.toml`에 `lightningcss =1.0.0-alpha.72`와 `parcel_selectors =0.28.3`을 정확 핀하지 않으면 패치 릴리스에서 컴파일이 깨진다고 명시.<br>2. **자체 레이아웃·PDF 라이터 유지보수 부담**: Flexbox/Grid/Table/SVG/PDF 1.4를 모두 수동 구현해 브라우저 CSS 엣지케이스에서 Chrome과 편차 발생.<br>3. **크기·CJK 성능 절벽**: C 릴리스 아카이브 **29.4–34.8 MB** + 별도 한국어 폰트 팩(`ironpress-font-cjk-kr.ttf`) **5.94 MB**, 공식 README 벤치마크에서 일반 보고서 15.9ms 대비 **200 CJK text-emphasis span 310ms**로 CJK 급락. |
| **[waka/sghtmltopdf](https://github.com/waka/sghtmltopdf)** | `v0.8.0` / 390★ / `MIT` *(전이 `MPL-2.0`)* | `html5ever 0.39` + `cssparser 0.37` + `selectors 0.39` + **자체 캐스케이드 & 자체 레이아웃** + `harfrust 0.12` + `skrifa 0.44` + `pdf-writer 0.12` + `svg2pdf 0.13` | 1. **의도된 CSS 서브셋 한계** ([`limitations.md`](https://github.com/waka/sghtmltopdf/blob/main/docs/src/appendix/limitations.md), [`properties.md`](https://github.com/waka/sghtmltopdf/blob/main/docs/src/supports/properties.md)): **WOFF/WOFF2 웹폰트 미지원**, **`linear-gradient()`·다중 배경 미지원**, `min-content`/`max-content`/`fit-content` 미지원, `z-index` 스태킹 컨텍스트 미지원(`position: relative`만), `display: inline-grid`/`subgrid`/`flow-root` 미지원, 다단(`column-count`)·세로쓰기 미지원.<br>2. **PDF 기능 누락**: PDF 북마크(아웃라인), Tagged PDF, PDF/A, GIF 미지원.<br>3. **바이너리 크기**: Linux musl gem 기준 **18.65 MB** (`svg-text`는 기본 비활성화 — 활성화 시 25개 크레이트 + 중복 `fontdb` 추가). |
| **[MoncefMak/ferropdf](https://github.com/MoncefMak/ferropdf)** | 미배포(crates.io 404, PyPI 전용) / 10★ / `MIT` *(전이 `MPL-2.0`)* | `html5ever 0.27` + `cssparser 0.31` + `selectors 0.25` + **자체 캐스케이드** + `taffy 0.5` + `cosmic-text 0.12` + `pdf-writer 0.10` + `svg2pdf 0.11` | 1. **Tailwind v4 완전 불가**: `crates/ferropdf-parse/src/css/parser.rs` 원문 검사 결과 `@layer` (0건), `oklch` (0건), `color-mix` (0건), CSS Nesting (0건) 전부 미구현. 자체 README에서도 "단순 문서 전용이며 WeasyPrint보다 CSS 커버리지가 훨씬 좁다"고 명시.<br>2. **구버전 크레이트 고착 & Python 중심**: `taffy 0.5`, `html5ever 0.27`, `pdf-writer 0.10` 등 1~2년 전 버전대이며 단독 Rust CLI/크레이트가 아닌 PyO3 Python 패키지 중심 설계. |

### `nochrome`가 피해야 할 4가지 아키텍처 막다른 길

1. **자체 CSS 캐스케이드 재구현의 롱테일 늪**: `cssparser`+`selectors`만 쓰고 속성을 수동 구현하면 Tailwind v4와 실무 HTML 템플릿을 만나는 순간 끝없는 미구현 속성 패치에 빠진다 → **`stylo` 채택으로 해결**.
2. **자체 Flexbox/Grid 레이아웃 또는 자체 저수준 PDF 라이터 작성**: `taffy`와 `krilla`를 우회하면 레이아웃·폰트 서브세팅·색공간·투명도·PDF/UA 버그를 모두 혼자 감당하게 된다 → **`taffy` (via `blitz-dom`) + `krilla` 채택으로 해결**.
3. **스크린 캔버스 추상화(`blitz-paint`/`anyrender`) 경유**: `anyrender::Glyph`의 텍스트 클러스터 소실과 단일 무한 캔버스 가정으로 인해 PDF 텍스트 검색·복사 및 페이지 분할이 근본적으로 깨진다 → **`BaseDocument`에서 직접 `krilla`로 방출**.
4. **레거시 `blitz-dom 0.2.x` 고정**: `border-collapse`, `MediaType::print()`, `@font-face`가 없는 `0.2.x`에 묶이면 우회 코드가 눈덩이처럼 불어난다 → **`blitz-dom 0.3.0-beta.6` 기반으로 출발하고 얇은 어댑터 모듈 뒤에 격리**.

---

## 5. 핵심 갭 분석: Pagination · Tailwind · CJK · 바이너리 크기

### 5.1 Tailwind v3 / v4 및 Chrome 픽셀 패리티 갭

| 영역 | `blitz-dom 0.3.0-beta.6` (`stylo 0.24+`) 제공 범위 | `nochrome` PDF 방출기(`krilla`)에서 직접 구현/매핑해야 할 항목 |
|---|---|---|
| **셀렉터 & 캐스케이드** | `@layer`, `@property`, CSS Nesting, `:is()`/`:where()`/`:has()`, `var()`, `calc()`, `@media print` (`set_media_type(MediaType::print())`) 모두 기본 제공 | `@page` 블록 및 `@page` 내 margin boxes(`@top-*`, `@bottom-*`), `position: running()` / `string-set`은 `stylo` 레이아웃에 자동 반영되지 않으므로 CSS 전처리 파서(`cssparser`) 또는 `stylo`의 `PageRule` 추출 계층 필요 |
| **색공간 (`oklch`, `color-mix`, `hsl`)** | `stylo`가 `AbsoluteColor`로 계산 완료 | **필수 주의 (`fulgur-xfzo` 교훈)**: `stylo`의 `AbsoluteColor::components`는 입력 색공간 그대로 유지되므로 반드시 `into_srgb_legacy()`로 sRGB 변환 후 `krilla`에 전달해야 함 (누락 시 `oklch`/`hsl` 색상 전면 왜곡) |
| **박스 페인트 (Tailwind 유틸리티)** | `ComputedValues`에 모든 스타일 존재 | `krilla` 표면 매핑 구현 대상: 배경색·다중 배경·`linear/radial/conic-gradient`, `border`(solid/dashed/dotted/double) + `border-collapse` 공유 테두리, `border-radius` + `overflow: hidden` 클리핑, `box-shadow`(outer/inset) 및 blur 근사, `opacity`(PDF 투명 그룹), `transform`(2D 아핀 행렬) |
| **이미지 & SVG** | `blitz-dom`은 `image`로 PNG/JPEG/GIF/WebP 디코딩 가능 | `krilla`는 PNG/JPEG/GIF/WebP 임베딩(`raster-images`) + `krilla-svg 0.8.1` (`usvg 0.47`) 벡터 SVG 임베딩 지원. **최적화 포인트**: `blitz-dom`의 `svg` feature(`usvg 0.50`)를 끄고 인라인/외부 SVG는 `krilla-svg` 단일 경로로 처리하면 바이너리 내 `usvg` 중복 컴파일을 제거할 수 있음 (단, SVG 고유 크기 측정 연동 검증 필요) |

### 5.2 Pagination / Fragmentation 갭 (→ Ticket #4 스파이크로 핸드오프)

- **핵심 사실**: `blitz-dom`과 `taffy 0.16`은 단일 무한 높이 뷰포트(scrolling canvas) 레이아웃만 수행하며 네이티브 CSS Fragmentation(페이지 분할)을 지원하지 않는다.
- **`fulgur`의 검증된 교훈 ([`2026-04-28-pagination-layout-spike.md`](https://github.com/fulgur-rs/fulgur/blob/main/docs/plans/2026-04-28-pagination-layout-spike.md))**:
  - `taffy::compute_child_layout`에 페이지 높이만큼 `available_space.height`를 제한해도 Taffy 블록 레이아웃 출력은 달라지지 않는다.
  - 따라서 `viewport = (page_content_width_px, page_content_height_px)`로 설정해 `stylo`가 `1vh = 1% of page height` 및 `@media print`를 정확히 해석하게 한 뒤, `BaseDocument::resolve()`로 계산된 `final_layout` 트리와 인라인 루트의 `parley::Layout` (`LineMetrics::min_coord` / `max_coord`)을 순회하여 **`PaginationGeometryTable` (노드 ID → 페이지별 Fragment 목록)**을 생성하는 2단계 모델이 `blitz`+`taffy` 스택에서 검증된 해법이다.
- **v0.1에서 반드시 검증해야 할 까다로운 분할 케이스**:
  1. **인라인 텍스트 줄 경계 분할**: `parley::Layout::lines()`의 정확한 줄 상하좌표(`min_coord`..`max_coord`) 기준으로 분할해 글자 수평 잘림 방지 + `orphans`/`widows` 준수.
  2. **테이블 행 단위 분할 & `<thead>` 반복**: `display: table-header-group` 높이를 페이지 잔여 공간에서 예약하고(고아 헤더 방지: 첫 데이터 행이 들어갈 공간이 없으면 테이블 전체를 다음 페이지로 이동), 연속 페이지 상단에 헤더 Fragment를 복제(`is_repeat = true`).
  3. **Flex / Grid 컨테이너 분할 (Tailwind 대시보드/카드 그리드)**: 동일 행(row)에 수평 배치된 Flex/Grid 형제 아이템들이 같은 페이지 Y 기준선을 공유하도록 병렬 분할(co-split)하거나 행 단위로 `break-inside: avoid` 적용.
  4. **`blitz-dom` 테이블 근사 한계**: `blitz-dom`은 테이블을 `taffy` Grid 트랙(`TableContext`)으로 변환해 계산하므로, 중첩 테이블(table-in-table) 분할이나 소스상 `<tbody>` 뒤에 선언된 `<thead>`의 자동 호이스팅은 별도 보정이 필요하다.

### 5.3 한글/CJK·웹폰트·서브세팅 갭 (→ Ticket #5 리서치로 핸드오프)

- **줄바꿈 (`icu_segmenter`)**: `parley 0.14` (`blitz-dom 0.3.0-beta.6`)는 `icu_segmenter` 기반 UAX #14 줄바꿈을 지원하며, `blitz-dom/complex-scripts` (`parley/complex-scripts`) feature로 CJK/태국어 등 사전 기반 분할을 선택 활성화할 수 있다(단, 사전 데이터 포함 시 바이너리 크기 증가폭을 Ticket #5에서 실측 필요; 한국어는 어절 공백 + `word-break: keep-all`/`break-all` 동작이 핵심).
- **폰트 브릿지 (`parley`/`fontique` → `krilla`)**:
  - `blitz-dom 0.3.0-beta.6`은 `skrifa ^0.49`를, `krilla 0.8.2`는 `skrifa 0.44`를 사용한다. 두 크레이트 간 직접 타입 공유 대신 `fontique`의 `Blob<u8>`(`Arc<[u8]>`) + `face_index`를 `krilla::text::Font::new(Data::from(...), face_index)`로 넘겨야 하며, TTC/OTC 컬렉션(macOS `AppleSDGothicNeo.ttc`, `NotoSansCJK.ttc`)의 인덱스 매핑 검증이 필수다.
  - `krilla 0.8.2`는 `subsetter = { version = "0.2.6", features = ["variable-fonts"] }`를 기본 내장하므로 한국어 대형 폰트(Pretendard, Noto Sans KR 등)에서도 사용된 글리프만 수십 KB 수준으로 서브세팅할 수 있다. 단, Variable Font 축 좌표(`normalized_coords`)가 `parley` → `krilla`로 전달될 때 굵기(weight)가 정상 인스턴스화되는지 검증이 필요하다.
  - **방어 로직 (`fulgur#639` 교훈)**: `font-size: 0`인 공백 억제 요소에서 `advance / font_size`가 `NaN`/`±Inf`를 PDF `Tm`/`TJ` 연산자로 흘리지 않도록 정규화 가드 필수.
- **`@font-face` & 15MB 컨테이너 전략**:
  - `blitz-dom 0.3.0-beta.6`은 `fetch_font_face` + `FontFaceOverrides` + `wuff` (순수 Rust WOFF/WOFF2 디코더, `MIT`)를 내장해 로컬/데이터 URI `@font-face`를 지원한다.
  - `FROM scratch` / `distroless` 컨테이너에는 시스템 폰트가 0개이므로, `ironpress`처럼 `cjk-kr.ttf` (5.94 MB)를 바이너리에 정적 내장할지, Docker 레이어(`/usr/share/fonts`)로 분리할지, `--font-dir` 명시 정책을 택할지를 Ticket #5에서 확정해야 한다.

### 5.4 빌드 시간 · MSRV · 단일 바이너리 크기 (~15MB 목표 검증)

- **MSRV**: `blitz-dom 0.3.0-beta.6` (`1.91.0`) + `krilla 0.8.2` (`1.92`) 조합의 최소 요구 버전은 **Rust `1.92+`** (로컬 검증 환경 `rustc 1.94.1`에서 즉시 빌드 가능). 단, `DioxusLabs/blitz` `main` git HEAD는 `1.96.0`을 요구하므로 crates.io 릴리스(`=0.3.0-beta.6`) 핀을 권장한다.
- **바이너리 크기 근거 (GitHub Releases 실측)**:
  - `fulgur v0.41.0` (`blitz-dom` + `stylo` + `taffy` + `parley` + `krilla` + `usvg` + `lopdf` + `minijinja` + `clap` 전부 포함):
    - `aarch64-apple-darwin.tar.gz`: **8.12 MB**
    - `x86_64-unknown-linux-musl.tar.gz`: **9.36 MB** (정적 musl)
  - `nochrome` 최적화 여지:
    - `blitz-dom`에서 불필요한 기본 feature(`accessibility`, `file-input`, `custom-widget`, `svg`) 제거 (`default-features = false, features = ["woff", "system-fonts", "text-transform-icu"]`).
    - `minijinja`, `lopdf`, `blitz-paint`, `vello`/`wgpu` 미포함.
    - `DioxusLabs/blitz`의 `[profile.tiny]` 패턴 적용: 전체 `opt-level = "s"` (또는 `"z"`), `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`, 핫패스 크레이트(`taffy`, `harfrust`, `skrifa`)만 `opt-level = 3`.
    - **추정 결과**: 폰트 미내장 기준 **비압축 단일 바이너리 ~12–16 MB (압축 ~5–7 MB)**로 v0.1 목표(~15MB) 달성 가능. (단, CJK 폰트 내장 시 +6 MB 이상 증가하므로 컨테이너 레이어 분리가 유리.)
- **빌드 시간 리스크**: `stylo` + `icu_segmenter` + `taffy` + `parley` + `krilla` 클린 릴리스 빌드는 1~3분 소요. 개발 시 `[profile.dev.package."*"] opt-level = 2, debug = false` (raikiri 검증 패턴) 적용으로 증분 빌드·테스트 속도 확보.

---

## 6. 핵심 리스크 및 후속 티켓 핸드오프

### 주요 기술 리스크와 완화책

1. **`blitz-dom 0.3.0-beta.6` 베타 API 변동 리스크**: `0.3.0` 정식 전 API 변경 가능성이 있으므로, `nochrome` 워크스페이스 내부에 `nochrome-layout` (또는 `blitz_adapter`) 크레이트를 두어 `blitz_dom`/`stylo` 타입이 외부 공개 API나 페이지네이션/PDF 모듈로 누수되지 않도록 격리한다.
2. **스레드 세이프티 확인 필요**: `fulgur`의 [2026-04-11 Blitz 스레드 세이프티 조사](https://github.com/fulgur-rs/fulgur/blob/main/docs/plans/2026-04-11-blitz-thread-safety-investigation.md)에서 `blitz-dom 0.2.4` 자체는 사실 thread-safe했으나(`suppress_stdout`의 `dup2` 레이스가 원인이었음), `BaseDocument`가 정적 타입 레벨에서 `Send + Sync`를 만족하지 못하는 지점(`ShellProvider`, `HtmlParserProvider`, `FontMetricsProvider`)이 존재한다. `blitz-dom 0.3.0-beta.6`에서도 서버 멀티스레드 사용 시 문서별 스레드 로컬 또는 `spawn_blocking` 패턴을 확인해야 한다.
3. **`skrifa` / `usvg` 버전 이원화**: `blitz-dom 0.3.0-beta.6` (`skrifa 0.49`, `usvg 0.50`)과 `krilla 0.8.2` (`skrifa 0.44`, `usvg 0.47`)의 버전 차이는 Cargo에서 공존 가능하나 바이너리 크기를 늘린다. `blitz-dom`의 `svg` feature 비활성화 가능 여부를 Ticket #4에서 검증한다.

### Ticket #4 (Pagination Prototype Spike) 핸드오프 항목

- [ ] `blitz-dom = "=0.3.0-beta.6"` + `blitz-html = "=0.3.0-beta.6"` + `krilla = "0.8.2"` 최소 스파이크 컴파일 및 로컬 `rustc 1.94.1` 빌드/바이너리 크기 실측.
- [ ] `BaseDocument::set_media_type(MediaType::print())` 적용 시 `@media print` 및 Tailwind `print:*` 유틸리티가 정상 반영되는지 확인.
- [ ] `stylo`의 `PageRule` 접근 vs `cssparser` 전처리 스트립 중 `@page` + margin boxes 추출에 더 깔끔한 경계 결정.
- [ ] 2페이지 이상 Tailwind(Flex/Grid) + 한글 + 긴 `<table>` 문서로 `PaginationGeometryTable` 검증:
  - `parley::Layout::lines()` 기준 줄 잘림 방지
  - `break-inside: avoid` 및 `<thead>` 반복 (고아 헤더 방지 포함)
  - Tailwind `grid-cols-2` / `flex` 카드 행의 페이지 경계 co-split 동작
  - `AbsoluteColor::into_srgb_legacy()` 적용으로 Tailwind v4 `oklch()` 색상이 Headless Chrome과 일치하는지 픽셀 diff 확인.
- [ ] `blitz-dom`에서 `svg` feature를 껐을 때 인라인 `<svg>`의 박스 크기(`width`/`height`/`viewBox`)를 `taffy`에 넘기고 페인트는 `krilla-svg`로만 수행하는 패턴 검증.

### Ticket #5 (Font Resolution & Subsetting Strategy) 핸드오프 항목

- [ ] `fontique` (`parley 0.13+`)와 `krilla 0.8.2` (`Font::new` + `subsetter 0.2.6` `variable-fonts`) 간 한글 TTC (`AppleSDGothicNeo.ttc`, `NotoSansCJK.ttc`) 및 가변 폰트(`PretendardVariable.woff2`) 연동·서브세팅 결과 PDF 크기 및 텍스트 복사(`/ToUnicode`) 검증.
- [ ] `blitz-dom/complex-scripts` (`parley/complex-scripts` → `icu_segmenter` 사전 데이터) ON/OFF 시 한국어 줄바꿈(`word-break: normal` vs `keep-all` vs `break-all`) 품질과 바이너리 크기 증가량 실측.
- [ ] `blitz-dom`의 `NetProvider`에서 `@font-face`의 `file://`·상대 경로·`data:` URI는 기본 허용하되 경로 탈출(`../`) 및 `http(s)://` 원격 요청은 기본 차단(명시적 플래그로만 허용)하는 보안 경계 설계.
- [ ] `FROM scratch` / `distroless` (~15MB) 컨테이너의 한글 폰트 폴백 전략 결정 (바이너리 미내장 + 최소 서브셋/경량 Docker 폰트 레이어 vs `--font-dir`).
- [ ] `blitz-dom/assets/` 내 `Mozilla_Bullet.bf` (SIL OFL) 및 MPL UA 스타일시트 고지 포함 방안 확정.
