# M9 결정 사항과 남은 확인

0.1.0 릴리스(후보 2026-10-19, W4b 반영 2026-10-20), 0.2.0(propertee2-java 0.47.0을 따라간 갱신, 2026-11-18),
0.3.0(propertee2-java 0.50.0을 따라간 갱신, 2026-11-29), 0.4.0(propertee2-java 0.51.0을 따라간 갱신,
2026-11-30), 0.5.0(propertee2-java 0.52.0을 따라간 갱신, 2026-12-01), 0.5.1(그 뒤의 Java `634443f`를 따라간
갱신, 같은 날), 0.6.0(propertee2-java 0.53.0을 따라간 갱신과 `--check`, 2026-12-05)에서 사람이 정하거나 직접
확인해야 하는 것을 모았다. 근거는
[`PORTING_PLAN.ko.md`](PORTING_PLAN.ko.md) §8.2와 M9 항목이다. (a)는 2026-11-29에 반영했고, (b)는 같은 날
B2로 정해 배포했다. (c)는
스펙이 정해 닫혔다. (e)는 W4b(2026-10-20)에서 정한 것의 기록이고, (f)는 그 결정에서 나온 스펙 수정 제안이며,
(g)는 0.2.0에서, (h)는 0.3.0에서, (i)는 0.4.0에서, (j)는 0.5.0과 0.5.1에서, (k)는 그 뒤 스펙 v0.41.0(propertee2-java
0.53.0)을 따라갈 때 정한 것의 기록이고, (l)은 `propertee2 --check`를 더할 때 정한 것이다(Java 0.54.0이 뒤따랐다).
(m)은 스펙 v0.42.0(propertee2-java 0.56.0, `LIST_DIR` 이름 패턴 여러 개)을, (n)은 스펙 v0.43.0(propertee2-java
0.57.0, 파일 인코딩)을, (o)는 propertee2-java 0.58.0(디버거 쪽 CLI의 `--show-shell`·`--show-result`와 JSON 표시)을,
(p)는 스펙 v0.44.0(인코딩 목록을 닫음)을, (q)는 스펙 v0.45.0(`PROGRESS`)을 따라갈 때 정한 것이다. (r)과 (s)는 편집기용
언어 서버 `propertee2 --lsp`를 더할 때 정한 것이고, (t)는 스펙 v0.46.0(propertee2-java 0.61.0, `LIST_DIR` 나열 옵션)을, (u)는
스펙 v0.47.0(propertee2-java 0.62.0, 모듈의 import)을 따라갈 때 정한 것이다.

## (a) 스펙 저장소 README의 구현체 표에 Rust 행 추가

**반영(2026-11-29):** 사용자 요청으로 아래 제안대로 넣었다(ProperTee 2e12e1d). (b)가 B2로 정해져 스펙 README의
대표 온라인 플레이그라운드가 Rust 엔진이 되었으므로, Rust 행의 상태 끝에 온라인 플레이그라운드 링크를 붙였다
(JavaScript 행은 그 전 커밋 066cece에서 "JavaScript playground"를 가리키게 했다). 표 아래 문단에 있는 다른
구현체의 수치(propertee2-java 0.10.0, 108개 픽스처 등)는 그대로다. 아래는 반영 전의 제안이다.

`ProperTee/README.md`의 `## Implementations` 표(열: `Implementation | Repository | Runtime | Status`)와
`ProperTee/README.ko.md`의 `## 구현체` 표(열: `구현체 | 저장소 | 런타임 | 상태`)에 한 줄씩 넣는다. 자리는
**JavaScript 행 바로 아래, Java (legacy) 행 위** — 활성 구현체 뒤, 유지보수 구현체 앞이다.

`README.md`:

```markdown
| **Rust** | [propertee2-rust](https://github.com/flatide/propertee2-rust) | Rust (single native binary `propertee2`; async single-baton executor; `wasm32` build for browsers) | Active — port of propertee2-java 0.50.0 (spec v0.38.0); passes the 175-fixture suite natively and as wasm |
```

`README.ko.md`:

```markdown
| **Rust** | [propertee2-rust](https://github.com/flatide/propertee2-rust) | Rust (단일 네이티브 바이너리 `propertee2`, async 단일 바톤 실행기, 브라우저용 `wasm32` 빌드) | 활성 — propertee2-java 0.50.0 포팅(스펙 v0.38.0), 175개 픽스처를 네이티브와 wasm 모두 통과 |
```

함께 고칠 곳:

- 표 아래 문단은 2026-11-29에도 "propertee2-java(0.10.0)… 스펙 v0.13.0… 108개 픽스처" 시점의 문장이다(스펙
  저장소의 제목은 v0.38.0). Rust를 넣는다면 한 문장을 더한다: "propertee-rust (0.3.0) implements spec v0.38.0
  and passes the same 175-fixture suite as propertee2-java 0.50.0, natively and as wasm32." /
  "propertee-rust(0.3.0)는 스펙 v0.38.0을 구현하고 propertee2-java 0.50.0과 같은 175개 픽스처를 네이티브와
  wasm32 모두에서 통과합니다."
- 같은 문단의 "All implementations share the same ANTLR4 grammar"는 Rust에도 맞지만 방식이 다르므로 괄호를
  붙이는 편이 정확하다: "(the Rust implementation parses with a hand-written parser that replays the
  generated parser's ATN, so its trees and syntax errors match ANTLR's)".
- (b)에서 A를 고르면 Rust 행 상태에 "powers the online playground"(KO: "온라인 플레이그라운드 구동")를
  붙이고 JavaScript 행에서는 뗀다. B를 고르면 JavaScript 행은 그대로 두고 `## Online Playground` 절의
  링크를 정한다.
- 링크 `https://github.com/flatide/propertee2-rust`는 `Cargo.toml`의 `repository` 값이다. 그 공개 저장소에
  2026-11-29에 0.3.0이 처음 올라갔다(crate와 이 문서들이 부르는 이름은 그대로 `propertee-rust`다).

## (b) 플레이그라운드 호스팅 위치 (§8.2-4)

**결정(2026-11-29):** 사용자 요청으로 B2를 택했다. 플레이그라운드는 https://flatide.github.io/propertee2-rust/
에 있고, `.github/workflows/pages.yml`이 `main`에서 배포한다(저장소 설정 Pages의 Source는 "GitHub Actions",
About의 Website도 이 주소). 아래 "권장: B2"의 링크 두 가지도 같은 날 넣었다. 스펙 README(`README.md`,
`README.ko.md`)는 맨 위 링크와 `## Online Playground`가 이 주소를 가리키고 JavaScript 플레이그라운드 주소를 따로
남긴다(ProperTee 066cece). propertee-js 플레이그라운드 페이지의 상단 바에는 이 플레이그라운드로 가는 링크가
있다(propertee-js f1f2e3d). 아래는 결정 전의 비교다.

지금 온라인 플레이그라운드는 propertee-js 저장소의 GitHub Pages(https://flatide.github.io/propertee-js/,
propertee-js README의 파일 표에 따르면 `main` 브랜치의 `docs/index.html`)에 있고 JavaScript 엔진
(`docs/dist/propertee-bundle.js`)을 쓴다. 이
저장소의 `web/playground/index.html`은 그 페이지를 가져와 엔진 호출부만 wasm 글루로 바꾼 것이고, 엔진을 두
배치에서 찾는다: 배포 배치(`index.html` 옆의 `propertee.js`와 `propertee.wasm`)와 저장소 배치(저장소
루트를 서빙하고 `/web/playground/`를 열면 `../propertee.js`와 `../../dist/wasm/propertee.wasm`).
`dist/wasm/`의 산출물은 저장소에 들어 있으므로 어느 쪽이든 Rust 빌드 없이 파일 복사만으로 배포된다.

### A. propertee-js의 Pages에서 엔진을 교체

```sh
# propertee-rust에서 sh build-wasm.sh로 dist/wasm/을 갱신한 뒤, propertee-js 작업 사본에서:
cp ../propertee-rust/web/playground/index.html docs/index.html
cp ../propertee-rust/dist/wasm/propertee.js ../propertee-rust/dist/wasm/propertee.wasm ../propertee-rust/dist/wasm/THIRD-PARTY-NOTICES docs/
git add docs/index.html docs/propertee.js docs/propertee.wasm docs/THIRD-PARTY-NOTICES
```

- Pages 설정은 그대로다(`main` / `docs`). URL이 바뀌지 않아 스펙 README와 propertee-js README의 링크가
  그대로 맞는다.
- `docs/dist/propertee-bundle.js`와 `docs/dist/scratch.html`은 남긴다 — 스펙 README의 "Embedding in a Web
  Page" 절이 가리킨다.
- 장점: 플레이그라운드가 하나이고, 방문자가 레퍼런스(Java)와 byte 단위로 같은 엔진을 쓴다.
- 단점: 릴리스마다 저장소를 건너 세 파일을 복사해야 한다(페이지·글루·wasm은 ABI 리비전 2로 묶인 한 벌이라
  어긋나면 안 된다). propertee-js가 다른 프로젝트의 바이너리(0.2.0에서 약 1.89 MB)를 릴리스마다 이력에 쌓는다.
  JavaScript 구현은 브라우저 시연 페이지를 잃고, propertee-js의 README "Try the Playground"와 `CLAUDE.md`
  (`docs/index.html`을 JS 플레이그라운드로 설명하고 `highlightSyntax()`의 빌트인 목록을 거기서 관리)가 실제와
  달라지므로 함께 고쳐야 한다.

### B. 이 저장소의 `web/`를 별도 Pages로 (https://flatide.github.io/propertee2-rust/)

두 가지 방식이 있다.

- **B1, 브랜치 배포.** Settings → Pages → Source: "Deploy from a branch", `main` / `(root)`. 페이지는
  `https://flatide.github.io/propertee2-rust/web/playground/`가 되고 저장소 배치를 그대로 쓴다(추가 파일
  없음). 루트 주소에는 페이지가 없으므로 루트에 `index.html`(리다이렉트)을 두거나 링크를
  `/web/playground/`로 건다. 저장소 전체가 Pages로 공개된다.
- **B2, Actions 배포(권장 형태).** Settings → Pages → Source: "GitHub Actions"로 두고 워크플로
  `.github/workflows/pages.yml`을 추가한다. 사이트 루트에 배포 배치(`index.html`, `propertee.js`,
  `propertee.wasm`)와 라이선스 고지 `THIRD-PARTY-NOTICES`만 올린다. 워크플로는 `dist/wasm`의 `.sha256`을
  검사할 뿐 빌드하지 않는다. 액션은 2026-11-29의 최신 메이저 버전(checkout v7, upload-pages-artifact v5,
  deploy-pages v5)이고, GitHub의 Pages 예제처럼 진행 중인 배포는 취소하지 않는다(`cancel-in-progress: false`).

- 장점: 페이지·글루·wasm이 같은 커밋에서 함께 배포되어 어긋날 수 없다. propertee-js는 자기 엔진의
  플레이그라운드를 그대로 갖는다. 다른 저장소에 바이너리를 쌓지 않는다.
- 단점: URL이 하나 더 생긴다. 스펙 README의 `## Online Playground` 링크를 어느 쪽으로 둘지 정해야 하고,
  기존 URL은 계속 JavaScript 엔진을 보여 준다. 저장소가 비공개면 요금제에 따라 Pages를 쓸 수 없을 수 있다.

### 권장: B2

페이지와 엔진은 ABI로 묶인 한 벌이므로 같은 커밋에서 배포하는 쪽이 안전하고, 릴리스 절차가
`sh build-wasm.sh` → 커밋 → 푸시로 끝난다. 스펙 README의 `## Online Playground`는 새 URL을 "the online
playground (the Rust engine, byte-exact with the reference runtime)"로 가리키고, propertee-js 플레이그라운드는
"JavaScript runtime playground"로 남긴다. propertee-js 쪽 페이지에는 새 플레이그라운드로 가는 링크 한 줄만
더하면 된다. 플레이그라운드를 하나로 합치는 것이 더 중요하면 A를 고르고, 위 복사 세 줄을 릴리스 절차에
넣는다.

## (c) 문자열 단위와 호출 깊이 상한을 스펙에 넣을지 (§8.2-2) — 스펙이 정했다

0.1.0 때의 제안은 "호출 깊이 상한은 스펙에 넣지 않는다, 문자열 단위는 비파괴적인 설명으로 적되 하나로 고정한다면
Unicode scalar value(code point) 쪽"이었다. 그 뒤 스펙이 둘 다 정했다:

- **문자열 단위는 UTF-16 code unit이다.** 스펙 v0.29.0의 Regular expressions 절이 "Positions and lengths count
  UTF-16 code units in both runtimes, as `LEN`, `SUBSTRING` and `FIND` do, so an emoji counts as 2"라고 적고,
  v0.31.0의 `ALIGN_*` 절도 `LEN`이 UTF-16 code unit을 센다고 다시 적는다. fixture `153_align`은
  `LEN("😀")`이 2이고 `SUBSTRING("😀", 1, 1)`이 짝 없는 surrogate 하나(한 칸)임을 고정한다. 0.1.0 때 권한
  code point 쪽은 받아들여지지 않았다. 그래서 0.2.0은 R-VAL-1(문자 단위)을 거두고 Java처럼 UTF-16 code unit을
  센다((g)1).
- **호출 깊이는 여전히 런타임 재량이고, Java는 64로 정했다.** 스펙 v0.37.0의 Resource Limits는 재귀 깊이를
  호스트·런타임 재량으로 두고 스크립트가 특정 깊이에 기대지 말라고 한다. Java 0.47.0은 그 안에서 64를
  고정했고(`Interpreter.MAX_CALL_DEPTH`; Java 저장소의 `docs/LANGUAGE.md` §Recursion에 런타임 주석으로 적었고, 스펙
  저장소의 정본에는 없다), 0.2.0도 모든 대상에서 64를 기본으로 한다((g)2). 숫자와 메시지를 스펙에 넣자는
  제안은 하지 않는다 — 0.1.0 때의 권장 그대로다.

`s = "a😀"`로 세 런타임을 직접 실행해 본 기록. 0.1.0 때의 표에 propertee-rust 0.2.0의 행을 더했다(2026-11-17
jar 0.47.0과 함께 돌려 `PRINT(LEN(s), CHARS(s), s.2, SUBSTRING(s, 2, 1), FIND(s, "😀"), SORT(["Ａ", "😀"]))`가
`3 [ 'a', '?', '?' ] ? ? [ 2 ] [ '😀', 'Ａ' ]`로 같았다):

| | `LEN` | `CHARS` | `SUBSTRING`·`FIND`·`.N` | 문자열 정렬 |
|---|---|---|---|---|
| propertee2-java | 3 (UTF-16) | `[ 'a', '?', '?' ]` (반쪽 surrogate) | UTF-16 단위(`s.2`는 `?`) | UTF-16 순서 |
| propertee-js | 3 (UTF-16) | `[ 'a', '😀' ]` (code point) | UTF-16 단위(`s.2`는 반쪽 surrogate) | UTF-16 순서 |
| propertee-rust 0.1.0 | 2 (code point) | `[ 'a', '😀' ]` (code point) | code point 단위(`s.2`는 `😀`) | UTF-16 순서 |
| propertee-rust 0.2.0 | 3 (UTF-16) | `[ 'a', '?', '?' ]` (반쪽 surrogate) | UTF-16 단위(`s.2`는 `?`) | UTF-16 순서 |

(0.1.0 때 세 런타임으로 직접 실행해 확인했다. propertee-js는 `LEN`이 `a.length`, `CHARS`가 `Array.from(str)`이라 한
런타임 안에서도 단위가 섞여 있다. 정렬은 셋 다 같다: `SORT(["Ａ", "😀"])`가 모두 `[ '😀', 'Ａ' ]`이다.)

## (d) 사람이 직접 확인할 것

### 1. Safari·Firefox에서 플레이그라운드 스모크

0.1.0은 Chrome 154(macOS)에서 확인했다: 샘플 23개가 jar 출력과 같고, 폭주 재귀 세 모양이
`Maximum function call depth exceeded (128)`(0.1.0의 문구)로 끝나고, SLEEP 루프의 Stop이 즉시 듣고, 디버거(진입 정지,
Step, Continue, `multi` 워커 안의 브레이크포인트, Stop)가 동작했다. 최종 트리(2026-10-21)에서 다시 확인한 것:
재귀 18가지 모양(`web/test/depth-probe.mjs`의 모양과 블록 20겹)을 `f(120)`·`f(127)`·`f(100000)`으로 돌린 54건이
모두 트랩 없이 끝나고 Node 25와 결과가 같다. 일시 정지 중의 Stop은 `multi` 안에서도 세션 전체를 끝낸다. 세션이
끝나면 VARIABLES 패널이 빈다. 읽지 않은 `FILE_LINES` 배열은 `<lines of '…', not read yet>`로 보이고 파일을
읽지 않는다. Safari와 Firefox는 아직이다.

0.2.0의 플레이그라운드는 2026-11-17에 macOS의 Chrome 154에서 확인했다. **사람이 아니라** 리드 에이전트(Claude)가
사용자의 Chrome에서 브라우저 자동화로 한 것이다(병합 트리 ee74fe0을 `python3 -m http.server`로 서빙; 정렬은 그 뒤
063162e에서 다시). 본 것:

- 페이지가 콘솔 에러 없이 뜬다. 키워드 바에 `on error`와 `otherwise`가 있고 편집기가 `otherwise`를 강조하며,
  빌트인 패널에 `PRINTF`, `TRUNC`, `FORMAT`, `TEXT`, `ALIGN_LEFT`/`RIGHT`/`CENTER`, `REGEX_FIND_ALL`이 있다.
  (바로잡음: "콘솔 에러 없이"는 자동화 도구로 읽은 `console.*` 메시지만 본 것이다. 브라우저가 직접 찍는 실패한
  요청의 에러는 그 도구에 보이지 않아서, 저장소 배치에서 엔진을 `index.html` 옆에서 먼저 찾다가 나던
  `propertee.wasm` 404를 놓쳤다. 0.1.0부터 있던 것을 0.3.0을 올린 뒤 사용자가 Chrome 개발자 도구에서 찾았고,
  그 뒤 고쳤다 — CHANGELOG [Unreleased], BUILD.md의 플레이그라운드 절.)
- 샘플 24: `Runtime error: Runtime Error at line 37:9: save report: disk full`이 한 번(빨간색) 보이고 그 뒤에
  핸들러의 출력(`handler: save report: disk full`, `at line 37 column 9`, `records before the error: 2`)이 오며 37번
  줄이 표시된다.
- 핸들러가 `SLEEP(60000)`하는 동안 Stop(Run 1.5초 뒤)한 스크립트: `start`, `Runtime error: Runtime Error at line
  7:9: boom`, `in handler: boom 7 9`, `Execution stopped.`이고 `never`는 찍히지 않으며 7번 줄이 표시된다(`_ERROR`의
  필드가 맞다).
- 4번 줄의 `PRINT(x +)`: `Parser Error: Line 4:14 - mismatched input ')' expecting {…}` — 열 14는 1부터 센 `)`이고,
  4번 줄이 표시된다.
- 디버거: 함수 안의 `debug`에서 3번 줄에 멈추고(표시) 변수가 n=3, total=6이며, Continue → `7`, "Debug session
  ended.". 화면은 줄만 보이므로 스냅샷·호출 스택의 열은 Node 하네스가 고정한다.
- `TEXT`의 도움말이 영어와 한국어로 보인다.
- 샘플 25개가 모두 끝까지 돈다(각 약 0.15–1 s). 에러 줄은 일부러 실패하는 `SHELL` 명령을 담은 샘플 20에만 있다.
- 샘플 25의 표가 처음에는 맞지 않았다: 출력 글꼴(SF Mono 13 px)이 한글·CJK·전각 문자를 2 × 7.8 px가 아니라
  11.25 px로 그려 `사과`가 든 줄이 왼쪽으로 밀렸다(텍스트는 jar와 같다). wasm 패키지가 넓은 문자 구간을 엔진의
  열 너비 상자로 감싸게 고친 뒤(063162e; BUILD.md의 플레이그라운드 절) 같은 Chrome에서 줄이 맞았다.
- `depth-probe.mjs` Part D 방식(모양 17가지 × Run·디버그, 바이너리·모듈 경유: 35칸, 프로세스 하나씩; UTF-16 병합
  전의 엔진 빌드): 트랩 없는 최대 예산이 메인 스레드 487 KiB로 기본 256 KiB에 1.90배 여유가 있고, 전용 워커는
  247 KiB(두 번 모두)로 256 KiB 아래로 내려가는 칸이 넷이다 — 워커의 `'auto'`(160 KiB)는 아직 필요하고 1.54배
  여유가 있다. 글루의 기본값으로는 두 곳 모두 트랩이 없었다(BUILD.md의 스택 예산 절, R-WASM-3).

아직 사람이 할 것: Safari와 Firefox(아래), 실제 VS Code 세션(2), Linux 호스트(3, 4). Firefox·Safari의 스택 한계와
스택 가드의 비용(`cpu.tee`)은 0.2.0에서 재지 않았다.

```sh
sh build-wasm.sh && python3 -m http.server 8000   # 저장소 루트에서
# Safari(데스크톱, 가능하면 iOS)와 Firefox에서 http://<host>:8000/web/playground/
```

- 콘솔에 에러가 없다(엔진 트랩 때의 `console.error`는 예외). 네트워크 탭에서 `propertee.wasm`과 `propertee.js`
  요청이 하나씩이고 둘 다 200이다.
- 샘플을 모두 실행한다. 출력은 `node web/test/playground-samples.mjs`가 비교하는 참조와 같아야 한다.
- 폭주 재귀: `return f(n - 1)`, `return 1 + f(n - 1)`, 루프·if·`{"a": [f(n - 1)]}` 모양이 모두 재귀 호출
  위치가 붙은 `Function calls exceeded maximum depth (N). Check for a function that calls itself without
  end.`(보통 64, 아주 깊게 중첩된 모양은 스택 예산 때문에 더 작은 N)으로 끝나고 트랩(`engine trap: …`)이
  아니다. Safari와 Firefox의 메인 스레드와 워커 스택은 재지
  않았다 — 트랩이 나면 `node web/test/depth-probe.mjs --part d` 방식으로 그 브라우저의 트랩 없는 최대 예산을
  재고, `crates/propertee-wasm/src/config.rs`의 `DEFAULT_STACK_BUDGET`(워커는 글루의 `SMALL_STACK_BUDGET`)을
  그보다 넉넉히 낮춘다(BUILD.md의 스택 예산 절).
- `SLEEP`이 든 루프를 Stop하면 바로 `Execution stopped.`이고 그 뒤 출력이 없다.
- 디버거: 진입 정지, Step(함수 안으로, 지역 변수 표시), Continue, 거터 브레이크포인트, Stop.
- 200만 번 도는 CPU 루프 중에도 페이지가 반응한다(poll 예산 5,000 step).

### 2. 바이너리를 쓰는 실제 VS Code 세션

