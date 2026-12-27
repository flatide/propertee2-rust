# propertee-rust

[English](README.md)

`propertee-rust`는 [ProperTee](https://github.com/flatide/ProperTee) 스크립트 언어의 Rust 런타임이다.
[`propertee2-java`](https://github.com/flatide/propertee2-java) Release 0.63.0(HEAD `348f7c7`)을 옮긴 것으로,
언어 명세 **v0.48.0**을 구현한다(명세는 ProperTee 저장소의 [`LANGUAGE.md`](https://github.com/flatide/ProperTee/blob/main/LANGUAGE.md)이고, 이
저장소는 그 사본을 두지 않는다).
값(어떤 컨테이너를 공유하고 어디서 복사하는지까지), 에러 메시지, 에러 위치, 출력 포맷은 Java 런타임과
byte 단위로 같고, 의도적으로 다른 몇 가지는
[`docs/conformance-tests.md`](docs/conformance-tests.md#rust-차이)에 정리했다.

코어 crate 하나로 세 가지를 만든다:

- **`propertee2`** — JDK가 필요 없는 단일 네이티브 바이너리. Java CLI와 같은 옵션·종료 코드·REPL·디버거
  콘솔·DAP 서버를 가지므로 VS Code 확장이 jar 대신 그대로 쓸 수 있다.
- **`propertee-core`** — 라이브러리로서의 런타임. path dependency로 임베드한다(`floe/rust` —
  [`docs/embedding.md`](docs/embedding.md)).
- **`propertee.wasm`** + **`propertee.js`** — 같은 코어를 `wasm32-unknown-unknown`으로 빌드한 엔진과
  의존성 없는 JavaScript 글루(브라우저·Node 공용), 그리고 이를 쓰는 플레이그라운드 페이지(온라인:
  https://flatide.github.io/propertee2-rust/).

실행 모델은 Java 런타임의 단일 바톤과 결정론적 round-robin 그대로지만, 논리 스레드는 가상 스레드가 아니라
컴파일러가 만든 async 상태 기계이고 단일 스레드 실행기가 돌린다 — 네이티브와 wasm이 같은 코드를 쓰기
위해서다. 파서는 손으로 짰고, 문법의 ATN으로 ANTLR 파서의 결정을 그대로 재현한다. 처음의 포팅 계획은
역사 문서로 남겨 두었다: [`docs/PORTING_PLAN.ko.md`](docs/PORTING_PLAN.ko.md)(지금은 코드와
[`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md)가 기준이다).

## 상태

**0.13.0 뒤(릴리스 전, `main`):** 이 트리는 propertee2-java Release 0.63.0과 명세 v0.48.0을 따른다. **동작이 바뀐다:**
루프는 시작할 때 뜬 컬렉션의 복사본을 돈다. 그래서 본문이 컬렉션에 한 일은, 아직 오지 않은 원소의 안을 고친 것까지도 루프
변수에 보이지 않는다. 변수 자체는 그 자리에서 바뀌고 바뀐 채로 남는다. `multi` 결과에 담기는 스레드의 값도 저마다의
복사본이다([`CHANGELOG.md`](CHANGELOG.md)). 루프의 복사는 스크립트가 알 수 없는 한 차례가 온 원소마다 하나씩 한다: 객체 2,000개를
돌다 세 번째에서 끝나는 루프는 2,000개가 아니라 셋만 복사한다. 2026-12-27에 0.63.0 jar와 비교했다: fixture 198/198(네이티브와
wasm32), CLI로 스크립트 204개 전부, CLI·REPL·디버거·`--check`·`--show-result`·DAP 시나리오 313개, 기록 말뭉치 131개, 파서 참조,
테스트 1,748개가 같다. 도는 것을 바꾸는 루프로 된 무작위 프로그램 11,400개(세션의 스니펫 약 207,000개)도 다섯을 빼고 출력과
에러가 같다. 넷은 jar가 스택 오버플로로 죽는 것이고, 하나는 파일을 읽는 두 스레드의 출력 순서다. 아래 목록은 0.13.0의 것이다.

**0.13.0**(2026-12-24). propertee2-java Release 0.62.0(명세 v0.46.0에서 v0.47.0까지)을 따른 판이다: 모듈도 다른 모듈을
몇 단계든 import할 수 있다. alias는 그 import를 쓴 소스의 것이고, 실행 하나에는 모듈·버전마다 인스턴스가 하나뿐이라
스크립트가 `config::init(…)`으로 정한 것을 `config`를 import하는 모든 모듈이 본다. 돌아서 자기에게 오는 import는 첫
문장 전에 거부한다(`Circular import: report -> util.config -> report`). 전에 돌던 스크립트는 모두 그대로
돈다([`CHANGELOG.md`](CHANGELOG.md)). 호스트의 모듈 resolver는 이제 모듈들의 import에 대해서도 요청을 받고, 같은
모듈·버전의 요청은 한 번만 온다. 디버거 서버와 언어 서버도 모듈을 거친 import를 따라간다. 2026-12-24에 macOS arm64에서
OpenJDK 25.0.4.1(Homebrew)의 0.62.0 jar와 비교해 측정했다:

- **Conformance:** fixture 194/194가 byte 단위로 일치한다. 네이티브(`tests/conformance.rs`의 테스트 198개, 5회 반복,
  스레드 하나)와 wasm32(실시간·가상 시계, 1,940 run에서 검사 388/388) 모두이고, CLI로도 release 바이너리가 스크립트
  200개 모두에서 jar와 같은 것을 찍는다(`tools/diff-run.sh`; `dist/`의 macOS 바이너리도 같다).
- **모듈의 import:** 무작위 모듈 그래프 4,100벌(함께 쓰는 모듈, 버전, 순환, 깨지거나 없는 모듈, 세션 도중에 바뀌는
  소스)의 스니펫 12,291개를 검사하고, 실행하고, 세션에서 평가한 출력과 에러, resolver가 받은 요청이 jar와 같다.
- **파서와 로드 시점 검사:** 문법은 Java와 이 저장소 모두 0.5.0 때 그대로다. 파서 참조(fixture 스크립트 200개와
  adversarial 묶음의 덤프)는 0.62.0 jar의 것이다([`tools/ast/`](tools/ast/README.md)).
- **테스트:** 워크스페이스의 테스트 1,733개가 통과한다(doctest 25개 포함, 4개는 제외). 빌드한 바이너리로 도는 언어
  서버의 테스트와, 내장 함수의 `CALL → VALUE` 꼴 예 57개를 엔진으로 돌려 보는 테스트도 그 안에 있다.
  CLI·REPL·디버거 콘솔·`--check`·`--show-result`·DAP 시나리오(313개)는 jar에 대고 돌려도 통과한다 — jar의 사용법에는
  `--lsp` 줄을 넣고 비교한다.
- **언어 서버:** 이웃 저장소의 `.tee` 파일 892개를 무작위 지점에서 잘라 입력 중인 문서로 만들어, `dist/`의 macOS
  바이너리가 문서 판 12,326개에 대한 요청 408,320개에 모두 답했다. 에러 진단은 4개 말고는 모든 파일에서
  `--check`와 같다. 그 4개는 `shop/invoice.tee`의 사본들로, 모듈인 이 파일의 import를 서버가 위의 디렉터리에서
  찾기 때문이다(`--check --module-root`로 그 디렉터리를 준 것과 같다).
- **자원**(release 빌드, JDK 25의 `java -jar propertee2.jar`와 비교): CLI로 돌린 `PRINT("hello")`가 3.4–3.7 ms 대
  83–114 ms 걸리고(40회와 20회의 중앙값, 2026-11-17·18에 다섯 번, load average 약 5; 0.2.0에서 잰 값) 최대 RSS는
  3.9 MB 대 66 MB다. macOS 바이너리는 약 4.5 MB(strip하면 3.8 MB), 정적 musl 빌드는 약 5.5 MB(x86_64)와
  5.1 MB(aarch64)다(`build-linux.sh`로 빌드한 것) — 언어 서버와 내장 함수 설명이 각각 약 0.4–0.5 MB를 차지한다.
  `propertee.wasm`은 약 2.00 MB(`gzip -9` 696 KB; 인코딩 변환표가 약 48 KB, gzip으로 30 KB를 차지한다).

0.12.0(2026-12-22)은 propertee2-java Release 0.61.0(명세 v0.45.0에서 v0.46.0까지)을 따른 판으로, `LIST_DIR`와
`LIST_DIR_NAMES`가 나열할 종류와 숨김 항목을 정하는 옵션 — `LIST_DIR(".", "*.png", {"type": "file", "hidden": true})` —
을 받고, 이름이 점으로 시작하는 항목은 `{"hidden": true}`일 때만 나열한다. 0.61.0 jar와 비교해 확인했다: fixture
193/193(네이티브와 wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 195개, CLI·REPL·디버거·`--check`·`--show-result`·DAP
시나리오 312개, 테스트 1,709개, 두 함수를 무작위로 부른 36,000건, `.tee` 871개로 언어 서버에 보낸 요청 400,040개.

0.11.1(2026-12-19)은 `propertee2 --lsp`에 hover, 정의로 이동, 포맷팅을([편집기](#편집기---lsp)), 코어에 hover가 보여
주는 짧은 설명 `builtin::docs::Brief`를 더한 판이었다. 0.60.0 jar와 비교해 확인했다: fixture 192/192(네이티브와
wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 194개, CLI·REPL·디버거·`--check`·`--show-result`·DAP 시나리오
312개, 테스트 1,704개, `.tee` 871개로 서버에 보낸 요청 797,000여 개. 포맷팅은 그 파일들과 변형 26,130개에서 flatcode의
Format과 같은 글을 내고, 식별자 29,785개에서 정의는 flatcode의 것과 72곳 말고는 같다 — 그 72곳은 서버가 더 아는
곳이다(가져온 모듈의 파일, flatcode가 못 찾는 바인딩).

0.11.0(2026-12-18)은 편집기용 Language Server Protocol 서버 `propertee2 --lsp`(진단, 시맨틱 토큰, 자동완성, 함수 파라미터
안내; R-CLI-11)와 코어의 `parser::pieces`, `builtin::docs`, `parser::lint`를 더한 판이었다. 0.60.0 jar와 비교해
확인했다: fixture 192/192(네이티브와 wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 194개, CLI·REPL·디버거·`--check`·
`--show-result`·DAP 시나리오 312개, 테스트 1,687개, `.tee` 871개에 대한 서버의 답.

0.10.1(2026-12-18)은 0.10.0에 호스트 쪽 변경 둘을 더한 판이었다: `propertee2 --dap`이 진행 보고를 받는 클라이언트에
스레드마다의 `PROGRESS`를 DAP 진행 이벤트로 보내고(R-DAP-6), 스레드 관찰자는 자기만의 값을 받는다. 0.60.0 jar와 비교해
확인했다: fixture 192/192(네이티브와 wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 194개, CLI·REPL·디버거·`--check`·
`--show-result`·DAP 시나리오 312개, 테스트 1,653개.

0.10.0(2026-12-18)은 propertee2-java Release 0.60.0(명세 v0.44.0에서 v0.45.0까지)을 따른 판으로, `PROGRESS(value)`가
어떤 값이든 부른 스레드의 진행 상황으로 보관하고, `multi` 블록의 monitor가 워커의 것을 스레드 정보의 `progress`로 읽으며,
호스트가 `Engine::set_thread_observer`로 실행의 스레드와 그 진행 상황을 받는다. 0.60.0 jar와 비교해 fixture
192/192(네이티브와 wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 194개, CLI·REPL·디버거·`--check`·`--show-result`·DAP
시나리오 311개, 테스트 1,651개, `PROGRESS`를 위해 쓴 스크립트 22개를 두 CLI로, fixture 198과 함께 REPL로 세 가지(69건)
검증했다.

0.9.0(2026-12-18)은 propertee2-java Release 0.59.0(명세 v0.43.0에서 v0.44.0까지)을 따른 판으로, 파일 인코딩이 닫힌
목록이 되었다 — 0.8.0의 여섯 인코딩을 명세 표의 이름 열한 개로만, ASCII 대소문자 무관으로 받는다 — 그래서 0.8.0이
받던 JDK의 다른 별칭(`l1`, `euckr`, …)은 `unsupported encoding`이 되었고 R-HOST-14의 차이도 없어졌다. 0.59.0 jar와
비교해 fixture 191/191(네이티브와 wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 193개,
CLI·REPL·디버거·`--check`·`--show-result`·DAP 시나리오 311개, 테스트 1,641개, jar의 `TextEncoding`에 대고 무작위
디코딩·인코딩·이름 124,624건으로 검증했다.

0.8.0(2026-12-17)은 propertee2-java를 Release 0.56.0에서 0.58.0까지(명세 v0.42.0에서 v0.43.0까지) 따라간 판으로,
`READ_FILE`, `READ_LINES`, `FILE_LINES`, `WRITE_FILE`, `WRITE_LINES`, `APPEND_FILE`가 파일의 인코딩을 마지막 인자로
받고 — `READ_FILE(path, "EUC-KR")` — 그 사이에 바꾸는 것이 없으며, 0.58.0으로 `--show-shell`이 `--dap`에서도,
`--show-result`가 `-i`·REPL·`--dap`에서도 동작하고 REPL·디버거·DAP 서버가 값을 JSON으로 보여 준다. 0.58.0 jar와
비교해 fixture 191/191(네이티브와 wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 193개,
CLI·REPL·디버거·`--check`·`--show-result`·DAP 시나리오 311개, 테스트 1,641개, 인코딩 변환표 다섯 개의 1·2바이트
입력 전부와 BMP 글자 전부를 JDK와, 무작위 디코딩·인코딩·이름 83,904건을 0.57.0 jar와, 파일을 읽고 쓰는 무작위
스크립트 447개를 두 CLI로, fixture 전부를 REPL로 세 가지(573건) 비교해 검증했다.

0.7.0(2026-12-17)은 propertee2-java를 Release 0.55.0에서 0.56.0까지(명세 v0.41.0에서 v0.42.0까지) 따라간 판으로,
`LIST_DIR`와 `LIST_DIR_NAMES`가 `,`나 `;`로 나눈 이름 패턴 여러 개를 한 번에 받고 — `LIST_DIR("/some", "*.txt,
*.png")`, `host::NamePattern`이 읽는다 — macOS에서 `LIST_DIR(d, "*")`가 0.56.0 jar처럼 한 글자짜리 합성형이 없는
글자 묶음을 가진 이름을 뺀다. aarch64 Linux용 정적 바이너리가 처음 들어간 판이다. 0.56.0 jar와 비교해 fixture
190/190(네이티브와 wasm32), CLI와 `dist/`의 macOS 바이너리로 스크립트 192개, CLI·REPL·`--check`·`--show-result`
시나리오 258개, 테스트 1,599개, 무작위 패턴 200,003개에서의 `NamePattern::split`과 6,015개에서의 `LIST_DIR`로
검증했다.

0.6.1(2026-12-12)은 propertee2-java를 Release 0.53.0에서 0.55.0까지 따라간 판으로, 언어는 바뀌지 않았다: Java
0.54.0이 0.6.0의 `propertee2 --check`를 옮겨 갔고, 0.55.0은 스크립트를 평소처럼 실행한 뒤 `--result-only`가 찍는
결과값을 덧붙이는 `propertee2 --show-result`를 더했다. 0.55.0 jar와 비교해 fixture 189/189(네이티브와 wasm32),
CLI 스크립트 191개, CLI·REPL·`--check`·`--show-result` 시나리오 258개, 테스트 1,588개, 0.54.0 jar에 대고 스크립트
2,653개에서의 `--check`, 명령줄 32가지에서의 `--show-result`(`-v`와 R-CLI-9 말고는 차이 없음)로 검증했다.

0.6.0(2026-12-05)은 propertee2-java를 `634443f`(그 뒤 0.52.1로 릴리스)에서 Release 0.53.0까지(명세 v0.40.0에서
v0.41.0까지) 따라갔다: `null`은 빈 객체 `{}`이고 JSON처럼 `null`로 적힐 뿐이라, `null == {}`이고 `TYPE_OF(null)`은
`"object"`이며 `{}`에서 되는 것은 `null`에서도 되고, 호스트에서는 `Value::Null`의 타입 이름이 `"object"`다. 그
판은 `propertee2 --check`도 더했고, Java가 0.54.0에서 옮겨 갔다. 0.53.0 jar와 비교해 fixture 189/189(네이티브와
wasm32), CLI 스크립트 191개, CLI·REPL 시나리오 246개, 테스트 1,579개, `null`에 맞춘 생성 프로그램 700개와 0.5.0
때의 902개(jar 자신도 보이는 monitor 타이밍 경합 말고는 차이 없음), 독립 검토, 스크립트 2,653개에서의 `--check`와
실행의 비교로 검증했다.

0.5.1(2026-12-01)은 0.5.0에 propertee2-java가 Release 0.52.0 뒤에 한 변경(`634443f`, 그 뒤 0.52.1로 릴리스) —
스펙 v0.40.0이 적는 규칙 — 을 더한 판이었다: 스레드 함수의 끝과 `onstop` 블록의 끝도 멈춤 지점이라, `return`에서
스스로 멈춘 스레드가 이유와 `onstop` 블록과 함께 멈춘 것으로 끝난다. 그 커밋으로 빌드한 jar와 fixture 185/185(네이티브와
wasm32), CLI 스크립트 187개, CLI·REPL 시나리오 246개, 테스트 1,556개, 0.5.0 때의 생성 프로그램 902개로 검증했다.

0.5.0(2026-12-01)은 propertee2-java를 0.51.0에서 0.52.0까지(명세 v0.39.0에서 v0.40.0까지) 따라간 판이었다:
`onerror`와 `onstop`이 각각 한 단어가 되고 뒤에 쓴 이름이 에러나 멈춤을 받으며, `STOP_THREAD`와 `KILL_THREAD`가
키 하나나 키 배열, 그리고 이유를 받는다. 그때 0.52.0 jar와 fixture 184/184(네이티브와 wasm32), 파서 입력
160,639개의 트리·로드 시점 판정, 생성 프로그램 902개(차이 없음), 독립 리뷰로 검증했다.

0.4.0은 propertee2-java를 0.50.0에서 0.51.0까지(명세 v0.38.0에서 v0.39.0까지) 따라간 판이었다: `STOP_THREAD`,
`KILL_THREAD`와 `on stop` 블록으로 `multi` 블록의 스레드를 끝내고, 호스트가 실행 밖에서 워커 하나를 멈출 수
있다. 그때 0.51.0 jar와 fixture 183/183(네이티브와 wasm32), 생성 프로그램 245개, 경계 사례 스크립트 10개, 실제
`SHELL` 프로세스, REPL·디버거 기록 6개, 그리고 fixture 밖의 네 가지를 찾은 독립 리뷰(셋은 고치고 하나는 문서에
적음)로 검증했다.

0.3.0은 propertee2-java를 0.47.0에서 0.50.0까지(명세 v0.37.0에서 v0.38.0까지) 따라간 판이었다:
`HAS_KEY(obj, key, ...)`가 여러 키를 따라 중첩된 데이터 안으로 들어가고, `GET(obj, key, ...)`이 없을 수도 있는 값을
Result로 읽으며, 디버거 콘솔의 `:list`(Java 0.49.0)와 `--show-shell`(Java 0.48.0)이 생겼다. 그때 0.50.0 jar와
fixture 175/175(네이티브와 wasm32), `HAS_KEY`·`GET`을 177,106번 부르는 생성 프로그램 8,000개, 멈춘 곳 7,540군데에서
`:list`를 쓴 REPL 세션 710개, `--show-shell` 245회, 독립 검토로 검증했다.

0.2.0은 propertee2-java를 0.35.0에서 0.47.0까지(명세 v0.26.0에서 v0.37.0까지) 따라간 판이었다: `on error`와
`otherwise`, 모든 런타임 에러의 위치, ±9,007,199,254,740,991까지의 정수, 유한한 소수, 자릿수 반올림,
`FORMAT`·`PRINTF`·`TEXT`·`ALIGN_*`, 정규식 매치 객체, `LIST_DIR` 패턴, 엄격한 JSON, UTF-16 code unit으로 세는
문자열, 호출 깊이 64. 그때 0.47.0 jar와 JSON 텍스트 779,550개(`JSON_PARSE`)와 2,118,565개(JSON 파서), 수 관련
2,911,971건, 정규식 381,869건, 파서 입력 139,792개, 목록 빌트인으로 돌린 `LIST_DIR` 패턴 19,997개(이름 판정 약
2,780만 번)와 JDK의 매처에 직접 물은 패턴 410,168개(판정 4,551만 번), 문자열 사례 32,800건, CLI 스크립트 1,566개와 REPL·디버거 콘솔 세션 766개, 그리고 독립 검토 한 회차의 5,261건으로
비교해 검증했다. 0.1.0도 0.35.0 jar와 같은 방식으로 검증했다([`CHANGELOG.md`](CHANGELOG.md)).

사람이 아직 확인하지 않은 것: Safari와 Firefox에서의 플레이그라운드, 바이너리를 쓰는 실제 VS Code 세션, Linux
호스트에서의 Linux 바이너리(x86_64·aarch64 musl 빌드는 macOS에서 교차 빌드했고, gnu 빌드는 Linux 빌드 머신이
필요하다), 그리고 실제 터미널에서의 `--show-shell`과 `debug>`의 `:list`(둘 다 파이프와 의사 터미널로 jar와
비교했다). 0.2.0 플레이그라운드는 macOS의 Chrome 154에서 확인했지만, 사람이 아니라 그 갱신을 이끈 에이전트(Claude)가 브라우저
자동화로 했다: 모든 샘플, `on error` 핸들러와 그 안에서의 Stop, 1부터 세는 열, 디버거, 영어·한국어 도움말, 넓은
문자의 줄 맞춤, 메인 스레드와 전용 워커의 스택 예산. 0.3.0에서 플레이그라운드는 함수 설명과 강조할 빌트인
목록(`HAS_KEY`, `GET`)만, 0.4.0에서는 같은 곳(`STOP_THREAD`, `KILL_THREAD`)과 키워드 바(`on stop`)만 바뀌었고,
이는 브라우저가 아니라 Node의 페이지 하네스로 확인했다. 0.5.0에서는 레이아웃(출력이 편집기 아래로, 함수 패널이
오른쪽 아래까지), 키워드 바와 색(`onerror`, `onstop`), 샘플 24·26, `STOP_THREAD`/`KILL_THREAD` 설명이 바뀌었고,
Claude가 macOS의 Chrome 154에서 브라우저 자동화로 확인했다(두 샘플 실행, 키워드 색, 영어·한국어 설명, 실패한
요청 없음) — 역시 사람이 한 것은 아니다. 0.5.1에서는 그 설명의 글만, 0.6.0에서는 `TYPE_OF`·`JSON_PARSE` 설명만 바뀌었고, 둘 다 Node의 페이지 하네스로 확인했다. 0.6.1의 페이지는 0.6.0의 것에 엔진만 새것이고, 0.7.0에서는 `LIST_DIR` 설명과 새 예제만, 0.8.0에서는 파일을 바이트로 두고 파일 I/O 설명(영·한)에 인코딩
인자를, 예제 17에 EUC-KR 줄을 더했으며, 0.9.0에서는 `READ_FILE` 설명(이름 열한 개)만 바뀌었고, 0.10.0에서는 `PROGRESS` 설명(영·한)과 그 강조가 더해졌으며, 모두 역시 Node의 페이지 하네스로 확인했다. 0.10.1과 0.11.0의 페이지는 0.10.0의 것에 엔진만 새것이고, 0.11.1에서는 `FILE_EXISTS`와 한국어 `LEN`의 설명을 고치고 내장 함수의 짧은 설명(`FN_BRIEF`, `FN_BRIEF_KO` — `tools/builtin-docs.mjs`가 코어용으로 읽고, 페이지는 보여 주지 않는다)을 더했으며, 0.12.0에서는 `LIST_DIR`·`LIST_DIR_NAMES`의 설명, 함수 열한 개의 실패 설명, 예제 17이 바뀌었고, 0.13.0에서는 `READ_JSON_FILE`·`WRITE_FILE`·`WRITE_LINES`·`APPEND_FILE`의 실패 설명이 바뀌었으며(새 엔진에서는 가상 저장소의 모듈도 다른 모듈을 import할 수 있다), 모두 Node의 페이지 하네스로 확인했다. [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md)
참고.

## 저장소 구성

| 경로 | 내용 |
|---|---|
| `crates/propertee-core/` | 런타임 라이브러리: `parser/`, `value/`, `builtin/`, `coop/`(실행기), `interp/`(인터프리터, `Engine`, 세션, 디버거), `host/`, `module/`, `task/`; `tests/`에 `conformance.rs`와 fixture 198개(`tests/fixtures/`) |
| `crates/propertee-cli/` | `propertee2`: 스크립트 모드, REPL, 디버거 콘솔, DAP 서버, 언어 서버(`lsp/`), 파일 모듈 리졸버 |
| `crates/propertee-wasm/` | wasm 엔진(C ABI, wasm-bindgen 없음). [`ABI.md`](crates/propertee-wasm/ABI.md)가 글루와의 계약 |
| `web/` | `propertee.js`(글루), `playground/index.html`, `test/*.mjs`(Node 하네스) |
| `dist/` | 빌드 산출물: `build-wasm.sh`의 `wasm/`(`propertee.wasm`, `propertee.js`, `.sha256`), `build-linux.sh`의 `propertee2-*` 바이너리 |
| `docs/` | `conformance-tests.md`, `embedding.md`, `m9-decisions.ko.md`, `PORTING_PLAN.ko.md`(역사 문서) |
| `tools/` | `ast/`(ANTLR와의 파서 비교), `diff-run.sh`(jar와 바이너리 비교), `third-party-notices.py`(`THIRD-PARTY-NOTICES` 생성), `builtin-docs.mjs`(플레이그라운드 패널에서 코어의 내장 함수 설명 생성) |
| `build-linux.sh`, `build-wasm.sh`, [`BUILD.md`](BUILD.md) | 릴리스 빌드: 폐쇄망에 반입할 바이너리, wasm 엔진 |

## 빠른 시작

### 빌드

Rust 1.97 이상(edition 2021). 외부 crate는 순수 Rust 5개(`regex`, `regex-automata`, `regex-syntax`,
`aho-corasick`, `memchr`)뿐이고 crates.io에서 받으며 버전은 `Cargo.lock`에 고정되어 있다. 처음 빌드할 때
내려받고, 그 뒤로는 cargo의 캐시로 오프라인에서도 빌드된다.

```sh
cargo build --release --locked -p propertee-cli   # -> target/release/propertee2
```

이 바이너리에는 로컬 경로가 박힌다(체크아웃과 cargo 레지스트리 캐시의 경로가 패닉 위치 문자열에). 다른
사람에게 줄 바이너리는 `sh build-linux.sh`로 만든다: 두 경로를 리매핑하므로 `dist/`의 산출물(macOS에서는
`propertee2-macos-<arch>`, 그리고 Linux 바이너리)에는 로컬 경로가 없다.

폐쇄망에는 소스가 아니라 빌드한 바이너리를 반입한다. Linux 배포용 산출물(Linux에서 만드는 glibc 동적 빌드,
어느 빌드 머신에서나 교차 빌드되는 x86_64·aarch64 완전 정적 musl 빌드)과 wasm 빌드는 [`BUILD.md`](BUILD.md)에 있다.

### 스크립트 실행

```sh
$ cat hello.tee
PRINT("hello", 1 + 2)
PRINT("args:", _ARGS)
$ propertee2 hello.tee a b
hello 3
args: [ 'a', 'b' ]
$ echo 'PRINT(::width * 2)' > props.tee
$ propertee2 -p '{"width": 50}' props.tee
100
```

`propertee2 [-p <json-object>] [--module-root <dir>] [--show-shell] [--show-result] [-i | --result-only | --check] [script.tee] [args...]`

| 옵션 | 동작 |
|---|---|
| `-p`, `--props <json>` | 호스트가 주입하는 프로퍼티(JSON 객체). 스크립트에서 `::name`과 `_PROPS` |
| `--result-only` | 스크립트의 결과값만 JSON 한 줄로 찍는다(최상위 `return` 값, 없으면 마지막 `result` 전역, 둘 다 없으면 `{}`). `PRINT` 출력은 버리고 stderr는 그대로 두며, 런타임 에러는 stderr에 쓰고 종료 코드 1이다. 그때는 스크립트의 `onerror` 핸들러가 돌려준 값이 결과다 |
| `--show-result` | 스크립트를 평소처럼 실행하고 — 출력, `Runtime error:` 줄, 종료 코드는 옵션이 없을 때와 같다 — 끝나면 `--result-only`가 찍는 결과값을 stdout의 마지막 줄로 덧붙인다(Java 0.55.0). 런타임 에러로 끝난 실행에는 아무것도 덧붙이지 않고, `onerror` 핸들러가 실행됐으면 그 핸들러가 돌려준 값을 덧붙인다. JSON으로 쓸 수 없는 결과는 stderr에 알리고 종료 코드 1이다. Java 0.58.0부터 `-i`·REPL·`--dap`에서도 동작해, 세션이 실행하는 스크립트(`-i`의 스크립트, `:run`, `:debug`, DAP 클라이언트가 띄운 스크립트)가 끝날 때마다 그 줄이 나온다 — REPL에서는 스크립트의 에코 대신이고, 직접 입력한 식은 전처럼 에코된다. `--result-only`, `--check`와 함께 쓸 수 없다 |
| `--show-shell` | `SHELL` 명령이 찍는 것 — 명령의 stdout과 stderr를 바이트 그대로 — 을 실행 중에 stderr에도 줄 단위로 쓴다(`multi` 블록에서 함께 도는 명령들의 줄은 섞이지 않고 차례로 나오며, 줄바꿈 없이 끝난 마지막 줄에는 줄바꿈을 붙인다). `SHELL`이 돌려주는 값과 stdout은 옵션이 없을 때와 같으므로 `> out.txt`와 `--result-only`는 그대로 동작한다. 그 값을 찍는 스크립트라면 터미널에서 두 번 보인다. 스크립트 모드와 REPL에서 쓰고, Java 0.58.0부터 `--dap`에서도 쓴다(category `stderr`의 `output` 이벤트로 나간다) |
| `--check` | 스크립트를 실행하지 않고 검사한다(Java 0.54.0에도 같은 옵션이 있다. 이 저장소에서 옮겨 갔다). 파싱하고, 로드 시점 규칙을 적용하고, import를 찾아 검사한다. 실행이 첫 문장 전에 하는 일까지만 하고 멈춘다. 실행될 스크립트라면 아무것도 찍지 않고 종료 코드 0이다. 아니면 실행이 멈췄을 에러를 실행과 같은 문구로 stderr에 쓰고 종료 코드 1이며, stdout은 비어 있다. 실행해야만 드러나는 에러(없는 함수, 타입 에러)는 알리지 않는다. `-i`나 `--result-only`와 함께 쓸 수 없다 |
| `-i`, `--interactive` | 스크립트를 REPL 세션에서 실행한 뒤(그 안의 `debug` 문이 멈춘다) 그 상태로 REPL에 남는다 |
| `--module-root <dir>` | `import`의 루트(기본: 스크립트의 디렉터리, REPL은 현재 디렉터리). 스크립트의 import와 그 모듈들의 import(명세 v0.47.0)를 모두 여기서 찾는다. `import util.file`은 `<root>/util/file.<N>.tee` 중 가장 큰 N, 없으면 `file.tee`를 읽는다. `util/report.tee`처럼 모듈이기도 한 스크립트를 바로 실행하려면 `util`이 들어 있는 디렉터리를 준다 |
| `--dap` | stdin/stdout 위의 Debug Adapter Protocol 서버. 스크립트와 그 props·인자는 `launch` 요청으로 받는다. 같은 명령줄의 `--show-shell`·`--show-result`는 그 스크립트에 적용되고(Java 0.58.0), 다른 옵션은 쓰지 않는다. 진행 보고를 받는 클라이언트(`initialize`의 `supportsProgressReporting`)에는 스레드마다의 `PROGRESS`를 진행 이벤트(`progressStart`·`progressUpdate`·`progressEnd`)로도 보낸다(Rust에만 있음, R-DAP-6) |
| `--lsp` | stdin/stdout 위의 Language Server Protocol 서버. 편집기용으로, 문서가 바뀔 때마다의 진단, 시맨틱 토큰, 자동완성, 함수 파라미터 안내(signature help), hover 도움말, 정의로 이동, 코드 포맷팅을 준다([편집기](#편집기---lsp) 참고). 이 빌드에만 있는 옵션이다: jar에는 없다(R-CLI-11). `--module-root`(문서의 import를 찾는 곳)만 받고, 다른 옵션이나 스크립트는 받지 않는다 |
| `-v`, `--version` | `propertee2 0.13.0 (<빌드 종류>)`(`macos`, `gnu`, `musl-static`)를 찍고 끝낸다 |
| `-h`, `--help` | 사용법을 찍고 끝낸다 |

옵션은 스크립트 경로 앞에 둔다. 경로 뒤의 인자는 모두 `_ARGS`가 된다. 스크립트 없이 실행하면 REPL이
뜬다. `SHELL`은 설정 없이 동작한다(프로세스 안의 `/bin/sh -c` 실행기).

종료 코드는 Java CLI와 같다(Java 0.46.0, 명세 v0.37.0부터의 규칙):

| 코드 | 의미 |
|---|---|
| 0 | 실행이 끝까지 돌았다(`--check`에서는 실행될 스크립트다) |
| 1 | 실행이 실패했거나 거부됐다(`--check`에서는 거부될 스크립트다): 런타임 에러(스크립트의 `onerror` 핸들러가 이어 돈 경우도), 로드 시점 거부, 구문 에러, 읽을 수 없는 파일, 잘못된 모듈 루트, DAP·LSP 스트림 실패, `shutdown` 없이 끝난 `--lsp` |
| 2 | 사용법 오류(메시지와 사용법을 stderr에). JSON 객체가 아니거나 표현할 수 없을 만큼 큰 수가 든 `-p` 값도 |

런타임 에러는 stdout(`--result-only`에서는 stderr)에 `Runtime error: Runtime Error at line L:C: <메시지>`로
찍히고, 줄과 열은 1부터 센다. 빌트인의 에러에는 그 호출의 위치가 붙는다. 스크립트에 `onerror name do … end`
핸들러가 있으면 이 줄을 먼저 찍고 그다음에 핸들러가 돈다(이름을 주면 그 이름이 실패를 받는다). 그래도 실행은
실패다(종료 코드 1). 로드 시점 규칙을 어긴 스크립트(import 바로 뒤가 아닌 `onerror`, 함수 끝이 아닌 `onstop`, 같은 함수 본문에 루프가 없는
`break`·`continue`, 값이 다음 줄에서 시작하는 `return`)는 첫 문장을 실행하기 전에 같은 모양의 줄로 거부된다.

### REPL과 디버거 콘솔

```sh
$ echo 'FIND("abcd", "c")' | propertee2
[3]
```

전역 변수와 함수는 입력 사이에 유지된다. 블록이 닫히지 않으면 다음 줄로 이어지고(`...>`), 빈 줄을 넣으면 그 입력을
버리며, 입력이 표현식 문장으로 끝나면 그 값을 스크립트가 쓰는 JSON으로 보여 준다 — `{"test":"hello"}`, `"hello"`
(Java 0.58.0부터; 전에는 `PRINT`의 표시형 `{ "test": 'hello' }`였다). 값이 `{}`이면 보여 주지 않는다. 명령: `:help`,
`:load <file>`(실행하지 않고 불러오기), `:run [file]`, `:debug [file]`(첫 문장에서 멈춘 채 실행), `:list [file]`,
`:b [line]` / `:bd [line]`(브레이크포인트), `:exit` / `:quit`(또는 Ctrl-D). 프롬프트와 배너는 stdin과 stdout이
모두 터미널일 때만 나온다.

`debug` 문이나 브레이크포인트에서 멈추면 그 범위에서 `debug>` 콘솔이 열린다. `:` 명령이 아닌 입력은 그 자리에서
평가되고(지역·전역 변수를 읽고 대입할 수 있다), `:c` 계속, `:n` 다음 문장(호출을 건너뜀), `:s` 호출 안으로, `:r`
현재 함수가 돌아올 때까지, `:w` 호출 스택과 위치, `:l`/`:list` 멈춘 줄과 그 앞뒤 다섯 줄(`>`가 멈춘 줄, `*`가
브레이크포인트; `:list all`은 소스 전체), `:vars`, `:globals`, `:b`/`:bd`, `:q` run 중단(REPL 세션 상태는
유지)이다. 여기서도 값은 JSON으로 보이고, DAP 서버의 변수와 `evaluate` 결과도 같다. `:list`가 보여 주는 소스는 멈춘 문장이 들어 있는 소스 — 스크립트, import한 모듈, 함수를 입력한 그
입력 — 이고, 읽었을 때의 내용 그대로다. `propertee2 -i script.tee`는 디버거를 켠 채 스크립트를 실행하고 REPL에 남는다.

### VS Code

ProperTee 확장(`ProperTee/editors/vscode`, 0.6.1)은 Run에 `<command> <args…> <file>`, Debug에
`<command> <args…> --dap`을 실행한다. 사용자나 워크스페이스의 `settings.json`에서 바이너리를 가리킨다:

```jsonc
"propertee.runtime.command": "/absolute/path/to/propertee2",
"propertee.runtime.args": []
```

`propertee2`가 `PATH`에 있으면 기본값(`"propertee2"`, `[]`)으로 이미 잡힌다. jar를 쓰도록 설정해 두었다면
(`"java"`와 `["-jar", "…/propertee2.jar"]`) command를 바꾸고 args를 `[]`로 되돌린다. `launch.json`
구성에서는 `command`와 `commandArgs`로 둘 다 덮어쓸 수 있고, `program`, `props`(`-p` 프로퍼티), `args`
(`_ARGS`)는 jar 때와 같이 동작한다. `--show-shell`·`--show-result`는 `propertee.runtime.args`에 넣으면
(`["--show-shell", "--show-result"]`) Run과 Debug에 함께 적용된다: DAP 서버가 jar 0.58.0처럼 자기 명령줄에서 읽는다.
VS Code는 진행 보고를 받으므로, 스크립트를 디버깅하는 동안 `PROGRESS`를 주는 스레드마다 그 진행 상황을 스레드의
키(메인 스레드는 `main`)를 제목으로 그 스레드가 끝날 때까지 보여 준다. jar는 이런 이벤트를 보내지 않는다.

### 편집기 (`--lsp`)

`propertee2 --lsp`는 stdin/stdout 위의 Language Server Protocol 서버로, 이 빌드에만 있다(jar에는 없다). 편집기는
이것을 한 번 띄워 열린 `.tee` 문서 전부에 쓴다. 주는 것:

- **진단**(`textDocument/publishDiagnostics`. `didOpen`·`didChange`·`didSave`마다, 문서의 `version`과 함께). 심각도
  1(Error): 실행이 거부될 이유를 `--check`처럼 찾은 것 — 첫 구문 에러(메시지에서 `syntax error at L:C - `를 뺀
  것), 없으면 첫 로드 시점 위반이나 import 실패. 모듈 자신의 에러는 그 모듈로 이어지는 `import`에 붙고, 위치는 메시지에
  있다. 심각도 2(Warning): 런타임에 없는 대문자 함수의 호출마다, 가장 가까운 아는 이름과 함께 —
  `unknown function 'PRNT' (did you mean 'PRINT'?)`, 플레이그라운드의 검사와 같다. `source`는 `propertee2`.
- **시맨틱 토큰**(`textDocument/semanticTokens/full`). 종류: `keyword`, `string`, `number`, `comment`, `operator`,
  `function`, `parameter`, `variable`, `property`, `namespace`. 수식어: `declaration`, `defaultLibrary`(내장 함수,
  `_PROPS`, `_ARGS`), `readonly`(`_PROPS`, `_ARGS`), `static`(전역: 최상위 변수와 `::name`). 파싱 결과가 아니라
  문서의 토큰에서 읽으므로, 편집하는 동안 문서가 파싱되지 않아도 같게 나온다. 여러 줄에 걸친 문자열·주석은 줄마다
  토큰 하나다.
- **자동완성**(`textDocument/completion`, 트리거 문자 `:`): 키워드, 내장 함수(`detail`은 시그니처, `documentation`은
  플레이그라운드 함수 패널의 설명 — 클라이언트의 `locale`이나 `initializationOptions.locale`이 `ko`로 시작하면,
  클라이언트가 locale을 주지 않을 때는 환경의 것(`LC_ALL`, 없으면 `LC_MESSAGES`, 없으면 `LANG`)이 그러면 한국어),
  문서의 함수, import 별칭, 그 자리에서 보이는 변수(함수 안에서는 파라미터와 지역 변수, 최상위 코드에서는
  전역과 `_PROPS`·`_ARGS`). `::` 뒤에는 전역, `alias::` 뒤에는 그 모듈의 함수. 주석·문자열 안, `.` 뒤, 이름을 정의하는
  자리에서는 아무것도 주지 않는다. 목록은 거르지 않은 전체이고(`isIncomplete: false`), 입력한 글자로 거르는 것은
  클라이언트다.
- **함수 파라미터 안내**(`textDocument/signatureHelp`, 트리거 문자 `(`와 `,`): 커서에서 열려 있는 가장 안쪽 호출 —
  내장 함수(여러 모양으로 부르는 함수는 모양마다: `RANDOM()`, `RANDOM(min, max)`), 문서의 함수, import한 모듈의
  `alias::name` — 과 커서가 있는 인자. 파라미터는 클라이언트가 받으면(`labelOffsetSupport`) 레이블 안의 위치로,
  아니면 문자열로 준다.
- **hover 도움말**(`textDocument/hover`), 이름 위에서: 내장 함수는 그 함수가 무엇을 하는지는 안다고 보고 쓴 짧은
  설명 — 시그니처, 파라미터마다 한 줄, 반환, 실패(런타임 에러, Result를 주는 함수는 `.ok=false`), 예
  (`SUBSTRING("ProperTee", 1, 6) → "Proper"`). 문서의
  함수와 import한 모듈의 `alias::name`은 파라미터와 정의 바로 위의 주석(`//` 줄들이나 `/* */` 블록, 빈 줄 없이
  붙은 것). import나 그 별칭은 그 import와 모듈 파일. 변수와 파라미터는 전역·지역·파라미터 중 무엇인지와 처음
  바인딩된 줄(`전역 변수 total · 2행`). `_PROPS`와 `_ARGS`는 담는 것. 평문(줄마다 하나)으로, `hover.contentFormat`에
  `markdown`을 먼저 적은 클라이언트에는 Markdown(시그니처는 `propertee` 코드 블록)으로 준다. 한국어 여부는 함수
  설명과 같다.
- **정의로 이동**(`textDocument/definition`): 함수의 정의(import한 모듈의 함수는 모듈 파일에서), 별칭의 `import` 속
  이름, `import`의 이름들에서는 모듈 파일, 변수와 파라미터는 런타임이 읽는 스코프에서의 첫 바인딩 — 최상위 코드와
  `::`는 전역, 함수는 자기 파라미터와 지역 변수, `multi` 설정은 자기 지역 변수 다음 그것을 둘러싼 함수의 것,
  monitor 본문은 자기 것과 블록의 결과 변수. 함수는 평범한 이름으로 전역을 보지 않고, 스스로 바인딩하지 않는 이름은
  실행될 때 호출한 코드의 지역 변수에서 읽으므로 정의가 없다. 내장 함수와 `_PROPS`·`_ARGS`도 없다. `Location`으로,
  `definition.linkSupport`가 있는 클라이언트에는 `LocationLink`(정의 전체와 커서 아래의 이름)로 준다.
- **코드 포맷팅**(`textDocument/formatting`): flatcode의 Format과 같은 배치를, 토큰 사이 공백만 고치는 편집으로 준다 —
  토큰·주석·`;`는 바꾸지 않고, 줄을 잇거나 나누지 않는다(`return`의 값은 그 줄에서 시작한다). 줄은 둘러싼 블록과
  괄호마다 한 단계(`tabSize`칸, `insertSpaces`가 false면 탭 하나) 들여 쓰고, 연산자나 이어지는 단어로 끝난 줄 다음은
  한 단계 더 들여 쓴다. 줄 머리의 `end`·`else`·`elseif`·`monitor`와 닫는 괄호는 연 줄의 들여쓰기로 돌아간다. 토큰
  사이는 한 칸이고, 괄호 안쪽, `.`·`..` 양옆, `$`·`::` 뒤, `,`·`:` 앞, 이름과 그 `(`·`::` 사이, 단항 `-` 뒤에는 띄우지
  않는다. 코드 뒤의 주석은 되도록 제 열을 지킨다. 빈 줄은 연달아 하나까지, 맨 앞에는 없고, 문서 끝은 줄바꿈으로
  끝났으면 줄바꿈 하나로 끝난다(`insertFinalNewline`이면 늘). lexer가 멈추는 문서 — 열린 채 끝난 문자열이나 블록
  주석, 어떤 토큰도 시작하지 않는 문자 — 에는 `null`을 준다.

문서는 통째로 동기화하고(`textDocumentSync.change` 1. 클라이언트가 그래도 보내는 부분 변경도 적용한다), 위치는 LSP
기본인 UTF-16 코드 단위로 센다. import는 실행과 같은 규칙으로 찾는다: `--module-root <dir>`, 없으면
`initializationOptions.moduleRoot`, 그것도 없으면 문서의 디렉터리. 다만 문서의 이름과 디렉터리들이 `import`에 쓸 수
있는 이름이면, 위의 디렉터리 가운데 문서의 import를 더 많이 찾는 가장 가까운 곳을 쓴다: `util/report.tee`는 `util`이 들어
있는 디렉터리에서 `util.config`를 import하는 모듈이고(명세 v0.47.0), 바로 실행하려면 `--module-root`가 필요하다.
자동완성, 함수 파라미터 안내, hover, 정의로 이동은 편집기에 열린 모듈을 저장 여부와 상관없이 편집기에 있는 대로
읽는다(진단은 실행처럼 파일을 읽는다). `shutdown` 뒤 `exit`이면 종료 코드 0, `shutdown` 없는 `exit`이나 입력 끝이면
1이다.

편집기의 클라이언트는 ProperTee 문서에 `propertee2 --lsp`를 띄우고, 여느 언어 서버처럼 `didOpen`/`didChange`를 보내고
진단을 읽는다. 강조에는 바뀔 때마다 `textDocument/semanticTokens/full`을 요청해 legend의 종류를 자기 색에 대응시키고,
파라미터 안내에는 `(`와 `,` 뒤에 `textDocument/signatureHelp`를 요청한다. flatcode(1.19부터)는 런타임에 `--lsp`가
있으면 `.tee` 문서에 이렇게 하고, 서버가 hover·정의로 이동·포맷팅을 주면 그것을 쓴다.

### 환경 변수

| 변수 | 읽는 곳 | 의미 |
|---|---|---|
| `PROPERTEE_STACK_MB` | `propertee2` | 모든 인터프리터 스레드의 스택(MiB). 기본 64, 최소 4 — 더 작은 값은 경고 뒤 4로 올리고, 잘못된 값은 경고 뒤 무시한다. 함수 호출은 스택 크기와 상관없이 64단계까지만 중첩된다. 스택이 작으면 단계마다 블록이 깊게 중첩된 재귀만 같은 `Function calls exceeded maximum depth (N). …` 에러로, 닿은 깊이를 적고 더 일찍 멈춘다 |
| `TZ` | `propertee2`, `SystemClock` | `DATE`/`TIME`의 시간대(없으면 `/etc/localtime`, 그것도 없으면 UTC) |
| `CARGO_TARGET_DIR` | `build-linux.sh`, `build-wasm.sh`, `tools/diff-run.sh` | cargo의 target 디렉터리(빌드 스크립트는 `CARGO_BUILD_TARGET_DIR`과 `build.target-dir`도 따른다) |
| `PROPERTEE_WASM_KEEP_NAMES=1` | `build-wasm.sh` | wasm 함수 이름 섹션 유지(트랩 스택이 읽힌다) |
| `PROPERTEE_CONFORMANCE_REPEAT` | `tests/conformance.rs` | fixture마다 N번 반복 |
| `PROPERTEE_WASM`, `NODE` | `cargo test -p propertee-wasm` | Node 하네스가 쓸 wasm 파일(기본 `dist/wasm/propertee.wasm`)과 Node 실행 파일 |
| `PROPERTEE_WASM_HEAVY=1` | `web/test/engine-checks.mjs` | 4 GiB 메모리 부족 검사까지 실행 |
| `PROPERTEE_JAR_CMD`, `PROPERTEE2_BIN` | `tools/diff-run.sh` | 참조 명령과 바이너리 |

스크립트는 `ENV(name)`으로 프로세스 환경 변수를 읽는다.

## 값: 공유되는 컨테이너, Java가 복사하는 곳에서만 복사

명세는 순수한 값 의미를 적는다("All assignments produce a deep copy of the right-hand side. Modifying a
variable never affects any other variable"). Java 런타임의 실제 동작은 그 문장보다 세밀하다(propertee-js와
첫 Java 구현체도 컨테이너를 공유한다): 객체와 배열은 정체성이 있는 컨테이너이고, 읽기(변수, `::x`, 멤버·원소, 함수의
반환값, `OK`·`UNWRAP`처럼 인자를 돌려주는 빌트인)는 살아 있는 그 컨테이너를 넘기며, 깊은 복사는 복사 지점에서만
한다:

- 모든 저장: 변수·멤버·원소에 대입, 매개변수, 프로퍼티 승격;
- 루프가 도는 컬렉션, 루프가 시작할 때(명세 v0.48.0; 결과가 같을 때는 원소를 차례가 올 때 하나씩 복사한다);
- 스레드 인자(평가하는 대로 하나씩), 전역의 `multi` 스냅샷, monitor가 잡는 컬렉션, 결과에 담기는 스레드의 값;
- 모듈 경계를 넘는 반환과 외부 함수의 반환, 디버거 step의 반환값, 복사하는 빌트인(`PUSH`, `CONCAT`,
  `SLICE`, `VALUES`, `ENTRIES` 등);
- 호스트 경계에서는 값을 materialize한다(`FILE_LINES` 배열은 통째로 읽는다).

복사 지점 사이에서는 한 컨테이너를 고친 것이 그것을 가진 모든 곳에 보인다:

```
a = [1, 2]
function m() do
    ::a.1 = 99
    return 0
end
PRINT(a, m())           // [ 99, 2 ] 0: 인자 a는 살아 있는 컨테이너다
```

이 런타임은 jar와 똑같이 동작한다(`tests/alias/`의 별칭 스크립트는 jar의 출력을 기록한 것이다). 명세의 문장과 jar가
어긋나는 곳에서는 jar를 따르고, 명세 수정안은 [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) (f)에 있다. 대입은 명세대로 여전히
복사한다: `b = a` 뒤의 `b.1 = 5`는 `a`를 바꾸지 않는다. 임베더에게도 같은 규칙이다
([`docs/embedding.md`](docs/embedding.md)): `Value`를 clone하면 컨테이너를 공유하고, `Value::deep_copy()`가
독립된 복사본을 만든다.

## 임베딩

```rust
use propertee_core::value::format;
use propertee_core::{Engine, EngineError, Obj, Value};

fn main() -> Result<(), EngineError> {
    let mut engine = Engine::new();
    engine
        .register_external("GET_BALANCE", |args| match args.first().and_then(Value::as_str) {
            Some("alice") => Ok(Value::Int(3000)),
            _ => Err("account not found".to_string()),
        })
        .expect("not an interpreter-dispatched name");
    engine.set_ignored_functions(["SHELL"]);

    let mut props = Obj::new();
    props.insert("width", Value::Int(100));
    let script = r#"
r = GET_BALANCE("alice")
PRINT("balance", r.value, "width", ::width)
return {"ok": r.ok}
"#;
    let outcome = engine.execute(
        script,
        &props,
        Box::new(|line| println!("{line}")),
        Box::new(|line| eprintln!("{line}")),
    )?;
    println!("result: {}", format::json(&outcome.result()?)?);
    Ok(())
}
```

`balance 3000 width 100`과 `result: {"ok":true}`를 찍는다. 외부 함수의 값은 `Result.ok(value)`, `Err(message)`는
`Result.error(message)`가 된다. 코어는 stdout·stderr에 직접 쓰지 않고 출력은 두 sink로만 나간다.

[`docs/embedding.md`](docs/embedding.md)에 `floe/rust`에서의 path dependency(크레이트를 vendor하는 워크스페이스
포함), 기능(`regex`, `shell`), blocking 진입점과 poll 진입점, 값과 별칭(컨테이너 핸들, `deep_copy`), 호스트
trait(플랫폼·시계·모듈 리졸버·태스크 러너), 세 종류의 외부 함수, 중단, 세션, 디버거 API, 스레드 안전성을
정리했다.

## WebAssembly와 플레이그라운드

```sh
sh build-wasm.sh                       # -> dist/wasm/propertee.wasm, dist/wasm/propertee.js (+ .sha256)
python3 -m http.server 8000            # 저장소 루트에서
# http://localhost:8000/web/playground/ 를 연다
```

플레이그라운드에는 별도 빌드 단계가 없고 HTTP 서버만 있으면 된다(`fetch`는 `file://`를 읽지 못한다).
엔진은 `index.html` 옆(배포 배치: `dist/wasm/propertee.js`와 `propertee.wasm`을 옆에 복사)이나 위의 저장소
배치에서 찾는다. 온라인 플레이그라운드 https://flatide.github.io/propertee2-rust/ 는 배포 배치다:
`.github/workflows/pages.yml`이 페이지나 `dist/wasm/`이 바뀔 때마다 `main`에서 올린다. `.sha256`을 검사할 뿐
빌드하지 않으므로, 엔진을 바꾸려면 새 `dist/wasm/`을 커밋한다.

글루는 브라우저와 Node에서 같은 ES 모듈이다:

```js
import { load } from './propertee.js';
const pt = await load();            // 글루 옆의 ./propertee.wasm, 또는 URL·경로·바이트·Response
const run = pt.createRun('PRINT("hi", 1 + 2)', {}, { out: line => console.log(line) });
const outcome = await run.done;     // { ok: true, result, returnValue, hasExplicitReturn } 또는 { ok: false, error, handler? }
```

스크립트에 `onerror` 핸들러가 있는 run이 실패하면 outcome에 `error` 옆으로 `handler`가 붙는다:
`{ kind: 'returned' | 'failed' | 'stopped', value, error? }` — 핸들러가 돌려준 값(돌려주지 않았으면 `{}`)과,
핸들러가 실패했으면 그 에러. 엔진은 핸들러가 돌기 전에 원래 에러를 `err`에 `Runtime error: …`로 썼으므로, run의
에러를 직접 보여 주는 호스트는 `handler`가 있는 outcome을 건너뛴다. 에러·검증 결과·디버거 정지의 줄과 열은 1부터
센다(ABI 리비전 2).

엔진에는 파일 시스템·환경 변수·네트워크·프로세스가 없다. 파일, `ENV`, HTTP, 외부 함수, 디버거 연산은
모두 `createRun`에 넘긴 호스트 객체에 대한 요청이다(HTTP 기본값은 `fetch`라 브라우저에서도 `https`가 되고
CORS 제약을 받는다). run마다 새 인스턴스를 쓰므로 트랩은 그 run만 끝낸다. 여기서도 함수 호출은 64단계까지만
중첩된다(`cfg.maxCallDepth`). 인터프리터가 JavaScript 엔진의 스택 위에서 재귀하므로 poll마다의 스택
예산(`cfg.stackBudget`, 256 KiB; 스택이 더 작은 브라우저 워커에서는 글루가 기본으로 160 KiB를 준다 —
`stackBudget: 'auto'` 로드 옵션)이 단계마다 너무 깊게 중첩된 재귀를 그 스택이 넘치기 전에 같은 깊이 에러로
끝낸다(`if` 블록 10겹 안의 `x = f(n - 1)`은 여전히 64까지 가고, 64겹 안에서는 21에서 멈춘다. 루프는 단계당
비용이 더 커서 loop 10겹 안의 `return 1 + f(n - 1)`은 53에서 멈춘다). 값 안의 객체는 기본으로
평범한 JS 객체로 호스트에 가서 정수 같은 키가 먼저 오고, `load(source, { ordered: true })`(플레이그라운드의
모드)는 스크립트 순서의 Map으로 디코딩한다. PT-JSON 텍스트(`outcome.resultJson`, 외부 함수의 `argsJson`,
정지의 `snapshotJson`)는 두 모드 모두 순서를 지킨다. ABI, 설정 키, 호스트 계약은
[`crates/propertee-wasm/ABI.md`](crates/propertee-wasm/ABI.md)에, 크기와 측정값은 [`BUILD.md`](BUILD.md)에
있다.

## 테스트

```sh
cargo test --workspace                                                # 모든 crate (테스트 1,748개, ignore 4개)
cargo test -p propertee-core --test conformance                       # fixture 198개: 실시간·가상 시계, poll 예산 1-16
PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance
cargo test -p propertee-core --test conformance f066_sort             # fixture 하나
sh build-wasm.sh
node web/test/wasm-conformance.mjs --repeat 5 --clock both            # Node에서 글루를 거쳐 fixture 실행
node web/test/wasm-conformance.mjs --smoke                            # ABI·글루·플레이그라운드·엔진 검사
node web/test/playground-samples.mjs                                  # 플레이그라운드 샘플 26개 vs jar 출력
tools/diff-run.sh crates/propertee-core/tests/fixtures                # jar와 바이너리 비교
```

`cargo test -p propertee-wasm`은 `node`가 있으면 `dist/wasm/propertee.wasm`으로 Node 하네스를 돌린다(직접
빌드하지는 않는다). 다른 Node 하네스는 [`BUILD.md`](BUILD.md)에 있다.

`tools/diff-run.sh [-j "JAR_CMD"] [-b BIN] [-n JAR_RUNS] [-t TIMEOUT] [-o RESULTS_DIR] PATH...`는 `.tee`
파일마다(디렉터리는 재귀로 찾는다) 그 파일의 디렉터리에서 stdin을 `/dev/null`로 두고 jar로 `JAR_RUNS`번
(기본 3), 바이너리로 한 번 실행한 뒤 stdout·stderr·종료 코드를 비교한다. 결과는 `SAME`, `DIFF`,
`JAVA-NONDETERMINISTIC`(jar 실행끼리 다름), `TIMEOUT`(실행당 기본 60초) 중 하나이고, `SAME`이 아닌 경우의
출력은 `.scratch/diff-run/` 아래에 남는다. `DIFF`가 하나라도 있으면 종료 코드 1이다. 기본 jar 명령은 이
저장소 기준 `/opt/homebrew/opt/openjdk@25/bin/java -jar ../propertee2-java/dist/propertee2.jar`이고, 다른
환경에서는 `PROPERTEE_JAR_CMD`나 `-j`로 바꾼다. 스크립트를 여러 번 실행하므로 부수효과가 있는 스크립트에는
쓰지 않는다.

## propertee2-java와의 차이

fixture 198개는 그대로 통과하고, 차이는 그 바깥에서만 드러난다. id가 붙은 전체 목록은
[`docs/conformance-tests.md`](docs/conformance-tests.md#rust-차이)에 있다. 요약:

- **Java의 스택이 먼저 바닥나는 깊은 중첩.** 함수 호출은 두 런타임 모두 64단계까지만 중첩되고, 65번째 호출은
  같은 위치의 같은 런타임 에러다. 호출 단계마다 블록이 많이(약 64겹부터, JIT와 부하에 따라) 중첩되어 있으면
  jar는 64단계 전에 스택이 넘쳐 `StackOverflowError`로 죽고, 이 런타임은 네이티브에서 64단계까지 간다. 스택을
  줄이거나(`PROPERTEE_STACK_MB`) 호스트가 상한을 올렸으면 넘치는 대신 같은 깊이 에러로, 닿은 깊이를 적고
  끝낸다(R-VAL-2).
- **구문 중첩에 상한이 있다.** 규칙 400단계(문장 수준에서 괄호 198겹, 블록 132겹, `+` 398항)보다 깊은 입력은
  구문 에러다. Java는 그런 입력도 파싱한다(R-VAL-3).
- **정규식**은 Java 문법을 `regex` crate 위에서 실행한다. 선형 시간이지만 전후방 탐색, 역참조, atomic 그룹,
  possessive 수량자는 `<FN>() unsupported regex pattern: …`로 거부하고, 드문 구성 몇 가지(뒤에 패턴이 더 오는
  `$`, 빈 문자열에 매치할 수 있는 그룹의 반복, 결합 문자 뒤의 `\b`, surrogate 쌍의 두 반쪽 사이의 매치)는 다르게
  매치한다(R-BI-1).
- **기본 플랫폼에는 HTTPS가 없다.** `https://`는 `HTTP request failed: https is not supported by the default
  platform`이다. 임베더는 자기 `PlatformProvider`를 쓰고, wasm 엔진은 `fetch`를 쓴다(R-HOST-1).
- **wasm 엔진은 호스트 요청으로만 밖과 닿는다**(파일, `ENV`, HTTP, 외부 함수, 디버거). HTTP에는 `fetch`
  자체의 제약이 따른다(R-WASM-1, R-WASM-2).
- **jar가 잡히지 않은 JVM 예외로 죽는 곳**(스택 넘침, 잘못된 경로, 메모리 부족, Java의 가장 긴 문자열(UTF-16
  code unit 2,147,483,647개)보다 긴 문자열(R-VAL-12), 규약을 깨는 정렬 비교, 자릿수 반올림이나 범위 경계에 쓴
  무한대 소수 리터럴 등)에서 이 런타임은 평범한 에러를 내거나 성공한다. `multi` 워커 안에서는 jar가
  죽지 않고 0.47.0부터 그 실패를 그 워커의 에러로 알리는데, 문구가 이 런타임과 달라 그런 스크립트는 거기서도
  결과가 다르다(R-GEN-1).
- **언어 서버.** `propertee2 --lsp`(편집기용 진단, 시맨틱 토큰, 자동완성, 함수 파라미터 안내, hover 도움말, 정의로
  이동, 코드 포맷팅)는 이 빌드에만 있다.
  jar는 `unknown option: --lsp`로 거부한다. CLI 테스트를 jar에 대고 돌릴 때는 jar의 사용법에 `--lsp` 줄을 넣고
  비교한다(R-CLI-11).
- **출력이 아니라 성능:** 깊고 좁은 구조를 거듭 복사하면 jar보다 상수 배 느리고(작은 컨테이너의 사슬에서
  3.4–4.1배, 0.1.0에서 측정; R-VAL-11), 깊은 재귀를 번갈아 도는 `multi` 워커는 바톤을 넘길 때마다 호출 깊이에
  비례하는 비용을 치르지만, 깊이 상한 64 덕분에 그 비용은 작다(R-CONC-5).
- 그 밖의 작은 차이: 중단하면 호스트 작업에 막힌 논리 스레드가 바로 풀리고 실행 중인 `SHELL` 프로세스가
  죽는 것, 디버거에서 식을 평가하는 동안 나머지 프로그램이 멈춰 있는 것, 자기 자신을 담은 값(`FILE_LINES`
  배열로만 생긴다)이 스택 넘침 대신 에러가 되는 것, 객체 키나 에러 메시지로 쓴 surrogate 쌍의 반쪽이 `?`가
  되는 것(문자열 값은 Java처럼 반쪽을 그대로 담는다 — R-VAL-5). 그리고 터무니없는 `LIST_DIR` 패턴 몇 가지,
  시간대, HTTP 헤더, `--version`, 로캘을 타지 않는 출력(UTF-8, 대소문자 변환, `:list`의 줄 번호)에서도 조금
  다르다.

## 문서

- [`BUILD.md`](BUILD.md) — Linux 서버용 릴리스 빌드(폐쇄망에 반입할 것)와 wasm 빌드
- [`docs/embedding.md`](docs/embedding.md) — `propertee-core` 임베딩(영문)
- [`docs/conformance-tests.md`](docs/conformance-tests.md) — conformance 스위트와 Rust 차이
- [`crates/propertee-wasm/ABI.md`](crates/propertee-wasm/ABI.md) — wasm ABI와 글루(영문)
- [ProperTee `LANGUAGE.md`](https://github.com/flatide/ProperTee/blob/main/LANGUAGE.md) — 언어 명세(영문; 이 런타임은 v0.40.0을 구현한다)
- [`docs/PORTING_PLAN.ko.md`](docs/PORTING_PLAN.ko.md) — 처음의 포팅 계획(역사 문서)
- [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) — 릴리스 결정 사항과 남은 수동 확인
- [`CHANGELOG.md`](CHANGELOG.md)

## 라이선스

BSD 3-Clause License. [`LICENSE`](LICENSE) 참고.

빌드 산출물에는 서드파티 코드도 들어 있다: crates.io의 크레이트 5개와 Rust 표준 라이브러리, 그리고 정적 Linux
바이너리(x86_64, aarch64)에는 LLVM libunwind와 musl libc. 그 라이선스 고지는 [`THIRD-PARTY-NOTICES`](THIRD-PARTY-NOTICES)에
있고, `build-linux.sh`와 `build-wasm.sh`가 산출물 옆(`dist/`, `dist/wasm/`)에 복사한다 — 배포할 때 함께
넘긴다. `tools/third-party-notices.py`가 `Cargo.lock`이 고정한 크레이트의 라이선스 파일과 Rust 툴체인의 고지로 만든다. Rust
툴체인에는 musl 자신의 `COPYRIGHT` 파일이 없으므로, 정적 바이너리를 넘기기 전에
`python3 tools/third-party-notices.py --musl-copyright <musl 1.2.5의 COPYRIGHT>`로 넣는다 — `sh build-linux.sh`
전에 돌리거나, 뒤에 돌렸다면 `sh build-linux.sh`를 다시 돌린다(도구는 루트의 파일만 고치고, 스크립트가 그것을
`dist/`로 복사한다).
