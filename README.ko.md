# propertee-rust

[English](README.md)

`propertee-rust`는 [ProperTee](https://github.com/flatide/ProperTee) 스크립트 언어의 Rust 런타임이다.
[`propertee2-java`](https://github.com/flatide/propertee2-java) Release 0.50.0(HEAD `d5ac487`)과 그 뒤의
명세 v0.39.0 작업(아직 릴리스 전)을 옮긴 것으로, 언어 명세 **v0.39.0**을 구현한다
([`docs/LANGUAGE.md`](docs/LANGUAGE.md)는 명세의 byte 사본).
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

**릴리스 전**(2026-11-30): 언어 명세 v0.39.0 — `STOP_THREAD`, `KILL_THREAD`와 `on stop` 블록으로 `multi` 블록의
스레드를 끝낸다 — 을 Java 런타임의 Release 0.50.0 뒤 작업(아직 릴리스 전)을 따라 구현했다. crate는 아직 0.3.0이고
`dist/wasm/`은 이 소스로 빌드했다([`CHANGELOG.md`](CHANGELOG.md); 정할 것은
[`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) (i)). 2026-11-30에 그 Java 작업으로 빌드한 jar와 비교했다:

- **Conformance:** fixture 183/183이 byte 단위로 일치한다. 네이티브(`tests/conformance.rs`의 테스트 186개, 5회
  반복, 병렬과 스레드 하나)와 wasm32(실시간·가상 시계, 1,830 run에서 검사 366/366) 모두이고, CLI로도 release
  바이너리가 스크립트 185개 모두에서 jar와 같은 것을 찍는다(`tools/diff-run.sh`).
- **파서와 로드 시점 검사:** 말뭉치 156,597개 입력(새 `on stop` 입력 포함)의 트리·위치·로드 시점 판정·결정 기록이
  jar와 같다([`tools/ast/`](tools/ast/README.md)).
- **테스트:** 워크스페이스의 테스트 1,551개가 통과한다(doctest 18개 포함, 4개는 제외). CLI·REPL·디버거 콘솔
  시나리오(246개)는 jar에 대고 돌려도 통과한다.
- **jar와의 차등 실행:** 생성한 프로그램 245개(실행 중·대기 중·끝난·중첩된 스레드의 멈춤, 워커와 monitor에서,
  값을 돌려주고 실패하고 기다리고 다른 스레드를 멈추는 `on stop` 블록, 로드 시점 거부), 경계 사례 스크립트 10개,
  실제 `SHELL` 프로세스(명령과 그것이 띄운 프로세스가 둘 다에서 죽는다), REPL·디버거 기록 6개에서 차이가 없다.
  Java 코드와 줄 단위로 대조하고 스크립트 약 40개를 더 돌린 독립 리뷰가 fixture 밖의 네 가지를 찾았다. 셋은
  고쳤고 하나는 문서에 적었다: 디버거에서 평가한 코드가 만난 멈춤이 이제 jar처럼 그 자리에서 정지를 끝내고, quit과
  중단이 그보다 앞선다; 스펙에 늦게 더해진 호스트의 워커 멈춤을 넣었다(`ThreadStopHandle`); kill한 명령의
  프로세스는 이제 `kill` 하나로 신호를 받고 jar의 순서대로 셸이 마지막이다; 짝 없는 surrogate 스레드 키는 문서에
  적었다(R-VAL-5).

**0.3.0**(2026-11-29). propertee2-java를 Release 0.47.0에서 0.50.0까지(명세 v0.37.0에서 v0.38.0까지) 따라간
판이다: `HAS_KEY(obj, key, ...)`가 여러 키를 따라 중첩된 데이터 안으로 들어가고, `GET(obj, key, ...)`이 없을 수도
있는 값을 Result로 읽는다(명세 v0.38.0, Java 0.50.0). 디버거 콘솔에서는 `:list`로 멈춘 줄 주변의 소스를 볼 수
있고(Java 0.49.0), `--show-shell`을 주면 `SHELL` 명령이 찍는 것이 실행 중에 보인다(Java 0.48.0;
[`CHANGELOG.md`](CHANGELOG.md)). 2026-11-29에 macOS arm64에서 OpenJDK 25.0.4.1(Homebrew)의 0.50.0 jar와 비교해
측정했다:

- **Conformance:** fixture 175/175가 byte 단위로 일치한다. 네이티브와 Node 위의 wasm32 모두, 실시간 시계와
  가상 시계에서(네이티브는 `tests/conformance.rs`의 테스트 178개, wasm32는 fixture마다 3회 반복한 검사
  350/350을 1,050 run에서). CLI로도 release 바이너리가 모든 fixture에서 jar와 같은 것을 찍는다(`tools/diff-run.sh`:
  모듈 파일 2개를 포함한 스크립트 177/177).
- **파서:** 0.47.0 이후 문법은 바뀌지 않았다. fixture 파일 177개(새 fixture 셋 포함)에서 이 런타임의 파서는
  jar의 ANTLR 파서로 만들어 저장해 둔 트리·위치·로드 시점 판정·결정 기록과 같은 것을 내고
  (`tests/parser_fixtures.rs`), 0.50.0 jar도 저장해 둔 기준을 byte 단위로 그대로 다시 낸다. 0.2.0 때의 말뭉치 비교
  (입력 139,792개, 확장 말뭉치 포함 1,665,276개; [`tools/ast/`](tools/ast/README.md))는 다시 돌리지 않았다.
- **테스트:** 워크스페이스 테스트 1,525개(문서 테스트 18개 포함)가 통과한다(`cargo test
  --workspace`; 4개는 ignore — 차등 도구의 도우미 셋과 JDK·jar가 필요한 테스트 하나). CLI·REPL·디버거 콘솔
  시나리오는 0.50.0 jar 자체에 대고 돌려도(`PROPERTEE2_CMD`) 통과한다.
- **jar와의 차등 테스트**(이번 갱신, stdout·stderr·종료 코드 비교): 중첩된 객체·배열·Result·JSON 데이터·`FILE_LINES`
  배열에 `HAS_KEY`와 `GET`을 177,106번 부르는 생성 프로그램 8,000개(7,763개가 같고, 나머지 237개는 워커가
  `FILE_LINES` 배열을 읽을 때의 `[THREAD ERROR]` 줄 순서만 다르다 — R-CONC-3), 같은 8,000개를 wasm 빌드로(네이티브와
  모두 같다), 컨테이너 22종에 대한 호출 10,912번; 멈춘 곳 7,540군데에서 `:list`를 쓴 REPL 세션 710개(707개가 같고,
  3개는 문서에 적은 디버거 차이 R-DBG-1); 스크립트 35개를 모드 7가지로 돌린 `--show-shell` 245회와 함께 도는 명령
  셋; 그리고 바뀐 코드를 Java 코드와 한 줄씩 대조하고 `HAS_KEY`·`GET` 호출 11,200번, `--show-shell` 약 20회, REPL
  세션 14개를 더 돌린 독립 검토. 이번 갱신의 결함인 차이는 없었고, 검증이 찾은 예전부터의 차이 둘은 이제 문서에
  있다(R-HOST-7, R-DBG-1).
- **자원**(release 빌드, JDK 25의 `java -jar propertee2.jar`와 비교): CLI로 돌린 `PRINT("hello")`가 3.4–3.7 ms 대
  83–114 ms 걸리고(40회와 20회의 중앙값, 2026-11-17·18에 다섯 번, load average 약 5; 0.2.0에서 잰 값) 최대 RSS는
  3.9 MB 대 66 MB다. macOS 바이너리는 약 3.9 MB(strip하면 3.3 MB), 정적 musl 빌드는 약 4.7 MB다(둘 다
  `build-linux.sh`로 빌드한 것). `propertee.wasm`은 약 1.89 MB(`gzip -9` 647 KB).

0.2.0은 propertee2-java를 0.35.0에서 0.47.0까지(명세 v0.26.0에서 v0.37.0까지) 따라간 판이었다: `on error`와
`otherwise`, 모든 런타임 에러의 위치, ±9,007,199,254,740,991까지의 정수, 유한한 소수, 자릿수 반올림,
`FORMAT`·`PRINTF`·`TEXT`·`ALIGN_*`, 정규식 매치 객체, `LIST_DIR` 패턴, 엄격한 JSON, UTF-16 code unit으로 세는
문자열, 호출 깊이 64. 그때 0.47.0 jar와 JSON 텍스트 779,550개(`JSON_PARSE`)와 2,118,565개(JSON 파서), 수 관련
2,911,971건, 정규식 381,869건, 파서 입력 139,792개, 목록 빌트인으로 돌린 `LIST_DIR` 패턴 19,997개(이름 판정 약
2,780만 번)와 JDK의 매처에 직접 물은 패턴 410,168개(판정 4,551만 번), 문자열 사례 32,800건, CLI 스크립트 1,566개와 REPL·디버거 콘솔 세션 766개, 그리고 독립 검토 한 회차의 5,261건으로
비교해 검증했다. 0.1.0도 0.35.0 jar와 같은 방식으로 검증했다([`CHANGELOG.md`](CHANGELOG.md)).

사람이 아직 확인하지 않은 것: Safari와 Firefox에서의 플레이그라운드, 바이너리를 쓰는 실제 VS Code 세션, Linux
호스트에서의 Linux 바이너리(musl 빌드는 macOS에서 교차 빌드했고, gnu 빌드는 Linux 빌드 머신이 필요하다), 그리고
실제 터미널에서의 `--show-shell`과 `debug>`의 `:list`(둘 다 파이프와 의사 터미널로 jar와 비교했다). 0.2.0
플레이그라운드는 macOS의 Chrome 154에서 확인했지만, 사람이 아니라 그 갱신을 이끈 에이전트(Claude)가 브라우저
자동화로 했다: 모든 샘플, `on error` 핸들러와 그 안에서의 Stop, 1부터 세는 열, 디버거, 영어·한국어 도움말, 넓은
문자의 줄 맞춤, 메인 스레드와 전용 워커의 스택 예산. 0.3.0에서 플레이그라운드는 함수 설명과 강조할 빌트인
목록(`HAS_KEY`, `GET`)만 바뀌었고, 이는 브라우저가 아니라 Node의 페이지 하네스로 확인했다. [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md)
참고.

## 저장소 구성

| 경로 | 내용 |
|---|---|
| `crates/propertee-core/` | 런타임 라이브러리: `parser/`, `value/`, `builtin/`, `coop/`(실행기), `interp/`(인터프리터, `Engine`, 세션, 디버거), `host/`, `module/`, `task/`; `tests/`에 `conformance.rs`와 fixture 183개(`tests/fixtures/`) |
| `crates/propertee-cli/` | `propertee2`: 스크립트 모드, REPL, 디버거 콘솔, DAP 서버, 파일 모듈 리졸버 |
| `crates/propertee-wasm/` | wasm 엔진(C ABI, wasm-bindgen 없음). [`ABI.md`](crates/propertee-wasm/ABI.md)가 글루와의 계약 |
| `web/` | `propertee.js`(글루), `playground/index.html`, `test/*.mjs`(Node 하네스) |
| `dist/` | 빌드 산출물: `build-wasm.sh`의 `wasm/`(`propertee.wasm`, `propertee.js`, `.sha256`), `build-linux.sh`의 `propertee2-*` 바이너리 |
| `docs/` | `LANGUAGE.md`(명세 v0.39.0), `conformance-tests.md`, `embedding.md`, `m9-decisions.ko.md`, `PORTING_PLAN.ko.md`(역사 문서) |
| `tools/` | `ast/`(ANTLR와의 파서 비교), `diff-run.sh`(jar와 바이너리 비교), `third-party-notices.py`(`THIRD-PARTY-NOTICES` 생성) |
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
macOS에서도 교차 빌드되는 완전 정적 musl 빌드)과 wasm 빌드는 [`BUILD.md`](BUILD.md)에 있다.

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

`propertee2 [-p <json-object>] [--module-root <dir>] [--show-shell] [-i | --result-only] [script.tee] [args...]`

| 옵션 | 동작 |
|---|---|
| `-p`, `--props <json>` | 호스트가 주입하는 프로퍼티(JSON 객체). 스크립트에서 `::name`과 `_PROPS` |
| `--result-only` | 스크립트의 결과값만 JSON 한 줄로 찍는다(최상위 `return` 값, 없으면 마지막 `result` 전역, 둘 다 없으면 `{}`). `PRINT` 출력은 버리고 stderr는 그대로 두며, 런타임 에러는 stderr에 쓰고 종료 코드 1이다. 그때는 스크립트의 `on error` 핸들러가 돌려준 값이 결과다 |
| `--show-shell` | `SHELL` 명령이 찍는 것 — 명령의 stdout과 stderr를 바이트 그대로 — 을 실행 중에 stderr에도 줄 단위로 쓴다(`multi` 블록에서 함께 도는 명령들의 줄은 섞이지 않고 차례로 나오며, 줄바꿈 없이 끝난 마지막 줄에는 줄바꿈을 붙인다). `SHELL`이 돌려주는 값과 stdout은 옵션이 없을 때와 같으므로 `> out.txt`와 `--result-only`는 그대로 동작한다. 그 값을 찍는 스크립트라면 터미널에서 두 번 보인다. 스크립트 모드와 REPL에서 쓴다 |
| `-i`, `--interactive` | 스크립트를 REPL 세션에서 실행한 뒤(그 안의 `debug` 문이 멈춘다) 그 상태로 REPL에 남는다 |
| `--module-root <dir>` | `import`의 루트(기본: 스크립트의 디렉터리, REPL은 현재 디렉터리). `import util.file`은 `<root>/util/file.<N>.tee` 중 가장 큰 N, 없으면 `file.tee`를 읽는다 |
| `--dap` | stdin/stdout 위의 Debug Adapter Protocol 서버. 스크립트는 `launch` 요청으로 받는다 |
| `-v`, `--version` | `propertee2 0.3.0 (<빌드 종류>)`(`macos`, `gnu`, `musl-static`)를 찍고 끝낸다 |
| `-h`, `--help` | 사용법을 찍고 끝낸다 |

옵션은 스크립트 경로 앞에 둔다. 경로 뒤의 인자는 모두 `_ARGS`가 된다. 스크립트 없이 실행하면 REPL이
뜬다. `SHELL`은 설정 없이 동작한다(프로세스 안의 `/bin/sh -c` 실행기).

종료 코드는 Java CLI와 같다(Java 0.46.0, 명세 v0.37.0부터의 규칙):

| 코드 | 의미 |
|---|---|
| 0 | 실행이 끝까지 돌았다 |
| 1 | 실행이 실패했거나 거부됐다: 런타임 에러(스크립트의 `on error` 핸들러가 이어 돈 경우도), 로드 시점 거부, 구문 에러, 읽을 수 없는 파일, 잘못된 모듈 루트, DAP 스트림 실패 |
| 2 | 사용법 오류(메시지와 사용법을 stderr에). JSON 객체가 아니거나 표현할 수 없을 만큼 큰 수가 든 `-p` 값도 |

런타임 에러는 stdout(`--result-only`에서는 stderr)에 `Runtime error: Runtime Error at line L:C: <메시지>`로
찍히고, 줄과 열은 1부터 센다. 빌트인의 에러에는 그 호출의 위치가 붙는다. 스크립트에 `on error do … end`
핸들러가 있으면 이 줄을 먼저 찍고 그다음에 핸들러가 돈다(`_ERROR`가 실패를 알려 준다). 그래도 실행은 실패다(종료
코드 1). 로드 시점 규칙을 어긴 스크립트(import 바로 뒤가 아닌 `on error`, 같은 함수 본문에 루프가 없는
`break`·`continue`, 값이 다음 줄에서 시작하는 `return`)는 첫 문장을 실행하기 전에 같은 모양의 줄로 거부된다.

### REPL과 디버거 콘솔

```sh
$ echo 'FIND("abcd", "c")' | propertee2
[ 3 ]
```

전역 변수와 함수는 입력 사이에 유지된다. 블록이 닫히지 않으면 다음 줄로 이어지고(`...>`), 빈 줄을 넣으면 그 입력을
버리며, 입력이 표현식 문장으로 끝나면 그 값을 보여 준다(값이 `{}`이면 보여 주지 않는다). 명령: `:help`,
`:load <file>`(실행하지 않고 불러오기), `:run [file]`, `:debug [file]`(첫 문장에서 멈춘 채 실행), `:list [file]`,
`:b [line]` / `:bd [line]`(브레이크포인트), `:exit` / `:quit`(또는 Ctrl-D). 프롬프트와 배너는 stdin과 stdout이
모두 터미널일 때만 나온다.

`debug` 문이나 브레이크포인트에서 멈추면 그 범위에서 `debug>` 콘솔이 열린다. `:` 명령이 아닌 입력은 그 자리에서
평가되고(지역·전역 변수를 읽고 대입할 수 있다), `:c` 계속, `:n` 다음 문장(호출을 건너뜀), `:s` 호출 안으로, `:r`
현재 함수가 돌아올 때까지, `:w` 호출 스택과 위치, `:l`/`:list` 멈춘 줄과 그 앞뒤 다섯 줄(`>`가 멈춘 줄, `*`가
브레이크포인트; `:list all`은 소스 전체), `:vars`, `:globals`, `:b`/`:bd`, `:q` run 중단(REPL 세션 상태는
유지)이다. `:list`가 보여 주는 소스는 멈춘 문장이 들어 있는 소스 — 스크립트, import한 모듈, 함수를 입력한 그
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
(`_ARGS`)는 jar 때와 같이 동작한다.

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

- 모든 저장: 변수·멤버·원소에 대입, 루프 변수와 매개변수, 프로퍼티 승격;
- 스레드 인자(평가하는 대로 하나씩), 전역의 `multi` 스냅샷, monitor가 잡는 컬렉션;
- 모듈 경계를 넘는 반환과 외부 함수의 반환, 디버거 step의 반환값, 복사하는 빌트인(`PUSH`, `CONCAT`,
  `SLICE`, `VALUES`, `ENTRIES` 등);
- 호스트 경계에서는 값을 materialize한다(`FILE_LINES` 배열은 통째로 읽는다);
- 루프는 시작할 때 컬렉션 원소 목록의 얕은 복사를 돈다.

복사 지점 사이에서는 한 컨테이너를 고친 것이 그것을 가진 모든 곳에 보인다:

```
g = [{"a": 1}, {"a": 1}]
loop e in g do
    PRINT(e.a)          // 1, 그다음 99: 두 번째 원소를 제자리에서 고쳤다
    g.2.a = 99
end
a = [1, 2]
function m() do
    ::a.1 = 99
    return 0
end
PRINT(a, m())           // [ 99, 2 ] 0: 인자 a는 살아 있는 컨테이너다
```

이 런타임은 jar와 똑같이 동작한다(별칭 스크립트 242개가 같다). 명세의 문장과 jar가 어긋나는 곳에서는 jar를
따르고, 명세 수정안은 [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) (f)에 있다. 대입은 명세대로 여전히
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

스크립트에 `on error` 핸들러가 있는 run이 실패하면 outcome에 `error` 옆으로 `handler`가 붙는다:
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
cargo test --workspace                                                # 모든 crate (테스트 1,551개, ignore 4개)
cargo test -p propertee-core --test conformance                       # fixture 183개: 실시간·가상 시계, poll 예산 1-16
PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance
cargo test -p propertee-core --test conformance f066_sort             # fixture 하나
sh build-wasm.sh
node web/test/wasm-conformance.mjs --repeat 5 --clock both            # Node에서 글루를 거쳐 fixture 실행
node web/test/wasm-conformance.mjs --smoke                            # ABI·글루·플레이그라운드·엔진 검사
node web/test/playground-samples.mjs                                  # 플레이그라운드 샘플 25개 vs jar 출력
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

fixture 183개는 그대로 통과하고, 차이는 그 바깥에서만 드러난다. id가 붙은 전체 목록은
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
- [`docs/LANGUAGE.md`](docs/LANGUAGE.md) — 언어 명세 v0.39.0(영문)
- [`docs/PORTING_PLAN.ko.md`](docs/PORTING_PLAN.ko.md) — 처음의 포팅 계획(역사 문서)
- [`docs/m9-decisions.ko.md`](docs/m9-decisions.ko.md) — 릴리스 결정 사항과 남은 수동 확인
- [`CHANGELOG.md`](CHANGELOG.md)

## 라이선스

BSD 3-Clause License. [`LICENSE`](LICENSE) 참고.

빌드 산출물에는 서드파티 코드도 들어 있다: crates.io의 크레이트 5개와 Rust 표준 라이브러리, 그리고 정적 Linux
바이너리에는 LLVM libunwind와 musl libc. 그 라이선스 고지는 [`THIRD-PARTY-NOTICES`](THIRD-PARTY-NOTICES)에
있고, `build-linux.sh`와 `build-wasm.sh`가 산출물 옆(`dist/`, `dist/wasm/`)에 복사한다 — 배포할 때 함께
넘긴다. `tools/third-party-notices.py`가 `Cargo.lock`이 고정한 크레이트의 라이선스 파일과 Rust 툴체인의 고지로 만든다. Rust
툴체인에는 musl 자신의 `COPYRIGHT` 파일이 없으므로, 정적 바이너리를 넘기기 전에
`python3 tools/third-party-notices.py --musl-copyright <musl 1.2.5의 COPYRIGHT>`로 넣는다 — `sh build-linux.sh`
전에 돌리거나, 뒤에 돌렸다면 `sh build-linux.sh`를 다시 돌린다(도구는 루트의 파일만 고치고, 스크립트가 그것을
`dist/`로 복사한다).