`tests/dap_vscode.rs`가 확장 0.6.1이 보내는 요청 순서를 재생해 검사하지만, 실제 VS Code에서 돌려 보지는
않았다.

1. 확장 설치: `ProperTee/editors/vscode/propertee-0.6.1.vsix`(Extensions → … → Install from VSIX…).
2. `settings.json`: `"propertee.runtime.command": "<절대 경로>/propertee2"`, `"propertee.runtime.args": []`.
3. `.tee` 파일을 열고 ▶(Run): 통합 터미널에 출력이 나온다.
4. F5(launch.json 없이): 줄 브레이크포인트에서 멈춤, step over/into/out, 호출 스택, Locals/Globals,
   Debug Console 평가와 hover 평가, `debug` 문, `multi` 워커 안의 브레이크포인트, Stop(disconnect)과
   Restart.
5. `launch.json`에 `"props": {"width": 100}`과 `"args": ["a", "b"]`를 넣고 `::width`·`_ARGS`가 보이는지,
   "Run Without Debugging"이 멈추지 않고 끝나는지 본다.

### 3. musl 바이너리를 Linux 호스트에서

musl 바이너리(`build-linux.sh`가 `dist/propertee2-linux-x86_64`와 `dist/propertee2-linux-aarch64`로 복사한다)는
macOS에서 rust-lld로 교차 빌드되고 `file`로 형식(x86_64는 `static-pie`, aarch64는 `statically linked`)을
확인했을 뿐, 한 번도 실행하지 않았다. aarch64 바이너리(2026-12-14 추가)는 테스트까지 aarch64 musl로
컴파일되는 것(`cargo check --workspace --all-targets --target aarch64-unknown-linux-musl`)도 확인했다. 아래를
x86_64 서버와 aarch64 서버에서 각각 그 아키텍처의 바이너리로 돌린다.

```sh
file propertee2-linux-x86_64              # ELF 64-bit ... static-pie linked
sha256sum -c propertee2-linux-x86_64.sha256
./propertee2-linux-x86_64 --version       # propertee2 0.3.0 (musl-static)
echo 'PRINT("hello", 1 + 2)' > /tmp/hello.tee && ./propertee2-linux-x86_64 /tmp/hello.tee
```

함께 볼 것: `SHELL("echo hi")`; `DATE()`/`TIME()`이 호스트 시간대와 맞는지(`/etc/localtime`과 `TZ` 직접 파싱 —
Debian 계열과 RHEL 계열 각각); `http://` 요청; 검색 권한이 없는 디렉터리(root가 아닌 사용자로 `chmod 000`)를
`SHELL_CTX`의 cwd로 줄 때의 메시지(R-HOST-6 — 없는 디렉터리는 그 전에 `directory does not exist`로 걸린다);
`LIST_DIR`의 패턴이 Linux JDK처럼 정준 등가 없이 맞는지(분해된 한글 이름의 파일을 `한*`로 — macOS에서는 맞고
Linux에서는 맞지 않아야 한다; `host::Glob`); 파일 에러가 jar와 같은지 — 파일 패키지의 비교는 macOS에서만 했으므로
`ENOTDIR`와 `EACCES`가 겹치는 경로에서 어느 쪽이 먼저인지, `chattr +i`로 만든 `EPERM`(`Operation not permitted:
<path>`), glibc·musl의 문구를 본다; OS
에러 문구가 glibc의 것인지(예: 심볼릭 링크 고리의 `Too many levels of symbolic links`, R-HOST-8 — 바이너리 안에
문구가 있음은 macOS에서 확인했다); `SHELL("ulimit -n")`이 올린 한도를 보이는지(R-CLI-8); UTF-8이 아닌 파일
이름(macOS APFS가 거부해 단위 테스트로만 검사했다); 폐쇄망 서버에서 `--dap`. JDK 25와 jar가 있으면
`tools/diff-run.sh`로 fixture와 샘플 스크립트를 비교한다(`-b`로 이 바이너리를 지정).

배포하기 전에: Rust 툴체인에는 musl 1.2.5의 `COPYRIGHT` 파일이 없어 `THIRD-PARTY-NOTICES`의 musl 항목은 그
파일이 빠졌다고만 적는다. musl 1.2.5 소스의 `COPYRIGHT`로
`python3 tools/third-party-notices.py --musl-copyright <파일>`을 돌려 넣고, `dist/THIRD-PARTY-NOTICES`를
바이너리와 함께 넘긴다. 도구는 루트의 파일만 고치므로 `sh build-linux.sh` 전에 돌리거나, 뒤에 돌렸다면
`sh build-linux.sh`를 다시 돌린다(스크립트가 루트의 파일을 `dist/`로 복사한다).

### 4. Linux에서 gnu 빌드

gnu 빌드(`dist/propertee2-linux-gnu`)는 Linux 빌드 머신에서만 만들어지고 아직 만든 적이 없다.
[`BUILD.md`](../BUILD.md)의 A 절차대로(인터넷 되는 Linux 빌드 머신에서):

```sh
sh build-linux.sh                         # gnu + musl, 각각 .sha256
cargo test --workspace                    # Linux 전용 경로(시간대 파일, 파일 에러 메시지, 프로세스)까지 테스트
file dist/propertee2-linux-gnu            # dynamically linked
./dist/propertee2-linux-gnu --version     # propertee2 0.3.0 (gnu)
```

`build-linux.sh`는 cargo가 실제로 쓰는 target 디렉터리(`CARGO_TARGET_DIR`이나 cargo 설정)에서 복사한다.
`cargo test`는 이때 macOS에서 확인하지 못한 glibc `strerror` 문구 11개(musl 빌드가 쓰는 표의 일부,
`host/default/nio.rs`)도 확인한다 — `cargo test -p propertee-core --lib nio`만 돌려도 된다. macOS가 아닌
곳에서만 도는 `tests/builtins_listdir.rs`의 두 테스트 갈래(정준 등가 없는 매처)도 그때 처음 돈다. 대상
호스트의 glibc가 빌드 머신보다 오래되면(`GLIBC_x.xx not found`) 정적 바이너리를 쓴다.

### 5. 터미널에서 `--show-shell`과 `debug>`의 `:list` (0.3.0)

둘 다 파이프로 stdin·stdout·stderr를 받는 테스트로 jar와 비교했지만, 사람이 터미널에서 보는 모습은 확인하지
않았다. 오래 걸리는 명령을 하나 돌려 출력이 끝나기 전부터 stderr에 줄 단위로 보이는지, 그리고 대화형 REPL에서
`debug>` 프롬프트의 `:l`이 멈춘 줄을 `>`로 보여 주는지 본다:

```sh
printf 'r = SHELL("for i in 1 2 3; do echo step $i; sleep 1; done")\nPRINT(r.ok)\n' > /tmp/live.tee
propertee2 --show-shell /tmp/live.tee        # step 1..3이 1초 간격으로 보이고, 끝에 true
propertee2                                    # 대화형 REPL: 아래를 입력
#   function f(n) do
#       debug
#       return n
#   end
#   f(1)
#   :l          → 멈춘 줄에 ">"
#   :c
```

## (e) W4b에서 정한 것 (2026-10-20)

