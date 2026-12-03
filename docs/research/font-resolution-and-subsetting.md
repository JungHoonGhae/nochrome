# 폰트 해석·서브세팅 전략 및 `@font-face` 보안·15MB 컨테이너 폴백 설계

- **이슈**: [JungHoonGhae/nochrome#5](https://github.com/JungHoonGhae/nochrome/issues/5) (`wayfinder:research`)
- **기준일**: 2026-12-03
- **검증 환경**: macOS 26.5.2 (Apple M4 Max `arm64`), `rustc 1.94.1`, Poppler `26.03.0` (`pdfinfo`, `pdffonts`, `pdftotext`)
- **조사 원칙**: 모든 크레이트 버전·API 동작·바이너리 크기·라이선스 조항은 crates.io 릴리스 소스(`~/.cargo/registry/src/` 및 GitHub 태그 원문 `v0.3.0-beta.6`, `krilla-v0.8.2`, `v0.14.0`, `v0.2.6`), 로컬 폰트 스모크 바이너리(`/tmp/nochrome-font-smoke`) 실측, 그리고 업스트림 `OFL.txt`/`LICENSE` 원문에서 직접 검증했다.

---

## 1. Executive Summary & v0.1 핵심 결정 요약

### 한눈에 보는 아키텍처 결정 매트릭스

| 영역 | v0.1 확정 전략 | 핵심 근거 및 실측 수치 |
|---|---|---|
| **1. `fontique` ↔ `krilla` 브릿지 & 서브세팅** | `parley::FontData`의 `Blob<u8>`(`Arc`)을 `krilla::Data::from(...)`으로 **Zero-Copy** 공유하고, 캐시 키를 **`(blob_id, face_index, var_coords_bits)`** 복합 키로 구성하며 가변 폰트는 `fvar`/`avar` 역변환으로 **`Font::new_variable`**에 전달한다. | 공식 예제(`krilla/examples/parley.rs:79-81`)의 `blob_id` 단독 키 버그로 `AppleSDGothicNeo.ttc`(55.37 MB)의 Bold/Heavy가 Regular로 붕괴(`5,482 B`, 1폰트)되는 것을 실측 확인. 복합 키 적용 시 3개 웨이트 모두 별도 CID Type 0C 서브셋(`9,148 B`)으로 방출. `NotoSansKR[wght].ttf`(기본값 `100` Thin)도 `Font::new_variable`로 300/400/700 인스턴스화(`12,073 B`) 및 `pdftotext` `\u{FFFD}` **0건** 검증 완료. |
| **2. `blitz-dom/complex-scripts`** (`parley` → `icu_segmenter`) | **v0.1 기본 OFF**, 선택 Cargo feature(`complex-scripts`)로만 제공. | 실측 LTO stripped 릴리스 바이너리 크기: OFF **`7,226,736 B` (6.89 MiB)** vs ON **`11,041,040 B` (10.53 MiB)** — **`+3,814,304 B` (+3.64 MiB, +52.8%)** 증가(gzip-9 기준 `+2.34 MiB`, `+71.9%`). 반면 한국어(`normal`/`keep-all`/`break-all`), 한영+URL+문장부호 혼합, 일본어, 중국어 줄바꿈은 **100% 동일**(태국어만 사전 분할 차이). |
| **3. `@font-face` 리소스 로딩 & 보안 경계** | **`ResourcePolicy::Offline` 기본값**: `data:` URI와 `--base-dir` `canonicalize` 샌드박스 내부 `file://`/상대경로만 허용, `http(s)://` 기본 차단(`--allow-remote`로 옵트인 + SSRF/타임아웃/용량 제한). | `blitz-dom`의 `FontFaceHandler`는 `NetHandler::error()` 미구현 및 `pending_critical_resources` 미추적 → 자체 `NochromeNetProvider`가 in-flight 카운트·`DiagnosticsSink`·차단 경고를 직접 관리해야 함. 차단 시 패닉/행 없이 구조화된 경고 후 폴백 폰트로 지속(`--strict-resources`로 엄격 종료 선택). |
| **4. 15 MB Docker 한글/CJK 전략** | 바이너리 자체에는 CJK 폰트 **미내장** + Linux 컨테이너 빌드에서 `yeslogic-fontconfig-sys` 동적 링크 제거(순수 Rust `--font-dir`/시스템 경로 스캐너 + `wuff` WOFF2 선해제 + 명시적 generic/script fallback 바인딩). Docker는 **`nochrome:slim` (~7–16 MB)** 과 **`nochrome:kr` (+1.74–3.34 MB 폰트 레이어, ~16–20 MB)** 2-티어 제공. | Linux에서 `fontique/system` 기본값은 `libfontconfig.so.1` 동적 링크를 요구해 `scratch`/`distroless`에서 크래시하거나 `dlopen` 실패 시 폰트를 0개 발견함. 바이너리 미내장으로 ~15 MB 목표를 지키고, `nochrome:kr`에는 무수정 `Pretendard` + `JetBrains Mono` (`SIL OFL 1.1`) 레이어를 얹음. GID `0`(`.notdef`) 발생 시 토부 경고 및 `--fail-on-missing-glyphs` 제공. |
| **5. 비-Cargo 내장 에셋 & 라이선스 준수** | `Cargo.lock` + `THIRD_PARTY_NOTICES.md`에 `default.css`(`MPL-2.0`), `moz-bullet-font.otf`(`SIL OFL 1.1`), `krilla/icc/*.icc`(`CC0-1.0`), 컨테이너 폰트 `OFL.txt`(RFN 준수) 명시 포함. | `cargo-deny`는 `include_str!`/`include_bytes!` 에셋과 `/usr/share/fonts`를 검사하지 못함(`blitz/docs/licensing.md`). `moz-bullet-font.otf`는 내부 `name` 테이블에 라이선스 문구가 없으나 Firefox `Mozilla_Bullet.bf` 원문 기준 `SIL OFL 1.1`임. |

---

## 2. `fontique` (`parley 0.13.0`) ↔ `krilla 0.8.2` (`subsetter 0.2.6`) 연동 및 서브세팅 검증

### 2.1 실측 의존성 그래프 및 크레이트 버전 분기 (`Cargo.lock`)

`rustc 1.94.1` 환경에서 `blitz-dom = "=0.3.0-beta.6"` + `blitz-html = "=0.3.0-beta.6"` + `krilla = "0.8.2"`를 실제로 해석한 `/tmp/nochrome-font-smoke/Cargo.lock`의 폰트·텍스트 관련 크레이트 버전은 다음과 같다.

| 계층 | 크레이트 | 실측 버전 | 소속 경로 | 비고 |
|---|---|---|---|---|
| DOM / HTML | `blitz-dom`, `blitz-html`, `blitz-traits` | `0.3.0-beta.6` | Layout / `@font-face` | `parley ^0.13`, `wuff` 사용 |
| 텍스트 레이아웃 | `parley`, `parley_engine`, `fontique` | **`0.13.0`** | Layout / 폰트 DB | `parley 0.14.0`은 `rustc 1.96` 요구로 자동 배제됨 |
| 텍스트 유틸 | `parlance` | `0.1.1` | `FontFamily`, `NormalizedCoord` | `0.1.2`는 `rustc 1.96` 요구 |
| 셰이핑 | `harfrust` | `0.15.0` | OpenType/AAT 셰이핑 | `parley_engine 0.13.0` 의존 |
| WOFF1/2 디코더 | `wuff` | `0.2.10` (`MIT`) | `@font-face` / `--font-dir` | `brotli-decompressor 6.4.1`, `flate2 1.1.11` |
| Fontations (Blitz 측) | `skrifa`, `read-fonts` | **`0.49.0`**, **`0.46.0`** | `fontique` / `blitz-dom` | `font-types 0.12.7` |
| PDF 방출 / 서브세터 | `krilla`, `subsetter` | **`0.8.2`**, **`0.2.6`** | PDF 방출 | `subsetter` 기본 `variable-fonts` 활성 |
| Fontations (Krilla 측) | `skrifa`, `read-fonts`, `write-fonts` | **`0.42.1`**, **`0.39.2`**, **`0.48.1`** | `krilla` / `subsetter` | `font-types 0.11.3`, `kurbo 0.13.1` |
| 줄바꿈 사전/규칙 | `icu_segmenter`, `icu_segmenter_data` | `2.3.0`, `2.3.0` | UAX #14 / #29 | `Unicode-3.0` |
| Linux 시스템 폰트 | `yeslogic-fontconfig-sys` | `6.0.2` | `fontique/system` (Linux) | 컨테이너 빌드 주의 대상 (§5.1) |

- **버전 이원화 영향**: `blitz-dom`/`parley` 측(`skrifa 0.49.0`)과 `krilla`/`subsetter` 측(`skrifa 0.42.1`)은 서로 다른 semver major(`0.49` vs `0.42`)를 사용한다. 따라서 두 크레이트 간에는 `skrifa::FontRef` 같은 타입을 직접 넘길 수 없으며, **`Blob<u8>`(`Arc<dyn AsRef<[u8]> + Send + Sync>`) + `face_index: u32` + `(Tag, f32)` 유저 공간 좌표**라는 바이트/스칼라 경계로만 연결한다.

### 2.2 Zero-Copy 데이터 흐름 및 복합 캐시 키 설계

`parley 0.13.0`의 `Run::font()` (`parley-0.13.0/src/layout/run.rs:86-95`)는 `linebender_resource_handle::FontData`를 반환하며, 내부는 `{ data: Blob<u8>, index: u32 }`다.

```rust
let font = run.font().clone();
let (font_data, blob_id) = font.data.into_raw_parts(); // Arc<dyn AsRef<[u8]> + Send + Sync>, u64
let krilla_data = krilla::Data::from(font_data);       // Zero-copy! Arc 클론만 수행
```

`krilla 0.8.2::Data` (`crates/krilla/src/data.rs:7, 21-24`)는 `Arc<dyn AsRef<[u8]> + Send + Sync>`를 그대로 래핑하므로, `AppleSDGothicNeo.ttc` (55.37 MB) 같은 대형 TTC를 수백 페이지에 걸쳐 그려도 폰트 바이트 버퍼 복제는 **0바이트**다.

#### 치명적 함정 1: `krilla/examples/parley.rs`의 `blob_id` 단독 캐시 버그
`krilla 0.8.2`의 공식 예제(`crates/krilla/examples/parley.rs:79-81`)는 다음과 같이 `blob_id`만으로 `krilla::Font`를 캐시한다:
```rust
let krilla_font = font_cache
    .entry(id)
    .or_insert_with(|| Font::new(font_data.into(), font.index).unwrap());
```
이 패턴은 두 가지 치명적 오류를 일으킨다:
1. **TTC 컬렉션 붕괴**: TTC 내 모든 페이스(예: `AppleSDGothicNeo.ttc`의 18개 페이스)가 동일한 `blob_id`를 공유할 때(`register_fonts` 및 CoreText/Fontconfig 경로), 두 번째 웨이트(Bold `index=6`, Heavy `index=16`)가 첫 번째 캐시 엔트리(`index=0` Regular)를 재사용하여 **다른 페이스의 GID를 Regular 폰트에 대입**한다(글자 깨짐 또는 굵기 소실).
2. **가변 폰트 붕괴**: 가변 폰트는 모든 웨이트가 같은 `(blob_id, index=0)`을 공유하므로 첫 인스턴스(또는 기본 축 값)로 전부가 덮어써진다.

**확정 캐시 키 (`nochrome-pdf` 필수 규칙)**:
```rust
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct PdfFontKey {
    pub blob_id: u64,
    pub face_index: u32,
    pub var_coords: SmallVec<[([u8; 4], u32); 4]>, // (OpenType axis tag, f32::to_bits())
}
```
또한 문서(`krilla::Document`) 전체 수명 동안 `HashMap<PdfFontKey, krilla::text::Font>`를 유지하면, `krilla::text::Font` 자체도 `Arc<Prehashed<Repr>>` (`krilla-0.8.2/src/text/font.rs:25`)이므로 페이지 간 해싱·비교 비용이 O(1)이다.

#### 치명적 함정 2: `fontique 0.13.0::Collection::load_fonts_from_paths`의 TTC 중복 `SourceId`
`fontique-0.13.0/src/collection/mod.rs:700-722` 소스를 감사한 결과, `load_fonts_from_paths`는 `scan_paths` 콜백마다 **`SourceId::new()`를 새로 발급**한다(반면 `register_fonts`는 732-745행에서, `CoreText`/`Fontconfig` 백엔드는 `SourcePathMap`으로 파일당 1개의 `SourceId`를 공유한다). 결과적으로 `load_fonts_from_paths`로 `NotoSansCJK.ttc` 같은 TTC를 읽으면, `SourceCache` (`source_cache.rs:99-108`)가 **사용한 페이스 수만큼 TTC 파일을 별도 `Mmap`으로 중복 매핑**하여 서로 다른 `blob_id`를 부여한다.
→ **해결**: `nochrome`의 `--font-dir` 로더는 `load_fonts_from_paths`를 직접 쓰지 않고, 디렉터리를 순회해 파일당 1회 `Mmap`(또는 WOFF/WOFF2일 때 `wuff` 디코딩) 후 `collection.register_fonts(Blob::new(...), None)`을 호출한다.

#### `parley 0.13` vs `parley 0.8` (`krilla/examples/parley.rs`) API 차이
`blitz-dom 0.3.0-beta.6`가 쓰는 `parley 0.13.0`은 `krilla` 예제의 `parley 0.8.0` 대비 API가 변경되었다:
- `glyph.style_index` 필드 제거 → **`cluster.style_index()`** (`parley-0.13.0/src/layout/cluster.rs:177`) 사용.
- `run.normalized_coords()` 반환 타입 `&[parlance::normalized_coord::NormalizedCoord]` → `.to_bits()`로 `i16` F2Dot14 값 추출.
- `layout.align(...)` 제거 → `break_all_lines()` 호출 전에 **`layout.set_alignment(alignment, AlignmentOptions::default())`** 호출.

### 2.3 가변 폰트 좌표 브릿지 및 `subsetter 0.2.6` 내부 동작

`parley::Run` (`parley-0.13.0/src/layout/run.rs:108-121`)은 두 가지 가변 축 정보를 제공한다:
1. `run.synthesis().variation_settings()` (`&[(Tag, f32)]`): `fontique::FontInfo::synthesis`가 CSS `font-weight`/`font-width`/`font-style`과 `fvar` 축 기본값 차이를 비교해 자동 합성한 유저 공간 좌표(`wght`, `wdth`, `slnt`, `ital`).
2. `run.normalized_coords()` (`&[NormalizedCoord]`): `parley_engine`이 `harfrust` 셰이핑 시 최종 적용한 정규화 F2Dot14(`i16`) 좌표 — `synthesis`뿐 아니라 CSS **`font-variation-settings`** 및 **`font-optical-sizing: auto` (`opsz`)**까지 모두 반영된 최종 결과다(`parley_engine-0.13.0/src/shape/shaper.rs:467-482`).

반면 `krilla 0.8.2::text::Font::new_variable(data, index, variation_coords: &[(Tag, f32)])` 및 `subsetter::subset_with_variations` (`subsetter-0.2.6/src/lib.rs:125-132`)는 **유저 공간 `(Tag, f32)`** 좌표를 요구한다. 따라서 `nochrome`은 `run.normalized_coords()`가 비어있지 않고 `0`이 아닌 축이 하나라도 있으면, 해당 폰트의 `fvar` + `avar` (v1.0 `axis_segment_maps`)을 역변환해 유저 공간 `(Tag, f32)`로 복원한 뒤 `Font::new_variable`에 전달해야 한다. (Test B에서 `NotoSansKR[wght].ttf`가 **`avar` 테이블을 실제로 포함**하고 있음에도 `avar` 역변환 로직이 `2621 → 300.0`, `6390 → 400.0`, `12780 → 700.0`을 정확히 복원함을 확인했다.)

`subsetter 0.2.6` 소스 감사 결과(`src/lib.rs:155-255`, `src/interjector.rs:56-175`, `src/cff2.rs:7-28`):
- **Static TrueType (`glyf`) / CFF (`CFF `)**: 아웃라인을 직접 서브세팅하며 TrueType 힌팅 테이블(`cvt`, `fpgm`, `prep`)도 보존한다. `cmap`, `OS/2`, `GASP`, `VORG`는 제거된다(PDF `CIDFont`의 자체 `/ToUnicode` 및 `/W` 배열 사용).
- **Variable TrueType (`glyf` + `fvar`/`gvar`)**:
  - `interjector.is_default_location() == true`이면 일반 정적 서브세팅 경로를 사용한다.
  - 비기본(non-default) 위치면 `SkrifaInterjector`가 `skrifa`로 각 글리프의 인스턴스화된 `SimpleGlyph`를 추출하고 `LSB = simple_glyph.bbox.x_min`으로 재계산한다(힌팅 테이블은 폐기).
- **Variable OpenType (`CFF2` + `fvar`)**: `subsetter::subset_with_variations`가 `kurbo::CubicBez::to_quads(0.025)`로 3차 베지어를 2차 베지어(`glyf`)로 변환하여 TrueType `CIDFontType2`로 임베딩한다(`cff2.rs` & `interjector.rs:153-174`). 단, 일반 `subset()`은 `CFF2`를 거부하므로 **`krilla`가 호출하는 `subset_with_variations` 경로(`variable-fonts` feature)가 필수**다.
- **합성 기울임/굵게(`synthesis.skew()`, `synthesis.embolden()`) 주의**: `krilla::Font::new_variable`은 `fvar` 축만 처리하고 faux bold/italic은 적용하지 않는다. 정적 한글 폰트에 `<em>`이나 `font-weight: 900`이 걸려 `run.synthesis().skew()` 또는 `embolden()`이 설정되면, PDF 방출기에서 각각 14°(또는 지정 각도) CTM 기울임 행렬(`Transform::from_skew`)과 스트로크 보강(+경고)을 별도 처리해야 한다.

### 2.4 `blitz-dom 0.3.0-beta.6` `@font-face` 및 `FontContext` 업스트림 제약 (1차 소스 검증)

`packages/blitz-dom/src/net.rs`와 `document.rs`를 감사한 결과, v0.1 통합 시 반드시 인지·보완해야 할 5가지 업스트림 동작이 발견되었다:

1. **`FontFaceOverrides.weight` 범위 하한 절단 (`net.rs:51-60, 433-446`)**:
   - CSS `@font-face { font-weight: 100 900; }`를 Stylo는 범위로 파싱하지만, `blitz-dom`의 `FontFaceOverrides`는 `weight: Option<f32>` 단일 필드만 가져 **하한(`100.0`)**만 저장한다.
   - 단일 가변 폰트 패밀리(`TestVarKR`)에서는 `fontique::FontInfo::synthesis`가 `wght` 축 범위(`[100..900]`)를 보고 `400`/`700`을 정상 합성한다. 그러나 **동일 `font-family` 안에 가변 폰트(`100 900`)와 정적 폰트(`700`)가 혼재**하면(`Test D MixedFamily`), 가변 폰트가 `weight=100.0`으로 등록되어 `font-weight: 600` 요청 시 거리 비교에서 정적 `700` 폰트로 점프하는 현상이 실측되었다.
2. **`unicode-range` 미지원 (`fontique 0.13.0` & `blitz-dom`)**:
   - `fontique 0.14.0`(`parley 0.14.0`, `rustc 1.96` 요구)에서 `FontInfoOverride::unicode_range`가 추가되었으나, `blitz-dom 0.3.0-beta.6`가 의존하는 **`fontique 0.13.0` (`font.rs:478-492`) 및 `FontFaceOverrides`에는 `unicode_range` 필드가 없다**. 따라서 Google Fonts나 Pretendard Dynamic Subset CSS(100여 개 `@font-face` 블록)를 그대로 읽으면 페이지에 없는 유니코드 슬라이스까지 전부 요청·등록된다. v0.1 문서·가이드에서는 단일 정적/가변 `@font-face` 사용을 권장하고, 향후 `parley 0.14` 전환 및 `blitz-dom` 업스트림 PR로 `unicode_range`·`weight` 범위 전달을 개선한다.
3. **`Source::Local(_)` 미지원 (`net.rs:474`)**: `@font-face { src: local("...") }`는 `None`으로 건너뛴다.
4. **대체 `src` 재시도 부재 & WOFF2 실패 통과 버그 (`net.rs:318-385, 469`)**:
   - `preferred_font_source`가 첫 번째 지원 포맷 URL을 선택한 뒤 네트워크/디코딩이 실패해도 `src` 목록의 다음 URL로 재시도하지 않는다.
   - `FontFaceHandler::parse`의 매직 바이트 판별(`320-341행`)에 `b"ttcf"`(TTC)가 누락되어 있어 `data:` URI나 확장자 없는 URL의 TTC는 `format('collection')` 힌트가 없으면 `Resource::None`이 된다. 또한 `wuff::decompress_woff2` 실패 시 `tracing::warn!`만 찍고 **압축된 WOFF2 바이트를 그대로 `Ok(Resource::Font(bytes, ...))`로 반환**한다(`368-376행`). → `nochrome`의 `NetProvider`에서 사전 검증(§4.3)으로 방어한다.
5. **커스텀 `DocumentConfig { font_ctx: Some(...) }` 시 `BULLET_FONT` 누락 (`document.rs:472-495`)**:
   - `BaseDocument::new`는 `config.font_ctx`가 `None`일 때만 `crate::BULLET_FONT` (`<ul>` 불릿용)를 자동 등록하며, 커스텀 `font_ctx`를 주입하면 등록을 생략한다.
   - 또한 `BaseDocument.font_ctx` 필드는 `pub(crate)`이다(`document.rs:305`). → `nochrome`은 `CollectionOptions { shared: true, .. }`로 `FontContext`를 생성해 `BULLET_FONT`를 명시 등록하고, 그 클론을 `DocumentConfig.font_ctx`에 넘겨 `@font-face` 등록 결과를 공유한다(Test D에서 검증 완료).

### 2.5 스모크 테스트 실측 결과표 (Tests A–D)

`/tmp/nochrome-font-smoke` 바이너리로 로컬 한글 폰트 3종 + `blitz-dom 0.3.0-beta.6` `@font-face` 파이프라인을 직접 구동하고 Poppler `26.03.0` (`pdfinfo`, `pdffonts`, `pdftotext`)으로 교차 검증한 결과다.

| 테스트 | 입력 폰트 (원본 크기) | 조건 / 캐시 키 | 출력 PDF 크기 | `pdffonts` 임베딩 결과 | `pdftotext` UTF-8 & `\u{FFFD}` |
|---|---|---|---|---|---|
| **Test A-1** (버그 재현) | `AppleSDGothicNeo.ttc` (55,373,848 B, 18 faces) | `blob_id` 단독 키 (`krilla/examples/parley.rs` 패턴), `register_fonts` 단일 Blob (`blob_id=0`, face `0`/`6`/`16`) | `5,482 B` | **1개만 임베딩** (`AppleSDGothicNeo-Regular`, Bold/Heavy 소실!) | `FFFD=0` (단, Bold/Heavy 글리프가 Regular로 대체됨) |
| **Test A-2** (수정 검증) | `AppleSDGothicNeo.ttc` (55,373,848 B, 18 faces) | **`(blob_id, index, var_coords)` 복합 키**, `Data::from(Arc)` zero-copy | **`9,148 B`** | **3개 CID Type 0C 서브셋** (`Regular`, `Bold`, `Heavy`, `emb=yes, sub=yes, uni=yes`) | `'nochrome 한글 TTC 테스트 — Regular / Bold / Heavy ₩1,250,000'`, **`FFFD=0`** |
| **Test B-1** (Naive) | `NotoSansKR[wght].ttf` (10,414,588 B, `glyf`+`avar`, `wght` `100..900` default `100`) | `Font::new` (변형 좌표 미전달) | `6,845 B` | **1개** (`NotoSansKR-Thin` 100으로 300/400/700 전부 붕괴!) | `FFFD=0` (윤곽선 전부 Thin 100) |
| **Test B-2** (Instanced) | `NotoSansKR[wght].ttf` (10,414,588 B) | **`Font::new_variable`** + `avar` 역변환 (`2621→300.0`, `6390→400.0`, `12780→700.0`) | **`12,073 B`** | **3개 별도 인스턴스 CID TrueType 서브셋** (`emb=yes, sub=yes, uni=yes`) | `'가변 폰트 테스트 — Light(300) / Regular(400) / Bold(700) ₩980,000'`, **`FFFD=0`** |
| **Test C** (Static OTF) | `Pretendard-Regular.otf` (`1,574,352 B`) + `Bold.otf` (`1,576,660 B`) | 정적 CFF OTF 2종 | **`7,556 B`** | **2개 CID Type 0C 서브셋** (`Pretendard-Regular`, `Pretendard-Bold`) | `'프리텐다드 OTF 서브세팅 검증 — Regular & Bold ₩450,000'`, **`FFFD=0`** |
| **Test D** (`blitz-dom` E2E) | `NotoSansKR[wght].ttf` + `Pretendard-Bold.otf` + `default.css` WOFF2 data URI (`1,507` chars → `1,112 B`) + `https://` + `../../../../etc/hosts` | `BaseDocument` + `SmokeNetProvider` (`shared: true`) | DOM 해석 성공 | `InlineWoff2` WOFF2 해제 성공, `BULLET_FONT` 수동 등록 확인, `has_pending_critical_resources() == false` | `#v400→6390`, `#v700→12780`, `#m400/500→NotoSansKR`, `#m600/700→Pretendard-Bold`, `/private/etc/hosts` 차단 확인 |

> **참고**: `AppleSDGothicNeo.ttc`의 SystemFonts(CoreText) 경로도 동일하게 전 페이스에서 `blob_id=1`, `index=0, 6, 16`을 공유함이 확인되었다. 또한 Test B에서 `NotoSansKR[wght].ttf`의 `PostScript Name`이 인스턴스화 후에도 `NotoSansKR-Thin`을 유지하는 것은 `subsetter`가 원본 `name` 테이블의 PS 이름을 유지하기 때문이며, 6글자 서브셋 태그(`DGXFSN+`, `CKJPTC+`, `DGPNTH+`)로 PDF 내부에서 안전하게 구분된다(`krilla/src/text/cid.rs:425-434`).

---

## 3. `blitz-dom/complex-scripts` (`parley/complex-scripts` → `icu_segmenter`) 영향 분석

### 3.1 소스 레벨 동작 원리

`blitz-dom/Cargo.toml`의 `complex-scripts` feature는 `parley/complex-scripts` → `parley_engine/complex-scripts`를 활성화한다. `parley_engine-0.13.0/src/analysis.rs`를 보면 차이가 정확히 두 곳에 국한된다:

- **OFF (기본값)**: `LineSegmenter::new_for_non_complex_scripts(opt)` 및 `WordSegmenter::new_for_non_complex_scripts(...)` 사용. UAX #14 / #29 규칙 기반 세그멘터(`icu_segmenter`의 경량 규칙 테이블)만 실행하며, 태국어·크메르어·라오어·미얀마어 등 공백 없는 동남아 스크립트 사전은 포함하지 않는다.
- **ON (`complex-scripts`)**: `LineSegmenter::new_dictionary(opt)` 및 `WordSegmenter::new_dictionary(...)` 사용. `icu_segmenter_data`의 `segmenter_dictionary_auto_v1` + `segmenter_dictionary_extended_v1` (중국어·일본어 단어 분할 + 태국어/크메르어/라오어/미얀마어 사전)을 바이너리에 정적 내장한다.
- 참고로 `blitz-dom/src/layout/text_transform.rs:27-28`의 `text-transform: capitalize` 단어 경계 탐색은 `complex-scripts` 여부와 무관하게 항상 `WordSegmenter::new_for_non_complex_scripts`를 사용한다.

**한국어(Hangul)는 사전 기반 복잡 스크립트가 아니다**: 한국어는 띄어쓰기(어절 공백) + UAX #14의 한글 음절(`H2`/`H3`/`JL`/`JV`/`JT`) 규칙 + CSS `word-break: normal | keep-all | break-all` 및 `line-break` 옵션(`LineBreakWordOption::Normal | KeepAll | BreakAll`, `LineBreakStrictness`)으로 완전히 처리된다.

### 3.2 실측 바이너리 크기 및 줄바꿈 델타 (ON vs OFF)

동일한 `/tmp/nochrome-font-smoke` 프로젝트를 `[profile.release]` (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`, 핫패스 `taffy`/`harfrust`/`skrifa`만 `opt-level = 3`)로 빌드해 실측한 결과는 다음과 같다.

| 측정 항목 | `complex-scripts` **OFF** | `complex-scripts` **ON** | 절대 델타 | 증가율 |
|---|---:|---:|---:|---:|
| **Stripped 릴리스 바이너리 (`arm64` Mach-O)** | **7,226,736 B** (6.89 MiB) | **11,041,040 B** (10.53 MiB) | **+3,814,304 B (+3.64 MiB)** | **+52.8%** |
| **`gzip -9` 압축 크기** | **3,419,972 B** (3.26 MiB) | **5,877,299 B** (5.61 MiB) | **+2,457,327 B (+2.34 MiB)** | **+71.9%** |

`./bin_off --line-break-test` vs `./bin_on --line-break-test` 출력의 `diff -u` 비교 결과:

| 케이스 (`max_advance`) | CSS 설정 | OFF 결과 | ON 결과 | 차이 여부 |
|---|---|---|---|---|
| `ko_normal_140` | `lang="ko"`, `word-break: normal` | 3줄 (`"대한민국의 모든 국민은 "` / `"법률이 정하는 바에 의하"` / `"여 납세의 의무를 진다."`) | 동일 3줄 | **0% 차이** |
| `ko_keep_all_140` | `lang="ko"`, `word-break: keep-all` | 4줄 (`"의하여 납세의 의무를 "` / `"진다."` 어절 단위 유지) | 동일 4줄 | **0% 차이** |
| `ko_break_all_140` | `lang="ko"`, `word-break: break-all` | 3줄 | 동일 3줄 | **0% 차이** |
| `ko_mixed_url_punct_180` | 한영 + URL + `「₩1,250,000」` | 4줄 (`https://` / `example.com/...` / `「₩1,250,000」입니다.`) | 동일 4줄 | **0% 차이** |
| `ja_normal_140` | `lang="ja"`, `word-break: normal` | 3줄 (금칙 처리 `。」` 유지) | 동일 3줄 | **0% 차이** |
| `zh_normal_140` | `lang="zh"`, `word-break: normal` | 2줄 (표점 회피 규칙 유지) | 동일 2줄 | **0% 차이** |
| `th_normal_140` | `lang="th"`, `word-break: normal` | **1줄 (줄바꿈 실패, 오버플로)** | **3줄 (사전 기반 단어 분할)** | **유일한 차이** |

> *(메모: 한국어 `word-break: normal`과 `break-all`의 차이는 순수 한글 음절이 아니라 `"한국어 Invoice2026Summary"`처럼 영문/숫자가 섞인 어절 내부 분할에서 나타난다. 해당 동작은 `icu_segmenter`의 `LineBreakWordOption::BreakAll`이 담당하므로 `complex-scripts` OFF 상태에서도 완전히 동작한다.)*

### 3.3 v0.1 결정

- **기본값 OFF 확정**: `nochrome`의 기본 릴리스 바이너리와 `nochrome:slim` Docker 이미지에서는 `blitz-dom/complex-scripts`를 **끈다**. 한국어·영어·일본어·중국어 줄바꿈 품질 손실 **0%**로 바이너리 크기를 **3.64 MiB (3.81 MB)** 절감하여 ~15 MB 단일 바이너리/컨테이너 목표를 안정적으로 지킨다.
- **선택적 옵트인**: `nochrome` 크레이트에 `[features] complex-scripts = ["blitz-dom/complex-scripts"]`를 노출해 태국어·크메르어·라오어·미얀마어 문서가 필요한 사용자만 활성화할 수 있게 한다. v0.2 이후 필요 시 `parley::DictionaryProvider` 트레이트(`parley-0.13.0/src/lib.rs:155`)로 외부 사전 파일을 런타임 로드하는 확장을 검토한다.

---

## 4. `@font-face` 리소스 로딩(`NetProvider`) 및 보안 경계 설계

### 4.1 `blitz-dom 0.3.0-beta.6` 리소스 파이프라인 구조 및 함정

```mermaid
sequenceDiagram
  participant HTML as "HTML/CSS (@import, @font-face)"
  participant BD as "blitz-dom (net.rs / document.rs)"
  participant NP as "NochromeNetProvider"
  participant FC as "FontContext (shared: true)"

  HTML->>BD: "<style> / <link rel=stylesheet>"
  BD->>NP: "fetch(StylesheetHandler)"
  NP-->>BD: "Resource::Css -> fetch_font_face()"
  BD->>NP: "fetch(FontFaceHandler)"
  Note over NP: "ResourcePolicy 검사(Offline / Sandbox / SSRF)<br/>+ wuff WOFF1/2 선검증·해제"
  alt 허용 및 성공
    NP->>BD: "handler.bytes(url, raw_sfnt_or_woff)"
    BD->>FC: "register_fonts(Blob, FontInfoOverride)"
  else 차단 또는 실패
    NP->>NP: "DiagnosticsSink에 WarningCode 기록"
    NP->>BD: "handler.error(url, reason)"
    Note over BD: "FontFaceHandler는 error() 미구현<br/>pending_critical_resources도 미사용!"
  end
```

1차 소스(`packages/blitz-dom/src/net.rs`, `document.rs:1487-1547`)에서 확인한 헤드리스 PDF 렌더러의 필수 처리 포인트 3가지:

1. **`FontFaceHandler`는 `NetHandler::error()`를 구현하지 않고, `pending_critical_resources`에도 포함되지 않는다**:
   - `blitz-traits/src/net.rs:38`의 기본 `NetHandler::error()`는 no-op이며, `ResourceHandler<StylesheetHandler>`만 이를 오버라이드한다(`net.rs:149-151`).
   - `BaseDocument::has_pending_critical_resources()`는 `<head>` 내 `<link rel="stylesheet">`만 추적하고 `@font-face`나 `@import`의 완료를 보장하지 않는다.
   - **설계 귀결**: `nochrome`의 `NochromeNetProvider`가 스스로 **in-flight 요청 카운터(`Arc<AtomicUsize>` + `Condvar`)**와 **구조화된 진단 수집기(`DiagnosticsSink`)**를 소유해야 한다. 문서 파싱 후 `net_provider.wait_idle()` → `doc.handle_messages()`를 `@import`(최대 깊이 `MAX_IMPORT_DEPTH = 16`, `net.rs:188`) → `@font-face` 연쇄가 더 이상 새 요청을 만들지 않을 때까지(예: 상한 32패스) 드레인한 뒤 `doc.resolve(0.0)`을 호출한다.
2. **`wuff 0.2.10`의 DoS 가드와 `blitz-dom`의 통과 버그**:
   - `wuff` 자체는 `K_MAX_PLAUSIBLE_COMPRESSION_RATIO = 100.0`과 `MAX_OUTPUT_SIZE = 128 * 1024 * 1024` (128 MiB) 폭탄 방어를 내장한다(`wuff/src/decompress_woff2.rs:23-27`).
   - 단, `blitz-dom`의 `FontFaceHandler::parse` (`net.rs:347-376`)가 디코딩 실패 시 손상된 압축 바이트를 그대로 `Ok(Resource::Font(...))`로 넘기는 문제가 있으므로, `NochromeNetProvider`가 (a) 리소스 수신 크기 상한을 적용하고, (b) WOFF/WOFF2 매직 바이트(`wOFF` / `wOF2`)일 때 `wuff` 선해제 검증(또는 해제 바이트 전달)을 수행해 손상 폰트 경고를 정확히 기록한다.
3. **`blitz-net` 직접 채택 비추천**:
   - `packages/blitz-net/src/lib.rs:153-178`는 `file://` 경로 샌드박스가 없고(임의 `/etc/passwd` 읽기 가능), `http`/`https`에 SSRF IP 차단이 없으며, `reqwest` + `tokio` 전체를 끌어와 바이너리 크기를 키운다. `nochrome`은 `blitz-traits::net::NetProvider`를 직접 구현하는 경량 `nochrome-net` 모듈을 둔다.

### 4.2 `ResourcePolicy` 보안 설계 (기본 Offline + Opt-in Remote)

```rust
pub enum ResourcePolicy {
    /// 기본값: 네트워크 완전 차단. data: URI + sandboxed file://(base_dir 내)만 허용.
    Offline {
        base_dir: Option<PathBuf>,     // HTML 파일 입력 시 부모 dir, stdin/문자열 입력 시 None(file:// 전면 차단)
        max_resource_bytes: usize,     // 기본 16 MiB (폰트/CSS 단일 리소스)
        max_total_bytes: usize,        // 기본 64 MiB (문서당 누적 상한)
    },
    /// --allow-remote 명시 시에만 활성화.
    AllowRemote {
        base_dir: Option<PathBuf>,
        allow_private_network: bool,   // 기본 false (SSRF 방어; 내부망 허용은 --allow-private-network 별도 플래그)
        connect_timeout: Duration,     // 기본 5s
        request_timeout: Duration,     // 기본 10s
        total_budget: Duration,        // 기본 30s
        max_redirects: u8,             // 기본 5 (매 홉 스킴 + IP 재검증)
        max_resource_bytes: usize,     // 기본 16 MiB
        max_total_bytes: usize,        // 기본 64 MiB
        max_concurrent_per_host: usize,// 기본 6
    },
}
```

#### 경로 탈출 및 심볼릭 링크 차단 규칙 (`file://` & 상대 경로)
1. **기본 `--base-dir` 정책**:
   - 파일 입력(`nochrome render dir/invoice.html out.pdf`): `--base-dir` 미지정 시 `canonicalize("dir/")`로 자동 제한.
   - `stdin` / 라이브러리 문자열 입력(`nochrome render - out.pdf`): `--base-dir` 미지정 시 `base_dir = None` → **`file://` 요청 일괄 거부** (CSS `url("file:///etc/passwd")` 원천 차단).
2. **이중 정규화 검사**:
   - `request.url.to_file_path()` (윈도우 드라이브 문자 포함 `url.rs` 변환)로 경로 추출 후,
   - `let canon = std::fs::canonicalize(&path)?;` (모든 `../` 및 심볼릭 링크를 실제 커널 경로로 해결 — Test D에서 `../../../../etc/hosts` → `/private/etc/hosts` 차단 검증 완료),
   - `canon.starts_with(&canon_base_dir)` 확인,
   - `std::fs::symlink_metadata(&canon)?.is_file()` + 파일 크기 `<= max_resource_bytes` 검사 (FIFO, `/dev/urandom`, 소켓 차단).
3. **`data:` URI 규칙**:
   - `Offline`과 `AllowRemote` 모두에서 허용하되, 디코딩 전 문자열 길이 및 디코딩 후 바이트 수를 `max_resource_bytes` (16 MiB) / `max_total_bytes` (64 MiB)로 제한한다.
4. **`--allow-remote` SSRF 방어**:
   - 스킴은 `http` / `https`만 허용(`ftp`, `gopher`, `jar` 등 거부).
   - `ToSocketAddrs`로 사전 DNS 해석 후 루프백(`127.0.0.0/8`, `::1`), 사설망(`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `fc00::/7`), 링크로컬/클라우드 메타데이터(`169.254.0.0/16`, `fe80::/10`), CGNAT(`100.64.0.0/10`), 미지정 주소(`0.0.0.0/8`, `::`)가 포함되면 `allow_private_network == false`일 때 즉시 차단한다.
   - DNS Rebinding 방지를 위해 검증한 `SocketAddr`로 직접 연결(pinning)하고, HTTP 리다이렉트(`301`/`302`/`307`/`308`)마다 URL 스킴과 해석 IP를 재검증한다.

### 4.3 오프라인 차단·실패 시 폴백 및 진단 계약

- **절대 패닉·무한 대기 금지**: 리소스 차단 또는 실패 시 `NetHandler::error()`를 동기/즉시 호출해 `NochromeNetProvider`의 in-flight 카운터를 감소시킨다.
- **구조화된 진단 이벤트 (`RenderReport.warnings` + CLI `stderr`)**:
  - `WarningCode::RemoteResourceBlocked { url, kind: "font" | "stylesheet" | "image", hint: "pass --allow-remote or bundle local font / use --font-dir" }`
  - `WarningCode::PathSandboxViolation { url, resolved_path, base_dir }`
  - `WarningCode::FontDecodeFailed { url, reason }`
- **런타임 동작**:
  - **기본 모드**: 경고를 남긴 채 CSS `font-family` 폴백 스택(`'BlockedRemote', 'Pretendard', sans-serif`) 및 로컬/`--font-dir` 폰트로 정상 렌더링을 완료한다.
  - **엄격 모드(`--strict-resources`)**: 차단 또는 로드 실패가 1건이라도 발생하면 비정상 종료 코드(예: Exit `3`)를 반환해 CI/프로덕션 환경에서 의도치 않은 폴백 PDF 유포를 막는다.

---

## 5. `FROM scratch` / `distroless` (~15 MB) Docker 한글/CJK 폰트 전략

### 5.1 치명적 발견: Linux `yeslogic-fontconfig-sys` 동적 링크 함정

`fontique-0.13.0/Cargo.toml:44, 51-59, 98` 및 `src/backend/fontconfig.rs:604-612`를 감사한 결과, 초경량 Linux 컨테이너에서 가장 흔히 터지는 함정이 확인되었다:

1. `blitz-dom/system-fonts` → `parley/system` → `fontique/system`을 켜면 Linux 타깃에서 **`yeslogic-fontconfig-sys 6.0.2`**가 활성화된다.
2. 기본 `yeslogic-fontconfig-sys`는 빌드시 `libfontconfig.so.1`을 동적 링크하려 하므로:
   - **`x86_64-unknown-linux-musl` 정적 바이너리 빌드가 링크 실패**하거나,
   - glibc 동적 바이너리를 `FROM scratch` / `gcr.io/distroless/static`에 복사하면 **`libfontconfig.so.1: cannot open shared object file`**로 기동 즉시 크래시한다!
3. `fontique/fontconfig-dlopen`을 켜더라도 `scratch`/`distroless` 컨테이너에는 `libfontconfig.so.1`이 없으므로 `LIB_RESULT.is_err()`가 되어 `SystemFonts::new()`가 **빈 DB를 반환**한다(`fontconfig.rs:610-612`). 즉, `/usr/share/fonts`에 한글 폰트를 복사해도 **시스템 폰트가 0개로 인식**된다!

#### 해결 아키텍처: 100% Pure-Rust 폰트 로더 + 명시적 폴백 배선
- **Linux 컨테이너 / 정적 musl 빌드 정책**:
  - `blitz-dom`의 `system-fonts`를 끄고(또는 Linux에서 `fontique/fontconfig-dlopen`을 선택 활성화한 뒤), **`nochrome` 자체 순수 Rust 디렉터리 스캐너**가 `--font-dir`, `NOCHROME_FONT_DIR`, 그리고(비 `--no-system-fonts` 시) 표준 디렉터리(`/usr/share/fonts`, `/usr/local/share/fonts`, `~/.local/share/fonts`)를 재귀 탐색해 `.ttf`/`.otf`/`.ttc`/`.otc`/`.woff`/`.woff2`를 직접 등록한다. (macOS/Windows는 필요 시 네이티브 CoreText/DirectWrite 사용 가능; `--no-system-fonts`로 모든 OS에서 100% 차단 가능 → 픽셀-diff 결정론!)
  - 파일당 1회 `Mmap`(또는 `wuff` 해제) + `collection.register_fonts(...)`를 호출해 TTC `SourceId` 중복(§2.2)을 방지한다.
- **`fontconfig` 미사용 시 필수 Generic/Script 폴백 배선 (`fontique-0.13.0/src/fallback.rs:200-293`)**:
  - `Collection::new(CollectionOptions { system_fonts: false, .. })` 상태에서는 `sans-serif`, `serif`, `monospace`, `system-ui`와 스크립트 폴백 맵(`FallbackMap`)이 **완전히 비어 있다**.
  - `fontique/src/fallback.rs:200-293`의 `canonical_locale()`을 보면 스크립트별 로케일 추적 목록에 `Hani`(`ko`, `ja`, `zh-*`), `Arab`, `Beng`, `Deva`, `Ethi`, `Hebr`, `Tibt`가 있으며, **`Hang` (한글)은 로케일 없는 기본 키(`FallbackKey::new(Script::from_bytes(*b"Hang"), None)`)로 등록**해야 `set_or_append`가 `true`를 반환한다.
  - 따라서 `nochrome` 로더는 로드된 패밀리를 휴리스틱/메타데이터(또는 명시 설정)로 분류해 다음을 반드시 호출해야 한다:
    1. `collection.append_generic_families(GenericFamily::SansSerif / Serif / Monospace / SystemUi, ...)`
    2. `collection.append_fallbacks(Script::from_bytes(*b"Hang"), ...)` (한글 음절 폴백)
    3. `collection.append_fallbacks((Script::from_bytes(*b"Hani"), "ko"), ...)` 및 `Script::from_bytes(*b"Hani")` (공통 구두점·한자 폴백 — `fontique/src/collection/query.rs:110`이 항상 `Hani` 폴백을 추가함!)
    4. 마지막으로 `collection.register_fonts(Blob::new(Arc::new(blitz_dom::BULLET_FONT) as _), None)` 등록.

### 5.2 Docker 이미지 2-티어 전략 및 후보 폰트 실측 용량/라이선스 비교

1차 출처(GitHub API 원문 저장소 및 릴리스 에셋)로 확인한 후보 폰트의 실제 크기와 라이선스다:

| 폰트 후보 | 파일 구성 (1차 출처 실측) | 디스크 용량 | 한글/CJK 커버리지 | 라이선스 & RFN (Reserved Font Name) | 비고 |
|---|---|---|---|---|---|
| **`Pretendard` Static WOFF2** (`v1.3.9`) | `Pretendard-Regular.woff2` (`765,892 B`) + `Pretendard-Bold.woff2` (`791,156 B`) | **1.56 MB** *(+JetBrains Mono 0.19 MB = **1.74 MB**)* | KS X 1001 + 현대 한글 11,172자 + Inter Latin | `SIL OFL 1.1` (RFN: `'Pretendard'`, `'Source'`, `'Inter'`, `'M PLUS 1'`) | 정적 CFF 윤곽선이라 `subsetter` 가변 인스턴스화 오버헤드 없음. 컨테이너 기동 시 `wuff` 1회 해제(~수 ms). |
| **`PretendardVariable` WOFF2** (`v1.3.9`) | `PretendardVariable.woff2` (`2,057,688 B`) | **2.06 MB** *(+JetBrains Mono = **2.24 MB**)* | 전 웨이트(100–900) 11,172자 + Inter Latin | `SIL OFL 1.1` (RFN 동일) | `font-weight: 100..900` 전부 1파일로 커버 (`Font::new_variable` 인스턴스화 필요). |
| **`Pretendard` Static OTF** (`v1.3.9`) | `Pretendard-Regular.otf` (`1,574,352 B`) + `Pretendard-Bold.otf` (`1,576,660 B`) | **3.15 MB** *(+JetBrains Mono = **3.34 MB**)* | 11,172자 + Inter Latin | `SIL OFL 1.1` (RFN 동일) | WOFF2 해제 비용 **0ms** (`Mmap` 즉시 등록). |
| **`Noto Sans KR` Static OTF** (`Noto CJK Sans2.004`) | `NotoSansKR-Regular.otf` (`4,644,748 B`) + `NotoSansKR-Bold.otf` (`4,816,044 B`) | **9.46 MB** *(1웨이트 ~4.64 MB)* | 11,172 한글 + 한자(KS X 1001) + 가나 + Latin | `SIL OFL 1.1` (RFN: `'Source'`) | 한자/일문 혼용 한국어 문서에 유리하나 용량 3배. |
| **`NotoSansKR[wght].ttf`** (`google/fonts`) | `NotoSansKR[wght].ttf` (`10,414,588 B`) | **10.41 MB** | 11,172 한글 + 한자 + 가나 (가변 100–900) | `SIL OFL 1.1` (RFN: `'Source'`) | 단일 파일이나 10 MB대, `default=100` 주의(§2.5). |
| **`Noto Sans CJK` Super TTC** (`Sans2.004`) | `00_NotoSansCJK.ttc.zip` (`95,183,504 B`) | **~95 MB+** | 한·중·일·홍콩 전종 7웨이트 | `SIL OFL 1.1` (RFN: `'Source'`) | Pan-CJK 전용 태그(`nochrome:cjk`)로만 제공. |
| **`Inter` / `JetBrains Mono`** (`google/fonts`) | `Inter[opsz,wght].ttf` (`876,576 B`), `JetBrainsMono[wght].ttf` (`187,208 B`) | **0.88 MB / 0.19 MB** | Latin / Monospace 코드블록 | `SIL OFL 1.1` (**RFN 없음** — `google/fonts` `OFL.txt` 원문 확인) | 영문/`<code>` 폴백용. |

#### Docker 2-티어(및 선택 CJK 티어) 확정안
- **핵심 원칙**: **`nochrome` Rust 바이너리 자체에는 CJK 폰트를 절대 `include_bytes!`로 내장하지 않는다.**
  - 바이너리 본체는 `musl` 정적 링크 기준 **~7–12 MB** (비압축)를 유지한다(실측 macOS LTO 바이너리 `6.89 MiB`, `fulgur v0.41.0` musl `.tar.gz` `9.36 MB`).
- **티어 구성**:
  1. **`ghcr.io/<org>/nochrome:slim` (또는 `:latest`, `FROM scratch`)**:
     - `nochrome` 정적 바이너리 + `THIRD_PARTY_NOTICES.md` + `LICENSE-*`만 포함 (**~8–16 MB**).
     - 웹폰트(`@font-face`) 자체 포함 HTML이나 호스트 폰트 볼륨 마운트(`-v ./fonts:/fonts --font-dir /fonts`) 사용자에게 최적.
  2. **`ghcr.io/<org>/nochrome:kr` (`FROM nochrome:slim` 위에 폰트 레이어 1개 추가)**:
     - `/usr/share/fonts/nochrome/`에 **무수정 업스트림 폰트** + `OFL.txt` 원문 배치:
       - 기본 추천 레이어: **`Pretendard-Regular.woff2` + `Pretendard-Bold.woff2` + `JetBrainsMono[wght].ttf` = `1.74 MB`** (총 이미지 **~10–18 MB**, OCI 압축 **~6–8 MB**! 400/700 정적 OTF 기반이라 `subsetter` 변형 오버헤드도 없고, `sans-serif`/`monospace` 즉시 완비).
       - *(WOFF2 기동 해제 3~5ms조차 없애려면 `.otf` 2종 + `JetBrainsMono` = `3.34 MB`, 총 이미지 **~12–20 MB** 선택 가능.)*
  3. **`ghcr.io/<org>/nochrome:cjk`** (선택): `NotoSansCJK` SubsetOTF/TTC 레이어(~30–100 MB)가 필요한 다국어(중·일·한) SaaS용 별도 태그.

#### SIL OFL 1.1 Reserved Font Name (RFN) 컴플라이언스 주의
`Pretendard` (`'Pretendard'`, `'Source'`, `'Inter'`, `'M PLUS 1'`)와 `Noto Sans KR` (`'Source'`)의 `OFL.txt`에는 **Reserved Font Name(RFN)**이 선언되어 있다.
- **컨테이너 레이어에 넣는 폰트 파일**: 글리프를 임의로 깎아낸 커스텀 서브셋 폰트를 원본 이름 그대로 배포하면 **RFN 위반**이 된다(수정 버전은 반드시 이름을 바꿔야 함). 따라서 컨테이너 폰트 레이어에는 **업스트림 릴리스의 무수정 폰트 파일**과 해당 `OFL.txt`를 그대로 포함한다.
- **PDF 파일 내부의 `subsetter` 서브세팅**: SIL OFL 공식 FAQ Q1.15에 따라 PDF 내 문서 임베딩(document embedding) 및 렌더링용 서브세팅은 허용되며, PDF 자체가 OFL로 전염되지 않는다.

### 5.3 한글 글리프 누락 / 토부(`.notdef`, GID 0) 진단 계약

`scratch`/`distroless`에서 한국어 텍스트를 렌더링할 때 시스템에 한글 폰트가 없으면 `parley`가 fallback을 찾지 못해 GID `0` (`.notdef` 두부/토부 `□`)을 방출한다.
- **감지 지점**: `parley` → `krilla` 방출 루프에서 `!cluster.is_space_or_nbsp() && !cluster.is_hard_line_break()`인 글리프의 `glyph.id == 0`을 카운트하고 샘플 문자·스크립트(`Hang` 등)를 수집한다.
- **기본 동작**: PDF는 계속 생성하되 구조화된 경고(`WarningCode::MissingGlyphs { count, sample_chars, hint: "mount fonts with --font-dir or use nochrome:kr image" }`)를 `stderr` 및 `RenderReport.warnings`에 출력한다(절대 무음 실패 금지).
- **엄격 모드(`--fail-on-missing-glyphs`)**: GID `0`이 1개라도 발생하면 Exit `4`로 실패시켜, 영수증·계약서에 `□□□`가 찍힌 PDF가 고객에게 발송되는 사고를 원천 차단한다.

---

## 6. 비-Cargo 내장 에셋 및 라이선스 컴플라이언스 감사

`blitz/docs/licensing.md`가 지적한 대로 `cargo-deny`는 Rust 크레이트의 `Cargo.toml` 메타데이터만 검사하며, `include_str!` / `include_bytes!`로 바이너리에 정적 내장되는 에셋은 누락된다. `blitz-dom 0.3.0-beta.6`과 `krilla 0.8.2` 소스를 직접 대조한 전체 비-Cargo 에셋 인벤토리는 다음과 같다:

| 파일 경로 | 크기 | 내장 방식 | 실제 라이선스 | 비고 및 준수 조치 |
|---|---|---|---|---|
| `blitz-dom-0.3.0-beta.6/assets/default.css` | **23,855 B** (1,171줄) | `include_str!` (`DEFAULT_CSS`) | **`MPL-2.0`** (1–3행 명시) | Gecko/Firefox UA 스타일시트 파생. 10–13행에 `@font-face { font-family: -moz-bullet-font; src: url("data:font/woff2;base64,...") }` (길이 1,507자 data URI → `1,112 B` WOFF2) 포함. |
| `blitz-dom-0.3.0-beta.6/assets/moz-bullet-font.otf` | **5,064 B** | `include_bytes!` (`BULLET_FONT`) | **`SIL OFL 1.1`** *(업스트림 Firefox 원문 기준)* | `name` 테이블에 `Mozilla`, `Mats Palmgren`, `Version 1.0`, `Mozilla_Bullet`이 기록되어 있으나 **파일 내부에 라이선스 문구가 빠져 있음**. Firefox [`layout/style/res/Mozilla_Bullet.bf`](https://searchfox.org/firefox-main/source/layout/style/res/Mozilla_Bullet.bf) 원문이 `SIL OFL 1.1`을 선언하므로 릴리스 고지문에 **명시적 SIL OFL 1.1 + 저작권 고지**를 수동 추가해야 함. |
| `krilla-0.8.2/icc/*.icc` (4개 파일) | `sRGB-v2-magic.icc`, `sRGB-v4.icc`, `sGrey-v2-magic.icc`, `sGrey-v4.icc` | `include_bytes!` | **`CC0-1.0`** (`saucecontrol/Compact-ICC-Profiles`) | 퍼미시브 퍼블릭 도메인 헌정; 저작권 제한 없음. |
| Docker 레이어 폰트 (`nochrome:kr` 등) | ~1.74–3.34 MB | 컨테이너 `/usr/share/fonts/nochrome/` | **`SIL OFL 1.1`** (`Pretendard`, `JetBrains Mono`) | 무수정 원본 파일 + `OFL.txt` 원문을 동일 디렉터리 및 `/licenses/`에 동봉. |

### 릴리스 `THIRD_PARTY_NOTICES.md` 및 `deny.toml` 필수 항목 템플릿

1. **`deny.toml`**: GPL/AGPL/LGPL 전면 거부, `MPL-2.0`만 `stylo`/`cssparser`/`selectors` 14개 크레이트 사유 주석과 함께 허용(`Unicode-3.0`, `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`, `CC0-1.0`, `MIT`, `Apache-2.0` 포함).
2. **`THIRD_PARTY_NOTICES.md`** (바이너리 릴리스 아카이브 & 모든 Docker 이미지 루트에 동봉):
   - **Cargo 의존성 고지**: `cargo-about`로 `Cargo.lock` 기반 전체 크레이트 고지 자동 생성.
   - **`MPL-2.0` Section 3.2(a) 소스 접근 안내**: 수정 없는 `MPL-2.0` 크레이트(`stylo`, `selectors`, `cssparser` 등 14종 + `blitz-dom/assets/default.css`)의 정확한 버전 고정 크레이트/저장소 위치(`Cargo.lock` 동봉) 및 `LICENSE-MPL-2.0` 전문.
   - **비-Cargo 내장 에셋 고지**:
     - `Mozilla_Bullet.bf` / `moz-bullet-font.otf`: `Copyright Mozilla & Mats Palmgren — SIL Open Font License 1.1` (+ OFL 1.1 전문 또는 링크).
     - `Compact-ICC-Profiles` (`krilla/icc/*.icc`): `CC0-1.0 Universal`.
   - **컨테이너 폰트 고지** (`nochrome:kr` 이상): `Pretendard` (`Copyright (c) 2021 Kil Hyung-jin`, `Adobe`, `Inter Project`, `M+ FONTS Project` — `SIL OFL 1.1` 전문) 및 `JetBrains Mono` (`SIL OFL 1.1` 전문).

---

## 7. v0.1 구현 규칙 체크리스트 & 후속 티켓 핸드오프

### 후속 티켓(#4, #6) 및 v0.1 크레이트 구현 규칙

- [ ] **Rust 툴체인 & 크레이트 핀**: MSRV `1.92+`, `blitz-dom = "=0.3.0-beta.6"`, `blitz-html = "=0.3.0-beta.6"`, `krilla = "0.8.2"`. (`parley 0.14`는 `rustc 1.96` 요구이므로 `0.13` 핀 유지.)
- [ ] **`nochrome-fonts` (FontContext 관리)**:
  - `CollectionOptions { shared: true, system_fonts: ... }` 사용 (`BaseDocument.font_ctx` 비공개 우회).
  - `BULLET_FONT` (`blitz_dom::BULLET_FONT`) 생성 직후 수동 등록 필수.
  - Linux 컨테이너 타깃에서 `yeslogic-fontconfig-sys` 동적 링크 회피(`system-fonts` 비활성 또는 `fontconfig-dlopen` + 순수 Rust 디렉터리 스캐너).
  - `--font-dir` 스캐너는 `load_fonts_from_paths` 대신 파일당 1회 `Mmap` + `wuff` 선해제 + `collection.register_fonts`로 TTC 중복 매핑 차단.
  - `fontconfig` 미존재 환경용 `append_generic_families` + `append_fallbacks(Hang / Hani+ko / Hani)` 자동 바인딩.
- [ ] **`nochrome-pdf` (`parley 0.13` → `krilla 0.8.2` 브릿지)**:
  - `Font` 캐시 키 `(blob_id, face_index, var_coords_bits)` 강제.
  - `run.normalized_coords()`가 비기본 값이면 `fvar`+`avar` 역변환 후 `Font::new_variable` 호출.
  - `run.synthesis().skew()` / `embolden()` 및 `font-size == 0` `NaN`/`Inf` 가드 구현.
  - GID `0`(`.notdef`) 토부 감지 카운터 + `--fail-on-missing-glyphs` 플래그 지원.
- [ ] **`nochrome-net` (`NetProvider` 보안 샌드박스)**:
  - 기본 `ResourcePolicy::Offline` (`data:` + `canonicalize`된 `--base-dir` 내부 `file://`만 허용, `stdin` 시 `file://` 전면 차단).
  - `--allow-remote` 시 SSRF 사설/메타데이터 IP 차단 + 타임아웃 + 리다이렉트 재검증 + 용량 상한.
  - 자체 in-flight 카운터 + `@import`→`@font-face` 유한 드레인 루프 + `wuff` 선검증 + `--strict-resources`.
- [ ] **릴리스 & Docker 파이프라인**:
  - `blitz-dom/complex-scripts` 기본 OFF (선택 feature로만 노출).
  - Docker 2-티어(`nochrome:slim` `FROM scratch` ~8–16 MB, `nochrome:kr` +`Pretendard-Regular/Bold.woff2` + `JetBrainsMono[wght].ttf` ~10–18 MB) + `THIRD_PARTY_NOTICES.md` & `OFL.txt` 포함.

---

## Primary Sources & References

- **Blitz (`v0.3.0-beta.6`)**:
  - [`packages/blitz-dom/Cargo.toml`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-dom/Cargo.toml) (`complex-scripts`, `system-fonts`, `woff`, `skrifa`)
  - [`packages/blitz-dom/src/lib.rs`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-dom/src/lib.rs) (`DEFAULT_CSS`, `BULLET_FONT`, `build_single_font_ctx`)
  - [`packages/blitz-dom/src/document.rs`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-dom/src/document.rs) (`BaseDocument::new`, `load_resource`, `pending_critical_resources`)
  - [`packages/blitz-dom/src/net.rs`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-dom/src/net.rs) (`FontFaceOverrides`, `FontFaceHandler`, `fetch_font_face`, `MAX_IMPORT_DEPTH`)
  - [`packages/blitz-dom/src/layout/text_transform.rs`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-dom/src/layout/text_transform.rs) (`WordSegmenter::new_for_non_complex_scripts`)
  - [`packages/blitz-dom/assets/default.css`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-dom/assets/default.css) & [`moz-bullet-font.otf`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-dom/assets/moz-bullet-font.otf)
  - [`packages/blitz-traits/src/net.rs`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-traits/src/net.rs) & [`packages/blitz-net/src/lib.rs`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/packages/blitz-net/src/lib.rs)
  - [`docs/licensing.md`](https://github.com/DioxusLabs/blitz/blob/main/docs/licensing.md) & [`deny.toml`](https://github.com/DioxusLabs/blitz/blob/v0.3.0-beta.6/deny.toml)
- **Firefox Mozilla Bullet Font**:
  - [`layout/style/res/Mozilla_Bullet.bf`](https://searchfox.org/firefox-main/source/layout/style/res/Mozilla_Bullet.bf) (`SIL OFL 1.1`)
- **Parley / Fontique (`v0.13.0` / `v0.14.0`)**:
  - [`parley/Cargo.toml`](https://github.com/linebender/parley/blob/v0.14.0/parley/Cargo.toml), [`parley_engine/src/analysis.rs`](https://github.com/linebender/parley/blob/v0.14.0/parley_engine/src/analysis.rs), [`parley_engine/src/shape/shaper.rs`](https://github.com/linebender/parley/blob/v0.14.0/parley_engine/src/shape/shaper.rs)
  - [`fontique/Cargo.toml`](https://github.com/linebender/parley/blob/v0.14.0/fontique/Cargo.toml), [`fontique/src/collection/mod.rs`](https://github.com/linebender/parley/blob/v0.14.0/fontique/src/collection/mod.rs), [`fontique/src/backend/fontconfig.rs`](https://github.com/linebender/parley/blob/v0.14.0/fontique/src/backend/fontconfig.rs), [`fontique/src/fallback.rs`](https://github.com/linebender/parley/blob/v0.14.0/fontique/src/fallback.rs), [`fontique/src/source_cache.rs`](https://github.com/linebender/parley/blob/v0.14.0/fontique/src/source_cache.rs)
- **Krilla (`krilla-v0.8.2`) & Subsetter (`v0.2.6`) & Wuff (`v0.2.10`)**:
  - [`krilla/crates/krilla/src/text/font.rs`](https://github.com/LaurenzV/krilla/blob/krilla-v0.8.2/crates/krilla/src/text/font.rs), [`cid.rs`](https://github.com/LaurenzV/krilla/blob/krilla-v0.8.2/crates/krilla/src/text/cid.rs), [`data.rs`](https://github.com/LaurenzV/krilla/blob/krilla-v0.8.2/crates/krilla/src/data.rs), [`examples/parley.rs`](https://github.com/LaurenzV/krilla/blob/krilla-v0.8.2/crates/krilla/examples/parley.rs)
  - [`krilla/crates/krilla/icc/LICENSE`](https://github.com/LaurenzV/krilla/blob/krilla-v0.8.2/crates/krilla/icc/LICENSE) (`CC0-1.0`)
  - [`typst/subsetter/src/lib.rs`](https://github.com/typst/subsetter/blob/v0.2.6/src/lib.rs), [`interjector.rs`](https://github.com/typst/subsetter/blob/v0.2.6/src/interjector.rs), [`cff2.rs`](https://github.com/typst/subsetter/blob/v0.2.6/src/cff2.rs)
  - [`nicoburns/wuff/wuff/src/decompress_woff2.rs`](https://github.com/nicoburns/wuff/blob/main/wuff/src/decompress_woff2.rs)
- **컨테이너 폰트 1차 출처**:
  - [`orioncactus/pretendard` (`v1.3.9`) & `LICENSE`](https://github.com/orioncactus/pretendard/blob/main/LICENSE)
  - [`notofonts/noto-cjk` (`Sans2.004`)](https://github.com/notofonts/noto-cjk/releases/tag/Sans2.004)
  - [`google/fonts`: `NotoSansKR/OFL.txt`](https://github.com/google/fonts/blob/main/ofl/notosanskr/OFL.txt), [`Inter/OFL.txt`](https://github.com/google/fonts/blob/main/ofl/inter/OFL.txt), [`JetBrainsMono/OFL.txt`](https://github.com/google/fonts/blob/main/ofl/jetbrainsmono/OFL.txt)