W4a의 교차 검증(의미·동시성·차등·견고성·종단 간)이 찾은 결함을 W4b에서 고치며 정한 것이다. 각 항목의 Java와의
차이는 [`conformance-tests.md`의 "Rust 차이"](conformance-tests.md#rust-차이)에 id로 있다.

### 1. 값은 Java의 참조 의미론을 따른다 (스펙과 충돌)

PORTING_PLAN D3은 컨테이너를 `Arc` + copy-on-write로 두면 `Clone`이 곧 Java의 deep copy라서 관찰 결과가
같다고 보았다. W4a가 그것이 틀렸음을 보였다: Java(그리고 다른 ProperTee 구현체 전부)는 복사 지점 사이에서
**살아 있는 컨테이너 참조**를 넘긴다. jar와 W4b 이전 Rust의 차이(`propertee-js`, propertee-java v1도 a1–a4는
jar와 같다):

| 스크립트 | jar | W4b 이전 Rust |
|---|---|---|
| a1 `loop e in g` 중에 `g.2.a = 99` — 뒤 원소를 제자리에서 고침 | `1`, `99` | `1`, `1` |
| a2 `loop k, v in {"x": 0, "y": a}` 중에 `a.1 = 99` | `y [ 99, 2, 3 ]` | `y [ 1, 2, 3 ]` |
| a3 그래프의 방문 표시(`nodes.$(n.next).seen = true`) | `skip 2` | `visit 2` |
| a4 `PRINT(a, m())`, `m`이 `::a.1 = 99` | `[ 99, 2 ] 0` | `[ 1, 2 ] 0` |
| a5 루프 중에 뒤 원소를 통째로 바꿈(`g.2 = {...}`) | `1`, `1` | `1`, `1` |

**결정: jar가 이긴다.** 컨테이너는 정체성이 있는 공유·가변 핸들(`Value::Object(ObjRef)`,
`Value::Array(ArrRef)`)이고, 읽기(변수, `::x`, 멤버·원소, 함수 반환, `OK`·`UNWRAP`처럼 인자를 돌려주는
빌트인)는 살아 있는 컨테이너를 넘긴다. 복사는 Java가 하는 곳에서만 한다: `Values.deepCopy`(대입, 멤버·원소 쓰기,
루프·매개변수 바인딩, 프로퍼티 승격, 스레드 인자, `multi` 스냅샷, monitor 캡처, 모듈 간·외부 함수 반환, 디버거
step 반환, 복사 빌트인 `PUSH`·`SLICE` 등), `Values.materialize`(호스트 경계), 그리고 원소 목록의 얕은 복사(루프의
컬렉션). 위 다섯 스크립트와 별칭 말뭉치 242개가 jar와 같고(네이티브·wasm), 받아들였던 차이 둘이 없어졌다
(R-VAL-8 `FILE_LINES` 복사본의 공유, R-VAL-9 할당 체인의 동적 키). 멤버·원소 쓰기는 제자리 O(1)이 됐다.
새로 생긴 차이: 자기 자신을 담은 값(R-VAL-10 — Java에서도 `FILE_LINES`의 얕은 복사로만 생기며 Java는 스택이
넘친다), 깊고 좁은 구조를 거듭 복사할 때의 상수 배 비용(R-VAL-11, W4b-2 성능 라운드에서 한 번 줄이고 남는
배수를 기록했다 — (e)12).

**스펙과의 충돌.** `LANGUAGE.md` §Value Semantics는 "All assignments produce a **deep copy** of the right-hand
side. Modifying a variable never affects any other variable, even for objects and arrays"이고 "This applies
everywhere values cross boundaries"라고 한다(changelog: "No shared mutable state between variables"). 대입은
jar에서도 깊은 복사지만, 위의 a1–a4처럼 복사 지점 사이에서는 한 컨테이너를 고친 것이 이미 읽어 둔 값과 루프에
보인다. 이 저장소의 문서는 jar의 동작을 적는다. 스펙 쪽 제안은 (f).

(2026-12-26: 스펙 v0.48.0이 루프를 정해 a1–a3은 이제 jar에서도 `1`·`1`, `y [ 1, 2, 3 ]`, `visit 2`다 — (v). a4는
그대로다.)

### 2. 글루의 `stackBudget` 기본값은 `'auto'`

Chrome 154(macOS)의 전용 워커는 메인 스레드의 절반쯤 되는 스택을 받는다: 트랩 없는 최대 예산이 메인 스레드
515–519 KiB, 워커 267 KiB(배열 리터럴 모양)라 기본 256 KiB는 워커에서 4% 여유밖에 없다(W4b-2b에 프로세스를 여럿
띄워 다시 재 보니 그 예산은 Node에서 프로세스마다 많아야 11% 달라서, 4%는 여유가 못 된다 — BUILD.md). **결정:**
글루의 `stackBudget` 로드 옵션은 기본이 `'auto'`다 — 브라우저 워커(`WorkerGlobalScope`)에서는
`SMALL_STACK_BUDGET` (160 KiB, 1.67배 여유), 그 밖(메인 스레드, Node — `worker_threads`도)에서는 엔진 기본값.
run의 `cfg.stackBudget`이 언제나 이기고, `stackBudget: undefined`(또는 `null`)나 바이트 수도 받는다. 4% 여유로
트랩을 걸기보다 일찍 깊이 에러로 끝나는 편이 낫다(R-WASM-3). 엔진의 기본값 256 KiB와 플레이그라운드(메인
스레드)의 동작은 그대로다. Firefox·Safari의 워커는 재지 않았다((d)1). 0.2.0의 엔진(UTF-16 병합 전 빌드)으로
2026-11-17에 다시 잰 값은 메인 스레드 487 KiB, 워커 247 KiB다: 이제 기본값은 워커에서 아예 맞지 않으므로 이
결정이 더 필요해졌고, 160 KiB의 여유는 1.54배다((d)1).

### 3. CONC-1(번갈아 도는 깊은 재귀의 제곱 비용)은 문서로 남긴다

`multi` 워커들이 번갈아 깊이 재귀하면 재개마다 중첩된 future 사슬 전체를 다시 poll하므로 시간이 깊이의 제곱에
비례한다(워커 4개 × 깊이 4,000: 2026-10-20 load average 약 3에서 Rust 1.98 s, jar 0.16 s로 약 12배이고 부하가
크면 더 벌어진다 — R-CONC-5; 출력은 같다). jar의 워커는 hand-off 사이의 프레임만 스택에 두므로 Rust의 깊이 상한
5,000보다 깊이 간다. 고치려면 stackful 네이티브 fiber가 필요해 async tree walk의 설계(D1)와 부딪친다. **결정:**
고치지 않고 R-CONC-5와 R-VAL-2에 적는다. 깊이 약 50 아래에서는 Rust가 같거나 빠르다. (0.2.0: 깊이 상한이 Java
0.47.0처럼 64가 되어 이 비용은 작게 묶였다 — (g)2, R-CONC-5.)

### 4. SHELL 중단은 작업의 `/bin/sh`만 죽인다

run이 중단되면(호스트 중단, 세션 latch, 끝나지 않은 run의 drop, 워커의 디버거 quit) 실행 중인 SHELL 작업을
kill한다 — jar는 막힌 호출을 interrupt하지 않고 기다리므로 이것 자체가 받아들인 차이다(R-CONC-2). kill의
범위는 jar의 `killTask`(`destroyForcibly()`)와 같게 `/bin/sh`에 SIGKILL 하나다: 셸이 `exec`한 단일 명령은 함께
죽고, 복합 명령을 위해 셸이 띄운 프로세스는 끝까지 돈다(jar의 `SimpleTaskRunner.killTask`도 3회 모두 같다).
프로세스 그룹 전체를 죽이려면 SHELL 자식을 새 그룹에 넣어야 하는데, 그러면 터미널의 foreground 그룹에서 빠져
Ctrl-C가 닿지 않는다(CLI는 시그널을 전달할 수 없다, R-CLI-5). **결정:** jar의 범위를 유지하고 문서로 남긴다
(`tests/task_kill_scope.rs`). (spec v0.39.0: jar의 `killTask`가 `destroyTree`로 셸이 띄운 프로세스까지 죽이게
되어, 같은 결정대로 jar의 범위를 따라 넓혔다 — (i)4.)

### 5. `rlimit.rs`의 `unsafe` 예외

JVM(HotSpot `-XX:+MaxFDLimit`)은 시작할 때 `RLIMIT_NOFILE`의 soft 한도를 올린다. macOS launchd의 기본 soft
한도 256에서는 동시에 도는 SHELL이 파이프를 다 써 버리므로(W4a CONC-4) CLI도 같은 일을 해야 하는데, std에는
`getrlimit`/`setrlimit`가 없고 `libc` 크레이트는 들이지 않는다(D6). **결정:** `propertee-cli`를
`#![forbid(unsafe_code)]`에서 `#![deny(unsafe_code)]`로 바꾸고 `rlimit.rs` 한 모듈만 `#[allow(unsafe_code)]`로
둔다 — 두 C 함수의 선언과 호출뿐이고 호출마다 SAFETY 주석이 있으며, `struct rlimit`이 64비트 두 필드이고
리소스 번호를 아는 대상(64비트 macOS, 일반 번호를 쓰는 64비트 Linux)에서만 부른다. `propertee-core`는 여전히
`#![forbid(unsafe_code)]`다(D7 행). macOS에서 시작 한도 13가지 조합에 jar와 같은 한도를 확인했다(R-CLI-8).

### 6. musl 빌드는 glibc의 `strerror` 문구를 쓴다

jar는 Linux에서 glibc JDK로 돌므로 파일·소켓 에러에 glibc 문구를 찍는데, musl 정적 빌드는 musl 문구를 찍고
있었다(W4a E2E-4). **결정:** musl 문구가 다른 errno 72개의 glibc 문구 표(`host/default/nio.rs`의
`glibc_text`)를 두고, 일반 errno 번호를 쓰는 아키텍처(x86, x86_64, arm, aarch64, riscv, s390x, loongarch64)의
musl 빌드에서만 쓴다. glibc 표에 없는 코드는 musl 문구 그대로다. 11개 문구는 glibc 호스트에서 아직 확인하지
못했다((d)4, R-HOST-8).

### 7. 파서 예측 메모를 프로세스 전체 풀에 둔다

REPL의 한 줄이나 짧은 스크립트도 파싱 때마다 ATN closure를 처음부터 다시 계산하고 있었다. ANTLR의 DFA가 JVM이
살아 있는 동안 남는 것처럼, **결정:** 예측 메모를 파싱이 끝나도 버리지 않고 프로세스 전체의 작은 풀(최대
4개, 131,072 항목을 넘은 메모는 버린다)에서 꺼내 쓴다. 메모는 순수해서 결과가 이전 파싱에 좌우되지 않는다 —
입력 94,098개에서 데운 메모와 차가운 메모의 트리·위치·에러·예측 결정이 같았다(`src/parser/memo_tests.rs`,
R-IMPL-1). REPL은 입력마다 한 번만 파싱한다(`Session::parse` + `Session::eval_parsed`).

### 8. blocking 작업의 200 µs 선행 시간과 미리 데운 보조 스레드 풀

Java는 바톤을 놓은 fiber 자신의 virtual thread에서 blocking 작업을 바로 돌리므로, `ENV`·`FILE_EXISTS` 같은
빠른 작업은 다음 바톤 보유자의 첫 문장 경계 전에 끝난다. Rust는 보조 스레드를 띄우는 동안 형제가 먼저 돌아
순서가 달라질 수 있었다(W4a CONC-5: 20회 중 0–3회만 jar 순서). **결정:** 다른 fiber가 READY이면 보조 스레드에
최대 200 µs를 주고, 그 안에 끝난 작업은 wasm32처럼 바로 READY로 돌아온다. 더 오래 걸리는 작업은 전처럼
BLOCKED다. 보조 스레드는 프로세스 전체의 미리 데운 풀이다(유휴 최대 16개, 각 5 s; run마다 하나를 미리 띄운다).
결과: 같은 스크립트가 2026-10-20 8코어, load average 7–37(CPU만 쓰는 프로세스를 옆에 띄운 경우 포함)에서
릴리스 빌드 실행의 98.6–98.9%, 디버그 빌드의 96.9–98.3% jar 순서다. 보조 스레드가 200 µs 안에 CPU를 받아야
하므로 CPU 과다 할당이 이어지면 20회 묶음이 0–10회로 떨어지기도 한다. 비용: 오래 걸리는 작업에서
형제가 최대 200 µs 늦게 시작한다(R-CONC-7; `tests/coop_head_start.rs`는 통계적이라 기준에 못 미친 묶음을 두
번까지 다시 돈다).

### 9. K5: 두 poll 사이의 중단은 Java의 규칙을 따른다

K5 수정 뒤의 문서는 "두 poll 사이에 온 중단은 그 자리에서 run을 끝낸다(더는 문장을 시작하지 않는다)"고 했지만,
`multi`에서는 사실이 아니었다: poll 예산으로 멈춘 fiber는 그 자리에서 끝나지만, hand-off로 바톤을 넘기고 기다리던
워커나 아직 시작하지 않은 워커는 다음에 바톤을 받으면 문장 하나를 더 실행한다. Java도 같다(`Scheduler.yield_`
→ `parkUntilRunning`에 중단 검사가 없고, 워커 본문은 검사 없이 시작한다; jar도 워커의 디버거 quit 뒤 다른 워커가
한 줄을 더 찍는다). **결정:** 동작은 Java의 것으로 두고 문서(`Run::set_poll_budget`, 엔진 검사의 이름)를 고치고
`multi_coop.rs::an_abort_between_polls_lets_each_worker_run_at_most_one_statement`로 고정한다(0.2.0: Java 0.46.1이
워커 본문 앞에 중단 검사를 두어 아직 시작하지 않은 워커는 이제 아무 문장도 실행하지 않고, Rust도 따랐다 —
hand-off로 기다리던 워커의 한 문장만 남는다). Stop 뒤에 아무것도
찍지 않게 하는 엄격한 대안(중단 표시를 Yield 재개와 워커 시작에서 검사)은 시험해 보았지만 어떤 Java 실행도 낼
수 없는 결과라 새 차이가 되므로 쓰지 않는다. 글루는 그런 문장이 만난 디버거 정지와 호스트 요청에 직접 답한다
(R-WASM-8).

### 10. 열린 제안: poll 방식 호스트를 위한 waker (D4)

poll로 run을 구동하는 네이티브 호스트는 `Step::WaitHost` 뒤 보조 스레드의 작업(blocking 외부 함수, 플랫폼
파일·HTTP, SHELL)이 끝나도 알림을 받지 못한다: 짧은 타이머로 다시 poll하거나 `Execution::block_on`(내부
condvar로 기다린다)을 써야 한다(embedding.md). `std::task::Waker`를 받는 훅을 더하면(예:
`Execution::set_waker` — 보조 스레드가 작업을 끝낼 때 wake) 비동기 런타임 안의 호스트가 깔끔하게 붙는다.
기존 API에 더하기만 하는 변경이다. **아직 정하지 않았다** — floe처럼 비동기 런타임이 없는 소비처에는 지금의
타이머 poll이나 `block_on`으로 충분하다.

### 11. ABI 퍼저의 메모리 검사: 정말로 같은 라운드, 살아 있는 힙 바이트의 정확한 비교

`web/test/abi-fuzz.mjs`의 "같은 라운드를 반복해도 선형 메모리가 자라지 않는다" 검사가 W4b-2 통합에서 시드 300개
중 2개(6379, 6609)를 실패로 보고했는데, 누수가 아니라 라운드가 실제로는 같지 않았기 때문이다: 앞 라운드에서
해제한 run이 다음 라운드의 무작위 선택에 섞여, 원래 퍼저로는 시드 300개 모두에서 라운드가 처음 1–11 동작 안에
갈라졌다(main도 6379에서 실패했다). 호스트 `random` import가 퍼저의 난수열을 같이 쓰던 것은 잠재 원인일 뿐이었다
(말뭉치에 `RANDOM` 호출이 없다).

**결정 1(fuzz-fix):** 라운드마다 같은 시드·시계·모델 상태에서 시작하고(`random` import는 따로 둔 생성기를 라운드마다
다시 seed, 앞 라운드에서 해제한 핸들은 무작위 선택에 넣지 않고 라운드 시작에서 정해진 순서로 `-4`인지 검사), 각
라운드의 trace(export 호출과 반환 코드, import와 퍼저의 응답; 핸들은 라운드 안의 순번, 주소는 뺀다)가 라운드 0과
사건 단위로 같아야 한다 — 처음 다른 사건에서 그 시드가 실패한다. 동작 배합과 기본값은 그대로다(시드 300개의
통계 계수기가 3.4% 안에서 같고 합계는 +0.4%).

**남은 문제:** 같은 라운드에서도 시드 약 2,100개에 1개(78432, 12106)가 라운드 1 뒤에 8 page 한 번 자랐다. 할당
계수기를 넣은 빌드에서 라운드 경계의 살아 있는 바이트가 8 round 내내 바이트까지 같았으므로 누수가 아니라 할당기
단편화다: 깊은 JSON 입력을 파싱하는 448 KiB의 일시 요청이 앞 라운드들이 남긴 빈 블록 배치에서 들어갈 자리를
찾지 못하면 메모리가 한 번 늘고, 메모리는 줄지 않으므로 그 뒤로는 평평하다. 페이지 수만 보는 검사는 이것과
누수를 가릴 수 없고, 누수 감도도 힙의 여유분(0–560 KB)에 묶였다(라운드마다 70 KB가 새도 3 round에서 시드의
14%만 잡았다).

**결정 2(W4b-2b):** 게이트는 흔들려서도, 누수에 느슨해져서도 안 된다. 그래서 wasm32 전역 할당자(`abi.rs`의
`reporting_alloc`)가 살아 있는 바이트를 세고(alloc·alloc_zeroed·dealloc·realloc, 성공했을 때만) 진단 export
`pt_heap_live`로 내준다. ABI.md에 진단 export로 적었고, export를 더하는 것은 호환되는 변경이라 ABI revision은 1
그대로다(이전 빌드에는 없다). 메모리 검사는 두 부분이 된다.
- **정확:** 라운드 2부터 각 라운드 끝의 살아 있는 바이트가 라운드 1 끝과 같아야 한다 — 크기와 상관없이 누수는
  라운드 2에서 걸린다. 기준을 라운드 0이 아니라 라운드 1로 둔 것은 캐시나 풀(성능 작업의 deep-copy 풀처럼
  해제한 컨테이너를 고정점에 이를 때까지 붙잡는 것)이 첫 라운드에 채워지는 것을 견디기 위해서다. 잰 시드에서는
  그럴 필요가 없었다: 이 트리와, 이 트리에 성능 작업의 `value/mod.rs`(15:24 판)를 합친 빌드 모두 시드 200개 ×
  3,000 step × 8 round에서 라운드 0 끝부터 모든 라운드 끝의 살아 있는 바이트가 같았다.
- **페이지:** 정확 검사가 통과했는데 선형 메모리가 라운드 1 뒤에 자라면 그 시드를 8 round로 다시 돌리고, 라운드
  1 뒤의 둘 이상의 라운드에서 자랄 때만 실패한다(단편화는 한 번 자라고 평평하다; 계속 자라는 것은 실패한다).
  다시 돌린 것은 그 시드의 줄에 보인다.
- `pt_heap_live`가 없는 빌드는 그렇다고 알리고 페이지 검사만, 그 export 전의 엄격한 꼴로 한다: 살아 있는
  바이트 없이는 단편화와 누수를 가릴 수 없으므로 라운드 1 뒤에 한 번이라도 자라면 실패하고 다시 돌리지
  않는다(W4b-2b 검증 web/F1: 다시 돌린 끝에 "단편화"로 통과시키면 그런 빌드에서 느린 누수를 덜 잡았다 —
  `--leak 70000`에 시드 100개 중 7개, 엄격한 꼴로는 17개). 라운드가 3보다 적으면 메모리를 비교하지 않고
  그렇다고 알린다.

결과(성능 라운드 전 W4b-2 병합 트리의 wasm, 3,000 step × 3 round): 시드 3,300개(6325–6624, 10000–12699,
78265–78564)가 모두 통과했다 — 12106과 78432는 라운드 2에서 한 번 자라고 8 round까지 평평하며 살아 있는 바이트가
일정해(385,193 B, 385,245 B) 다시 돌린 끝에 통과했고, 6612는 라운드 1에서 자라 검사 밖이다. `--leak 70000`은
시드 300개 중 300개가 정확 검사에서 실패한다(fuzz-fix 때의 페이지 검사로는 45개). 라운드마다 컨테이너 풀이 차던
성능 작업의 이전 변형(`final1.wasm`, export 없음)은 페이지 검사만으로 시드 300개 중 266개가 실패한다(엄격한 꼴로
다시 재도 266개).

성능 라운드의 컨테이너 셀 풀과 수정 라운드를 합친 최종 트리의 wasm에서는(2026-10-20): 시드 200개 × 3,000 step ×
8 round(6325–6524)에서 살아 있는 바이트가 모든 시드에서 라운드 0 끝부터 일정하고 페이지도 자라지 않았다 — 풀은
라운드 0 안에서 고정점에 이르므로 라운드 1 기준이 그대로 맞다. 새 시드 3,000개(160000–162999)가 모두
통과했고(160229만 라운드 2에서 한 번 자라고 8 round까지 평평하며 살아 있는 바이트 444,139 B가 일정해 다시 돌린
끝에 통과), `--leak 70000`은 시드 300개(163000–163299) 중 300개가 정확 검사에서 실패한다.

### 12. 깊은 복사의 상수 배: 성능 라운드 한 번과 스레드마다의 셀 풀

값 모델을 Java의 참조 의미론으로 바꾼 뒤((e)1) 작은 컨테이너의 사슬을 거듭 복사하는 스크립트(`a = [a]` 반복,
60–70단계 사슬을 루프에서 복사, `p = p.next`로 걷기)가 jar보다 6–9배 느렸다. 복잡도와 복사 횟수는 jar와 같고,
복사한 컨테이너마다 malloc/free가 두 쌍 들며 macOS의 `free`가 블록을 0으로 채우는 것이 시간의 약 절반이었다.
**결정:** 범위를 정한 성능 라운드를 한 번만 하고(`value/mod.rs`만, 안전한 Rust, API 그대로), 남는 배수는 문서에
적는 것으로 받아들인다(R-VAL-11).

결과: 스레드마다 상한이 있는 컨테이너 셀 풀 — 해제한 컨테이너의 셀과 작은 원소 버퍼(원소 1–3개)를 붙잡아
두었다가 다음에 만드는 컨테이너에 쓴다 — 과 더 가벼운 복사 순회·제자리 해체. 복사와 해제가 1.7–2.1배 빨라져,
2026-10-20 최종 트리에서 load average 1.6–2.4에 deep10k 3.4배, wide60 3.9배, wide70 4.1배, bo4000
1.3배·1.5배다(풀이 없는 트리는 같은 측정에서 6.0배, 8.2배, 8.5배, 2.1배·2.8배). 남는 것은 복사하고 버리는
컨테이너마다 안전한 Rust의 `Arc<RwLock>` 핸들에 드는 원자 연산 약 6개와 순회 자체다 — 더 줄이려면 저장할 때의
복사를 줄이거나(인터프리터 변경) 다른 핸들 표현이 필요해 하지 않았고, 남는 배수는 받아들였다(W4b-2b).

메모리: 풀은 스레드마다 종류별 셀 16,384개와 같은 수의 버퍼, 약 9 MiB(wasm32는 약 절반)를 넘지 않고, 스레드가
스스로 만든 것보다 많은 셀은 붙잡지 않으며, 스레드가 끝나면 해제된다 — 스레드 사이의 합에는 상한이 없다.
blocking 진입점은 run마다 스레드를 쓰므로 run과 함께 끝나고, 스크립트를 계속 돌리는 오래 사는 스레드(호스트의
poll 스레드, wasm 인스턴스)는 그만큼을 살아 있는 동안 붙잡는다. 다른 곳에서 만든 값만 해제하는
스레드(`Outcome`을 버리는 호스트 스레드)와 엔진의 blocking 보조 스레드는 하나도 붙잡지 않는다 — 처음 판은 유휴
보조 스레드 16개가 58 MiB를 붙잡았고(검토 F1), 호스트 코드가 풀을 쓰는 동안 만든 컨테이너가 라운드마다
쌓였다(F2). 고친 뒤 재검토를 통과했다. 다시 쓴 셀로 만든 컨테이너는 새 컨테이너와 구별되지 않는다: 순차 의미
퍼저, 별칭 말뭉치 242개, 무작위 그래프 702,842줄이 풀 없는 트리·jar와 같고, ABI 퍼저의 살아 있는 바이트도 라운드
0부터 일정하다((e)11). 임베더가 볼 곳: `value` 모듈 rustdoc, `docs/embedding.md`("Threads"), BUILD.md(wasm
메모리).

## (f) 스펙 수정 제안: Value Semantics의 문장

(e)1의 충돌을 풀려면 스펙이 구현체 셋(jar, propertee-js, propertee-java v1)과 이 저장소가 실제로 하는 것을 적어야
한다. 제안(영문 스펙의 §Value Semantics를 바꾼다):

> Every store produces a **deep copy** of the value: assignment to a variable, a property or an element,
> function arguments, loop variables, thread arguments and the `multi` snapshot. Between those points a value
> read from a variable is the variable's own container, so a change made to it before the value is used is
> visible — for example in `PRINT(a, f())` when `f` changes `::a`, or in a loop over an array whose later
> elements the loop body changes in place. Assigning the value to another variable always gives an independent
> copy.

같은 뜻의 문장을 스펙 v0.26.0 changelog의 "Deep-copy value semantics" 항목 옆에도 단다. 이것은 동작을 바꾸지
않는 설명이지만(jar가 이미 그렇다), "Modifying a variable never affects any other variable"을 믿고 쓴 스크립트가
있다면 그 스크립트의 기대가 틀렸다는 뜻이다. **아직 정하지 않았다** — 스펙 저장소에서 정한다. fixture
`68_cow_semantics`는 대입 뒤의 독립성만 검사하므로 바뀌지 않는다.

**루프는 정해졌다(2026-12-26).** 스펙 v0.48.0은 이 제안과 반대로, 루프가 시작할 때 뜬 깊은 복사본을 돈다고 정했다((v)).
문장 하나 안의 읽기(`PRINT(a, f())`)는 여전히 스펙에 없다.

## (g) 0.2.0에서 정한 것 (2026-11)

propertee2-java 0.47.0(스펙 v0.37.0)을 따라가며 정한 것이다. 각 항목의 Java와의 차이는
[`conformance-tests.md`의 "Rust 차이"](conformance-tests.md#rust-차이)에 id로 있다.

### 1. R-VAL-1을 거둔다: 문자열은 UTF-16 code unit을 센다

(c)대로 스펙이 UTF-16 code unit을 정했고 fixture `153_align`이 그것을 고정하므로, 포팅 계획에서 정했던 문자
단위(R-VAL-1)를 거둔다. **결정:** `LEN`, 문자열 인덱스, `SUBSTRING`, `CHARS`, `FIND*`의 위치, 정규식의
`position`이 Java처럼 UTF-16 code unit을 센다. 위치가 한 쌍의 두 반쪽 사이에 떨어지면 Java 문자열처럼 그
반쪽(짝 없는 surrogate)을 담은 문자열이 생긴다.

표현(`value::Text`; `Value` 하나의 크기는 그대로다): ASCII 텍스트와 512바이트보다 짧은 텍스트는 텍스트 옆에
단위 수를 들고, 더 긴 비 ASCII 텍스트는 128단위마다 한 항목인 단위→바이트 색인을 처음 위치를 찾을 때 만든다.
짝 없는 surrogate를 담은 문자열만 Java의 UTF-16 단위를 따로 들고(반쪽 하나는 값 안에 바로 둔다), 그 옆에
Java의 UTF-8 인코더가 쓰는 텍스트(반쪽마다 `?`)를 둔다. `LEN`은 어느 표현이든 O(1)이고 ASCII는 위치도 O(1)이다.

Java와 정확히 같게 한 것: 자르기(인덱스, `SUBSTRING`, `CHARS`)와 다시 잇기(`+`, `JOIN`; 만난 반쪽은 원래 문자가
된다), 같음과 정렬(`SORT`는 단위 순서, `SORT_BY`의 키는 Java `String.valueOf`의 텍스트), `FIND*`·`CONTAINS`·
`STARTS_WITH`·`ENDS_WITH`·`REPLACE`·`SPLIT`(쌍을 자르는 자리는 Java처럼 구분자가 아니다)·`TRIM`·`WORDS`,
대소문자 변환(반쪽은 그대로 둔다), `FORMAT`·`PRINTF`·`ALIGN_*`(반쪽은 한 칸), `JSON_FORMAT`·`JSON_PARSE`(문자열
값은 반쪽을 담는다), 반쪽이 든 내용을 쓰는 파일 빌트인(아무것도 쓰지 않고 `Input length = 1`). 출력(`PRINT`,
`SHELL`, HTTP, 에러 메시지)은 Java처럼 반쪽을 `?`로 쓴다. 검증: jar와의 차등 실행 32,800건(스크립트 360개, 출력
281,238줄)에서 마지막 바이너리의 출력이 2,314줄 말고 모두 같고, 그 2,314줄은 아래의 정규식 차이(2,303줄)와
R-BI-3(U+FFFF 뒤의 `Σ`, 11줄)이다(2026-11-17).

받아들인 차이: 객체 키와 에러 메시지는 평범한 텍스트라 반쪽이 `?`가 된다(R-VAL-5). 정규식 crate는 한 쌍의 반쪽
사이를 찾지 않고, 검사할 문자열의 반쪽을 U+FFFF로 보며, 반쪽이 든 패턴은 지원하지 않는다(R-BI-1). 반쪽이 든
경로는 jar가 죽는 곳에서 에러다(R-HOST-4). 호스트는 Java의 인코더가 쓰는 텍스트를 읽고, 정확한 단위는
`Text::utf16()`이 준다(R-API-5). 공개 API가 바뀌었다: `Text::char_len`은 `len_utf16`, `char_at`은 `unit_at`이
되었고, `from_utf16`·`has_unpaired_surrogate`·`utf16()`이 새로 생겼으며, 같음과 해시의 약속을 지키려고
`Borrow<str>`를 뺐다(반쪽을 담은 `Text`는 어떤 `&str`와도 같지 않다).

비용(UTF-16 패키지가 잰 CPU 시간, 9회의 최솟값/중앙값, 바꾸기 전 cdf241e와 번갈아, 2026-11-17 21:50–21:51,
load average 5.5–6.7): ASCII 문자열의 인덱스 93.3/94.6 → 96.9/97.9 ms, `SUBSTRING` 129.3/132.6 → 132.2/135.5 ms,
`LEN` 66.3/67.9 → 68.0/68.8 ms; BMP 텍스트의 인덱스 126.2/126.8 → 128.7/129.8 ms, `SUBSTRING` 163.1/164.7 →
160.8/161.6 ms; 이모지가 든 텍스트는 같은 11글자 블록이 단위로 13이 되어 반복이 늘어서 인덱스 141.8 → 156.1 ms,
`SUBSTRING` 181.7 → 220.8 ms였다(반복 하나로는 인덱스가 7% 빠르고 `SUBSTRING`이 약 3% 느리다). 한 글자 조각
245K개로 문자열을 만드는 일(200회)은 `JOIN`이 8%, `TO_STRING`이 11%, `JSON_FORMAT`이 4% 느려졌다.
`propertee.wasm`은 62.6 KB 커졌다.

### 2. 호출 깊이 64를 기본으로 하고 `Engine::set_max_call_depth`는 남긴다

Java 0.47.0은 스크립트 함수 호출이 64단계까지 중첩될 수 있게 고정했다(`Interpreter.MAX_CALL_DEPTH`): 끝없이
자신을 부르는 함수가 Java 스택이 넘칠 때까지, 바톤을 넘기는 꼴이면 힙이 찰 때까지 돌았기 때문이다. 0.1.0은
네이티브 5,000·wasm 128의 상한을 두고 그 위에서 같은 문구의 에러를 냈다(Java에는 상한이 없었다 — 옛
R-VAL-2). **결정:** `interp::MAX_CALL_DEPTH` = 64를 모든 대상의 기본(`DEFAULT_MAX_CALL_DEPTH`)으로 하고 Java의
문구 `Function calls exceeded maximum depth (64). Check for a function that calls itself without end.`를 쓴다.
깊이는 import한 함수와 `multi` 워커로 이어지고(워커는 그 블록의 깊이에서 시작한다) `on error` 핸들러는 0에서
시작한다 — Java의 `ExecContext.depth` 규칙 그대로다. `Engine::set_max_call_depth`는 남긴다: 상한을 바꾸면
레퍼런스의 동작에서 벗어나지만, 임베더가 깊이를 고를 길을 없애지는 않는다(에러는 그때의 상한을 적는다). 스택
가드(엔진 전용 스레드의 남은 스택, poll의 스택 예산)도 그대로 두고, 닿은 깊이를 적게 했다. 64단계에 드는
네이티브 스택(2026-11-17 aarch64 macOS, 릴리스 / 디버그 빌드)은 단순한 `return 1 + f(n - 1)`이 135 / 269 KiB,
루프·`if`·객체 리터럴 안의 호출이 244 / 613 KiB, `if` 10겹 안의 호출이 0.4 / 1.5 MiB, 40겹이 1.2 / 5.2 MiB,
125겹이 3.5 / 15.7 MiB다 — 기본 64 MiB 스택이면 파서가 받는 가장 깊은 중첩에서도 64단계에 닿고, 그런 곳에서
jar는 64 전에 스택이 넘친다(약 64겹부터 JIT와 부하에 따라, 80겹이면 늘 — R-VAL-2). 번갈아 도는 워커의 깊이 제곱
비용(R-CONC-5, (e)3)도 이 상한으로 작게 묶인다.

### 3. `Engine::session`은 프로퍼티 거부를 미룬다

스펙 v0.36.0은 Infinity나 NaN이 든 호스트 값을 들어오는 곳에서 거부한다. Java의 `Engine.Session` 생성자는
그런 props에 던진다. Rust의 `Engine::session`은 0.1.0부터 실패할 수 없는 생성자라 `Result`를 돌려주게 바꾸면
세션을 만드는 모든 임베더의 코드가 깨진다. **결정:** 시그니처를 그대로 두고, 그런 세션의 모든 평가가 그
에러(`EngineError::Runtime`, 위치 없음: `rates.2 is Infinity, which ProperTee numbers cannot represent`)로
실패하게 한다(R-API-6). `Engine::start`·`run`·`execute`는 Java처럼 실행 전에 실패하고, CLI의 DAP 서버는 세션을
만들기 전에 props를 검사해 jar처럼 launch 응답에서 실패한다.

### 4. 핸들러가 끝난 방식은 `EngineError::Handled`로 넘긴다

Java는 실패를 알리는 `TeeError`에 핸들러의 결과(`handler()`: `RETURNED`·`FAILED`·`STOPPED`와 값)를 붙인다.
**결정:** Rust는 `EngineError`에 `Handled { error, handler }`를 더하고 `HandlerOutcome { Returned(value),
Failed(error), Stopped }`로 결과를 넘긴다 — `Runtime`과 다른 갈래라서, 실행의 에러를 직접 찍는 호스트가 이미
보고된 에러를 다시 찍지 않도록 구별할 수 있다(에러는 핸들러보다 먼저, `Engine::set_failure_reporter`의 보고자나
err 싱크의 `Runtime error: …` 줄로 보고된다). `Engine::run`은 그 에러를 다시 붙이지 않는다. 0.1.0의
`Runtime`만 보던 호스트는 `Handled`를 실패로 다뤄야 한다(`match`가 새 갈래 때문에 컴파일되지 않으면 그것이
알림이다).

### 5. wasm ABI: 열은 1부터 세고, 실패한 outcome에 `handler`를 둔다

메시지와 `_ERROR.column`이 1부터 세므로(스펙 v0.37.0) **결정:** ABI가 호스트에 넘기는 모든 `column` — 런타임
에러, 구문 에러, 검증 결과(`violations`, 모르는 함수), 멈춘 디버거 프레임과 그 호출 위치 — 도 1부터 센다(코어의
`DebugFrame::column()`은 Java처럼 0부터다). 핸들러가 돈 실패의 outcome에는 원래의 `error` 옆에
`"handler": {"kind": "returned" | "failed" | "stopped", "value": …, "error": …}`를 둔다(`error`는 `failed`일
때만). 엔진은 그 에러를 핸들러 전에 err 싱크에 `Runtime error: <report>`로 보고하므로, 실행의 에러를 직접 찍는
호스트(글루의 결과, 플레이그라운드)는 `handler`가 있는 에러를 다시 찍지 않는다. 열의 뜻이 바뀌므로 ABI 리비전을
2로 올렸고, 글루는 다른 리비전의 모듈을 `propertee.wasm speaks ABI N, this glue 2`로 거부한다. `pt_validate`는
로드 시점 검사의 첫 위반을 `load` 문제로 알린다(코어의 검사처럼 첫 것만). 글루는 `handler.value`를 디코딩
방식대로 풀고 그 PT-JSON 텍스트를 열거되지 않는 `valueJson`으로 함께 준다. 핸들러가 돌려준 값을 쓸 수 없으면
(자기 자신을 담은 값) `failed`(값 `{}`, 에러 `The value contains itself…`)로 알린다. 플레이그라운드는 핸들러가
이어 돈 실패를 한 번만 보이고, 핸들러가 돌려준 값은 보이지 않는다(jar의 CLI도 기본 모드에서는 찍지 않는다).

### 6. 정규식 crate의 우회와 그 비용

차등 실행에서 `regex` crate(1.12.3)가 Java와 다른 매치를 고르는 두 경우가 나왔다: 패턴의 모든 매치가 리터럴로
끝나거나 리터럴을 품으면 crate는 그 리터럴의 첫 위치에서 거꾸로 맞춰 가장 왼쪽이 아닌 매치를 내고
(`REGEX_FIND("yxaac11", "a|.aa")`: jar `xaa`, Rust `a`), 대안들이 같은 접두로 시작하면 그것을 묶어 내어 첫
대안이 먼저 시도되지 않는다(`REGEX_FIND("aabab", "a+ab|a+bab")`: jar `aab`, Rust `aabab`). **결정:** 모든 패턴에
매치할 수 없는 대안을 덧붙여 crate가 거꾸로 찾지 않게 하고, 모든 대안 묶음 끝에도 매치할 수 없는 대안을 둔다
(`jregex.rs`). 비용: crate의 거꾸로 찾기가 꺼져, 매치가 없는 끝 고정 패턴이 1.2 MB 입력에서 0.3 µs에서 250 µs가
되고 다른 패턴은 많아야 1.8배 느려진다. 우회는 `Cargo.lock`에 고정된 regex 1.12.3 / regex-automata 0.4.14 /
regex-syntax 0.8.10에서만 검증했다 — crate를 올리면 차등 실행으로 다시 본다. Java의 multi-line `^`가 입력 끝에서 맞지 않는 것을
따르려고, 그런 `^`가 든 패턴은 입력 끝에서 시작하는 매치용으로 한 번 더 컴파일한다(`\G`가 있으면 검색마다
한 번 더; 캐시 항목 하나에 많아야 여섯 개, R-IMPL-2).

### 7. glob의 정준 등가는 macOS의 네이티브 빌드에만

Java의 `LIST_DIR` 패턴은 JDK의 glob 매처이고, macOS JDK는 그것을 `Pattern.CANON_EQ`로 컴파일하며 Linux JDK는
그러지 않는다. **결정:** `host::Glob::new`는 macOS에서 `Glob::canonical`, 그 밖에서 `Glob::plain`이다 —
기본 플랫폼이 그 OS의 jar와 같은 이름을 고른다. wasm32 빌드에는 정준 등가를 넣지 않는다(그 표가 모듈을 82 KB
키운다). 패턴의 클래스와 그룹은 상한 없이 중첩될 수 있게 했다(파서가 자기 스택에 둔다): Java는 자기 스택이
다하는 수천 겹에서 멈추지만 그 깊이는 JVM마다 다르고, 중첩된 클래스는 어차피 닫히지 않아 둘 다 같은
에러다(R-HOST-12). 파일
패키지가 2026-11-17에 jar와 비교한 결과와 남는 차이(R-HOST-4, R-HOST-9–13)는 `conformance-tests.md`에 있다.

### 8. 버전 0.2.0

세 crate(`propertee-core`, `propertee-cli`, `propertee-wasm`)는 0.2.0이다. `SPEC_VERSION`은 `0.37.0`,
`JAVA_BASELINE`은 `0.47.0`이다. 스펙이 열한 판 나아가며 깨지는 변경(정수 범위와 에러 문구, 위치 규칙, 매치
객체, 1부터 세는 열, 예약어 `on`·`otherwise`, 런타임 에러 뒤의 종료 코드 1)과 임베딩 API의 깨지는 변경
(`Value::Int(i64)`, `EngineError::Handled`, `INTERPRETER_DISPATCHED_NAMES`의 길이)이 들어가므로 0.1.x가 아니다.

## (h) 0.3.0에서 정한 것 (2026-11-29)

propertee2-java 0.48.0–0.50.0(스펙 v0.38.0)을 따라가며 정한 것이다. 바뀐 것은 셋뿐이다: `HAS_KEY`가 여러 키를
따라가고 `GET`이 새로 생겼고(스펙), REPL의 `debug>`에서 `:list`가 되며, CLI에 `--show-shell`이 생겼다(둘 다 CLI와
호스트 API만). 문법은 바뀌지 않았다.

### 1. `DebugFrame::source_text`는 필수 메서드다

Java는 `DebugFrame.sourceText()`를 기본 구현 없는 인터페이스 메서드로 더했다("a host with its own `DebugFrame`
must add the method"). **결정:** Rust도 기본 구현 없이 더한다. 빈 문자열 같은 기본값을 두면 자기 `DebugFrame`을
가진 호스트에서 `:list`가 아무 말 없이 빈 목록을 보이게 되기 때문이다. 영향: `DebugFrame`을 직접 구현한 코드는
컴파일되지 않으므로 메서드를 더해야 한다. 이 저장소에서는 인터프리터의 프레임 말고는 테스트 대역(CLI 테스트의
`FakeFrame`, wasm 크레이트 테스트의 `Frame`)뿐이고, floe 쪽 저장소에는 아직 `propertee_core`를 쓰는 코드가 없다
(2026-11-29 확인).

### 2. `--show-shell`의 출력 흐름: `SimpleTaskRunner::with_live`와 `Output`의 `Write`

Java의 `new SimpleTaskRunner(OutputStream live)`는 Rust에서 `SimpleTaskRunner::with_live(writer)`다(`new()`는 그대로
출력을 모으기만 한다). 줄 단위로 내보내는 규칙(`LiveLines`: 읽은 조각마다 마지막 줄바꿈까지 한 번에, 64 KiB를 넘는
줄은 조각으로, 줄바꿈 없이 끝난 마지막 줄에는 줄바꿈)과, 여러 작업의 줄 묶음이 runner의 잠금 아래 한 번에 하나씩
나가는 것은 Java와 같다. **결정:** CLI는 그 writer로 자기 stderr `Output`을 준다. `Output`은 Java `PrintStream`처럼
쓰기 한 번을 자기 잠금 안에서 하고(`println`도 같은 잠금을 쓴다) 쓰기 에러를 삼킨다 — 그래서 `--show-shell`의 줄
묶음은 CLI가 같은 stderr에 쓰는 `[THREAD ERROR]` 같은 줄과 섞이지 않고, stderr가 닫혀도 Java처럼 계속 시도한다.
`LiveLines`의 "쓰기가 실패하면 그 스트림은 더 넘기지 않는다"(작업의 stdout과 stderr가 따로따로; `SHELL`은 둘을
합친 한 스트림)는 Java의 `System.err`가 에러를 던지지 않으므로, 임베딩 호스트가 준 writer에서만 일어난다.

### 3. `GET` 메시지 속의 쌍의 반쪽은 `?`로 둔다 (R-VAL-5)

`GET`이 없는 단계를 알리는 메시지는 키를 그대로 담는다. Java에서는 문자열 키의 반쪽(짝 없는 surrogate)이 메시지에
그대로 남고, Rust에서는 에러 메시지가 평범한 텍스트라 `?`가 된다 — 찍히는 출력과 `LEN`은 같고,
`CONTAINS(r.value, h)`처럼 반쪽 자체를 찾을 때만 다르다. **결정:** 다른 에러 메시지와 같이 R-VAL-5로 문서에 남기고,
메시지를 반쪽을 담는 `Text`로 만들지는 않는다. 객체 키가 이미 `?`로 합쳐지므로(R-VAL-5) 그런 키는 `GET`으로
찾아도 `?`로 찾게 되고, 메시지만 따로 Java처럼 만들어도 얻는 것이 없다.

### 4. 확인의 범위

문법이 바뀌지 않았으므로 0.2.0의 파서 말뭉치 비교(입력 139,792개)는 다시 돌리지 않았다. 대신 fixture 파일
177개의 파서 기준 덤프(트리·위치·로드 시점 판정·결정 기록)를 0.50.0 jar로 다시 만들어, 기존 174개가 byte 단위로
같고 새 셋만 더해짐을 확인했다. 0.47.0 jar로 기록해 둔 말뭉치(`tests/alias/`·`tests/strings/`·`tests/numbers/`의
스크립트 126개)와 CLI·REPL 시나리오도 0.50.0 jar로 다시 돌려 같음을 확인했다.

### 5. 버전 0.3.0

세 crate는 0.3.0이다. `SPEC_VERSION`은 `0.38.0`, `JAVA_BASELINE`은 `0.50.0`이다. 스크립트 쪽에서는 기존
`HAS_KEY` 호출의 뜻이 바뀌고(세 번째부터의 인자를 따라가고, 배열과 정수 키가 에러 대신 답을 낸다; 두 에러
문구가 바뀐다), 임베딩 API에서는 `DebugFrame`에 필수 메서드가 생기므로 0.2.x가 아니다.

### 6. `vendor/`를 뺀다: 폐쇄망에는 실행 파일만 반입한다

처음 계획(`PORTING_PLAN.ko.md` D6)은 폐쇄망 안에서도 빌드할 수 있도록 의존 크레이트 5개를 `vendor/`에 넣고
`.cargo/config.toml`이 crates.io를 그것으로 대체하게 했다. 2026-11-29에 사용자가 정정했다: 폐쇄망에서는 빌드하지
않고 실행 파일만 반입한다(floe2도 폐쇄망 밖에서 gnu 빌드해 반입한다). **결정:** `vendor/`(7.0 MB, 파일 311개)와
대체 설정을 빼고, 저장소의 첫 커밋도 그렇게 고쳐 강제 푸시했다(사용자 요청). 의존 크레이트는 crates.io에서
`Cargo.lock`이 고정한 버전과 체크섬으로 받는다 — 처음 빌드할 때만 인터넷이 필요하다. 함께 바꾼 것:
`build-linux.sh`·`build-wasm.sh`는 `--offline` 없이 `--locked`로 빌드하고, cargo 레지스트리 캐시의 경로도
`cargo-home`으로 리매핑한다(그러지 않으면 홈 경로가 바이너리에 박힌다); `tools/third-party-notices.py`는 라이선스
파일을 cargo가 받아 둔 곳에서 읽는다(본문은 그대로이고 이름 표기만 `COPYING of aho-corasick 1.1.4` 식으로
바뀌었다); BUILD.md의 B 절은 "소스 zip 반입 빌드"에서 "실행 파일만 반입"으로 바뀌었다. floe처럼 크레이트를
vendor하는 워크스페이스는 이 저장소에서 `cargo vendor`로 받은 5개를 복사한다(embedding.md). 그 5개는 예전
`vendor/`와 바이트 단위로 같다.

## (i) 0.4.0에서 정한 것 (2026-11-30)

스펙 v0.39.0(`STOP_THREAD`, `KILL_THREAD`, `on stop`)을 구현할 때 ProperTee·propertee2-java·propertee-js 모두
아직 커밋 전이었다. 그래서 구현은 2026-11-30의 그 작업 사본을 따랐고, 그날 저녁 Java가 Release 0.51.0
(`085809a`)으로, 스펙이 `0334cf1`로 커밋된 뒤 릴리스했다.

### 1. 기준

- 스펙: ProperTee 작업 사본의 `LANGUAGE.md`(v0.39.0). 그때의 `docs/LANGUAGE.md`는 그 byte 사본이었고(SHA-256
  `96b00e33…a8d`), 커밋된 `0334cf1`의 `LANGUAGE.md`도 이와 byte 단위로 같았다(사본은 그 뒤 지웠다 — 3).
- 동작: propertee2-java 작업 사본(0.50.0 `d5ac487` 위의 커밋하지 않은 변경 42개 파일). 그 사본을 복사해 빌드한
  jar로 구현하고 검증했다. 그 jar로 fixture 9개(새 181–188과 바뀐 170)가 `.expected`와 같고, Java 자체 테스트도
  모두 통과한다. Release 0.51.0은 그 사본과 코드·테스트가 같고 버전 표기(`build.gradle`, CHANGELOG, README,
  CLAUDE.md)만 다르다. 마지막 게이트는 0.51.0 jar로 돌렸다.
- fixture: Java의 181–188과 170을 그대로 복사했다. propertee-js 작업 사본의 181–188과 170도 byte 단위로 같다.

### 2. 버전 0.4.0: Java 0.51.0과 함께 릴리스한다

Java가 릴리스하기 전까지는 crate를 0.3.0으로 두고 CHANGELOG의 [Unreleased]에 적었다(커밋 `322acd4`). 그때도
`dist/wasm/`은 다시 빌드했다. `cargo test -p propertee-wasm`이 `dist/wasm/propertee.wasm`으로 fixture 전부를
돌리므로 엔진이 바뀌면 다시 빌드해야 저장소의 테스트가 통과하고, GitHub Pages는 페이지와 그 엔진을 함께
배포하기 때문이다. Java가 0.51.0을 릴리스한 뒤 사용자 요청으로 0.4.0을 릴리스했다. 세 crate는 0.4.0이고,
`SPEC_VERSION`은 `0.39.0`, `JAVA_BASELINE`은 `0.51.0`이다. `dist/` 전부(정적 Linux, macOS, wasm)를 다시 빌드했다.
`Signal`에 변형이 늘고 `INTERPRETER_DISPATCHED_NAMES`의 길이가 바뀌어 공개 API가 깨지므로 0.3.x가 아니다.

### 3. 스펙 사본 속 "Rust는 아직"이라는 문장

커밋된 스펙(`0334cf1`)의 v0.39.0 변경 기록은 "the Rust runtime has not caught up yet"이라고 적고 있었다. 이
저장소의 `docs/LANGUAGE.md`는 스펙의 byte 사본이라 그 문장도 그대로였다. **반영(2026-11-30):** 0.4.0을 릴리스한 뒤
사용자 요청으로 스펙의 문장을 "The Java 25, JavaScript and Rust runtimes implement this"로 고치고(한국어판과
`grammar/LANGUAGE.md`도), 스펙 README 구현체 표의 Rust 행을 0.51.0·v0.39.0·183개로 고쳤다. 그리고 사용자 결정으로
각 구현체는 스펙의 사본을 두지 않고 ProperTee의 `LANGUAGE.md`를 가리키기로 해, 이 저장소의 `docs/LANGUAGE.md`를
지웠다(README가 스펙으로 링크한다; ProperTee `docs/design-notes.md`에도 적었다).

### 4. SHELL kill: 프로세스 트리를 읽고, `kill` 하나로 자손과 셸을 죽인다

새 jar의 `killTask`는 `destroyTree`로 명령이 띄운 프로세스까지 죽인다. `SimpleTaskRunner`도 그렇게 바꿨다
(R-CONC-2). std는 자기 자식에게만 신호를 보낼 수 있고 core는 `unsafe`를 금하므로, 다음처럼 한다.
- 트리는 Linux에서 `/proc`, 그 밖에서는 `ps -A -o pid= -o ppid=`로 읽는다(macOS에서 10–30 ms).
- 자손과 셸에게 `/bin/sh`의 `kill -9` 하나로, Java의 순서대로(자손 먼저) 신호를 보낸다. 그동안 러너는 셸을 거두지
  않아 셸의 pid가 다른 프로세스의 것이 될 수 없다. 자손이 없으면 std로 셸만 죽인다.
- 처음에는 셸을 먼저 죽이고 자손을 나중에 죽였다(셸이 자손이 죽은 몇 ms 사이에 명령의 나머지를 실행하지
  않도록). 그러나 독립 리뷰가 짚었듯, 출력을 리다이렉트한 백그라운드 자손은 SHELL이 돌아온 뒤에도 잠깐 살아
  있을 수 있었다. 한 번의 `kill`로 둘 다 피한다.
- 프로세스 그룹으로 죽이는 방법은 쓰지 않는다. SHELL 자식이 터미널의 foreground 그룹에서 빠져 Ctrl-C가 닿지 않고
  `/dev/tty`를 읽는 명령이 멈추기 때문이다.

### 5. 호스트의 멈춤은 옮기고, 스레드 리스너는 옮기지 않는다

스펙의 "From the host"(Java `Interpreter.stopThread`)는 `ThreadStopHandle`로 옮겼다. 이 항목은 처음 읽은 뒤(17:28)
기준 작업 사본에 더해진 것이라, 처음 구현에서 빠졌다가 독립 리뷰가 찾았다. Java façade의 스레드 리스너
(`ThreadState.STOPPED`, `ThreadObserver.stopped`)는 façade가 없어 옮기지 않았다(D5). 그래서 Rust 호스트는 스레드
id를 디버거의 `thread_id`나 monitor의 thread information `id`로 안다. **사람이 정할 것:** Rust 호스트(예: floe)에
스레드 표가 필요해지면 그때 관찰자 API를 더한다. → 2026-12-18 사용자 요청으로 더했다((q) 2).

### 6. 디버거와 스레드 멈춤

디버거에서 평가한 코드가 그 스레드의 멈춤을 만나면(평가한 코드가 스스로 `STOP_THREAD`를 부른 경우 등), abort처럼
보류했다가 핸들러가 돌아오면 다시 올린다(R-API-1). 그 사이 run이 중단되거나 핸들러가 quit하면 그쪽이 이긴다.
`DebugFrame::unwinding`이 true가 되므로 CLI 콘솔은 그 자리에서 정지를 끝내고, 그래서 jar와 같은 기록이 나온다
(독립 리뷰가 처음 구현의 차이를 찾았다: 남은 eval이 거부되고 `:q`가 멈춤에 가려졌다).


## (j) 0.5.0과 0.5.1에서 정한 것 (2026-12-01)

사용자 요청("스펙 업데이트 되었으니 확인해줘")으로 스펙 v0.40.0 — 한 단어 `onerror`·`onstop`, 이름이 일어난 일을
받음, `STOP_THREAD(keys, [reason])` — 을 옮겼다.

### 1. 기준

처음에는 ProperTee·propertee2-java·propertee-js의 커밋 전 작업 사본을 보고 했다(스냅숏을 떠 두었다). 작업하는
동안 셋 다 커밋되었고(ProperTee `d15ce18`, Java Release 0.52.0 `088ac7d`, JS `b3820bf`), 스냅숏과 다시 비교해 스펙
diff·Java의 core·CLI 소스·문법·fixture가 같음을 확인했다(Java 커밋에만 있는 것은 버전과 `dist/` jar). 그래서 최종
기준은 Release 0.52.0 jar(`dist/propertee2-0.52.0.jar`의 사본)다. `SPEC_VERSION`은 0.40.0, `JAVA_BASELINE`은
0.52.0으로 올렸다. crate 버전은 처음에 0.4.0으로 두었다(6).

### 2. 파서: 생성 파서끼리 맞대어 번호를 옮긴다

문법이 바뀌면 ANTLR 생성 파서의 상태·결정·규칙 번호가 밀린다. `parse.rs`는 생성 파서를 상태 번호까지 따라
쓴 것이라 손으로 고치면 실수하기 쉽다. 그래서 옛·새 `ProperTeeParser.java`를 번호를 지우고 줄 단위로 맞대어
상태 대응표(253개, 단조 증가)를 만들고 `set_state`와 상태를 받는 보조 함수의 인자(`otherwise_opt`, `loop_tail`,
`binary_step`의 상태 자리)에 기계적으로 적용했다. 결정 번호는 7 이상이 +2(두 핸들러의 `ID?`), 규칙 번호는 5
이상이 +1(`stopHandler`)이다. 대응표는 정규화한 줄이 같은 곳에서 짝을 잘못 지을 수 있어(옛 `errorHandler`의
꼬리가 새 `stopHandler`의 꼬리와 짝지어졌다) 그 함수는 손으로 다시 썼고, 새 `parse.rs`가 부르는 상태가 새 생성
파서의 `setState` 261개와 빠짐없이·남김없이 같음을 확인했다. atn 테스트의 기준값은 새 jar의 ATN에서 jshell로
뽑았다. 파서 말뭉치가 0.52.0 jar와 모두 같다(159,853개; fixture 190이 넓어진 뒤 160,639개).

### 3. 스펙 문장과 Java가 다른 곳: Java를 따른다

스펙 "Stopping a Thread"의 "Ending it" 문단은 `KILL_THREAD`가 끝낸 `onstop` 블록과 에러로 끝난 블록 뒤의 값을
v0.39.0 그대로 `{}`라고 적었다. 그러나 Java 0.52.0은 그 두 경우 `stopValue`를 비우고 `stoppedValue`가 멈춤의 메시지를 주며, fixture
182(`c stopped Stopped by thread 'boss'`)·183(`stopped Stopped by thread 's'`)의 기대 출력도 그렇다. 바이트 일치가
기준이므로 Java를 따랐다. 알린 뒤 사용자가 스펙의 "What it can do"·"Ending it" 문단(영문·한국어, `grammar/` 사본)을
메시지로 고쳤다(2026-12-01): `return`이 없거나 `return {}`이면, `KILL_THREAD`가 블록을 끝내면(블록이 실행되던
`STOP_THREAD`의 메시지), 블록 안의 에러 뒤에도 값은 멈춤의 메시지다(ProperTee `e2eb419`). Java `a23a476`이
fixture 190에 그 두 경우를 더했고(런타임 변경 없음), Rust는 처음 받은 메시지를 지키므로(KILL이 뒤따라도) 바꾸지
않고 통과한다(네이티브·wasm, CLI는 jar와 같음).

### 4. 테스트의 기대값은 jar에서 다시 받는다

옛 문법을 쓰던 테스트는 Java가 한 대로 표기만 바꿨다(`on error do` → `onerror e do`, `_ERROR` → `e`; CLI·REPL
시나리오는 다른 변수와 겹치지 않게 `failure`). 위치가 들어간 기대값은 손으로 고치지 않고 0.52.0 jar에서 다시
받았다: 로드 검사 97건은 AstDump `--checks`로, 대표 구문 에러는 AstDump로, CLI·REPL 시나리오는 `PROPERTEE2_CMD`로
jar에 대고 돌려서. 이제 문법 에러가 된 경우(`on foo do`, `on` 한 단어로 여는 이어쓰기)는 의도를 살려 새 문법의
경우로 바꿨다.

### 5. 플레이그라운드

직전에 만든 "`on` 바로 뒤 `error`·`stop` 강조"는 새 키워드로 필요 없어져 지웠다. 키워드 바와 함수 설명(영문)은
propertee-js 플레이그라운드와 같게 했다(`onerror failure do`, `onstop how do`; `STOP_THREAD(keys, [reason])`).
샘플 24는 `onerror failure do`로, 샘플 26은 배열 키와 이유, `how.message`, 이유 없이 끝낸 스레드의 기본 메시지를
보이도록 다시 썼다(둘 다 0.52.0 jar와 출력이 같다).

### 6. 버전 0.5.0

처음에는 crate를 0.4.0으로 두고 CHANGELOG의 [Unreleased]에 적은 채 사용자 요청으로 푸시했다(커밋 `5b48320`;
`dist/wasm/`만 다시 빌드했고, GitHub Pages가 그 엔진을 배포했다). 이어서 사용자 요청으로 0.5.0을 릴리스했다. 세
crate는 0.5.0이고 `dist/` 전부(정적 Linux, macOS, wasm)를 다시 빌드했다. `on error`·`on stop`으로 쓴 스크립트가
구문 에러가 되고, `ast::ErrorHandler`가 `ast::Handler`(이름은 `Option`)로 바뀌며 `ast::StmtKind`에 `OnStop`이
늘어 공개 API가 깨지므로 0.4.x가 아니다.

### 7. 릴리스 전 검증과 남은 것

0.52.0 jar에 대고 독립 리뷰(Java 코드와 대조하고 스크립트·파서 입력·REPL·디버거 세션·플레이그라운드 샘플 191개를
비교)와 생성 프로그램 902개의 차등 실행을 돌렸다. 동작 차이는 없었다(jar 자신의 실행끼리 다른 3개는 판정하지
않음). 리뷰가 찾은 틀린 문장 넷 — CHANGELOG의 셋(`on` 뒤의 단어, 새 에러로 적은 옛 메시지, fixture가 바뀐 범위)과
`conformance-tests.md` v0.40.0 절의 항목 값 — 은 고쳤다. 이때 CHANGELOG와 README에 0.4.0의
`STOP_THREAD("a", "b")`(키 둘)가 이제 에러 없이 `a`를 이유 `"b"`로 멈춘다는 것도 적었다. 남은 것:

- 플레이그라운드의 `KILL_THREAD` 설명은 항목 값을 "멈춤의 메시지 — 이유, 또는 누가 멈췄는지"라고만 적어, 이미
  멈춘 스레드를 kill하면 처음 메시지가 남는다는 것(fixture 190)을 말하지 않았고, `STOP_THREAD`의 실패 목록에는
  인자 없는 호출이 빠져 있었다. 사용자 요청으로 Rust 플레이그라운드의 영문·한국어 설명에 더했다(2026-12-01, 0.5.0
  뒤): 이미 멈춘 스레드는 처음 메시지를 지키고 끝난 스레드는 그대로라는 것, 인자 없는 호출과 검사 순서(키를 모두
  검사한 뒤에야 멈춘다). 그 영문은 propertee-js 플레이그라운드와 같던 글이라, 이제 JS 쪽이 옛 글이다.
- 스펙은 자기 자신을 멈춘 워커가 "다음 멈춤 지점 — 호출 바로 뒤"에 끝난다고 적는다. 그러나 `return
  STOP_THREAD("me")`는 문장 끝의 멈춤 지점보다 먼저 함수를 떠나, 항목이 `done`, 값 `{}`가 된다(Java와 Rust가
  같다). 사용자 요청으로 검토한 결론(2026-12-01): 스펙 문장이 아니라 동작을 고치는 쪽을 권한다. Java는 멈춤을 문장을
  끝낸 뒤(`exec(s); coop.yield_()`)와 루프 반복·대기에서만 보므로, 스스로 멈춘 뒤 다음 문장 끝보다 먼저 스레드 함수를 떠나면 멈춤이
  사라진다 — `return STOP_THREAD("me", r)`, `x = f() otherwise return STOP_THREAD("me", r)`(성공 `done`으로
  끝나 `otherwise`도 성공으로 본다), 조건에서 멈춘 뒤 블록의 `return`, `return helper()`(헬퍼가 멈춤을 돌려줄 때),
  `thread a: STOP_THREAD("a")`. 다른 스레드·monitor·호스트의 멈춤은 차례를 넘겨받은 직후 보므로 사라지지 않는다.
  같은 의도가 문장 배치에 따라 `stopped`와 `done`으로 갈리고, 구현체끼리도 이미 어긋난다: 조건 뒤 `return`은 Java
  `done 5`, JS `stopped r`; `thread a: STOP_THREAD("a")`는 Java `done {}`, JS `Unknown function 'STOP_THREAD'`.
  제안: 워커의 스레드 호출이 끝나는 곳도 멈춤 지점으로 보아, 멈춤이 남아 있으면 돌려준 값은 버리고(스펙이 호스트
  호출에 이미 쓰는 원칙) `onstop` 블록을 `return`한 때의 scope에서 실행한 뒤 `stopped`로 끝낸다. 기존 fixture는
  이 경우를 쓰지 않아 그대로다. 정할 것: `onstop` 블록 안에서 스스로 KILL한 뒤의 `return`(지금 `[ {}, 5 ]` 같은
  값)도 같은 원칙으로 메시지로 할지, 스스로 멈춘 뒤 같은 문장의 에러는 지금처럼 에러로 둘지. 고친다면 스펙과
  Java(기준)가 먼저이고 Rust(`call.rs` `call_user`, `multi.rs` 워커 끝)와 JS가 따른다.
  **결정(2026-12-01):** 사용자가 이 규칙을 스펙 v0.40.0에 더하고(ProperTee `284d0c7`, "릴리스 뒤에 정함") Java
  `634443f`·propertee-js `661c3f0`에 fixture 191과 함께 넣었다(커밋만, 푸시 전). 정할 것 둘은 이렇게 정해졌다:
  `onstop` 블록의 끝도 멈춤 지점이라 블록이 스스로 요청한 KILL 뒤의 `return` 값은 버려지고 STOP의 메시지가
  남으며, 같은 문장에서 이어 난 에러는 에러로 끝난다. Rust는 Java를 그대로 따랐다: `CoopHandle::stop_point`(Java
  `Scheduler.stopPoint()`)를 `call_user`(스레드 함수의 본문·`return` 뒤, 프레임을 내리기 전), `run_on_stop`(블록의
  본문·`return` 뒤), 워커의 `invoke_named` 뒤에서 부른다. fixture 191이 네이티브·wasm에서 통과하고, 0.5.0 때
  `done`이던 자기 멈춤 스크립트들이 `634443f` jar와 같다.

### 8. 버전 0.5.1

7의 변경(`b3deab9`)을 사용자 요청("커밋하고 릴리즈해줘")으로 0.5.1로 릴리스했다. Java는 그 변경을 아직 릴리스하지
않았지만(`634443f`, 버전 그대로) 이미 푸시했고, 규칙은 스펙 v0.40.0 안에 있으며(ProperTee `284d0c7`) 공개 API는
깨지지 않으므로(`CoopHandle::stop_point`가 늘었을 뿐) 패치 판이다. `SPEC_VERSION`은 0.40.0, `JAVA_BASELINE`은
마지막 Java 릴리스인 0.52.0 그대로이고, README 첫 문단과 CHANGELOG가 `634443f`를 따른다고 적는다. `dist/`
전부(정적 Linux, macOS, wasm)를 다시 빌드했다.

## (k) 스펙 v0.41.0: `null`은 빈 객체 (propertee2-java 0.53.0, 2026-12-04)

### 1. 기준

스펙 v0.41.0(ProperTee `00c5f54`), Java Release 0.53.0(`227e36d`, 저장소의 `dist/propertee2-0.53.0.jar`를 그대로
기준 jar로 썼다), propertee-js `8ca3dcd`. 사이의 Java 0.52.1(`3dbd323`)은 0.5.1이 이미 따른 `634443f`의 릴리스로,
런타임 코드가 같다. 문법은 바뀌지 않았다. fixture는 189개(192–195가 새로, 93–96·180이 바뀜)이고 Java에서 그대로
복사했다.

### 2. 표현: `Value::Null`을 그대로 두고, 객체를 받는 곳이 빈 객체로 본다

Java는 `JsonNull.NULL`을 항목 없는 불변 `Map`으로 바꿔 `instanceof Map`인 곳이 모두 받아들이게 했다. Rust에서 같은
효과를 내는 길은 둘이었다: (가) `Value::Null`을 두고 객체를 받는 곳마다 빈 객체로 보기, (나) `Value::Null`을 없애고
"`null`로 쓰인다"는 표시가 붙은 빈 `Obj`로 만들기. (가)를 골랐다. 호스트 API가 그대로이고(Java도 `JsonNull.NULL`을
같은 객체로 남겼다), `null`에는 handle이 없어 무엇도 그 안에 쓸 수 없으며(Java는 `put`에서 예외), (나)였다면
`MERGE(null, null)`·`REMOVE_KEY`처럼 새 객체를 만드는 곳마다 표시가 복사되지 않는지 따로 봐야 했다. 대신 객체를
받는 곳을 하나씩 찾아야 하므로, Java의 `instanceof Map`·`object(...)`·`isEmpty()` 자리와 Rust의 `Value::Object`·
`as_object()`·`is_object()` 자리를 맞대어 목록을 만들었다(`conformance-tests.md`의 spec v0.41.0 절). 도우미는
`Value::object_view()`(객체의 handle, `null`이면 읽기용 새 빈 객체)이고, `is_object()`는 Java `Values.isObject`처럼
`null`에도 참이며, `as_object()`는 handle이 있는 `Value::Object`에만 `Some`이다.

### 3. 멤버 쓰기: Java `Held`

`a = null` 뒤 `a.name = "Alice"`처럼 `null`에 멤버를 쓰면 `null`을 담고 있던 자리에 보통 객체가 생긴다. Java
`assign`은 `resolveContainer`가 자리(`Held`: scope와 이름, 객체와 키, 배열과 위치)를 알려 주게 했고, Rust는 대입
사슬의 뿌리와 중간 단계에서 읽은 값이 `null`일 때만 자리를 기억한다(`interp/exec.rs`의 `Held`; 객체의 키 글은
그때 값에서 다시 만든다 — 키 식은 다시 평가하지 않는다). 자리가 마지막 키를 평가하기 전에 정해지는 것, 프레임은
동적 스코프로 찾은 것, 승격된 내장 속성은 전역에 있는 것이 Java와 같다.

### 4. 스펙이 말하지 않는 것: Java를 따른다

스펙은 SHELL·HTTP 옵션을 말하지 않지만, Java에서는 `instanceof Map`으로 옵션을 받으므로 `null`이 빈 옵션이 된다:
`SHELL("cmd", null)`·`SHELL(null, "cmd")`가 에러 대신 실행되고, `SHELL_CTX(cwd, null)`은 `"env": null`인 문맥이며,
HTTP의 `{"headers": null, "header": {...}}`는 더 이상 `header`로 넘어가지 않는다. Rust도 그렇게 했고, 로컬 에코
서버로 jar와 같은 헤더가 가는 것을 확인했다. `CONTAINS`는 배열의 잠금을 쥔 채 스칼라만 비교하는데, `null`은 빈
객체와 같으므로 객체 원소는 잠금을 푼 뒤 비교한다(잠금 규칙: 한 컨테이너를 잠근 채 다른 것을 잠그지 않는다).

### 5. 플레이그라운드

함수 설명의 `TYPE_OF`가 `"null"`을 돌려줄 수 있다고 적고 있어 영·한 모두 `"object"`로 고쳤고, `JSON_PARSE`
설명에 `null`이 빈 객체를 `null`로 적은 것이라고 더했다. propertee-js 플레이그라운드의 같은 영문은 아직 옛 글이다
(`8ca3dcd`는 주석만 고쳤다).

### 6. 버전 0.6.0

포팅 커밋(`0ec56db`)과 `--check`(`3152fc2`, (l))를 사용자 요청("릴리즈해줘")으로 0.6.0으로 릴리스했다(2026-12-05).
스펙 변경이 스크립트와 호스트(`Value::Null`의 타입 이름) 모두에 breaking이라 부 버전을 올렸다. `SPEC_VERSION`
0.41.0, `JAVA_BASELINE` 0.53.0이고, `dist/` 전부(정적 Linux, macOS, wasm)를 다시 빌드했다. 태그는 이전처럼 만들지
않았다.

### 7. 검증 (2026-12-05)

- 게이트 21개를 jar 0.53.0에 대고 두 번 통과했다(검토 뒤 수정을 넣은 두 번째: 테스트 1,566/0/4 debug·release,
  conformance 192/192 병렬 10.2 s·한 스레드 46.9 s, wasm 378/378 1,890 run, diff-run 191 `SAME`, CLI·REPL 시나리오
  246, jar 기록 말뭉치 126, 파서 참조 191 무변경).
- 독립 검토(Java의 `instanceof Map` 자리를 Rust와 하나씩 맞대고, `Held`를 평가·에러 순서, 동적 스코프, 승격된
  속성, 모듈, 워커·monitor, SLEEP하는 키, 도중에 바뀌는 변수·컨테이너로 시험, 내장 함수 호출 1,052번에 `null`을
  인자마다 넣어 jar와 비교): 스크립트 의미론의 차이는 없었다. 그 밖에서 셋을 찾아 고쳤다 — DAP 본문 `null`(Java
  0.53.0은 건너뛰고 Rust는 세션을 끝냈다; `dap::a_null_message_is_skipped`가 0.53.0 jar에서 통과하고 0.52 jar에서
  실패한다), wasm 엔진이 호스트 JSON의 `null`을 `object`라고 부르던 메시지(`codec::kind`), `values_equal`의 옛 문서
  주석 둘.
- 행동 검증: `null`에 맞춘 무작위 프로그램 700개(동등성·`CONTAINS`·객체 내장 함수·루프·중첩된 쓰기 사슬·전역과
  동적 스코프의 쓰기를 스레드마다 하나씩; 스레드 6,317개, 그중 1,763개가 값으로 끝남)가 jar와 모두 같다. 0.5.0 때
  생성 프로그램 902개는 `SAME` 898, jar 비결정 3, `DIFF` 1(`078_nested`: monitor 틱 경합 — jar도 열 번 중 두 번
  같은 대안 출력을 낸다).

## (l) `propertee2 --check` (2026-12-05)

사용자 요청("스크립트 실행 없이 진단만 반환하는 `--check` 옵션을 추가")으로 더했다. Java CLI에는 없는, 이
빌드만의 옵션이다(R-CLI-10). 정한 것:

1. **무엇을 보나.** 실행이 첫 문장 전에 하는 일 전부, 그리고 그것만: 스크립트 읽기, 파싱, 로드 시점 규칙,
   import(찾기·파싱·모듈의 규칙). 판정은 실행과 언제나 같다 — 통과하면 실행이 시작되고, 거부하면 실행도 같은
   에러로 거부된다(`tests/engine_check.rs`가 fixture 전부에서 `Engine::start`와 맞댄다). 실행해야만 드러나는
   에러(없는 함수, 타입 에러, 스크립트 자신의 대문자 함수 이름 — 그 `function` 문이 실행될 때의 에러다)는 보지
   않는다. 그런 정적 분석은 언어가 정한 규칙이 아니어서 새로 만들지 않았다.
2. **에러는 하나.** 실행처럼 첫 에러에서 멈춘다(파서는 첫 구문 에러, 로드 시점 규칙은 문서 순서의 첫 위반).
3. **출력.** 실행과 같은 문구를 stderr에 쓴다(stdout은 비어 있다 — `--result-only`가 런타임 에러를 stderr에 쓰는
   것과 같은 규칙). 통과하면 아무것도 찍지 않는다(`node --check`처럼). 종료 코드는 기존 규약 그대로 0·1·2.
4. **옵션 조합.** `--module-root`·`-p`·`--show-shell`은 받는다(`-p`는 실행처럼 먼저 검사된다). `-i`·`--result-only`와는
   사용법 에러다. 스크립트 뒤의 인자는 실행에서처럼 `_ARGS`라 무시된다 — 여러 파일을 한 번에 검사하지 않는다.
5. **호스트 API.** 같은 일을 `Engine::check(source)`로 연다(임베딩·rust-floe용; wasm 내보내기에는 넣지 않았다).
6. **Java와의 차이는 사용법 텍스트뿐이다.** CLI 테스트를 jar에 대고 돌릴 때는 jar의 사용법에 `--check` 줄을 넣고
   비교한다. — 7로 없어졌다.
7. **Java가 뒤따랐다 (2026-12-05).** 0.6.0 릴리스 뒤 propertee2-java Release 0.54.0(`622ce4b`)이 이 옵션과
   `Engine.check`를 그대로 옮겨 갔다(언어 변경 없음; Java `CheckTest`·`EngineCheckTest`는 이 저장소 테스트의 이식).
   그래서 사용법 텍스트가 다시 Java의 것과 같고, 테스트 틀의 보정(`with_our_usage`)을 지웠으며 `check.rs`도 jar에
   대고 돈다. `JAVA_BASELINE`은 0.54.0이고, Java가 `ConformanceTest`에 더한 검사를 `conformance.rs`로 옮겼다
   (`check_agrees_with_the_run_on_every_fixture`). Rust와 jar 0.54.0의 `--check`는 스크립트 2,653개에서 byte 단위로
   같다.
8. **`--show-result` (Java 0.55.0, 2026-12-11).** 이어서 Java가 Release 0.55.0(`85cf487`)에서 `--show-result`(평소
   실행 뒤 `--result-only`의 결과 줄)를 더했고, 사용자 요청으로 그대로 옮겼다. 그 검사가 `--check`의 검사보다 먼저라,
   `--check`와 함께 쓰면 `--show-result`의 사용법 에러가 난다. `JAVA_BASELINE`은 0.55.0이다.
9. **버전 0.6.1 (2026-12-12).** 7과 8을 담은 포팅 커밋(`a86883e`)을 사용자 요청("릴리즈해줘")으로 0.6.1로
   릴리스했다. 언어도 공개 API도 깨지지 않고 CLI에 옵션이 하나 늘 뿐이라 패치 판이다. `dist/`는 모두 다시 빌드했다.

## (m) 스펙 v0.42.0: `LIST_DIR` 이름 패턴 여러 개 (propertee2-java 0.56.0, 2026-12-17)

사용자 요청("NamePattern.split과 fixture 196을 확인해서 반영")으로 옮겼다. 기준은 작업 중에 커밋·푸시된 스펙
v0.42.0(ProperTee `52c0c20`), Java Release 0.56.0(`fb7d54a`, `dist/propertee2.jar`는 `dist/propertee2-0.56.0.jar`와
같다), propertee-js `7204768`(플레이그라운드)이다. 시작할 때 떠 둔 세 저장소의 커밋 전 작업 사본과 내용이 같음을
확인했다. 문법은 바뀌지 않았다.

1. **`host::NamePattern`.** Java `host/NamePattern`을 같은 이름·같은 세 동작(`split`, `new`, `matches`)으로 옮겼다.
   `split`은 Java처럼 글자 단위로 읽는다(Java의 UTF-16 단위와 결과가 같다 — 구분자와 괄호가 모두 ASCII라서).
   `new`는 첫 번째 형식 에러를 `GlobError`로 돌려주고, 빈 패턴은 거부하지 않는다(Java처럼 — 빌트인이 먼저
   거부한다). 빌트인 검사, `PlatformProvider`의 기본 `list_dir_matching`, 기본 플랫폼의 목록이 이것을 쓴다.
2. **macOS의 `*`도 jar를 따른다.** Java 0.56.0은 `Files.newDirectoryStream(dir, glob)`(매처 없이 모두 돌려주는
   `*` 지름길이 있다) 대신 `NamePattern` 필터를 쓰므로, macOS에서 `LIST_DIR(d, "*")`가 한 글자로 합쳐지지 않는
   묶음이 든 이름을 빼게 되었다(0.55.0은 나열했다; 0.55.0·0.56.0 jar로 같은 디렉터리를 돌려 확인). Java
   CHANGELOG에는 없는 변화이고, Rust도 지름길(`listing.rs`의 `Some("*") => None`)을 빼서 같아졌다. Linux에서는
   달라지지 않는다. 의도한 것인지는 Java 쪽이 정할 일이라 사용자에게 알렸다.
3. **플레이그라운드.** 매칭은 wasm 엔진(`Glob::plain`)이 하므로 페이지에는 JS `7204768`의 `LIST_DIR` 설명(영·한)과
   예제만 옮겼다(JS 페이지의 `splitPatterns`는 JS 가상 파일 시스템의 것이라 옮길 것이 없다). 예제의 출력은
   `true a.txt c.png`(네이티브로 확인).
4. **버전 0.7.0 (2026-12-17).** 1–3을 담은 포팅 커밋(`142405f`)을 사용자 요청("릴리즈 해줘")으로 0.7.0으로
   릴리스했다. 스펙의 마이너 판이 올랐고, 이름에 든 `,`·`;`를 찾던 패턴과 macOS의 `"*"`가 다르게 동작하므로
   (깨질 수 있는 변화) 마이너 판이다. `JAVA_BASELINE`은 0.56.0, `SPEC_VERSION`은 0.42.0이다. `dist/`는 모두 다시
   빌드했고, 2026-12-14에 더한 aarch64 Linux 정적 바이너리((d)3)가 처음 들어간 릴리스다.

## (n) 스펙 v0.43.0: 파일 인코딩 (propertee2-java 0.57.0, 2026-12-17)

사용자 요청("file i/o 인코딩 관련 수정이 있었으니 확인해서 반영")으로 옮겼다. 기준은 스펙 v0.43.0(ProperTee
`99b48c5`), Java Release 0.57.0(`00b2dfb`, `dist/propertee2.jar`는 `dist/propertee2-0.57.0.jar`와 같다), propertee-js
`e32d3c8`(플레이그라운드)이다 — 셋 다 이 작업을 시작할 때 커밋되어 있었고(푸시 전), 그 커밋을 기준으로 삼았다. 문법은
바뀌지 않았다.

1. **인코딩은 여섯 개만 안다(R-HOST-14).** Java는 `Charset.forName`으로 JDK의 charset 중 ASCII를 ASCII로 쓰는 것을
   모두(백 개쯤) 받는다. 명세가 모든 런타임에 요구하는 것은 여섯 개(UTF-8, US-ASCII, ISO-8859-1, windows-1252, EUC-KR,
   CP949)이고 "더 알 수도 있다"고 할 뿐이며, propertee-js 플레이그라운드도 여섯 개만 안다. 나머지를 jar와 같게 하려면
   JDK의 표를 수십 개(일본어·중국어 2바이트 표는 각각 수만 칸) 넣어야 해서 wasm 크기가 크게 는다. 그래서 여섯 개만,
   그 대신 JDK와 바이트까지 같게 했다. 이름은 JDK가 그 여섯에 주는 이름과 별칭 52개에 Java가 직접 바꾸는 `CP949`를 더해
   대소문자(ASCII) 무관으로 받는다. 일본어·중국어 파일을 다뤄야 하면 그때 표를 더하면 된다(`tools/encodings/`의
   생성기에 charset을 더하는 일).
2. **표는 JDK에서 뽑는다.** `tools/encodings/GenTables.java`가 KS X 1001 표와 windows-1252의 0x80–0x9F를 Rust
   소스(`value/encoding/tables.rs`, 생성물)로 쓴다. CP949는 표를 따로 두지 않고 EUC-KR(0xA2E8, U+327E 제외)에 규칙을
   더해 계산한다 — EUC-KR에 없는 한글 8,822자를 코드 포인트 순으로 리드 0x81–0xC6에, 0xC9·0xFE 행을 U+E000–U+E0BB로.
   생성기가 이 규칙이 JDK의 `x-windows-949`와 1·2바이트 입력 전부에서 같은지 먼저 확인하고, 다섯 인코딩의 1·2바이트
   입력 전부와 BMP 글자 전부를 JDK로 돌린 체크섬을 함께 쓴다. 단위 테스트가 같은 체크섬을 Rust 코드로 다시 계산한다.
3. **UTF-8도 엄격하게, 줄을 밝혀 읽는다.** Java 0.57.0처럼 기본 플랫폼의 `READ_FILE`은 전체 바이트를 디코딩하고
   `READ_LINES`는 `LineReader.window`(파일을 스트림으로, 창 앞의 줄은 디코딩하지 않고, 창을 채우면 멈춤)로 읽는다.
   예전의 `Files.lines` 재현(8,192바이트 디코드 창, `Input length = N`)은 지웠다. 그래서 창 밖의 잘못된 줄이 더는
   `READ_LINES`를 실패시키지 않고, FIFO도 jar처럼 한 번 연다(0.56.0 jar는 두 번 열어 첫 writer를 잃었다 —
   R-HOST-4의 그 차이가 없어졌다). 반면 CLI가 스크립트·모듈·`:load`·DAP 프로그램을 읽는 것은 Java CLI가 여전히
   `Files.readString`이므로 그대로 `Input length = 1`이다(`host::default::read_string`으로 따로 둠).
4. **provider 계약.** Java처럼 UTF-8은 provider의 텍스트 메서드로, 다른 인코딩은 `read_at`과 새
   `PlatformProvider::write_bytes`로 간다. `write_bytes`의 기본 구현은 Java의 기본 메서드처럼 파일을 직접 쓴다(가상
   파일을 쓰는 provider는 `read_at`처럼 덮어써야 한다 — embedding.md에 적음). provider가 UTF-8이 아닌 파일을 만나면
   `value::encoding::Mismatch`를 담은 에러로 알리고, 빌트인이 그것을 `READ_FILE() cannot read '<path>': line 3 is not
   valid UTF-8`로 바꾼다. 공개 API가 늘었지만(새 모듈 `value::encoding`, `value::lines::window`, trait의 기본 메서드
   하나) 깨지는 것은 없다.
5. **wasm 호스트 계약.** 다른 인코딩의 쓰기는 새 호스트 op `file.writeBytes`(바이트를 JSON 숫자 배열로), 읽기는
   `file.readAt`이다. UTF-8 읽기도 `file.readAt`의 바이트를 엔진이 디코딩하도록 바꿔 `file.read`를 보내지 않는다 —
   호스트가 문자열로 돌려주면 잘못된 UTF-8을 알 길이 없어서다. 추가와 사용 중지뿐이라 ABI 리비전은 2 그대로다(문자열
   파일만 가진 호스트도 UTF-8은 글루의 `readFile` 대체 경로로 계속 된다). 글루는 `fs.writeBytes`가 없는 호스트에
   `Unsupported` 에러를 준다. 플레이그라운드의 파일은 바이트로 바꿨고, 함수 설명(영·한)과 예제 17은 JS `e32d3c8`의
   것이며, 예제 17의 기대 출력은 0.57.0 jar로 다시 떴다.
6. **버전 0.8.0 (2026-12-17).** 1–5는 (o)와 함께 커밋 하나(`f2c6f3b`)로 들어갔고, 사용자 요청("릴리즈해줘")으로
   0.8.0으로 릴리스했다(아래 (o) 5). 처음 적은 내용: crate 버전은 0.7.0 그대로이고 `JAVA_BASELINE`은 0.57.0(뒤에 (o)에서 0.58.0), `SPEC_VERSION`은 0.43.0이다.
   `dist/wasm`은 다시 빌드했고(변환표 때문에 약 48 KB, gzip으로 약 30 KB 커졌다), 네이티브 `dist/` 바이너리는 다음
   릴리스에서 다시 빌드한다. 릴리스하면 마이너 판(0.8.0)이 맞다: 스크립트의 마지막 인자가 이제 읽히고(전에는 무시),
   잘못된 UTF-8의 에러 문구가 바뀐다.

## (o) `--show-shell`·`--show-result`를 디버거 쪽에서도, 값은 JSON으로 (propertee2-java 0.58.0, 2026-12-17)

사용자 요청("--show-shell, --show-result 관련 변경을 했으니 확인해서 반영")으로 옮겼다. 기준은 Java Release
0.58.0(`8c31a6f`, `dist/propertee2.jar`는 `dist/propertee2-0.58.0.jar`와 같다)과 ProperTee `7aca297`(VS Code 확장
README만 바뀜)이다 — 둘 다 이 작업을 시작할 때 커밋되어 있었고 푸시 전이다. 언어와 fixture는 바뀌지 않았다. (n)의
인코딩 작업이 아직 커밋되지 않은 트리 위에서 했다.

1. **그대로 따랐다.** `--dap`을 다른 옵션처럼 파싱하고(뒤의 모르는 옵션은 사용법 에러), `--show-shell`·
   `--show-result`는 launch 요청이 아니라 명령줄에서 읽는다. `--show-result`는 `-i`·REPL·`--dap`에서도 동작하고
   `--result-only`·`--check`와만 함께 쓸 수 없다(새 문구). REPL·디버거·DAP가 사람에게 보여 주는 값은 JSON이고
   (`repl::show` = Java `Main.show`: JSON으로 쓸 수 없는 Infinity가 들면 표시형), `PRINT`는 그대로다. core에는
   `Session::result`(Java `Engine.Session.result()`)를 더하고 스니펫마다 최상위 `return`을 지운다 — 공개 API가 하나
   늘었고 동작이 바뀌는 것은 `Session`의 내부 상태뿐이다(전에는 다음 스니펫까지 남았지만 그것을 읽는 API가 없었다).
2. **`--show-shell --dap`의 문자 경계.** Java `Dap.ShellOutput`처럼 runner가 flush할 때마다 `stderr` output 이벤트
   하나를 보내고, 마지막 세 바이트 안에서 시작한 UTF-8 문자가 모자라면 다음 flush까지 기다린다. 디코딩은 Java의
   `new String(bytes, UTF_8)`과 같은 대체 규칙(`jstring::decode_lossy`)이다. 64 KiB 넘는 한글 줄로 jar와 같은 텍스트가
   됨을 확인했다.
3. **R-CLI-9를 넓혔다.** `onerror` 핸들러가 돌려준 값에 Infinity가 들면 jar 0.58.0의 REPL은 `NotJsonException`으로
   죽고, DAP 스크립트 스레드는 `exited` 이벤트 없이 죽는다(스크립트 모드에서 이미 그렇던 것과 같은 원인). Rust는
   스크립트 모드처럼 거절 줄을 stderr(DAP는 `stderr` 이벤트)에 쓰고 계속한다. 세션 결과를 읽을 수 없으면(`FILE_LINES`
   파일이 지워짐) Java처럼 그 실행의 런타임 에러 줄이다.
4. **테스트의 기대값.** 값을 표시형으로 기대하던 REPL·디버거·DAP 테스트(약 40개)를 고쳤다. 기대 줄은 Rust 출력으로
   바꾼 뒤 모두 0.58.0 jar에 대고 다시 돌려 같음을 확인했다. DAP 테스트(`tests/dap.rs`, `tests/dap_vscode.rs`)도
   이제 jar에 대고 돌린다(게이트 `cli-vs-jar`).
5. **버전 0.8.0 (2026-12-17).** (n)과 이 절을 담은 커밋(`f2c6f3b`)을 사용자 요청("릴리즈해줘")으로 0.8.0으로
   릴리스했다. 스펙의 마이너 판이 올랐고, 여섯 빌트인의 마지막 인자가 이제 읽히며(전에는 무시), 잘못된 UTF-8의 에러
   문구, REPL·DAP의 값 표시, `--dap` 뒤 옵션의 처리가 바뀌므로 마이너 판이다. `JAVA_BASELINE`은 0.58.0,
   `SPEC_VERSION`은 0.43.0이다. `dist/`는 모두 다시 빌드했다. macOS에서 `build-linux.sh`가 이미 있는
   `dist/propertee2-macos-arm64` 위에 `cp`로 덮어쓰자(같은 inode) 새 바이너리가 실행하자마자 SIGKILL(137)로 죽었다 —
   서명은 유효했고 같은 바이트의 새 파일은 정상이었으므로 커널이 그 파일에 붙여 둔 옛 코드 서명 정보 때문이다. 같은
   바이트의 새 파일로 바꿔 두었다(해시 그대로). 릴리스 뒤 사용자 요청("build-linux.sh도 rm -f 하도록 고쳐줘")으로
   스크립트가 `cp` 전에 `rm -f`로 지우게 고쳤고(`build-scripts.mjs`가 하드 링크로 새 파일인지 검사한다), 실제 macOS
   재빌드에서 새 inode의 바이너리가 바로 실행됨을 확인했다(바이트는 같아 `dist/`는 그대로).

## (p) 스펙 v0.44.0: 인코딩 목록을 닫음 (2026-12-18)

사용자 요청("인코딩 별칭 제한등 변경이 있으니 확인해서 반영")으로 옮겼다. 기준은 세 저장소의 **커밋 전 작업 사본**
(2026-12-18 00:28에 뜬 스냅숏): ProperTee(`7aca297` 위, `LANGUAGE.md` v0.44.0), propertee2-java(`8c31a6f` 위,
CHANGELOG `Unreleased` — 0.59.0 예정; jar는 그 사본을 복사해 `./gradlew --offline :propertee-cli:fatJar`로 빌드했고
버전 표기는 아직 0.58.0), propertee-js(`e32d3c8` 위, 플레이그라운드 설명과 대소문자 비교만). (n) 1에서 내린 결정 —
"여섯 개만, 대신 JDK와 바이트까지 같게" — 이 스펙이 되었다(design-notes에 "Rust로 옮기다 사용자가 제기"로 적혀 있다).

1. **이름은 열한 개.** 인코딩 여섯은 그대로이고, 이름표를 JDK 별칭 52개와 `CP949`에서 스펙의 열한 개(`UTF-8`/`UTF8`,
   `US-ASCII`/`ASCII`, `ISO-8859-1`/`LATIN1`, `windows-1252`/`CP1252`, `EUC-KR`, `CP949`/`MS949`)로 줄였다. 대소문자는
   전처럼 ASCII의 것(`eq_ignore_ascii_case`)이라 Java의 새 `asciiUpperCase`와 같다. 그 밖의 이름은 모르는 이름과 같은
   `unsupported encoding`이다. R-HOST-14가 없어졌다(Java도 같은 여섯·열한 개만 받는다).
2. **깨지는 변화.** 0.8.0에서 `l1`, `ISO8859-1`, `euckr`, `ksc5601`, `x-windows-949` 같은 JDK 별칭을 쓰던 스크립트는 이제
   error Result를 받는다(스펙 changelog가 Rust 0.8.0을 이름으로 적었다). 릴리스하면 마이너 판(0.9.0)이 맞다.
3. **`SPEC_VERSION`은 0.44.0, `JAVA_BASELINE`은 0.58.0 그대로.** Java가 아직 이 변경을 릴리스하지 않았으므로 기준 릴리스는
   0.58.0으로 두고, 이 절과 crate 문서 첫 줄에 이름표만 Java 작업 사본을 따랐다고 적었다. Java가 0.59.0으로 릴리스하면
   `JAVA_BASELINE`을 올리고 그 jar로 다시 확인한다. `pt_version`이 스펙 버전을 담으므로 `dist/wasm`은 다시 빌드했다.
4. **플레이그라운드.** 인코딩은 wasm 엔진이 하므로 페이지에는 JS 작업 사본의 `READ_FILE` 설명(영·한)만 옮겼다(JS의
   `encodingOf`가 ASCII 대문자로 바꾼 것은 JS 가상 파일 시스템의 일이다).
5. **버전 0.9.0 (2026-12-18).** 1–4를 담은 커밋(`6667af5`)을 사용자 요청("릴리스해줘")으로 0.9.0으로 릴리스했다.
   받던 이름이 에러가 되므로 마이너 판이다. 릴리스 준비 중에 세 저장소가 커밋되었다 — ProperTee `fe4d11b`,
   propertee2-java Release 0.59.0(`9067cf2`), propertee-js `51597e2`. ProperTee와 JS의 커밋은 00:28 스냅숏과 바이트까지
   같고, Java는 코드·테스트·fixture가 같고 버전 표기(`build.gradle`, CHANGELOG 제목, README·runtime-notes의 버전
   문구)만 다르며 jar는 MANIFEST만 다르다. 그래서 `JAVA_BASELINE`을 0.59.0으로 올리고(3의 "그대로"는 여기서 끝난다;
   crate 문서 첫 줄도 "Release 0.59.0, spec v0.44.0"), `dist/`를 모두 다시 빌드한 뒤 0.59.0 jar(`dist/propertee2.jar`)로
   게이트 22개를 다시 돌렸다. `JAVA_BASELINE`을 담는 것은 wasm의 `pt_version`뿐이라 macOS 바이너리는 바이트가 그대로였고,
   두 Linux 바이너리는 바뀌었다(빈 target 디렉터리에서 다시 빌드해도 같은 바이트다). `build-linux.sh`가 이제 새 파일로
   복사하므로 macOS 바이너리는 다시 빌드한 뒤에도 바로 실행된다.

## (q) 스펙 v0.45.0: 스레드의 진행 상황 `PROGRESS` (2026-12-18)

사용자 요청("PROGRESS 함수 추가했으니 확인해서 반영")으로 옮겼다. 기준은 세 저장소의 **커밋 전 작업 사본**(2026-12-18
12:41에 뜬 스냅숏): ProperTee(`fe4d11b` 위, `LANGUAGE.md` v0.45.0), propertee2-java(`9067cf2` 위, CHANGELOG `Unreleased`
— runtime-notes는 0.60.0이라 적음; jar는 그 사본을 복사해 `./gradlew --offline :propertee-cli:fatJar`로 빌드했고 버전
표기는 아직 0.59.0), propertee-js(`51597e2` 위, 런타임·플레이그라운드). 문법은 바뀌지 않았다.

1. **옮긴 것.** `PROGRESS(value)`(값을 사본으로 앞의 것 대신 보관, `{}`를 돌려줌, 인자 하나가 아니면
   `PROGRESS() requires a value argument`), monitor 스레드 정보의 `progress`(`state` 뒤, 주기 전에는 `{}`), monitor
   본문의 `PROGRESS`는 블록을 실행하는 스레드의 것, `multi` 밖은 메인 스레드의 것. Java의 구조를 그대로 따랐다:
   워커 슬롯의 `progress`(Java `Slot.progress`), 실행 문맥의 `progress_slot`(Java `progressSlot`; monitor는 블록이 시작할
   때 그 블록을 실행하는 문맥에서 읽는다 — Java `progressOwner`), 캡처가 사본을 스레드 정보에 넣음(Java
   `monitorValue`). `INTERPRETER_DISPATCHED_NAMES`가 여덟 개라 등록도 거부된다.
2. **호스트 쪽: 관찰자 API를 더했다.** Java는 모든 `PROGRESS`를 `Interpreter.ThreadObserver.progress(id, value)`(id 0은
   메인 스레드)로 알리고, v1 façade가 그것을 `ThreadContext.progress`와 `onThreadUpdated`로 TeeBox에 넘긴다. 관찰자를
   다는 것은 façade뿐이라(Java `Engine`에도 없다) 처음에는 옮기지 않았는데((i) 5와 같은 판단), 0.10.0 릴리스를 준비하던
   중 사용자가 "flatcode등에서 사용할 수 있으니 추가해줘"라고 해서 옮겼다: `interp::ThreadObserver`와
   `Engine::set_thread_observer`. 메서드는 셋이고 모두 기본으로 아무것도 하지 않는다 — `created(&ThreadInfo)`(id, parent,
   function, key; 블록이 워커를 모두, spawn 순서로, 어느 것도 돌기 전에 알린다), `ended(id, &ThreadEnd)`(Java의
   `completed`·`error`·`stopped`를 하나로: `Done(value)`, `Error(text)`, `Stopped(value)` — 차례 전에 멈춘 워커도 —,
   `Aborted` — 중단과 디버거 quit; 알린 워커마다 한 번), `progress(id, &Value)`(런타임의 사본 그대로, 메인 스레드는 0).
   부르는 자리는 Java와 같다(`run_threads`, 워커의 끝, `end_unstarted`, `do_progress`), 모두 바톤 위에서 잠금을 쥐지 않은
   채로. Java와 다른 점 하나: `ThreadInfo.parent`는 그 블록을 실행하는 스레드(monitor 본문이면 그 블록을 실행하는
   스레드 — `PROGRESS`가 그 스레드의 것인 것과 같다)이고 Java는 늘 0을 준다 — 중첩 블록의 키가 겹쳐도 호스트가 나무로
   그릴 수 있게. 테스트 `tests/interp_thread_observer.rs`(Java `FacadeTest.progressReachesTheHostListener`의 시나리오, 끝나는
   방식 전부와 부모, 중단된 실행, 세션). **남은 것(사람이 정할 것):** flatcode는 외부 런타임(`propertee2`)이 있으면 그것을
   `--dap`으로 돌리는데, 이 API는 코어의 것이라 그 길로는 닿지 않는다 — DAP 이벤트로 내보낼지(Java DAP에는 없음)는
   따로 정한다.
3. **`SPEC_VERSION`은 0.45.0, `JAVA_BASELINE`은 0.59.0 그대로.** (p) 3과 같은 이유다: Java가 릴리스하면(0.60.0 예정)
   `JAVA_BASELINE`을 올리고 그 jar로 다시 확인한다. `pt_version`이 스펙 버전을 담으므로 `dist/wasm`은 다시 빌드했다.
4. **플레이그라운드.** `PROGRESS` 설명의 영문은 JS 작업 사본의 것 그대로이고(예제 출력 `running 2/3`, `running 3/3`,
   `done 3/3`은 jar와 이 CLI로 확인), 한글은 이 저장소에서 옮겼다. 강조 목록도 JS와 같다.
5. **깨지는 정도.** 스레드 정보 객체에 키가 하나 늘어, 그 객체를 통째로 찍거나 비교하거나 키를 도는 monitor는 출력이
   바뀐다(ProperTee design-notes의 "mildly breaking"). 공개 상수 `INTERPRETER_DISPATCHED_NAMES`의 타입도 `[&str; 8]`이 되었다.
   릴리스하면 마이너 판(0.10.0)이 맞다.
6. **검증 (2026-12-18).** Java 작업 사본으로 빌드한 jar에 대고 게이트 22개가 통과했다(테스트 1,645개 debug·release,
   fixture 192/192 네이티브와 wasm32, CLI 스크립트 194개 `SAME`, 시나리오 311개, 말뭉치 126개, 파서 참조). 첫 실행에서는
   스레드 정보 객체를 통째로 찍는 `tests/multi_shell.rs`의 테스트 하나가 옛 모양을 기대해 실패했고, 기대값에
   `"progress": {}`를 넣었다(스펙이 말한 바로 그 경우). `PROGRESS`를 위해 쓴 스크립트 22개(값의 종류, 사본, 에러와
   `onerror`, 멈춘·kill된·`limit`에 기다리던 워커와 `onstop`, monitor 안의 monitor, 모듈, `FILE_LINES`, `SHELL`)가 CLI로
   jar와 같고, fixture 198과 함께 REPL 세 방식 69건, 디버거에서 멈춘 워커가 평가한 `PROGRESS`, `--check`·`--show-result`도
   같다.
7. **버전 0.10.0 (2026-12-18).** 반영 커밋(`7e0e535`)을 사용자 요청("릴리즈해줘")으로 0.10.0으로 릴리스했고,
   준비하던 중 사용자 요청으로 2의 관찰자 API를 같은 릴리스(릴리스 커밋)에 더했다. 스레드 정보에 키가 늘고 공개 상수의
   타입이 바뀌므로 마이너 판이다. 릴리스를 시작할 때 세 저장소는 아직 커밋 전이라 Java보다 앞서 릴리스하려고
   `JAVA_BASELINE`을 0.59.0으로 둔 채 `dist/`를 빌드하고 게이트를 돌렸는데, 그 사이 세 저장소가 커밋되었다 — ProperTee
   `8eae220`, propertee2-java Release 0.60.0(`4b424af`), propertee-js `0f5649b`. ProperTee와 JS의 커밋은 12:41 스냅숏과
   바이트까지 같고, Java는 코드·테스트·fixture가 같고 버전 표기(`build.gradle`, CHANGELOG 제목, README·runtime-notes의 버전
   문구)만 다르며 jar는 MANIFEST만 다르다(클래스 전부 같음). 그래서 0.9.0 때처럼 `JAVA_BASELINE`을 0.60.0으로 올리고
   (3의 "그대로"는 여기서 끝난다; crate 문서 첫 줄도 "Release 0.60.0, spec v0.45.0"), 문서의 "작업 사본" 표현을 커밋
   해시로 바꾸고, `dist/`를 다시 빌드한 뒤 0.60.0 jar(`dist/propertee2.jar`)로 게이트 22개를 다시 돌렸다. `dist/`: wasm
   `b8b22d71…`(1,974,972 B, gzip 688,503), macOS `1ea16fa6…`(4,089,408 B — `JAVA_BASELINE`만 바뀐 재빌드에서 바이트 그대로),
   musl x86_64 `3057144c…`(4,897,520 B), aarch64 `37795aaf…`(4,531,312 B).
8. **DAP 진행 이벤트 (2026-12-18, 0.10.0 뒤).** 사용자 요청("DAP 이벤트도 추가해줘")으로, flatcode처럼 외부 런타임을
   `propertee2 --dap`으로 돌리는 호스트도 진행 상황을 받게 했다(R-DAP-6). 정한 것: DAP 표준 진행 이벤트
   (`progressStart`·`progressUpdate`·`progressEnd`)를 쓰고, 클라이언트가 `initialize`에 `supportsProgressReporting: true`를
   줄 때만 보낸다 — 프로토콜이 정한 협상이라 그 값을 주지 않는 클라이언트는 jar와 같은 흐름을 받고, VS Code는 그
   값을 주므로 디버깅 중 진행 알림을 보여 준다. 사용법 텍스트는 Java와 같게 두었다(CLI 테스트가 jar의 것과 비교한다).
   스레드마다 진행 하나(`thread-<DAP 스레드 id>`), 제목은 결과 컬렉션의 키(함수 이름은 겹치기 쉽다), 메인 스레드는
   `main`. 메시지는 `PRINT`의 글(문자열은 따옴표 없이 — DAP의 값 표시인 JSON은 진행 문구로 읽기 어렵다). 같은 메시지는
   다시 보내지 않고, 시간으로 솎지는 않는다(마지막 값이 늦게 갈 수 있어서) — 큰 루프에서 매번 다른 값을 주면 그만큼
   이벤트가 나간다. 끝: 워커는 관찰자의 `ended`에서, 메인 스레드와 아직 열린 것은 스크립트가 끝날 때 `exited` 앞에서.
   flatcode가 받으려면 `initialize`에 `supportsProgressReporting: true`를 넣고 세 이벤트를 처리해야 한다(지금은 넣지
   않는다).
9. **관찰자의 값은 관찰자만의 사본 (2026-12-18, 0.10.0 뒤).** 8을 만들며 DAP 쪽이 진행 값을 `PRINT`의 글로 바꾸다 보니,
   0.10.0처럼 런타임이 보관한 사본(monitor의 스레드 정보가 거기서 복사된다)을 관찰자에게 그대로 주면 그 안의
   `FILE_LINES` 배열을 읽는 순간 그 사본이 읽힌 상태가 된다는 것을 알았다 — 이 런타임의 `FILE_LINES` 배열은 같은 배열을
   가리키는 모든 별칭에 읽힌 것이 보인다. 그러면 파일이 그 사이 다시 쓰였을 때 jar의 monitor는 에러를 내는데 Rust는
   관찰자가 읽어 둔 줄을 찍는다. `ended`의 `Done`·`Stopped` 값(엔트리 값 자체)도 같다. 그래서 둘 다 관찰자에게 깊은
   사본을 준다(관찰자가 있을 때만 드는 비용; 자기 자신을 담은 값은 복사할 수 없어 그대로). Java는 런타임의 것을 주고
   "바꾸지 말 것"이라고만 한다(R-API-7). 테스트 `an_observer_reading_a_file_lines_progress_changes_nothing_the_script_sees`는
   두 경우를 jar의 출력과 비교하고, 사본 없이 되돌리면 둘 다 실패함을 확인했다.
10. **버전 0.10.1 (2026-12-18).** 8과 9를 담은 커밋(`76c0a60`)을 사용자 요청("진행해줘" — 커밋하고 0.10.1로 낼지 물은
    것에 대한 답)으로 패치 판 0.10.1로 릴리스했다. 언어는 바뀌지 않았고, DAP 클라이언트는 진행 보고를 청할 때만 새 이벤트를
    받으므로 패치 판이다. `SPEC_VERSION` 0.45.0·`JAVA_BASELINE` 0.60.0 그대로. `dist/`는 모두 다시 빌드했다: wasm
    `1702f398…`(1,975,880 B, gzip 689,081), macOS `ef73eb9f…`(4,107,264 B), musl x86_64 `f7c006cc…`(4,922,720 B), aarch64
    `39ee2b26…`(4,552,176 B).

## (r) `propertee2 --lsp`: 편집기용 언어 서버 (2026-12-18)

사용자 요청("--lsp 를 구현하려고 함. Semantic Tokens / 자동완성 및 함수 파라미터 / 실시간 문법 검사 를 구현해서
flatcode에서 사용할 수 있도록")으로 더했다. 범위는 사용자가 골랐다: 이 저장소의 서버만 만들고 flatcode는 고치지 않으며
(스크립트 클라이언트로 확인하고, 붙이는 법은 README에 적는다), Java에는 없는 이 빌드만의 옵션이다(R-CLI-11). 정한 것:

1. **틀.** `propertee2 --lsp`가 stdin/stdout으로 JSON-RPC를 받는다. 메시지 틀은 DAP와 같은 `Content-Length` 틀이라
   `dap_wire`의 읽기·쓰기를 그대로 쓴다. 요청은 받는 즉시 순서대로 답하므로 `$/cancelRequest`는 무시한다. 초기화 전의
   요청은 -32002, 모르는 메서드는 -32601, `shutdown` 뒤의 요청과 두 번째 `initialize`는 -32600. `exit`의 종료 코드는
   LSP 규칙대로 `shutdown` 뒤면 0, 아니면 1이고, 입력이 끝나도 같다.
2. **옵션.** `--module-root`만 받는다(문서의 import를 찾는 곳 — 실행에서와 같은 뜻). 다른 옵션이나 스크립트와 함께면
   사용법 에러다 — `--dap`처럼 쓰지 않는 옵션을 조용히 넘기면 잘못 쓴 줄 모르기 때문이다. `-h`·`-v`는 여느 때처럼 바로
   동작한다.
3. **문서 구조는 토큰에서 읽는다.** 시맨틱 토큰·자동완성·파라미터 안내는 파싱 결과가 아니라 코어의 새
   `parser::pieces`(렉서가 읽는 그대로의 조각, 공백·주석·읽지 못하는 글까지)에서 읽은 구조로 한다: `if`와 `do`가 블록을
   열고 `end`가 닫는다는 문법의 성질만으로 함수의 머리·본문, import, 식별자의 역할(함수 정의·호출, 파라미터, 전역·지역
   변수, 속성, 모듈)을 안다. 입력하는 동안 문서는 대개 파싱되지 않으므로, 파싱 결과에 기대면 글자 하나에 색이 바뀌고
   완성 후보가 사라진다. AST로 분류하는 첫 시안은 그래서 버렸다. 머리가 깨진 함수(파라미터 자리의 키워드, 닫히지 않은
   괄호)도 본문을 연다.
4. **진단은 둘.** 에러는 실행이 거부될 이유 하나 — `--check`와 같은 `Engine::check`(구문, 로드 시점 규칙, import)라
   실행과 판정이 같다. 구문 에러의 메시지는 `syntax error at L:C - ` 뒤의 것(위치는 범위가 말한다, 플레이그라운드와
   같다). import의 에러는 그 `import` 문 전체에, 모듈 안의 에러는 그 모듈을 가져오는 `import`에 붙고 메시지가 모듈의
   위치를 말한다. 경고는 없는 대문자 함수의 호출마다 — 플레이그라운드의 `pt_validate`가 하던 검사를 코어의
   `parser::lint`로 옮겨 둘이 같은 규칙과 같은 제안을 쓴다(wasm의 출력은 그대로다). 실행해야만 드러나는 다른 에러는
   보지 않는다((l) 1과 같은 이유).
5. **내장 함수 설명은 플레이그라운드의 것.** 함수 패널(`web/playground/index.html`의 `BUILT_IN`·`FN_DOCS_KO`)이 이미 영어와
   한국어로 시그니처·설명·반환값·실패를 갖고 있어, `tools/builtin-docs.mjs`가 그것을 코어의 `builtin::docs`
   (`docs_data.rs`)로 만든다. 손으로 고치지 않으며, `playground-page.mjs`가 패널과 같은지, 코어 테스트가 호스트 없이
   부를 수 있는 이름마다 하나씩 있는지 본다. 한국어는 클라이언트의 `locale`(또는 `initializationOptions.locale`)이
   `ko`로 시작할 때.
6. **동기화와 위치.** 문서는 통째로 받는다(`change` 1). 그래도 부분 변경을 보내는 클라이언트를 위해 범위 변경도
   적용한다. 위치는 LSP 기본인 UTF-16이고, `\r\n`·`\r`·`\n` 모두 줄을 끊는다. 런타임의 위치(줄은 `\n`만, 열은 문자
   수)와는 바이트 위치를 거쳐 바꾼다.
7. **flatcode.** 고치지 않았다. 지금 flatcode의 LSP 클라이언트는 Python·Bash에만 쓰이고(진단과 자동완성, 받은 후보를
   자기 쪽에서 접두어로 거른다), ProperTee는 번들한 코어(0.5.1)로 자체 렉서·색·완성·파라미터 표를 쓴다. 이 서버를 쓰려면
   클라이언트가 `.tee`에 `propertee2 --lsp`를 띄우고, 시맨틱 토큰과 파라미터 안내를 요청하도록 고쳐야 한다(README의
   Editors).
8. **버전 0.11.0 (2026-12-18).** 기능 커밋(`dcd820e`)을 사용자 요청("릴리즈해줘")으로 0.11.0으로 릴리스했다. CLI에
   옵션이, 코어에 공개 API(`parser::pieces`, `builtin::docs`, `parser::lint`)가 늘었으니 `--check`를 낸 0.6.0처럼 마이너
   판이고, 스크립트는 그대로 돈다. `SPEC_VERSION` 0.45.0·`JAVA_BASELINE` 0.60.0 그대로. 코드는 버전 번호 말고 게이트
   22개가 통과한 것과 같아, 게이트를 다시 다 돌리지 않고 버전이 닿는 검사만 했다: 버전 출력·LSP·`--check`가 든 CLI
   테스트, wasm 하네스 전부(fixture 384/384), 고지문, `dist/`의 macOS 바이너리로 jar 차등 실행(194개 `SAME`)과 언어 서버
   스트레스·`--check` 대조(871개 같음). `dist/`는 모두 다시 빌드했다: wasm `ba6fce1a…`(1,976,499 B, gzip 689,866), macOS
   `cf51c575…`(4,345,872 B), musl x86_64 `417d618d…`(5,214,568 B), aarch64 `96fd6e4d…`(4,822,584 B) — 네이티브 바이너리는
   언어 서버와 내장 함수 설명으로 230–290 KB씩 커졌고, wasm은 그것을 쓰지 않아 그대로다.

## (s) `--lsp`: hover, 정의로 이동, 코드 포맷팅 (2026-12-18)

사용자 요청("lsp에 정의이동, hover 도움말, 코드 포맷팅 기능을 추가해줘")으로 더했다. 그 사이 flatcode 1.19.0이 이 서버를
쓰게 됐다((r) 7은 그 전의 기록이다): `.tee`에 런타임의 `--lsp`를 띄우고, 정의로 이동(Alt+G)·hover(Alt+H, 마우스)·
Format(F4)은 서버가 `definitionProvider`·`hoverProvider`·`documentFormattingProvider`를 알리면 서버에 묻고, 아니면
(0.11.0) 자기 구현(`language/symbols.rs`, `language/format.rs`)을 쓴다. 서버가 `null`이나 에러로 답해도 자기 구현으로
간다. 그래서 목표는 flatcode가 혼자 하던 것과 같게, 서버가 더 아는 곳에서는 더 낫게였다. 정한 것:

1. **포맷팅은 flatcode의 Format 그대로.** 알고리즘을 `lsp/format.rs`로 옮겼다. 줄은 그대로 두고 공백만 다시 쓰며, 블록과
   괄호의 프레임으로 들여쓰고, 이어지는 줄은 한 단계 더 들인다. 토큰 사이 공백 규칙, 코드 뒤 주석의 열 맞춤, 빈 줄은 하나까지,
   `;` 보존도 같다. 사용자가 받아들인 배치이고, flatcode가 서버의 결과를 받아도 자기 결과와 같은 글이 된다. flatcode의
   `format.rs`·`lexer.rs`를 고치지 않고 그대로 컴파일한 것과 대조했다. 워크스페이스의 `.tee` 871개와 그 변형(들여쓰기를
   뺀 것, `\r\n`·`\r`, 공백을 흩뜨린 것, 무작위로 자른 것) 8,710개씩을 시드 셋으로 돌린 26,130건에서, 서버의 편집을 적용한
   글이 flatcode의 결과와 모두 같았다. 691건은 둘 다 같은 곳에서 거부했고, 결과를 다시 포맷하면 편집이 없었다.
2. **편집은 공백에서만, 작게.** 토큰 사이 공백마다 달라진 부분만 고친다(앞뒤로 같은 글자는 남긴다). 문서를 통째로 바꾸면
   커서와 표식이 흔들리기 때문이다. 편집은 `\r\n`의 두 글자 사이에서 시작하거나 끝나지 않는다: LSP 위치로 나타낼 수 없고,
   flatcode도 그런 위치를 거부한다. 옵션은 `tabSize`(1–32, 아니면 4), `insertSpaces`(false면 단계마다 탭),
   `insertFinalNewline`을 따른다.
3. **포맷하지 않는 문서는 `null`.** 렉서가 멈추는 문서, 곧 열린 채 끝난 문자열·블록 주석이나 어떤 토큰도 시작하지 않는
   문자가 있는 문서다. 에러 응답 대신 `null`을 주는 것은, 저장할 때마다 포맷하는 편집기가 에러 창을 띄우지 않게 하려는
   것이다(무엇이 문제인지는 진단이 이미 보여 준다). flatcode는 `null`을 받으면 자기 Format으로 가서 위치가 든 메시지를
   보인다. 파싱은 안 되지만 렉싱은 되는 문서는 flatcode처럼 포맷한다. 공백만 바꾸므로 해가 없다.
4. **변수의 정의는 런타임의 스코프로.** 스코프가 무엇을 보는지 Rust와 jar 0.60.0으로 확인했다(둘이 같다).
   - 함수는 평범한 이름으로 전역을 보지 않는다. 스스로 바인딩하지 않은 이름은 호출한 쪽의 지역 변수에서 읽는다(동적
     스코프: `g`가 자기를 부른 `f`의 `y`를 읽는다).
   - `multi` 설정은 둘러싼 함수의 지역 변수를 읽는다. 최상위의 설정은 평범한 이름으로 전역을 읽지 못한다.
   - monitor 본문은 설정의 것도 함수의 것도 보지 못하고, 결과 변수만 본다.

   그래서 정의는 이 스코프에서 그 이름의 첫 바인딩이다:
   - `::`와 최상위 코드는 전역, 함수는 자기 파라미터·지역 변수.
   - 설정은 자기 것, 그다음 둘러싼 설정·함수의 것. monitor는 결과 변수와 자기 것.
   - 바인딩은 대입, 루프 변수, `multi` 결과, `onerror`·`onstop`·`otherwise`의 이름, 파라미터다.

   바인딩이 사용보다 뒤에 있어도 찾는다. 루프 안에서 나중에 대입하는 이름, `onerror` 핸들러가 읽는 아래쪽의 전역이 그렇다.
   함수 안에서 바인딩이 없는 이름은 실행 때 호출한 쪽에서 오므로 정의가 없다고 답한다. 스코프는 outline이 토큰에서 읽으므로,
   문서가 파싱되지 않는 동안에도 같다.
5. **flatcode의 것과 대조했다.** flatcode의 `symbols.rs`를 그대로 컴파일하고(쓰는 `Syntax` 메서드는 flatcode에서 줄째
   옮겼다) 871개 파일의 식별자 29,785개마다 비교했다.
   - 정의: 둘 다 같은 파일을 가리킨 곳은 모두 같았다(같은 곳 15,368, 둘 다 없음 14,345).
   - 다른 72곳은 모두 서버가 더 아는 곳이다. 57곳은 모듈 함수와 import 문의 이름으로, 서버는 모듈 파일로 간다(flatcode는
     import 안의 별칭에서 별칭 자신을 주고, 모듈 함수의 정의는 클라이언트 쪽에서 따로 찾는다). 15곳은 flatcode가 못 찾는
     바인딩이다: `onerror` 핸들러가 읽는 아래쪽 전역, 함수 안 설정에서 그 함수의 파라미터, 예약된 이름의 정의 위.
   - hover의 첫 줄은 변수의 종류(“Variable” → “Global variable”·“Local variable”) 말고는 같았다. 다른 4곳은 예약된 이름의
     정의(`function LEN(x)`) 위로, flatcode는 내장 함수 설명을, 서버는 그 정의를 보인다.
6. **hover의 모양.**
   - 평문은 한 줄에 하나씩, 빈 줄 없이 쓴다. flatcode의 팝업은 여덟 줄이라 빈 줄이 자리를 먹는다.
   - 클라이언트가 `hover.contentFormat`에 `markdown`을 먼저 적으면(VS Code) Markdown으로 준다: 시그니처는 `propertee`
     코드 블록에 넣고, 글은 문단마다 이스케이프한다. flatcode는 `plaintext`를 먼저 적는다.
   - 내장 함수는 아래 11의 짧은 설명이다(처음에는 패널의 설명·반환값·실패를 보였다).
   - 함수에는 정의 바로 위의 주석(`//` 줄들이나 `/* */`, 빈 줄 없이 붙은 것)을 더한다.
   - 변수는 전역·지역·파라미터 중 무엇인지와, 첫 바인딩이 있는 줄을 보인다.
7. **정의의 모양.** `Location`의 배열로 준다. `definition.linkSupport`가 있는 클라이언트에는 `LocationLink`를 준다:
   원래 이름의 범위, 정의 전체(함수는 `function`부터 `end`까지), 정의의 이름. 함수의 정의가 여럿이면(뒤의 정의가 앞의
   것을 바꾼다) 모두 준다. import의 이름에서는 모듈 파일의 처음으로 간다.
8. **편집기에 열린 모듈은 편집기의 글로.** 모듈 함수의 정의 위치는 편집기가 보여 주는 글에서 맞아야 한다. 그래서 모듈이
   편집기에 열려 있으면(실제 경로가 같으면) 그 문서의 글과 URI를 쓴다. 자동완성과 함수 파라미터 안내도 같게 바꿨다
   (0.11.0은 파일을 읽었다). 진단은 실행처럼 파일을 읽고, 저장하면 다시 낸다.
9. **locale이 없으면 환경의 것.** flatcode는 `initialize`에 locale을 보내지 않고, 자기 hover는 `LC_ALL`·`LC_MESSAGES`·
   `LANG`으로 한국어를 고른다. 서버도 클라이언트가 locale을 주지 않으면 이 순서로 환경을 본다. 클라이언트가 locale을
   주면 그것이 먼저다. 테스트는 서버를 이 변수들 없이 띄운다.
10. **flatcode로 확인했다.** 배포된 flatcode 1.19.0(고치지 않음)에 새 서버를 `--runtime`으로 주었다.
    - flatcode의 `tests/propertee_lsp.py`가 통과한다.
    - 서버만 주는 것(함수의 문서 주석, “Global variable x”)이 화면에 나오고, Alt+G와 F4가 서버의 답대로 되는 것을 PTY로
      봤다.
11. **내장 함수의 hover는 짧은 설명으로 (2026-12-19).** 사용자 요청("hover 도움말은 사용자가 해당 함수의 역할은 안다는
    가정을 하고 파라메터, 리턴값, 실패 조건, 간단한 샘플로 최대한 단순하고 명확하게 구성하면 좋겠음")으로 바꿨다.
    - **내용.** 시그니처, 파라미터마다 한 줄(이름은 열을 맞춤), 반환, 실패, 예. 하는 일(패널의 설명)은 뺐다. 실패는
      그대로 쓰면 런타임 에러이고, Result로 알리는 함수는 `.ok=false`로 시작한다. 예는 둘 중 하나다:
      `CALL → VALUE`(그 호출이 주는 값)나 `CODE  // 메모`(시간, 난수, 파일, 셸, HTTP, 출력처럼 값이 정해지지 않는 것).
    - **새로 쓴 글.** 패널의 반환값·실패 글은 hover에 너무 길었다(실패 88개 중 58개가 60자를 넘고, 파일·HTTP의 반환값은
      150자를 넘음). 파라미터별 설명은 아예 없었다. 그래서 88개 함수의 짧은 설명을 영어와 한국어로 새로 썼다. 글은 패널의
      설명과 런타임에서 가져왔고, 애매한 것은 런타임으로 확인했다(네 반올림 함수가 음수 `digits`를 받는 것, `SHELL`의 출력
      끝 줄바꿈이 빠지는 것 등).
    - **자리.** 플레이그라운드 페이지의 패널 표 옆 `FN_BRIEF`·`FN_BRIEF_KO`에 둔다. 내장 함수의 설명이 한 곳에 모이고,
      `tools/builtin-docs.mjs`가 패널과 함께 코어의 `builtin::docs::Brief`(`BuiltinDoc::brief`, `brief_ko`)로 만든다.
      도구는 짧은 설명마다 시그니처의 파라미터를 모두, 그것만 적었는지 보고, 아니면 멈춘다. 페이지는 아직 이 표를
      보여 주지 않는다. 한국어 표에는 메모가 말로 된 예만 따로 적고, 나머지는 영어의 예를 쓴다.
    - **크기.** flatcode의 팝업은 68칸 여덟 줄이다. 88개 함수를 두 언어로(176개) 줄바꿈까지 쳐서 세어 모두 여덟 줄 안에
      들게 했다(가장 긴 것이 여덟 줄; `READ_LINES`의 실패는 그래서 `start/count < 1`로 줄였다).
    - **검사.** `CALL → VALUE`인 예 57개(두 언어로 114번)는 코어 테스트(`every_example_gives_what_it_says`)가 엔진으로
      `(CALL) == (VALUE)`를 돌려 본다. 메모가 값을 말하는 예(`PRINT`, `PRINTF`, `SHELL`의 출력, `DATE`·`TIME`의 꼴)는
      바이너리로 돌려 확인했다.
    - **고친 글.** 확인하다 패널의 설명 셋이 런타임과 다른 것을 찾아 고쳤다. `FILE_EXISTS`(영어·한국어)는 문자열이 아닌
      경로에 `.ok=false` Result를 준다고 했지만, 실제로는 jar에서도 런타임 에러다. `LEN`(한국어)은 다른 타입에 0을
      돌려준다고 했지만 실제로는 런타임 에러다(스펙 v0.7.0, 영어는 맞았다). 자동완성의 설명과 플레이그라운드 패널도
      이 글을 쓴다.
    - **그대로 둔 것.** 자동완성의 설명(어떤 함수를 쓸지 고를 때 읽는다)과 함수 파라미터 안내는 패널의 설명을 그대로
      쓴다. 사용자 함수의 hover는 시그니처와 문서 주석 그대로다(반환·실패를 알 길이 없다).
12. **버전 0.11.1 (2026-12-19).** 기능 커밋(`8b7b42e`)을 사용자 요청("릴리즈해줘")으로 패치 판 0.11.1로 릴리스했다.
    - **패치 판인 까닭.** 언어는 그대로이고, 코어의 공개 API는 늘기만 했다(`Brief`와 `BuiltinDoc`의 `brief`·`brief_ko`;
      두 구조체 모두 `#[non_exhaustive]`라 바깥 코드가 깨지지 않는다). 서버의 새 답은 클라이언트가 물을 때만 간다. 0.10.1과
      같은 판단이다. 그리고 flatcode는 이 저장소의 두 크레이트를 경로와 `version = "0.11.0"`으로 쓰므로, 패치 판이면
      flatcode를 고치지 않아도 그대로 빌드된다(마이너 판이면 그 요구가 맞지 않아 빌드가 멈춘다).
    - **검사.** 코드는 버전 번호 말고 게이트 22개가 통과한 것과 같아, 버전이 닿는 검사만 했다: 버전 출력·LSP의
      `serverInfo`·`--check`가 든 CLI 테스트 전부와 HTTP User-Agent 테스트, wasm 하네스 전부(fixture 384/384), 고지문,
      `dist/`의 macOS 바이너리로 jar 차등 실행(194개 `SAME`)과 언어 서버 스트레스·`--check` 대조(871개 같음).
    - **`dist/`.** 모두 다시 빌드했다: wasm `c7d4e68b…`(1,976,499 B, gzip 689,869 — 0.11.0과 버전 문자열만 다르다), macOS
      `2686c990…`(4,495,136 B), musl x86_64 `431ac13c…`(5,423,744 B), aarch64 `ddfc583f…`(5,010,720 B). 네이티브
      바이너리는 hover·정의로 이동·포맷팅과 짧은 설명으로 0.11.0보다 150–210 KB씩 커졌다.
    - `SPEC_VERSION` 0.45.0·`JAVA_BASELINE` 0.60.0 그대로.

## (t) 스펙 v0.46.0: `LIST_DIR` 나열 옵션 (propertee2-java 0.61.0, 2026-12-22)

사용자 요청("LIST_DIR, LIST_DIR_NAMES에 option 추가했으니 확인해서 반영")으로 옮겼다. 기준은 커밋된 두 저장소다:
ProperTee `106b3ee`(v0.46.0)와 propertee2-java Release 0.61.0(`740ae18`, `dist/propertee2.jar`). 둘 다 이 시점에는 로컬
커밋이고 아직 푸시되지 않았다. propertee-js의 새 커밋(`8212bc6`)은 이 변경과 상관없는 스레드 수정이고, 그 동작은 이
런타임이 이미 하던 것이다. 문법은 바뀌지 않았다.

1. **동작이 바뀐다: 숨김 항목이 빠진다.** 스펙이 정한 호환되지 않는 변경이다. 이름이 점으로 시작하는 항목은 어느 파일
   시스템에서든 `{"hidden": true}`일 때만 나열되고, 패턴이 되살리지 않는다. 옵션이 없으면 실패하지 않고 그냥 없으므로,
   `.env*`처럼 점으로 시작하는 이름을 찾던 스크립트를 살펴봐야 한다. CHANGELOG와 README의 맨 앞에 적었다.
2. **거르는 자리는 내장 함수다.** Java처럼 provider가 목록을 준 뒤에 이름과 `kind`로 거른다. `PlatformProvider`의 계약은
   그대로(숨김 항목까지 모두 나열)라, 호스트를 고칠 것이 없고 `list_dir`만 구현한 provider도 옵션을 따른다. 디렉터리를 읽는
   일도 그대로라 `{"type": "dir"}`이 더 빠르지는 않다. provider에게 옵션을 넘기는 새 메서드는 만들지 않았다(Java에 없다).
3. **Java 정규식의 구석까지 맞췄다.** 종류 앞뒤의 공백은 Java가 `replaceAll("^ +| +$", "")`로 빼는데, `$`가 글 끝의
   줄바꿈 앞에도 맞아 `"file \n"`의 공백도 빠진다. `trim_matches(' ')`로는 메시지의 글이 달라져 따로 옮겼다
   (`without_spaces_around`).
4. **남는 차이는 이미 있던 것뿐이다.** 메시지에 들어간 짝 없는 surrogate는 `?`가 된다(R-VAL-5, 찍히는 출력은 같다).
5. **설명은 이 저장소에서 썼다.** 지금까지 플레이그라운드의 영문 설명은 propertee-js의 것을 가져왔지만, 그쪽 페이지는
   v0.45.0에 멈춰 있고 이 저장소의 플레이그라운드가 그 자리를 잇는다. 그래서 두 함수의 설명(영·한), 짧은 설명(hover·파라미터
   안내), 샘플 17을 여기서 썼다. 짧은 설명은 옵션이 늘어도 flatcode 팝업의 68칸 여덟 줄 안에 든다.
6. **고친 글.** 쓰다가 두 함수의 설명이 "문자열이 아닌 path는 `.ok=false`"라고 하는 것을 보고, 인자를 받는 내장 함수 79개의 인자마다
   다른 타입을 넣어 jar에 물었다. 파일 함수 아홉(`FILE_INFO`, `WRITE_FILE`, `WRITE_JSON_FILE`, `WRITE_LINES`, `APPEND_FILE`, `MKDIR`,
   `DELETE_FILE`, 그리고 두 목록 함수)과 `SHELL_CTX`, `JSON_PARSE`의 설명이 같은 잘못을 담고 있었고, 모두 런타임 에러가 맞다.
   영어와 한국어, 패널과 짧은 설명을 모두 고쳤다. 0.11.1에서 `FILE_EXISTS`와 `LEN`만 고친 것의 나머지다.
7. **버전 0.12.0 (2026-12-22).** 기능 커밋(`40d5101`)을 사용자 요청("릴리즈해줘")으로 마이너 판 0.12.0으로 릴리스했다.
   - **마이너 판인 까닭.** 기존 스크립트의 결과가 바뀐다(숨김 항목). 스펙을 따라 동작이 바뀐 판은 지금까지 모두 마이너였다.
     flatcode(1.22.0)는 이 저장소의 두 크레이트를 경로와 `version = "0.11.1"`로 쓰므로, 그 요구를 `0.12.0`으로 올릴 때까지
     flatcode의 빌드가 멈춘다. flatcode는 고치지 않았고 사용자에게 알렸다.
   - **검사.** 코드는 버전 번호 말고 게이트가 모두 통과한 것과 같아, 버전이 닿는 검사만 했다: CLI 테스트 전부와 HTTP
     User-Agent 테스트, wasm 하네스 전부(fixture 386/386), 고지문, `dist/`의 macOS 바이너리로 jar 차등 실행(195개
     `SAME`)과 언어 서버 스트레스·`--check` 대조(871개 같음).
   - **`dist/`.** 모두 다시 빌드했다: wasm `810df189…`(1,980,631 B, gzip 692,227), macOS `d0cc8170…`(4,496,064 B), musl x86_64
     `0164ee39…`(5,432,696 B), aarch64 `0e59bfc9…`(5,014,976 B).
   - `SPEC_VERSION` 0.46.0, `JAVA_BASELINE` 0.61.0. 따르는 propertee2-java `740ae18`과 ProperTee `106b3ee`는 이 릴리스를 푸시하기
     전에 사용자가 푸시했다.
8. **0.12.0 뒤: fixture 199의 순서와 `thread` 문의 에러 (2026-12-24).** 사용자가 Java의 스레드 관련 에러를 고쳤다고 해서
   propertee2-java `399210f`를 반영했다.
   - **Java에서 바뀐 것은 fixture 하나다.** 199의 마지막 `multi`에 `limit 1`이 들어갔고 `src/main`은 0.61.0 그대로다. 우리도 같은
     이유로 흔들렸다(25회 묶음 36개 가운데 3개 실패, 고친 뒤 0개). `JAVA_BASELINE`은 그대로 둔다.
   - **propertee-js의 수정은 여기 해당하지 않는다.** 같은 날 propertee-js(`9eb75a9`)는 `thread` 문의 호출이 실패할 때 실행
     전체가 멈추던 것 등을 Java처럼 고쳤다. 이 런타임은 이미 Java와 같다(무작위 스크립트 240개, 호스트 함수
     스크립트 여섯). 다만 그것을 지키는 테스트가 없어 `tests/multi_thread_call.rs`를 더했다.
   - **설명.** 같은 시각의 TeeBox 커밋(`baf1f79`)이 우리 (t) 6과 같은 잘못을 고치면서 `READ_JSON_FILE`도 들었다. 우리 것도 "스크립트를
     중단하지 않음"이라고만 해서 고쳤고, 쓰는 함수 셋의 `encoding`도 문자열이 아니면 런타임 에러라고 적었다.
   - **가져오지 않은 것.** propertee2-java에는 인자 개수를 검사하는 작업이 stash로 남아 있다("spec v0.47.0 … set aside, back to
     v0.46.0"). 사용자가 치워 둔 것이라 반영하지 않았다. 지금의 스펙 v0.47.0은 그것이 아니라 모듈의 import다((u)).

## (u) 스펙 v0.47.0: 모듈의 import (propertee2-java 0.62.0, 2026-12-24)

사용자 요청("import된 모듈도 import를 할 수 있도록 수정했으니 확인해서 반영해줘")으로 옮겼다. 처음에는 커밋되지 않은
작업 사본을 보고 옮겼고, 그 사이에 사용자가 릴리스해 푸시했다: ProperTee `23b9f40`(v0.47.0), propertee2-java Release
0.62.0(`aa74fe7`), propertee-js `e08c100`(같은 fixture와 모듈 파일). 릴리스된 소스와 jar의 클래스는 작업 사본의 것과
같다(다른 것은 버전 번호뿐). 문법은 바뀌지 않았다. `SPEC_VERSION` 0.47.0, `JAVA_BASELINE` 0.62.0, 크레이트는 0.12.0에
둔다.

1. **재귀로 읽지 않는다.** Java의 `ModuleLoader`는 모듈 안의 import를 재귀로 읽어, 한 줄로 이어진 모듈 4,000개에서
   `StackOverflowError`로 죽는다. Rust에서 스택이 넘치면 프로세스가 죽고, wasm에서는 트랩이다. 그래서 명시적 스택으로
   읽는다. 읽는 순서, resolver에 묻는 순서, 처음 만나는 에러는 재귀와 같다(R-VAL-13).
2. **alias는 약한 참조다.** 순환 import는 거부되지만, 세션에서는 다시 읽은 모듈을 다른 모듈이 물려받으므로 두 모듈이 서로를
   쓰게 될 수 있다. alias가 인스턴스를 강하게 잡으면 그 고리가 풀리지 않는다. 인스턴스는 run의 전역 저장소가 갖고, 더 쓰는
   곳이 없는 것은 전역과 함께 그때 버린다.
3. **resolver가 받는 요청이 달라진다.** 모듈의 import까지, 같은 요청은 한 번만 온다. 어느 소스가 import하는지는 요청에 없다 —
   스펙이 모듈 id는 run 어디서나 같은 뜻이라고 정했다. `ModuleRequest::of(&Import)`는 도구가 import를 따라갈 때 버전 검사까지
   런타임과 같게 하려고 공개했다. 이 저장소의 디버거와 언어 서버가 쓴다.
4. **`--dap`: 모듈을 거친 모듈의 중단점.** 어댑터는 실행 전에 준 중단점과 도는 동안 바꾼 중단점을 한 집합으로 잇기 위해
   import된 소스들을 미리 안다. 직접 import한 것만 세면 모듈이 import한 모듈에서는 도는 동안 바꾼 중단점이 먹지 않으므로
   닿는 모듈을 모두 센다. jar도 그렇게 동작한다.
5. **`--lsp`는 Java에 없어 정해야 했다.**
   - **에러의 자리.** 모듈이 import한 모듈의 에러에는 이 문서의 위치가 없다. 그리로 이어지는 첫 `import`에 붙이고, 소스와 위치는
     지금처럼 메시지에 둔다.
   - **모듈인 문서의 루트.** 모듈 id는 스크립트의 디렉터리에서 찾으므로, `util/report.tee`를 열면 그 안의 `util.config`를 문서의
     디렉터리에서는 찾지 못한다. 그대로 두면 옳은 모듈마다 "not found"가 뜬다. 그래서 루트를 주지 않았을 때, 이름이
     `import`에 쓸 수 있는 것인 동안 위로 올라가며 import를 더 많이 찾는 가장 가까운 디렉터리를 쓴다. 문서의 디렉터리에서 다
     찾으면 올라가지 않는다. 그 파일을 바로 실행하면 `--module-root`가 필요하므로 `--check`와 판정이 다를 수 있는 유일한
     곳이다.
   - flatcode의 로컬 대체 기능은 여전히 문서의 디렉터리에서만 찾는다. 고치지 않고 사용자에게 알렸다.
6. **플레이그라운드의 샘플은 그대로다.** propertee-js도 페이지를 바꾸지 않았다. 가상 저장소의 resolver는 이미 모든 요청에 답하므로
   모듈 편집 칸에 `import`를 써 넣으면 그대로 된다.
7. **버전 0.13.0 (2026-12-24).** 기능 커밋(`165e1b8`)과 (t) 8의 커밋(`b1c462d`)을 사용자 요청("릴리즈하고 푸시해줘")으로 마이너 판
   0.13.0으로 릴리스했다.
   - **마이너 판인 까닭.** 돌던 스크립트는 모두 그대로 돌지만, 호스트의 resolver가 전에 없던 요청을 받는다. 스펙을 따라 동작이
     바뀐 판은 지금까지 모두 마이너였다. flatcode는 이 저장소의 두 크레이트를 경로와 `version = "0.12.0"`으로 쓰므로, 그 요구를
     `0.13.0`으로 올릴 때까지 flatcode의 빌드가 멈춘다. flatcode는 고치지 않았고 사용자에게 알렸다.
   - **검사.** 코드는 버전 번호 말고 게이트가 모두 통과한 것과 같아, 버전이 닿는 검사만 했다: CLI 테스트 전부, HTTP User-Agent
     테스트와 코어의 doctest, wasm 하네스 전부(fixture 388/388), 고지문, `dist/`의 macOS 바이너리로 jar 차등 실행(200개
     `SAME`)과 언어 서버 스트레스·`--check` 대조(892개, 5의 `shop/invoice.tee` 4개만 다름).
   - **`dist/`.** 모두 다시 빌드했다: wasm `57dc3d45…`(1,998,622 B, gzip 696,144), macOS `cd3dbf9d…`(4,537,552 B), musl x86_64
     `f7e22b18…`(5,477,272 B), aarch64 `f097e5dc…`(5,056,344 B).
   - `SPEC_VERSION` 0.47.0, `JAVA_BASELINE` 0.62.0. 따르는 propertee2-java `aa74fe7`, ProperTee `23b9f40`, propertee-js
     `e08c100`은 이 릴리스 전에 사용자가 푸시했다.

## (v) 스펙 v0.48.0: 루프는 컬렉션의 복사본을 돈다 (propertee2-java 0.63.0, 2026-12-26)

사용자 요청("스펙 0.48.0을 반영해줘")으로 옮겼다. ProperTee `b347aea`(루프)·`aa68980`(문자열 순서), propertee2-java Release
0.63.0(`588c153`)과 fixture `66_sort`에 줄을 더한 `348f7c7`, propertee-js `7b7f1e0`·`e260785`의 묶음이고 모두 푸시돼 있었다.
문법은 바뀌지 않았다. `SPEC_VERSION` 0.48.0, `JAVA_BASELINE` 0.63.0, 크레이트는 0.13.0에 둔다.

1. **루프가 돌 것을 시작할 때 한 번에 복사한다.** 스펙이 그렇게 정했다. (2026-12-27에 바뀌었다: 스크립트에 보이는 것은 그대로
   두고, 변수가 가진 컬렉션은 원소를 필요할 때 하나씩 복사한다 — (w). 아래 비용은 바뀌기 전의 것이다.) 루프만 가진 값(리터럴, 함수의 결과)은 복사하지 않고 그대로 쓴다(`Value::into_copy`).
   - **비용**(release CLI, 3회 가운데 값, 0.13.0 → 이 트리, 괄호는 0.63.0 jar): 정수 100만 개를 5번 도는 루프 0.50 → 0.50 s(1.06),
     객체 10만 개를 10번 0.31 → 0.35 s(0.82)이고 최대 RSS 91 → 138 MB(731), 세 원소짜리 리터럴 루프 30만 번 0.18 → 0.17 s(0.45),
     객체 2,000개의 배열을 세 번째 원소에서 `break`하는 루프 2,000번 0.01 → 0.42 s(0.51). 마지막 것이 스펙이 치르기로 한 값이고
     Java도 같다.
   - **지나간 원소를 붙들지 않는다.** 원소를 복사본에서 꺼내 루프 변수에 넣는다. 본문이 그 변수에 넣은 것(파일의 내용 같은 큰
     값)은 다음 반복에서 놓인다(Java `LoopMemoryTest`).
2. **스레드의 값도 결과에 복사해 넣는다.** 스펙 변경이 아니라 Java 0.63.0의 수정이다: 같은 전역을 돌려준 스레드들이 값 하나를 함께
   가졌고, 스레드가 돌려준 프로퍼티는 결과를 거쳐 고칠 수 있었다. 복사에 실패하는 값(자기 자신을 담은 값)을 돌려준 스레드는 에러로
   끝난다. jar는 `onstop`이 그런 값을 돌려주면 항목을 `running`으로 남기는데, Rust는 에러로 끝낸다(R-VAL-10, R-GEN-1).
3. **읽어 들인 `FILE_LINES` 배열에서는 Java 0.63.0이 스펙과 다르고, jar를 따른다.** 그 배열의 복사는 얕다(`LazyLines.copy()` —
   줄은 문자열이라 더 복사할 것이 없다는 생각이다). 스크립트가 그 배열에 객체를 넣어 두면 루프 변수가 그 객체 자체라서, `v.k = 0`이
   배열까지 바꾼다. 0.62.0까지는 루프 변수가 복사본이라 그러지 않았다. 이 저장소의 기준은 jar이므로 같게 두고
   `fl_loop_loaded_objects_prop`으로 고정했다. 사용자에게 알렸다 — Java가 고치면 이 말뭉치가 다르다고 나오므로 그때 따라간다.
4. **문자열 순서는 이미 맞다.** `SORT`·`SORT_DESC`·`SORT_BY`·`SORT_BY_DESC`·`LIST_DIR*`는 UTF-16 코드 단위로 비교한다((g)1). 바뀐 것은
   플레이그라운드와 `--lsp`의 설명뿐이다.
5. **플레이그라운드의 샘플은 그대로다.** 26개 가운데 루프 중에 컬렉션을 바꾸는 것이 없다. propertee-js의 플레이그라운드는 멈춰 있다.
6. **앞서 틀리게 기록된 말뭉치 하나를 고쳤다.** `mt_args_alias`는 스레드가 돌려준 `_ARGS`를 보려는 스크립트인데 인자 없이 기록되어
   `Array index out of bounds`만 보고 있었다. 인자 파일을 더해 0.63.0 jar로 다시 기록했다.
7. **검증.** 2026-12-26, 0.63.0 jar와 비교: fixture 198/198(네이티브 5회 반복, wasm32 두 시계 1,980 run), CLI로 스크립트 204개 `SAME`,
   CLI·REPL·디버거·`--check`·`--show-result`·DAP 시나리오 313개, 기록 말뭉치 128개, 파서 참조, 테스트 1,741개(doctest 25개는 debug에서, 나머지는 debug·release). 도는 것을
   바꾸는 루프와 전역을 돌려주는 스레드로 된 무작위 프로그램 6,900개(스니펫 약 136,000개)의 출력과 에러가 같다. 같은 비교에서
   0.13.0 엔진은 300개 중 117개가 다르므로, 이 비교는 이번 변경을 볼 수 있다.

## (w) 루프의 복사를 필요할 때 한다 (2026-12-27)

사용자가 물었다: "loop에서 컬렉션의 불변을 유지하면서도 깊은 복사를 하지 않는 방법을 생각해 봐야 할 것 같음. 배열에 마크등을 하는 방법이
있을 것 같은데 멀티 쓰레드에서 레이스 컨디션등 부작용이 걱정됨." 방법과 시제품의 측정값을 답했고, 구현하기로 했다("커밋하고 이어서
구현해줘"). Rust에만 있는 구현 방식이고 스크립트에 보이는 것은 스펙 v0.48.0과 jar 그대로다.

1. **방식**(`interp/loops.rs`). 변수가 가진 컬렉션(`a`, `::a`, `a.b.$k`)을 도는 루프는 시작할 때 아무것도 복사하지 않는다. 원소는
   차례가 올 때 하나씩 복사해 루프 변수에 넣는다. 대입이 아직 오지 않은 원소를, 또는 그 안을 바꾸려 하면 루프가 그 원소를 먼저
   복사해 둔다. 저장된 컨테이너를 제자리에서 바꾸는 것은 대입의 사슬(`interp/exec.rs`의 `assign_prop`·`set_member`)뿐이라 거기서만 살핀다.
2. **배열에 표시하지 않는다.** 어떤 루프가 도는 중인지는 그 논리 스레드의 `ExecContext::loops`가 갖는다. 표시를 배열에 두면 같은
   배열을 도는 두 루프(중첩된 루프, 스냅샷을 함께 읽는 두 스레드)가 서로의 표시를 지우고, `break`·`return`·에러·멈춤으로 나갈 때마다
   지워야 하며, 스레드가 함께 쓰는 상태가 된다. 목록은 스레드마다 따로라 함께 쓰는 상태가 없다. 다른 스레드의 루프를 볼 필요도 없다:
   `multi`의 스레드와 monitor는 전역과 인자의 복사본만 갖고, 전역에 쓸 수 없다.
3. **통째로 복사하는 경우가 남는다.** 이 방식은 "저장된 컨테이너는 한 곳에만 있다"에 기댄다. 그렇지 않을 수 있으면 전처럼 시작할 때
   복사한다. 느릴 뿐 결과는 같다.
   - 변수가 가지지 않은 것: `loop v in SLICE(a, 1)`의 배열은 새것이지만 원소는 `a`의 것이라, `a.1.x = 9`가 그 배열을 거치지 않는다.
   - 읽어 들인 `FILE_LINES` 배열, 그리고 객체나 배열을 넣은 그런 배열이 한 번이라도 복사된 뒤의 모든 루프. 그 복사는 얕아서(Java
     `LazyLines.copy()`) 원소가 두 곳에 있다. 프로세스 전체에서 세는 수 하나(`value::shared_copies`)로 안다.
   - 호스트가 스크립트의 컨테이너를 쥐었을 수 있을 때: `register_builtin`을 쓴 엔진, 그리고 디버거를 붙였거나 `globals()`·echo로 살아
     있는 값을 받았거나 `set_global`로 넣은 뒤의 세션. 그런 값은 외부 함수 안에서나 다른 OS 스레드에서 언제든 바뀔 수 있다.
     플레이그라운드 엔진의 `RANDOM`과 HTTP 함수는 인자를 읽기만 하므로 숨은 메서드(`Engine::set_builtins_leave_arguments`)로 뺐다.
4. **읽는 때도 맞춘다.** 원소가 아직 읽지 않은 `FILE_LINES` 배열이면 시작할 때의 복사본은 나중에 따로 파일을 읽는다. 차례가 오기 전에
   본문이 그 원소를 읽었더라도 그 복사본이어야 하므로(그사이 파일이 바뀌면 답이 다르다), 배열이 읽힌 때와 루프가 시작한 때를
   비교한다(`Value::copy_as_of`).
5. **시제품에서 틀렸던 것.** 3의 `FILE_LINES`와 4는 시제품이 jar와 달랐던 곳이다. 무작위 비교 4,500개가 모두 같았는데도 그랬다 — 그
   프로그램들은 `FILE_LINES` 배열을 변수의 컬렉션 안에 담아 두고 돌지 않았다. 저장소에 옮기며 코드를 따라가다 찾았고, 그런 프로그램만 만드는 생성기 둘을
   더했다. 결함을 하나씩 넣은 변형 다섯(먼저 복사하지 않음, 한 칸 어긋남, 공유를 무시, 읽은 때를 무시, 모든 식에 적용)이 이 비교에 모두 걸린다.
6. **비용**(release CLI, 5회 가운데 값, jar는 1회, load average 약 6–8; 0.13.0 / 바꾸기 전 / 이 트리 / 0.63.0 jar):
   - 객체 2,000개의 배열을 세 번째 원소에서 `break`하는 루프 2,000번: 0.02 / 0.54 / 0.01 미만 / 0.64 s
   - 객체 10만 개를 10번: 0.44 / 0.47 / 0.41 / 1.22 s, 최대 RSS 97 / 145 / 93 / 743 MB
   - 같은 객체 10만 개를 5번 돌며 매번 다음 원소를 고침(가장 나쁜 경우): 0.48 / 0.56 / 0.53 / 1.70 s, 96 / 145 / 95 / 582 MB
   - 세 원소짜리 리터럴 루프 30만 번: 0.27 / 0.26 / 0.27 / 0.69 s
   - 정수 100만 개를 5번: 0.70 / 0.75 / 0.79 / 1.57 s, 52 / 52 / 28 / 782 MB. 원소를 하나씩 꺼내는 만큼 조금 느리고, 목록을 따로 갖지
     않는 만큼 덜 쓴다.
7. **원소의 복사까지 없애지는 않는다.** 루프 변수에 쓰는 것까지 살펴야 하고, `PRINT(v, f())`처럼 읽은 뒤에 바뀌는 식의 답이 달라질 수
   있다. 시제품에서 얻는 것은 객체 10만 개 루프의 0.44 → 0.28 s뿐이었다.
