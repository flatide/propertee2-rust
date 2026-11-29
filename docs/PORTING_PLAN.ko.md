# propertee-rust 포팅 계획

> **기준선 이동(2026-11 덧붙임).** 이 계획의 기준선은 propertee2-java 0.35.0(스펙 v0.26.0, fixture 136개)이다.
> 0.2.0은 propertee2-java 0.47.0(스펙 v0.37.0, fixture 172개)을, 0.3.0부터는 0.50.0(스펙 v0.38.0, fixture 175개)을
> 따른다. 무엇이 바뀌었는지는 [`CHANGELOG.md`](../CHANGELOG.md)의 0.2.0과 0.3.0에, 그때 정한 것은
> [`m9-decisions.ko.md`](m9-decisions.ko.md)의 (g)와 (h)에,
> 남는 차이는 [`conformance-tests.md`의 "Rust 차이"](conformance-tests.md#rust-차이)에 있다. 아래의 판 번호·fixture
> 수와 착수 때의 결정은 그 시점의 것이다. 특히 문자열을 문자(code point) 단위로 센다는 결정(R-VAL-1)은 0.2.0에서
> 거두었고(이제 Java처럼 UTF-16 code unit을 센다 — m9 (g)1), 호출 깊이 상한은 Java처럼 64다((g)2). 아래
> 2026-10-20 덧붙임의 API 스케치도 0.2.0과 0.3.0에서 더 달라졌다: `EngineError`에 `on error` 핸들러가 돈 실패를 알리는
> `Handled { error, handler }`가 더해졌고((g)4), 0.3.0에서는 `DebugFrame`에 `source_text`가 더해졌으며((h)1),
> `SPEC_VERSION`은 `"0.38.0"`이다. 폐쇄망 vendor 빌드(D6)도 0.3.0에서 거두었다: 폐쇄망에는 실행 파일만 반입하므로
> `vendor/`를 뺐다((h)6).

> **역사 문서(2026-10-20 덧붙임).** 이 문서는 착수 시점(2026-10-15–19)의 포팅 계획이고, 몇 군데의
> 덧붙임(D3·D7 행 등) 말고는 고쳐 쓰지 않았다. 지금의 동작과 API는 코드(rustdoc)와
> [`m9-decisions.ko.md`](m9-decisions.ko.md)가 기준이다. Java와의 의도적인 차이는
> [`conformance-tests.md`의 "Rust 차이"](conformance-tests.md#rust-차이), wasm ABI는
> [`ABI.md`](../crates/propertee-wasm/ABI.md), 임베딩은 [`embedding.md`](embedding.md)에 있다. 이 계획과
> 달라진 주요 지점:
>
> - **D3 값 모델.** copy-on-write 스냅샷(`Clone`이 곧 deep copy)이 아니라 Java의 참조 의미론이다:
>   컨테이너는 정체성이 있는 공유·가변 핸들이고, 복사는 Java가 `Values.deepCopy`/`materialize`를 부르는
>   곳에서만 한다(W4b; D3 행의 덧붙임과 m9-decisions의 W4b 결정). §3.3의 `enum Value` 스케치도 지난 것이다.
> - **API 스케치.** `Step`은 `Done | Sleep(ms) | WaitHost`뿐이다. `Step::Aborted`는 없다: 중단된 run도
>   `Step::Done`까지 풀린 뒤 `finish`가 `EngineError::Aborted`를 돌려주고, wasm에서는 poll 코드 `-2`다.
>   `EngineError`는 `Syntax | Runtime | Aborted | DebugQuit`이다. `EngineError::Module`은 없고 import 실패는
>   `Runtime`이다. 호스트가 poll하는 핸들은 `Engine::start`의 `Execution`(세션은 `Session::start_eval`의
>   `SessionEval`)이고 `coop::Run`은 그 안의 실행기다. wasm의 export·import 목록은 ABI.md가 기준이다.
> - **`SPEC_VERSION`**은 `"0.26.0"`이다(§3.7의 `"0.25.0"`은 기준선을 0.35.0으로 올리기 전의 값이다).
> - **임베딩 소비처**는 rust-floe가 아니라 `floe/rust`다. rust-floe는 개발이 2026-08-23에 `floe/rust`로 옮겨
>   간 뒤의 동결 스냅샷이다. 폐쇄망 vendor 병합도 `cargo vendor` 재실행이 아니라 이 저장소에 동봉된 크레이트
>   5개를 소비자의 `vendor/`로 복사하는 방법이다(embedding.md, `BUILD.md`).
> - 이 파일은 `docs/PORTING_PLAN.ko.md`로 옮겼다(§4 배치도의 "이동 예정").

> `propertee2-java`(0.35.0, 스펙 v0.26.0)를 Rust로 포팅한다. 계획 작성 2026-10-15, wasm 목표 반영 2026-10-16, 착수·기준선 갱신 2026-10-19.
> 기준선은 `../propertee2-java` HEAD(`e76ad86`, Release 0.35.0 — `FILE_LINES` 추가), 스펙 정본은 `../ProperTee/LANGUAGE.md`(v0.26.0). 계획 작성 후 착수 전에 Java가 0.35.0으로 전진해 처음부터 최신 기준선으로 시작했다(§8.1).

상태: 착수(2026-10-19). M0 골격과 공유 타입(spine) 완료, 모듈 구현 진행 중. 사용자 결정 반영 — 소비처는 **CLI(`propertee2`) + rust-floe 임베딩 + 브라우저 wasm 플레이그라운드**, **폐쇄망 vendor 빌드 필수**.
목표: JDK 없이 단일 네이티브 바이너리로 동작하는 ProperTee 런타임을 만들고, 136개 conformance fixture를 byte-for-byte 통과시킨다. 같은 코어 crate를 rust-floe가 path dependency로 임베드하고, 같은 코어를 `wasm32-unknown-unknown`으로 빌드해 propertee-js 플레이그라운드를 Rust 엔진으로 대체한다.

---

## 0. 한 줄 요약

**값 의미·에러 문자열·출력 포맷은 1바이트도 바꾸지 않고**, Java 런타임의 "단일 바톤 + 결정론적 round-robin" 규칙을 그대로 옮긴다. 다만 논리 스레드의 실행 스택은 OS 스레드(Java vthread) 대신 **컴파일러가 만든 async 상태 기계**로 두고 단일 스레드 실행기가 바톤을 돌린다 — 네이티브와 wasm이 같은 코드를 쓰기 위해서다. 파서만 ANTLR 대신 손으로 짠 재귀 하향 파서로 바꾸고, 나머지는 Java 소스를 모듈 단위로 1:1 대응시켜 포팅한다.

---

## 1. 포팅 대상 분석

### 1.1 원본 구조 (propertee2-java, 약 11,900줄)

| Java 패키지 | 역할 | 줄 수 | 포팅 방식 |
|---|---|---|---|
| `grammar/ProperTee.g4` | ANTLR4 문법(동결, 3개 구현체 공용) | 171 | **수제 파서로 재작성** (§3.1) |
| `value/` (`Values`, `TeeFormat`, `JsonParser`, `Result`, `TeeResult`, `TeeError`, `JsonNull`) | 값 모델·표시·JSON | ~570 | 1:1 포팅 |
| `value/LazyLines`, `value/LineReader` (0.35.0) | `FILE_LINES` — 쓰일 때 읽는 파일 배열 | ~400 | 1:1 포팅 (`Value::Lines`) |
| `builtin/` (`Builtins`, `Shell`) | 빌트인 74개 카탈로그 | ~1,060 | 1:1 포팅 |
| `coop/` (`Scheduler`, `Coop`, `Fiber`, `FiberState`, `AbortError`) | 단일 바톤 협력 스케줄러 | ~450 | 바톤 규칙 1:1, 실행 스택은 vthread → async 태스크 (§3.2) |
| `interp/` (`Interpreter` 1,504줄, `Engine`, `ExecContext`, `ModuleLoader`, `Validator`, `Debug*`, …) | 재귀 tree-walk 인터프리터·호스트 API·디버거 | ~2,800 | 1:1 포팅 (ANTLR 컨텍스트 → 자체 AST, 메서드는 `async fn`) |
| `host/` (`PlatformProvider`, `DefaultPlatformProvider`) | ENV·파일·HTTP 호스트 심 | ~220 | trait + 기본 구현(네이티브) + 웹 구현(wasm) |
| `module/` | `import` 리졸버 계약 | ~70 | trait |
| `task/` (`TaskRunner`, `SimpleTaskRunner`, …) | SHELL 프로세스 실행 | ~600 | trait + `/bin/sh -c` 구현(네이티브 전용) |
| `core/ interpreter/ platform/ runtime/ scheduler/` | **v1-API 호환 façade**(TeeBox 전용) | ~900 | **포팅 제외** (§2.3) |
| `propertee-cli/` (`Main`, `Repl`, `Dap`, `FileModuleResolver`) | CLI·REPL·DAP 서버 | ~1,200 | 단계적 포팅 (M6, M8) |
| `src/test/resources/tests/` | **136쌍 `.tee/.expected`** + `util/file.{1,2}.tee` | — | **그대로 복사, 수정 금지** |
| (참고) `../propertee-js/docs/index.html` | 브라우저 플레이그라운드 UI(GitHub Pages) | 3,188 | UI 재사용, 엔진 호출부만 wasm 글루로 교체 (§3.8, M7) |

### 1.2 반드시 지켜야 하는 불변식 (Java 런타임의 "Locked-in decisions"를 승계)

1. **값 의미는 스펙에 고정.** `docs/value-model-and-builtins.md`와 `LANGUAGE.md` §Runtime Errors의 에러 문자열, §Output Formatting의 표시형이 기준. `.expected`는 절대 편집하지 않는다.
2. **단일 바톤.** 한 순간에 하나의 논리 스레드만 인터프리터 코드를 실행한다. 락 없는 순수성·결정론은 여기서 나온다.
3. **바톤 보유 중 blocking 금지.** `SLEEP`·호스트 I/O·외부 함수·자식 join은 전부 "바톤 반납 → blocking → 재획득" 경로를 지난다.
4. **결정론적 round-robin.** 다음 바톤 수령자는 "lastRunId보다 큰 첫 READY, 없으면 최소 id READY". SLEEP 기상은 `(wakeTime, id)` 정렬. 이 순서가 깨지면 스레드 fixture가 흔들린다.
5. **재귀 tree-walk.** `exec`/`eval`이 값을 직접 반환하는 재귀 구조를 유지하고, v1의 stepper/replay 같은 수동 상태 기계는 쓰지 않는다. Rust에서는 컴파일러가 `async fn`을 상태 기계로 바꿔 주므로 소스는 Java와 같은 재귀 tree-walk 형태다.
6. **인터리빙 지점은 명시적.** 문장 경계(`exec_block`의 매 문장 뒤 `yield`), 루프 반복마다 `checkpoint`, `SLEEP`, blocking, spawn join. 그 외에는 양보하지 않는다. `.await`가 있는 곳이 곧 인터리빙 지점이므로 코드에서 바로 보인다.

---

## 2. 범위와 결정

### 2.1 목표 산출물

- **`propertee2` 단일 바이너리**(crate `propertee-cli`의 bin 타깃) — 스크립트 모드, `-p`, `_ARGS`, `--result-only`, `--module-root`, REPL, 디버거, `--dap`. 이름·옵션·exit code는 Java CLI와 동일해 VS Code 확장의 `propertee.runtime.args`를 jar에서 바이너리로 바꾸기만 하면 된다.
- **`propertee-core` 라이브러리 crate** — rust-floe가 path dependency로 임베드하는 대상(§3.7). 임베딩 API: `Engine`, `Run`, `Session`, 외부 함수 등록, 키워드/함수 숨김, `DebugHandler`, `AbortHandle`.
- **wasm 산출물** — `dist/wasm/propertee.wasm`(`wasm32-unknown-unknown`, wasm-bindgen 없음) + `web/propertee.js` 글루 + `web/playground/`(propertee-js 플레이그라운드 이식). 같은 코어 crate, 같은 136 fixture를 Node에서 글루 경유로 통과(§3.8).
- **폐쇄망 빌드**: 의존 crate를 `vendor/`에 동봉, `.cargo/config.toml`로 crates.io 대체. floe/rust와 같은 두 종 네이티브 산출물 — `dist/propertee2-linux-gnu`(glibc 동적, Linux 빌드 머신 전용)와 `dist/propertee2-linux-x86_64`(musl 완전 정적, rust-lld 링크, C 툴체인 불필요) + `.sha256`. wasm도 rust-lld만으로 링크되므로 같은 반입 툴체인(+ `rust-std` wasm32 컴포넌트)으로 빌드된다. macOS arm64는 개발용.
- 136 fixture 전부 통과하는 conformance 하네스(네이티브 `cargo test` + wasm Node 하네스)

### 2.2 핵심 결정 (변경하려면 근거 필요)

| # | 결정 | 근거 |
|---|---|---|
| D1 | **실행 모델 = 단일 스레드 실행기 + 논리 스레드당 async 태스크(stackless coroutine) + 단일 바톤.** 바톤 규칙·상태 기계·round-robin은 Java `coop.Scheduler` 그대로. 네이티브 blocking 호스트 호출은 보조 OS 스레드에서, wasm은 호스트 요청(Promise)으로 처리한다. Coop 표면(`yield`/`sleep`/`blocking`/`spawn`/`await_children`/`wake`)은 모듈 경계로 캡슐화한다. | **wasm이 목표(2026-10-16 사용자 결정)** 이므로 OS 스레드 모델은 성립하지 않는다 — `wasm32-unknown-unknown`에는 `std::thread`가 없고 브라우저 메인 스레드는 `Atomics.wait`를 못 쓴다. stable Rust·std만으로 네이티브와 wasm에서 같은 코드가 도는 모델은 async/await뿐이다. propertee-js `Scheduler.js`가 제너레이터 + 단일 루프 + `Date.now()`로 같은 구조를 이미 검증했다. 비용(평가기 coloring, 재귀 지점 `Box::pin`)과 대안 비교는 §3.2. |
| D2 | **파서는 수제 재귀 하향**(ANTLR Rust 타깃 불사용). AST는 Java의 ANTLR 컨텍스트 트리를 대체하는 자체 enum. | ANTLR4 Rust 타깃은 비공식·유지보수 부족이라 의존 위험이 크다. 문법이 171줄로 작고 동결 상태라 수제 파서가 현실적이다. 토큰 위치(1-based line, 0-based col)만 ANTLR과 동일하게 유지하면 에러 메시지 패리티는 지켜진다. |
| D3 | **값 타입은 `enum Value { Int(i32), Dec(f64), Str(Arc<str>), Bool, Null, Object(Arc<Obj>), Array(Arc<Vec<Value>>), Lines(Arc<LazyLines>) }`** + Result 브랜드 비트. 컨테이너는 `Arc` 공유 + copy-on-write(`Arc::make_mut`)라 `Clone`이 곧 Java의 deep copy다(관찰 결과 동일, 복사 O(1)). `Obj`는 삽입 순서를 보존하는 자체 구현 맵(작으면 선형 탐색, 8개 초과 시 해시 인덱스). **2026-10-19 W4b로 대체(superseded): 참조 의미론, 복사는 Java의 복사 지점에서만.** 컨테이너는 정체성이 있는 공유·가변 핸들(`Object(ObjRef)`/`Array(ArrRef)`, `Arc<RwLock<…>>`를 배타 잠금만 하는 뮤텍스로 쓴다 — macOS의 std `Mutex`는 첫 잠금 때 pthread 뮤텍스를 따로 할당하는데 복사마다 컨테이너가 생긴다; `Lines`는 `Arr`에 통합)이고, 읽기(변수·멤버·반환값·`OK`/`UNWRAP` 등)는 살아 있는 컨테이너를 넘기며, deep copy는 Java가 `Values.deepCopy`/`materialize`를 부르는 곳(대입·멤버 쓰기·루프/매개변수 바인딩·프로퍼티 승격·스레드 인자·`multi` 스냅샷·monitor 캡처·모듈 간/외부 함수 반환·디버거 step 반환·복사 builtin)에서만, 루프는 컬렉션 원소 목록의 얕은 복사를 돈다. 위의 "COW = Java deep copy와 관찰 결과 동일"은 틀렸다(W4a SEM-1~3·diff F2: 루프·피연산자·`multi` 결과의 별칭). 멤버/원소 쓰기는 제자리 O(1)이 됐다(PERF-1). 문자열은 `Str(Text)`: 공유 텍스트(`Arc<str>`)와 값을 만들 때 한 번 센 문자 수라서 `LEN`과 ASCII 텍스트의 위치 찾기(`s.$i`, `SUBSTRING`)가 O(1)이고, 512바이트 이상의 비ASCII 텍스트는 처음 위치를 찾을 때 128자마다 바이트 오프셋을 적은 희소 색인을 만들어 모든 복사본이 공유한다(W4b P1/F2/E2E-5). `size_of::<Value>()`는 그대로다(24바이트, wasm32 16바이트). | Java의 `Integer`/`Double` 박싱이 곧 "명목 정수/소수" 구분이다(스펙 v0.14.0). 32-bit 오버플로 검사는 `checked_add` 등으로 자연스럽다. 순서 보존 맵은 `Vec<(String, Value)>` + `HashMap<String, usize>` 인덱스 약 150줄이면 되므로 `indexmap`(+hashbrown, equivalent, foldhash)을 vendor에 넣지 않는다(D6). |
| D4 | **에러·제어 흐름은 `Result<Value, Signal>`**로 표현(`FILE_LINES` 배열을 읽을 수 있는 표시·JSON·동등 비교도 `Result`를 돌려준다). `Signal = Error(TeeError) | Return(Value) | Break | Continue | Abort | DebugQuit`. panic은 쓰지 않는다. | Java는 예외로 `Return`/`Break`/`AbortError`/`DebugQuit`를 던진다. Rust에서는 `?` 전파가 같은 역할을 한다. `[THREAD ERROR]` 포착 규칙(AbortError/DebugQuit는 잡히지 않음)은 enum 매칭으로 그대로 재현된다. wasm은 `panic = "abort"`로 빌드하므로 panic 금지가 더 중요하다. |
| D5 | **v1-API façade(`interpreter.ProperTeeInterpreter`, `scheduler.Scheduler` 등)는 포팅하지 않는다.** TeeBox는 당분간 Java 런타임을 그대로 쓴다. | façade는 TeeBox의 Java 호스트 계약 전용이고, Rust 바이너리는 다른 소비처(독립 CLI·네이티브 임베딩·브라우저)를 겨냥한다. TeeBox가 Rust로 갈아타려면 별도 IPC/FFI 계층이 필요하며 이는 후속 과제. |
| D6 | **의존성 정책 = floe/rust와 동일: 순수 Rust crate만, 전부 `vendor/`에 동봉, 빌드 중 네트워크 0.** 외부 의존은 **`regex` 계열 5개**(regex, regex-syntax, regex-automata, aho-corasick, memchr — 모두 순수 Rust·wasm 호환, 로컬 registry 캐시에 있음)뿐이다. 순서 보존 맵·JSON·숫자 포맷·HTTP/1.1 클라이언트·DAP 프레이밍·프로세스 실행·async 실행기·wasm ABI는 std로 자체 구현. serde, indexmap, ureq, libc, tokio, **wasm-bindgen/js-sys/web-sys 불사용**. | 폐쇄망 반입 빌드가 필수(사용자 확인)이고, floe/rust는 vendor 6개·9.7 MB 수준을 유지하는 문화다. musl 정적 링크가 rust-lld만으로 되려면 C 코드를 끌어오는 crate(rustls의 aws-lc-rs/ring 등)가 없어야 한다. serde를 안 쓰는 이유는 JSON 숫자 규칙(32-bit에 들어가면 정수, 아니면 소수; `.`/`e`/`E`면 소수)을 Java `JsonParser`와 byte-동일하게 맞춰야 하기 때문이다. wasm-bindgen을 안 쓰는 이유는 crate 10여 개(syn 포함)에 더해 **같은 버전의 `wasm-bindgen-cli`를 폐쇄망에 반입**해야 하기 때문이다 — 우리 ABI는 문자열 in/out + poll + 완료 콜백뿐이라 `extern "C"` + 수제 JS 글루 250줄이면 된다. 실행기는 `std::task`(`Wake`, `Waker::noop`)만으로 짤 수 있다. `regex`를 직접 짜는 것은 비현실적이므로 유일한 예외로 둔다. |
| D7 | **Edition 2021, MSRV = 현재 stable(1.97).** `unsafe` 금지 — `propertee-core`는 0건. `propertee-cli`는 `rlimit.rs` 한 모듈만 예외(HotSpot `MaxFDLimit` 재현용 `getrlimit`/`setrlimit` 선언·호출, `#![deny(unsafe_code)]` + 모듈 `#[allow]`, 호출마다 SAFETY 주석). `propertee-wasm`의 ABI 경계(JS가 넘긴 ptr/len ↔ 슬라이스 변환)만 `abi.rs` 한 파일에 격리해 허용한다. | 로컬 툴체인 1.97.1. 바톤 모델은 단일 스레드 실행기라 `unsafe`가 필요 없고, 재귀 `async fn`(1.77+)·`Waker::noop`(1.85+)은 stable이다. wasm 선형 메모리 접근은 `unsafe` 없이는 불가능하므로 범위를 최소로 못 박는다. |

### 2.3 포팅 제외

- v1-API 호환 façade 패키지 전부 (`core`, `interpreter`, `platform`, `runtime`, `scheduler`, `task.Task*`의 TeeBox 전용 메타데이터)
- `spike/` (역사적 PoC)
- VS Code 확장(`ProperTee/editors/vscode`)은 런타임 경로만 Rust 바이너리로 바꾸면 되므로 코드 포팅 대상이 아니다. `--dap`를 M8에서 구현하면 그대로 연결된다.
- JVM 전용 튜닝(`-Dpropertee2.coop.slice`, `Thread.yield()` 캐리어 양보) — 실행기는 단일 스레드라 캐리어 양보라는 개념이 없다. checkpoint에는 abort 검사만 남긴다.
- `coop-timer` 전용 스레드 — 실행기 루프가 만기 sleeper를 직접 깨우므로 없다(§3.2).

---

## 3. 설계

### 3.1 파서 (crate `propertee-core`, `parser/`)

- **렉서**: `ProperTee.g4`의 토큰 규칙을 그대로 옮긴다. 키워드 27개(`if then elseif else end loop in do break continue function thread return not and or true false null infinite limit multi monitor debug import as`), `::`, `ID`, `INTEGER`(부호 없음), `STRING`(`"` … `"`, 역슬래시 escape는 토큰에 raw 보존 — unescape는 인터프리터의 `unescape`가 담당), `//`·`/* */` 주석, 공백에 `;` 포함.
- **위치**: 토큰마다 `line`(1-based), `col`(0-based, ANTLR `charPositionInLine`), 그리고 `source_id`. Java 에러 메시지 `Runtime Error at line L:C: …`와 `Runtime Error at <sourceId> line L:C: …`가 이 값을 쓴다. 문자 단위는 **UTF-16 code unit이 아니라 문자(char)**로 센다 — fixture는 ASCII이므로 차이가 없지만 결정으로 기록해 둔다.
- **우선순위**: 문법의 좌재귀 `expression` 규칙은 ANTLR이 "먼저 나온 대안이 높은 우선순위"로 푼다. 수제 파서는 precedence climbing으로 다음 순서를 재현한다: 멤버 접근 `.` > 단항 `-`/`not` > `* / %` > `+ -` > 비교 > `and` > `or`. `not a == b`가 `(not a) == b`로 파싱되는 footgun(ProperTee #8)도 동일하게 유지한다.
- **AST**: `Stmt`/`Expr`/`Lvalue`/`Access`/`Atom` enum. 각 노드에 `Span { source_id, line, col }`. `statement_text()`(디버거 `:where`·DAP용)는 원문 슬라이스를 위해 바이트 오프셋도 보관.
- **구문 오류**: `SyntaxError { message, at_eof, source_id, line, col }`. REPL 계속 입력 판정은 Java와 같이 "offending token == EOF". 메시지 문자열은 ANTLR 텍스트와 동일할 필요 없음(fixture가 검증하지 않음, CLI는 stderr+exit 1).
- **검증**: 136 fixture + `util/file.{1,2}.tee`를 전부 파싱하는 smoke test(`ParseAllFixturesTest` 대응). 추가로 Java 런타임으로 각 fixture의 파스 트리를 S-식으로 덤프해 비교하는 일회성 스크립트를 M1에서 만든다(§6).

### 3.2 협력 런타임 (`coop/`) — 단일 스레드 실행기 + async 태스크

Java `coop.Scheduler`(331줄)의 **바톤 규칙·상태 기계·round-robin 규칙은 그대로** 옮기되, fiber의 실행 스택을 OS 스레드가 아니라 `Pin<Box<dyn Future>>`(컴파일러가 만든 상태 기계)로 둔다. 실행 루프의 모양은 propertee-js `Scheduler.js`(제너레이터 + 단일 루프 + BLOCKED 폴링)와 같다.

```
Run {                                    // Engine::start()가 반환. 한 실행(run)의 전부, Send
  fibers: Vec<Fiber>                     // id 오름차순
  sleepers: BinaryHeap<Reverse<(wake_at_ms, id)>>
  current: Option<FiberId>, last_run_id, id_seq, alive_count
  abort: Arc<AtomicBool>                 // AbortHandle과 공유
  replies: Arc<Mutex<Vec<(ReqId, HostReply)>>>, signal: Arc<RunSignal>   // 보조 스레드·wasm 브리지가 완료를 밀어 넣는 곳
  clock: Box<dyn Clock>
}
Fiber { id, name, state, task: Pin<Box<dyn Future<Output = FiberExit> + Send>>, suspend: Arc<Cell<Suspend>> }
FiberState = NEW | READY | RUNNING | SLEEPING | BLOCKED | WAITING | DONE      // Java와 동일
Suspend    = Yield | Sleep(until) | Blocked(ReqId) | WaitChildren            // fiber가 Pending을 돌려줄 때 남기는 이유
Step       = Done(Outcome) | Sleep(ms) | WaitHost | Aborted                  // Run::poll()의 반환
```

- **`Run::poll()` = 바톤 루프.** (1) `clock.now()` 기준 만기 sleeper를 `(wake_at, id)` 순으로 READY로 올린다. (2) 도착한 호스트 완료를 꺼내 해당 BLOCKED fiber를 READY로 올린다(Java `reacquire`). (3) **다음 바톤 수령자 = `last_run_id`보다 큰 첫 READY, 없으면 최소 id READY**(불변식 4). (4) `current = id`, RUNNING으로 바꾸고 `task.poll()`. `Ready(exit)`면 `complete()`(DONE, `alive_count--`, 부모 wake). `Pending`이면 fiber가 남긴 `Suspend`대로 상태 전이. `last_run_id = id`. (5) READY가 없어질 때까지 반복한 뒤 `Step`을 돌려준다 — 전부 DONE이면 `Done`, sleeper가 있으면 다음 기상까지 `Sleep(ms)`, BLOCKED/WAITING만 남았으면 `WaitHost`.
- **`Run::block_on()`(네이티브 전용)**: `loop { match poll() { Done → 반환, Sleep(ms) → signal.wait_timeout(ms), WaitHost → signal.wait(), Aborted → Err } }`. 보조 스레드와 `AbortHandle`이 `signal.notify()`로 깨운다. Java의 `coop-timer` 스레드를 이 루프가 대체한다.
- **wasm**: JS가 `pt_run_poll()`로 같은 `poll()`을 부르고 `Sleep(ms)`면 `setTimeout`, `WaitHost`면 호스트 Promise 완료 후 재호출한다(§3.8). 실행기 코드는 한 벌이다.
- **인터프리터 쪽 표면**은 Java `Coop`와 1:1: `cx.coop.yield_now().await`, `.sleep(ms).await`, `.blocking(host_future).await`, `.spawn(name, future)`, `.await_children().await`, `.wake(id)`. 각각 `Suspend` 이유를 남기고 `Pending`을 한 번 돌려주는 작은 future다. 내부 Waker는 필요 없다(바톤 루프가 상태로 판단한다). Waker는 보조 스레드의 완료 신호에만 쓴다(`std::task::Wake`, crate 불필요).
- **`blocking` 네이티브**: `std::thread::spawn`으로 작업을 돌리고 fiber는 `Blocked(req)`로 바톤을 반납한다. 완료가 `replies`에 들어오면 READY → 규칙대로 재획득 → abort 검사(Java `reacquire`와 같은 순서). 외부 blocking 함수·`DefaultPlatform`의 파일/ENV/HTTP·SHELL 드레이너가 이 경로를 쓴다. 작업이 Err로 끝나도 fiber는 반드시 READY로 돌아온다(spike check 5).
- **`blocking` wasm**: 보조 스레드가 없으므로 `HostFuture`가 곧 호스트 요청이다. Rust 쪽에 등록된 동기 외부 함수는 실행기 스레드에서 인라인으로 돈다(순서는 같고 wall-time만 밀린다).
- **`abort()`**: 플래그 set + `signal.notify()`. 각 checkpoint(`yield_now`/`sleep` 기상/`blocking` 반환/루프 반복)에서 `Signal::Abort`. 만기 전 sleeper도 강제 기상.
- **공유 상태**: 실행기가 단일 스레드라 fiber 간 경합은 없다. 그래도 `Run: Send`(생성 스레드와 구동 스레드가 달라도 됨)를 위해 `Rc`/`RefCell`은 쓰지 않고 `Arc<Mutex<_>>`를 쓰되 **guard를 `.await` 너머로 들고 있지 않는다**를 리뷰 체크리스트에 올린다. wasm32의 std `Mutex`는 재진입 시 panic이므로 이 규칙 위반이 바로 드러난다.
- **결정론**: 시간 소스는 `Clock` 하나이고 모든 스케줄 결정은 `poll()` 안에서 순차로 일어난다. Java에서 타이머 스레드가 비동기로 READY를 올리던 것을 여기서는 pick 직전에 일괄 처리하는데, 결정 지점이 같으므로 관찰 가능한 순서는 동일하다. 테스트용 `VirtualClock`(idle이면 다음 기상 시각으로 점프)을 끼우면 SLEEP fixture가 wall-time 없이 결정적으로 돈다 — Java 문서가 타이밍 민감이라고 경고한 20/56/132를 고정하는 수단이다.

**스택**: fiber의 재귀는 힙(boxed future)에 있지만 `poll` 자체는 중첩 깊이만큼 OS 스택을 쓴다(사용자 함수 1단당 `exec_block → exec → eval → call` 상태 기계 5~8개). 네이티브는 `block_on`을 큰 스택(64 MiB 가상 예약, `PROPERTEE_STACK_MB`)의 전용 스레드에서 돌리는 옵션을 CLI가 쓰고, wasm은 링크 시 `-zstack-size`로 선형 메모리 스택을 16 MiB로 둔다. 거기에 더해 **사용자 함수 호출 깊이 상한**을 두고 `Runtime Error`로 변환한다(스펙에 없는 항목 → 스펙 저장소 이슈로 제안). `10_recursion`은 깊이 10이라 영향 없다. (구현 후 보강: 호출마다 지역 변수 주소로 남은 스택도 검사한다 — 네이티브 전용 스레드에서, 그리고 poll 진입점에서 잰 스택 예산 안에서. wasm32는 이 예산이 기본으로 켜져 V8 콜 스택이 넘치기 전에 같은 오류를 낸다: `interp/stack.rs`, BUILD.md.)

**대안 비교(기록용)**

| 모델 | 장점 | 단점 | 판단 |
|---|---|---|---|
| A. OS 스레드 + 바톤 (2026-10-15 1차안) | Java 직역, 평가기가 평범한 동기 코드 | **wasm32 불가**(`std::thread` 없음, 메인 스레드 `Atomics.wait` 금지), 스레드당 메모리, 고정 스택 | wasm 목표로 **기각** |
| B. stackful coroutine(`corosensei` 등) | 전환 ns, 동기 평가기 | asm·`unsafe` 의존, **wasm은 스택 전환 불가**(stack-switching 제안 미출시, asyncify는 binaryen 후처리) | 기각 |
| C. async/await + 자체 실행기 | std만으로 네이티브·wasm 동일 코드, `unsafe` 0, 결정론 강화, propertee-js와 같은 구조 | 평가기가 colored(재귀 지점 `Box::pin` 할당), future 크기 관리 필요 | **채택** |
| D. 동기 평가기 + JSPI/asyncify | 평가기 동기 유지 | 브라우저 엔진 의존(JSPI는 일부만), 다중 fiber 스택은 별도 꼼수, 네이티브와 다른 구조 | 기각 |

### 3.3 값 모델 (`value/`)

```
enum Value { Int(i32), Dec(f64), Str(String), Bool(bool), Null,
             Object(Box<Obj>), Array(Vec<Value>) }
struct Obj { entries: Vec<(String, Value)>, index: HashMap<String, usize>, genuine_result: bool }
// get/insert O(1), 순서 보존 remove는 O(n) + 인덱스 재구성 (REMOVE_KEY 빈도 낮음). std만 사용 (D6).
```

`Value`는 `Send`여야 한다(`Run: Send`, 워커 fiber 스냅샷·인자가 future 안에 담기고, rust-floe 호스트가 다른 스레드에서 결과를 받는다). 따라서 `Rc`는 쓰지 않는다.

- `deep_copy` = `Clone`(값 타입이라 자연스럽다). 대입·루프 바인딩·함수 인자·외부 함수 경계·모듈 함수 반환에서 Java와 같은 지점에 복사한다. 브랜드(`genuine_result`)는 Clone으로 보존, `JSON_PARSE` 결과 내부에는 없고 래퍼만 genuine — Java `TeeResult` 규칙 그대로.
- `values_equal`: 숫자는 값 비교(`1 == 1.0`), 객체는 순서 무관 깊은 비교, 배열은 순서 있는 깊은 비교, `Null == Null`만 참.
- `type_name`: number/string/boolean/object/array/null.
- **표시형(`TeeFormat::display`)**: 최상위 문자열은 따옴표 없음, 컨테이너 안 문자열은 `'…'`, 객체 `{ "k": 'v' }`, 배열 `[ 1, 2 ]`, 빈 것은 `{}`/`[]`.
- **숫자 표시 = ECMA-262 `Number::toString`**: Rust `f64`의 `{}`/`{:e}`는 최단 왕복 자릿수를 주므로 Java의 `Double.toString` 자릿수 추출 단계를 대체할 수 있다. 자릿수 `s`(k자리)와 지수 `n`을 얻은 뒤 Java `TeeFormat.ecma`의 4분기(정수형 / 소수점 내부 / 앞자리 0 / 지수형)를 그대로 옮긴다. `-0.0 → "0"`.
- **JSON(`TeeFormat::json`)**: 컴팩트, 문자열 escape는 `" \ \n \r \t \b \f` + `<0x20`은 `\u00XX`. 숫자는 위 포맷 공유.
- **`JsonParser`**: Java 146줄 직역. 숫자 토큰에 `.`/`e`/`E`가 없고 i32에 들어가면 `Int`, 아니면 `Dec`. `null` 보존. 에러 메시지 동일.
- **`TeeError { message, source_id, line, col }`**, `positioned()` 3형식.
- **Range(`Ranges`)**: 정수 범위는 `i64`로 반복해 i32로 담고, 소수 범위는 Java `BigDecimal`을 대체할 **10진 고정소수**가 필요하다. 의존성 없이 하려면 `start/end/step`을 "소수점 자릿수 d = max(각 값의 10진 표현 소수 자릿수)"로 스케일한 `i128` 정수 산술로 반복한 뒤 `f64`로 되돌린다(`[0.0..0.3, 0.1]` → `[0, 0.1, 0.2, 0.3]`, fixture 62·76). `BigDecimal.valueOf(double)`는 `Double.toString` 표기를 쓰므로 Rust의 최단 표기와 같은 자릿수를 준다.

### 3.4 빌트인 (`builtin/`)

Java `Builtins.java` 865줄을 분류(`PURE / OUTPUT / HOST_GATED / BLOCKING`)와 함께 옮긴다. PURE/OUTPUT은 동기 함수, HOST_GATED/BLOCKING은 `HostFuture`를 돌려주는 async 경로다. 에러 문자열은 `LANGUAGE.md` §Built-in Functions와 Java 소스를 대조표로 만들어 그대로 쓴다.

Rust 전환 시 의미가 달라질 수 있는 지점(각각 단위 테스트로 고정):

| 함수 | Java 동작 | Rust 주의 |
|---|---|---|
| `LEN`/`SUBSTRING`/`CHARS`/`FIND*`/문자열 `.N` 인덱스 | UTF-16 code unit 기준 | **문자(code point) 기준으로 결정**하고 스펙 저장소에 "문자 단위" 명시를 제안. BMP 범위에선 동일. 비-BMP 차이는 `BuiltinsTest`급 단위 테스트로만 고정(fixture는 ASCII 유지 원칙). |
| `SORT`/`SORT_DESC`/`SORT_BY*` | `String.compareTo`(UTF-16 순서), 혼합 타입 에러 메시지 | Rust `str` 비교는 code point 순서. 비-BMP vs U+E000–U+FFFF 순서만 다름 → 위와 같은 처리. 에러 문자열은 `67_sort_errors` 기준. |
| `MATCHES`/`REGEX_FIND` | `java.util.regex` | `regex` crate는 lookaround·backreference 미지원. 1차는 `regex`로 가고 패턴 컴파일 실패 메시지를 Java 형식으로 맞춘다. 필요 시 `fancy-regex` feature. wasm에서도 같은 crate(순수 Rust). |
| `SPLIT` | `Pattern.quote(delim)` + `-1`(빈 필드 보존) | `str::split`으로 동일. 빈 구분자는 에러(v0.24.0). |
| `TRIM`/`WORDS`/`TO_NUMBER` 공백 | 스펙 고정 6문자(` \t\n\x0B\x0C\r`) | `char::is_whitespace` 쓰지 말 것. |
| `TO_NUMBER` | `DECIMAL_NUMERAL` 정규식 후 `Integer`/`Double` 파싱 | 같은 정규식을 수제 스캐너로. `1e999` → 범위 에러. |
| `FLOOR`/`CEIL`/`ROUND`/`ABS` | `Math.*Exact` 오버플로 → `Integer overflow` | `checked_*`. `ROUND`는 Java `Math.round`(half-up toward +∞) 의미 확인 후 재현. |
| `MILTIME`/`DATE`/`TIME` | `System.currentTimeMillis()`, `LocalDate.now()`, `LocalTime.now()`(`HH:mm:ss`) — JVM 기본 시간대 | `std::time`은 wasm32에서 panic이므로 **모든 시간은 `Clock` trait 경유**(§3.6). 네이티브 `SystemClock`은 `SystemTime` + `/etc/localtime`(TZif) 소형 파서로 로컬 오프셋을 구하고(실패 시 `TZ`→UTC), wasm은 `Date.getTimezoneOffset`. 날짜 산술(epoch→civil)은 수제 30줄. 코어에서 `Instant::now`/`SystemTime::now` 직접 호출은 CI grep으로 금지. |
| `RANDOM` | `intArg` 2개 필수 | 엔트로피는 `PlatformProvider::random_u64`(네이티브: `/dev/urandom` 시드 + xorshift, wasm: `Math.random`/`crypto`). |
| `SUM` | 정수 합은 `long` 누적 후 i32 범위 검사 | `i64` 누적, 범위 검사. |
| `HTTP*` | `HttpURLConnection`, 30 s 기본 timeout, 리다이렉트 추종, 2xx만 `ok` | 네이티브 `DefaultPlatform::http_request`는 **std `TcpStream` 위의 최소 HTTP/1.1 클라이언트(`http://` 전용)** — D6의 순수 Rust 규칙상 TLS crate를 넣을 수 없다. `https://`는 스펙의 transport 실패 계약대로 `ok=false, value={status:0, body:"HTTP request failed: https is not supported by the default platform", headers:{}}`를 돌려준다. HTTPS가 필요한 호스트(rust-floe 등)는 자기 `PlatformProvider`로 교체한다. **wasm은 `HTTP*`를 async 빌트인(`Engine::register_builtin_async` + `builtin::http::{build_request, response_value}`)으로 다시 등록해 `fetch`로 처리하므로 https도 된다**(CORS 제약). 요청 본문 JSON 직렬화·`"header"` 별칭·timeout 규칙은 Java `Builtins.registerHttp`와 동일. |
| `SHELL`/`SHELL_CTX` | `TaskRunner` + 1 MiB rolling tail, 64 KiB monitor 샘플, 100 ms 폴링 | `std::process::Command("/bin/sh", "-c")` + 드레이너 스레드 2개(`cfg(not(wasm32))`). `UnsupportedTaskRunner` 기본값 유지(fixture 72/78/80 메시지), wasm은 항상 Unsupported. |
| `ENV`/파일 I/O | `PlatformProvider` 경유, `Coop.blocking` | **동기** trait `PlatformProvider`(Java와 같은 모양) + 네이티브 `DefaultPlatform`. 인터프리터가 HOST_GATED/BLOCKING 빌트인을 `CoopHandle::blocking`으로 감싸 네이티브는 보조 스레드에서, wasm은 인라인(+바톤 1회 양보)으로 실행한다. wasm `WebPlatform`의 파일 연산은 JS 가상 FS 동기 import. 에러 메시지는 Java NIO `getMessage()` 모양(경로)을 흉내 내되 fixture에서는 검증하지 않는다. |
| `FILE_LINES` (0.35.0) | `LazyLines` — 루프는 64 KiB 청크 스트리밍, `LEN`은 저장 없이 셈, 그 밖에는 전체 적재(64 MiB 한도), 호출 시점 크기·mtime·CRC-32C로 변경 감지 | 1:1 포팅. 차이 1: 복제본이 적재된 줄을 공유한다(Java는 복제본마다 다시 읽음 — 내용은 같고 "호출 후 파일이 바뀜" 오류 발생 여부만 다를 수 있음). 차이 2: 루프 밖 빌트인(`LEN` 등)의 파일 읽기는 바톤을 놓지 않는다. |

### 3.5 인터프리터 (`interp/`)

Java `Interpreter.java`(1,504줄)를 메서드 단위로 대응시킨다. 시그니처 원칙:

```rust
async fn exec(&self, cx: &mut ExecContext, s: &Stmt) -> Result<(), Signal>
async fn eval(&self, cx: &mut ExecContext, e: &Expr) -> Result<Value, Signal>
// 재귀 호출은 Box::pin(self.eval(cx, sub)).await  (Rust 1.77+ 재귀 async fn)
```

- **colored 평가기의 비용 관리**: `.await`가 없는 큰 match 가지(산술·비교·멤버 접근·PURE 빌트인 디스패치)는 동기 helper 함수로 빼서 상태 기계 크기를 작게 유지한다. M3 끝에 jar 대비 fixture 전체 실행 시간을 재고, 필요하면 load-time `may_suspend` 표시(호출이 없거나 PURE/OUTPUT 빌트인만 있는 서브트리)로 동기 `eval_sync` 빠른 경로를 추가한다(선택, 약 400줄 중복). 1차 목표는 정확성이다.
- **`ExecContext`**(Java `ScopedValue<ExecContext>` 대체)는 fiber의 future가 소유하고 **명시적으로 전달**한다. `coop: CoopHandle`, `mode: Normal | Worker | Monitor`, `thread_id`, `globals_view`(Normal이면 라이브 globals, Worker/Monitor면 스냅샷 소유), `module_globals_views`, `frames: Vec<Obj>`, `setup_builders`, `call_stack`, `call_depth`, `shell_observation`.
- **라이브 globals는 루트 fiber만 만진다.** 워커·모니터는 `multi` 진입 시점의 deep-copy 스냅샷(fixture 121: setup 전에 찍음)을 소유하므로 공유 가변 상태가 아니다. 따라서 globals는 `Interpreter` 안의 `Mutex<Obj>`로 두고 루트 fiber만 잠근다(REPL 세션은 스니펫마다 새 루트 fiber를 쓰지만 순차적이라 충돌 없음).
- **진짜 공유되는 상태**: 사용자 함수 테이블(워커가 읽음; `function` 문이 워커 안에서 실행될 수 있어 쓰기도 가능), 모듈 인스턴스, `multi` 결과 컬렉션(워커 쓰기·모니터 읽기·부모 읽기), 출력 sink. 전부 `Arc<Mutex<_>>`, 짧게 잠그고 **`.await` 너머로 guard를 넘기지 않는다**.
- **스코프 규칙**(value-model §5)과 **`::` 접두**, **1-based 접근**, **동적 키 `.$x`/`.$(expr)`/`."k"`**, **COW deep copy 지점**, **정수 리터럴 범위·오버플로 검사**, **short-circuit `and`/`or`**, **strict boolean 조건**은 Java 메서드(`varActual`, `globalActual`, `readMember`, `setMember`, `numeric`, `comparison`, `logical`, `condition`)를 그대로 옮긴다.
- **함수 이름 해석 순서**: ignored → 스크립트 함수(모듈 한정 포함) → `PRINT`/`SLEEP`/`FAIL`/`UNWRAP`(인터프리터 디스패치, 위치 있는 에러) → 외부 함수 → 카탈로그. ALL-CAPS 정의 금지(`^[A-Z][A-Z0-9_]*$`).
- **`multi`(`execMulti`/`runThreads`)**: limit 평가(명목 정수) → 스냅샷 → 격리 setup 프레임에서 `thread` 수집 → `running` 선등록 → admission 게이트(`limit`)로 spawn → 모니터 fiber(sleep-first, 마지막 1회 보장, 매 틱 fresh 프레임 + 결과 컬렉션 deep-copy 캡처 + `{id,key,functionName,state,returnValue,shell}` 투영) → `await_children`. 워커 실패는 `[THREAD ERROR] <positioned>`를 err sink에 쓰고 `Result.error`. `Abort`/`DebugQuit`는 스크립트 에러로 잡히지 않는다.
- **루프 상한**: 기본 1000회, 초과 시 `Loop iteration limit exceeded`류 에러(메시지는 fixture 29 기준), `set_loop_limit_warns`면 경고 후 중단.
- **`import`**: `ModuleLoader` — 모든 직접 import를 resolve·parse·validate한 뒤 한 번에 설치, 깊이 1 제한, 모듈 top-level 미실행, `alias::fn()`만 허용, 모듈 globals 격리, 워커는 모듈 스냅샷. 세션 재바인딩 규칙(0.31.0) 포함. `ModuleResolver::resolve`도 `HostFuture`(wasm에서 호스트 요청).
- **디버거 훅**: `DebugHandler` trait(`on_break(&mut self, frame: &mut DebugFrame) -> HostFuture<()>`), `debug` 문·라인 브레이크포인트·스테핑(`step_into/over/out`, arm한 논리 스레드 고정)·`returns()`·`call_stack()`·`eval()`. 핸들러는 **바톤을 쥔 fiber의 poll 안에서** 실행된다(의도된 freeze). CLI 구현은 stdin을 동기로 읽고 즉시 완료된 future를 돌려주며, wasm 구현은 스냅샷을 보내고 JS의 continue/step을 기다린다(§3.8). M3에서 훅 자리를 비워 두고 M6에서 채운다.

### 3.6 호스트 API (`Engine`)

Java `Engine`의 체이너블 빌더를 유지한다.

```rust
Engine::new()
  .register_external("GET_BALANCE", |args| ...)        // 동기 Fn: 네이티브는 보조 스레드(off-baton), wasm은 인라인
  .register_external_async("SLOW", |args| ...)           // Java 별칭(blocking과 같음)
  .register_external_future("FETCH_X", Arc::new(|args| HostFuture)) // 호스트가 비동기로 완료(wasm 브리지)
  .register_builtin_async("HTTP", ...)                   // 카탈로그 빌트인을 async로 교체(wasm fetch)
  .register_pure("FAST", |args| ...)                     // 바톤 유지
  .set_ignored_functions(["SHELL"]).set_hidden_keywords(["multi"])
  .set_task_runner(SimpleTaskRunner::new())
  .set_module_resolver(FileModuleResolver::new(root))
  .set_platform(Arc::new(DefaultPlatform::new()))        // 기본값(wasm 기본은 UnavailablePlatform)
  .set_clock(Arc::new(SystemClock))                      // 기본값. wasm은 HostClock, 테스트는 VirtualClock
  .set_args(vec![...]).set_source_id(path)
  .start(source, props, platform, out_sink, err_sink) -> Result<Run, EngineError>   // 공용 진입점
  .execute(source, props, platform, out_sink, err_sink) -> Result<Outcome, EngineError> // 네이티브 편의: start + Run::block_on
```

- `run(source, props) -> String`: conformance 하네스용 버퍼 모드(두 채널 병합, `Runtime error: …` 줄 포함).
- `validate(source) -> Vec<String>`: 전체 트리 스캔(죽은 가지 포함) + 실행 전 load-time 거부(첫 위반, 문서 순서). wasm `pt_validate`가 propertee-js `checkScript` 자리에 쓴다.
- `session(props, out, err) -> Session`: 지속 인터프리터, 스니펫마다 새 루트 fiber, 에코 값 반환(`Option<Value>`), `set_debug_handler`, `debug_breakpoints()`. `Session::eval`은 네이티브 `block_on`, wasm은 `Session::start` + poll.
- `Outcome { has_explicit_return, return_value, globals }` + `result()`(top-level return → `result` 전역 → `{}`).
- **`HostFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>`**는 호스트가 비동기로 끝내는 일에만 쓴다: async 외부 함수(`register_external_future`), async 빌트인(wasm `fetch` HTTP), 비동기 디버거 정지(`BreakReply::Later`). `PlatformProvider`·`ModuleResolver`·`TaskRunner`는 Java처럼 **동기** trait이고, 바톤 반납은 인터프리터가 `CoopHandle::blocking`으로 처리한다(착수 시 단순화 — 빌트인이 전부 동기 함수로 남는다). `Clock`은 동기 trait(`monotonic_ns`, `wall_ms`, `local_offset_minutes`, `advance_idle`).
- 외부 함수 타입은 `Arc<dyn Fn(Vec<Value>) -> Result<Value, String> + Send + Sync>`(동기) 또는 `Arc<dyn Fn(Vec<Value>) -> HostFuture<Result<Value, String>> + Send + Sync>`(async). 실행은 `Engine::start(...) -> Execution`(`poll`/`block_on`/`finish`/`abort_handle`)이 공용 진입점이고 `execute`는 네이티브 편의 함수다. 세션은 `Session::eval`(네이티브)과 `Session::start_eval -> SessionEval`(poll 구동, wasm)을 둘 다 제공한다.
- `requireReplaceableName`: `PRINT`/`SLEEP`/`FAIL`/`UNWRAP` 등록 거부.
- **`AbortHandle`**(Java façade의 `scheduler.abort()` 대응): `Run`이 돌고 있는 동안 다른 스레드(또는 wasm의 `pt_run_abort`)에서 `abort()`를 부르면 문장 경계·루프 반복·SLEEP 기상·blocking 반환 시점에 `Signal::Abort`로 협력 종료되고 `execute`/`poll`은 `EngineError::Aborted`/`Step::Aborted`를 돌려준다. rust-floe 데몬의 취소 패턴(generation cancel)과 TeeBox의 cancel/timeout이 모두 이 훅 하나로 충분하다. 타임아웃은 호스트가 `AbortHandle`로 구현한다.
- 출력 sink는 `Box<dyn FnMut(&str) + Send>`(PRINT 한 줄 단위, 개행 제외). 코어는 stdout/stderr에 직접 쓰지 않는다 — 데몬 임베딩에서 표준 출력 오염을 막고, wasm에서 `pt_host.out`으로 바로 넘기기 위한 규칙이다.
- **플랫폼별 코드는 `cfg(not(target_arch = "wasm32"))`로 격리**: `DefaultPlatform`, `SystemClock`, `blocking_future`, `Run::block_on`, `SimpleTaskRunner`, `FileModuleResolver`. 코어 crate는 wasm32에서 default feature 그대로 빌드되어야 한다(CI).

### 3.7 rust-floe 임베딩 계약

rust-floe(및 통합 후의 `floe/rust`)는 `floe-oasis = { path = "../floe/rust/oasis" }`처럼 **path dependency**로 crate를 묶는다. `propertee-core`도 같은 방식으로 들어간다.

```toml
# rust-floe/Cargo.toml [workspace.dependencies]
propertee-core = { path = "../propertee-rust/crates/propertee-core", default-features = false, features = ["regex"] }
```

- **vendor 병합**: 소비자 워크스페이스에서 `cargo vendor`를 다시 실행하면 path dependency의 의존(regex 계열 5개)이 그쪽 `vendor/`에 추가된다. propertee-rust 자체도 독립 빌드를 위해 자기 `vendor/`를 가진다. 두 vendor의 crate 버전이 어긋나지 않도록 `Cargo.lock`의 regex 버전을 floe/rust 쪽과 맞춘다(현재 로컬 캐시: regex 1.12.3 / regex-automata 0.4.14 / regex-syntax 0.8.10 / aho-corasick 1.1.4 / memchr 2.8.x).
- **툴체인·edition 일치**: edition 2021, stable 1.97 — floe/rust `BUILD.md`가 반입하는 standalone 툴체인과 같은 버전으로 빌드되어야 한다. MSRV를 올릴 때는 floe 쪽 BUILD.md와 함께 올린다.
- **스레드 모델 호환**: `Engine`은 `Send + Sync`(설정만 담는 빌더). `execute`는 호출 스레드에서 실행기 루프를 돌리고 blocking 호스트 호출만 보조 스레드를 쓴다 — fiber용 OS 스레드는 없다. `Run: Send`이므로 생성 스레드와 구동 스레드가 달라도 되고, floe(비동기 런타임 없음, 확인됨)가 자기 루프에서 `Run::poll`을 직접 구동할 수도 있다. 여러 run을 서로 다른 스레드에서 동시에 돌려도 run 간 공유 상태가 없다(Java `Engine`도 run마다 `Coop`을 새로 만든다). 전역 가변 상태·`static mut`·프로세스 전역 레지스트리를 두지 않는다.
- **호스트 기능 주입 지점**: `register_external`/`register_external_async`/`register_pure`(floe 함수를 ProperTee에서 호출), `PlatformProvider` trait(파일·ENV·HTTP를 floe VFS나 자체 클라이언트로 대체 가능), `Clock`, `TaskRunner` trait(SHELL 금지 시 `UnsupportedTaskRunner` 기본값 유지), `ModuleResolver` trait(스크립트 저장소에서 `import` 해석), `set_ignored_functions`/`set_hidden_keywords`(샌드박스), `DebugHandler`.
- **에러 표면**: `EngineError { Syntax(SyntaxError), Runtime(TeeError), Module(ModuleError), Aborted }`. `TeeError::positioned()`가 Java와 같은 문자열을 준다.
- **feature 플래그**: `regex`(기본 on; off면 `MATCHES`/`REGEX_FIND`가 런타임 에러 `<NAME>() is not available in this environment` — Java의 미지원 기능 에러와 같은 형태), `shell`(기본 on; `/bin/sh` 실행기 포함, wasm32에서는 cfg로 비어 있음), `cli`는 별도 crate이므로 코어에 없음. rust-floe가 최소 vendor를 원하면 `regex`를 끄는 선택지가 생긴다.
- **버전 스탬프**: `propertee-core`는 `VERSION` 상수와 `SPEC_VERSION`(`"0.25.0"`)을 공개한다. floe의 `--version`/About 화면이 임베드된 런타임 버전을 표시할 수 있게 한다.
- 라이선스: ProperTee 계열은 BSD-3-Clause, floe는 proprietary. propertee-rust는 **BSD-3-Clause로 가정**(§8 잔여 확인 항목) — path 임베딩에는 어느 쪽이든 문제없다.

### 3.8 wasm 타깃과 플레이그라운드 (`crates/propertee-wasm`, `web/`)

- **타깃**: `wasm32-unknown-unknown`, `crate-type = ["cdylib"]`, wasm-bindgen 불사용(D6). 내보내기는 `#[no_mangle] extern "C"` 11개, 가져오기는 `pt_host` 모듈 7개. 문자열은 선형 메모리 `(ptr, len)`으로 주고받고 결과는 run별 결과 버퍼에 쓴다. WASI는 쓰지 않는다(브라우저가 1차 소비처, Node 하네스도 같은 글루를 쓴다).

| export | 역할 |
|---|---|
| `pt_alloc(len) -> ptr`, `pt_free(ptr, len)` | 호스트가 문자열을 넣을 버퍼 |
| `pt_version()` | `{version, specVersion}` JSON → 결과 버퍼 |
| `pt_validate(src, len)` | `Engine::validate` 결과 JSON(propertee-js `checkScript` 대응) |
| `pt_run_new(src, len, cfg, len) -> handle` | cfg JSON: `props, args, sourceId, ignored, hidden, externals(이름 목록), loopLimitWarns, debug(breakpoints)` |
| `pt_run_poll(handle) -> i32` | `0` Done / `n > 0` Sleep n ms / `-1` WaitHost / `-2` Aborted |
| `pt_run_outcome(handle)` | `{ok, error, result, returnValue, hasExplicitReturn}` JSON → 결과 버퍼 |
| `pt_host_complete(handle, req, ok, payload, len)` | 호스트 요청 완료(JSON Value 또는 에러 문자열) |
| `pt_run_abort(handle)`, `pt_run_free(handle)` | 취소·해제 |
| `pt_result_ptr()`, `pt_result_len()` | 마지막 결과 버퍼 |

| import (`pt_host`) | 역할 |
|---|---|
| `now_ms() -> f64`, `wall_ms() -> f64`, `tz_offset_min() -> i32` | `HostClock`(`performance.now`, `Date.now`, `getTimezoneOffset`) |
| `random() -> f64` | `random_u64` 재료 |
| `out(ptr, len)`, `err(ptr, len)` | 출력 sink(동기, PRINT 한 줄) |
| `request(handle, ptr, len) -> req_id` | 호스트 요청. JSON `{kind, ...}`, kind ∈ `env | file_read | file_write | file_append | file_exists | file_info | list_dir | mkdir | delete | http | external | resolve_module | debug_break` |

- **`propertee.js` 글루**(의존성 0, ES module, 약 250줄): 인스턴스화, `TextEncoder/Decoder`, `createRun(source, cfg, host) → { done: Promise<Outcome>, abort() }`, poll 루프(`Sleep(ms)` → `setTimeout`, `WaitHost` → 호스트 Promise 완료 후 `pt_host_complete` 뒤 재호출), 호스트 요청 디스패치(`host.readFile(path)` 같은 Promise 반환 메서드로 매핑). 브라우저와 Node에서 같은 파일.
- **`WebPlatform`**(Rust, wasm crate 안): `PlatformProvider`/`Clock`/`ModuleResolver`/`DebugHandler`/async 외부 함수를 호스트 요청으로 구현. 완료 테이블은 평범한 Rust 데이터라 `HostFuture: Send`를 만족한다(wasm-bindgen의 `JsValue`가 `!Send`인 문제를 피하는 또 다른 이유). 파일 I/O는 JS 쪽 가상 FS(propertee-js 플레이그라운드가 이미 가진 것), HTTP는 `fetch`, ENV는 빈 맵, SHELL은 `UnsupportedTaskRunner`.
- **디버거**: `on_break`가 프레임 스냅샷(`{threadId, threadName, sourceId, line, statement, vars, globals, callStack}`)을 `debug_break` 요청으로 보내고 완료 payload `continue | step_into | step_over | step_out | quit`을 받아 `DebugFrame`에 적용한다. 프레임 내 `eval`은 wasm 1차 범위 밖(propertee-js 플레이그라운드에도 없다).
- **플레이그라운드 UI**: `../propertee-js/docs/index.html`(3,188줄)을 `web/playground/index.html`로 가져와 엔진 호출부 2곳(`new ProperTeeCustomVisitor` + `scheduler.run`, 2646–2651과 2852–2874)과 디버그 제어 3개 함수(`debugStep/debugContinue/debugStop`, 2894–2910)만 글루 호출로 바꾼다. 가상 FS·HTTP·샘플·레퍼런스 패널·`checkScript` 호출(→ `pt_validate`)은 그대로 쓴다. JS 쪽에서 `registerExternal`로 덮어쓰던 파일 빌트인은 Rust에서는 `WebPlatform` 요청으로 같은 가상 FS에 닿는다.
- **빌드**: `[profile.wasm] inherits = "release", opt-level = "s", lto = "fat", panic = "abort"`; `.cargo/config.toml` `[target.wasm32-unknown-unknown] rustflags = ["-C", "link-arg=-zstack-size=16777216"]`; `build-wasm.sh` → `dist/wasm/propertee.wasm` + `propertee.js` + `.sha256`. binaryen `wasm-opt`은 있으면 쓰고 없어도 되는 선택 단계(C++ 도구라 폐쇄망 필수 도구에 넣지 않는다). `panic = "abort"`라 트랩이 나면 인스턴스를 버리고 run마다 새 인스턴스를 만든다(모듈 컴파일은 1회).
- **크기**: regex 포함 약 1.5–2 MB(gzip 0.5 MB) 예상 → M7에서 측정. 과하면 `regex` feature off 변형 또는 `regex-lite`(순수 Rust 단일 crate) 검토.
- **검증**: `web/test/wasm-conformance.mjs`가 Node(v25 확인됨)로 136 fixture 전부를 글루 경유로 실행한다. 호스트 주입은 Java `ConformanceTest.engineFor`와 같은 표를 JS로 옮긴다(props/args/외부 함수/ignored·hidden/temp dir은 Node `fs`/모듈 리졸버는 `tests/util`). `.expected`는 네이티브 하네스와 같은 파일.

---

## 4. Crate 구조

```
propertee-rust/
  Cargo.toml                 # workspace (resolver 2, edition 2021, license BSD-3-Clause 가정)
                             # [profile.release] lto thin, codegen-units 1 / [profile.wasm] inherits release, opt-level s, panic abort
  Cargo.lock                 # 커밋 (vendor와 짝)
  .cargo/config.toml         # floe/rust와 동일: musl은 rust-lld + crt-static, crates.io → vendored-sources; wasm32는 -zstack-size
  vendor/                    # `cargo vendor` 산출물 커밋 — regex 계열 5개 (순수 Rust)
  build-linux.sh             # floe/rust/build-linux.sh 대응: gnu 동적 + musl 정적, sha256
  build-wasm.sh              # wasm32 빌드 → dist/wasm/ (+ 선택적 wasm-opt), sha256
  BUILD.md                   # 오프라인 반입 빌드 절차 (floe/rust/BUILD.md 형식 + rust-std wasm32 컴포넌트)
  crates/
    propertee-core/          # 라이브러리: parser/ value/ builtin/ coop/ interp/ host/ module/ task/
      src/lib.rs             #   네이티브 전용(DefaultPlatform, SystemClock, block_on, SimpleTaskRunner)은 cfg(not(wasm32))
      tests/conformance.rs   # 136 fixture 하네스 (하드코딩 목록, Java Fixtures.java 대응)
      tests/fixtures/        # ../propertee2-java/propertee-core/src/test/resources/tests 복사본
    propertee-cli/           # [[bin]] name = "propertee2": main.rs repl.rs dap.rs file_module_resolver.rs (네이티브)
    propertee-wasm/          # cdylib: abi.rs(유일한 unsafe) exports.rs web_platform.rs
  web/
    propertee.js             # 글루 (브라우저·Node 공용, 의존성 0)
    playground/index.html    # propertee-js docs/index.html 이식
    test/wasm-conformance.mjs# Node로 136 fixture를 wasm 경유 실행
  dist/                      # propertee2-linux-gnu, propertee2-linux-x86_64, wasm/propertee.wasm + propertee.js (+ .sha256), propertee2-macos-arm64(개발용)
  docs/
    PORTING_PLAN.ko.md       # 이 문서(이동 예정)
    LANGUAGE.md              # 스펙 사본(런타임 주석 없는 정본 byte-copy — propertee-js 방식)
    conformance-tests.md     # Java 문서 사본 + Rust 차이 기록
  tools/
    dump-ast.sh              # Java/Rust 파스 트리 대조용 (M1)
    diff-run.sh              # jar vs 바이너리 차등 실행 (§6)
```

- `propertee-core` feature: `regex`(기본 on), `shell`(기본 on, `/bin/sh` 사용, wasm32에서는 비어 있음). HTTP는 feature 없이 std 구현(`http://` 전용, §3.4).
- 릴리스 프로필: `lto = "thin"`, `codegen-units = 1`(floe/rust와 동일). wasm은 별도 named profile.
- `cargo build --offline`과 `cargo build --offline --target wasm32-unknown-unknown -p propertee-core -p propertee-wasm`이 M0부터 항상 성공해야 한다(CI에서 네트워크 차단 상태로 빌드).

---

## 5. 마일스톤

각 마일스톤은 "통과 fixture 수"로 완료를 측정한다. Java 런타임의 PA–PF 단계를 거의 그대로 따른다.

### M0. 골격 (1일)
- workspace, 세 crate(bin 이름 `propertee2`, `propertee-wasm` 껍데기), CI용 `cargo test`, fixture 136쌍 + `util/` 복사, `conformance.rs` 하네스(전부 `#[ignore]`로 시작해 통과하는 것부터 해제).
- **폐쇄망 골격을 처음부터**: `regex`를 추가한 뒤 `cargo vendor`, `.cargo/config.toml`(vendored-sources + musl rust-lld + wasm32 stack size), `cargo build --offline --target x86_64-unknown-linux-musl`이 빈 프로젝트에서 통과하는지 확인. `build-linux.sh`/`BUILD.md`는 floe/rust 것을 바이너리 이름만 바꿔 가져온다.
- **wasm 골격**: `rustup target add wasm32-unknown-unknown`(현재 미설치 — 개발 머신은 온라인, 폐쇄망은 BUILD.md에 `rust-std-1.97.1-wasm32-unknown-unknown` 반입 추가), `cargo build --offline --target wasm32-unknown-unknown -p propertee-core -p propertee-wasm` 통과, `web/propertee.js` 최소 글루로 Node에서 `pt_version()` 문자열을 읽는 1회 확인. `Instant::now`/`SystemTime::now`/`std::thread` 직접 사용을 코어에서 금지하는 grep 체크 추가.
- rust-floe 쪽에 `propertee-core` path dependency를 임시로 추가해 `cargo vendor` 병합과 오프라인 빌드가 되는지 1회 확인(실제 사용 코드는 M10).
- 하네스 호스트 배선은 Java `ConformanceTest.engineFor`와 동일: `-p`(34, 86), 외부 함수(41, 71), ignored/hidden(73, 74, 111, 112), temp dir(85, 124, 125), `_ARGS`(130), 모듈 리졸버(133). `86_props_object`만 끝 개행 없음 처리.

### M1. 렉서·파서·AST (2일)
- 완료 조건: 136 fixture + 모듈 2개 파싱 성공, Java 파스 트리 덤프와 S-식 비교 일치, 구문 오류 `at_eof` 판정 테스트.

### M2. 값 모델·PURE 빌트인 (3일)
- `Value`, `TeeFormat`(display/json/ECMA 숫자), `JsonParser`, `Result`/브랜드, `TeeError`, `Ranges`, PURE 카탈로그 전부. `Clock` trait + `SystemClock`(TZif 파서) + `VirtualClock`, `random_u64`.
- 완료 조건: Java `TeeFormatTest`·`BuiltinsTest`를 Rust 단위 테스트로 이식(특히 `toNumberNumerals`, 숫자 표시 경계 `1e21`/`1e-7`/`0.0001`/`6000000000`). `DATE`/`TIME`이 로컬 시간대로 Java 출력과 일치.

### M3. 순차 인터프리터 (5일)
- `Engine::start`/`run` + `Interpreter`(`async fn`, multi/SLEEP/호스트 제외). `Run`은 루트 fiber 1개를 폴링하는 최소 실행기로 시작(`Suspend::Yield`만 처리). `HostFuture`·`PlatformProvider`·`ModuleResolver` trait 자리와 `cfg(not(wasm32))` 격리를 여기서 확정.
- 완료 조건: **순차 fixture 통과**(코어 언어 21개 + 에러 16개 + 빌트인/기능 대부분 + v0.7.0~v0.25.0 배치 중 multi 없는 것) — Java PB 기준으로 약 46개 + 이후 배치분 ≈ 85~90개. jar 대비 실행 시간 측정 기록(동기 빠른 경로 필요 여부 판단). 코어가 wasm32로 계속 빌드되는지 CI 확인.

### M4. Coop 런타임 + SLEEP + blocking + 호스트 게이트 (3일)
- `Run` 완전 포팅(sleeper 힙, `blocking_future` 보조 스레드 + 완료 신호, `block_on`, abort), `DefaultPlatform`(ENV·파일), 외부 함수 3종(`register_external`/`register_external_async`/`register_pure`), 키워드·함수 숨김과 load-time 거부.
- 완료 조건: `19_thread_sleep`을 제외한 SLEEP·호스트 fixture(41, 71, 73, 74, 83, 85, 111, 112, 124, 125) 통과. 스파이크 재현 테스트: `x = f()`/`a + f()`/`return f()` 안의 SLEEP 4개가 ~1x로 겹침, blocking 선행 부작용 1회, blocking Err 시 fiber가 READY로 복귀. `VirtualClock`으로 SLEEP fixture가 wall-time 없이 같은 출력.

### M5. multi / thread / monitor / limit / import (4일)
- `execMulti`/`runThreads`/모니터 워치독/투영/`limit` admission/`[THREAD ERROR]`/`[MONITOR ERROR]`/`ModuleLoader`.
- 완료 조건: **136/136 통과, 5회 반복 결정론**(실시간 `SystemClock`과 `VirtualClock` 양쪽). 타이밍 민감 fixture(`20_thread_monitor`, `56_monitor_reads_result`, `132`)는 Java 문서가 경고한 대로 재검증.
- 여기서 **0.1.0 태그**(Java 0.1.0 = PF와 같은 의미).

### M6. CLI·REPL·디버거 (3일)
- `propertee2 [-p json] [--module-root dir] [-i | --result-only] [script] [args…]`, `--version/--help`, exit code 규약(0/1/2), stdout/stderr 분리, `SimpleTaskRunner` 배선(스크립트 모드·REPL), 큰 스택 전용 스레드에서 `block_on`.
- REPL: `...>` 계속 입력, 에코 표시형(`{}` 억제), `:help :exit :load :run :debug :list :b :bd`, 파이프 입력.
- 디버거: `DebugHandler`(동기 stdin 구현), `debug>` 프롬프트(`:c :q :n :s :r :w :b :bd :vars :globals`), 워커 디버깅·스텝 고정·`quit()` 승격, 반환값 에코.
- 완료 조건: Java `ReplTest`(파이프 기반)·`DebugHandlerTest` 시나리오를 Rust 통합 테스트로 이식. `--result-only` JSON 한 줄.

### M7. wasm 브리지 + Node conformance + 플레이그라운드 (3일)
- `propertee-wasm`: ABI 11 export / 7 import(§3.8), `abi.rs`에 `unsafe` 격리, run 핸들 테이블, 결과 버퍼, `WebPlatform`(호스트 요청형 `PlatformProvider`/`Clock`/`ModuleResolver`/async 외부 함수), 스냅샷 기반 `DebugHandler`.
- `web/propertee.js` 글루 완성(poll 루프·요청 디스패치·abort), `web/test/wasm-conformance.mjs`.
- 플레이그라운드: `../propertee-js/docs/index.html` 이식, 엔진 호출부·디버그 제어 교체, 샘플 전부 실행, `debug` 문 step/continue/stop 동작.
- 완료 조건: **Node 하네스로 136/136, 5회 결정론**(네이티브와 같은 `.expected`). `.wasm` 크기·`pt_run_poll` 1회 비용 측정 기록. 브라우저(Chrome·Safari) 수동 스모크: SLEEP가 실시간으로 멈추고 Stop이 즉시 듣는다.

### M8. DAP 서버 + 배포 (2일)
- `--dap`: Content-Length 프레이밍, initialize/launch/setBreakpoints/configurationDone/threads/stackTrace/scopes/variables/evaluate/continue/next/stepIn/stepOut/disconnect. Query/Resume 큐 패턴(핸들러는 스크립트 스레드 위, 프레임 접근은 그 스레드에 위임).
- VS Code 확장의 `propertee.runtime.args`를 Rust 바이너리로 바꿔 실제 브레이크포인트 스모크.
- `sh build-linux.sh` → `dist/propertee2-linux-gnu` + `dist/propertee2-linux-x86_64` + `.sha256`(floe/rust와 같은 형식), `sh build-wasm.sh` → `dist/wasm/`, macOS arm64 개발 빌드. `propertee2 --version`은 Java처럼 `propertee2 <버전>`을 찍되 floe 관례대로 빌드 종류를 덧붙인다(`propertee2 0.1.0 (musl-static)`). 시작 스탬프는 찍지 않는다 — stdout은 conformance 계약이다.
- 오프라인 리허설: 네트워크를 끊은 상태(또는 `--offline`)에서 소스 zip만으로 `BUILD.md` 절차를 네이티브·wasm 모두 끝까지 재현.

### M9. 문서·릴리스 (1일)
- README(한/영), CHANGELOG, `docs/conformance-tests.md`에 Rust 차이(문자 단위 인덱싱, 정규식 엔진, 호출 깊이 상한, 네이티브 HTTPS 미지원, wasm 호스트 요청 계약) 기록, 스펙 저장소 README의 구현체 표에 Rust 행 추가 제안, 플레이그라운드 호스팅 위치 결정(§8.2).

### M10. rust-floe 통합 (별도 일정, 이 계획의 범위 밖)
- rust-floe 워크스페이스에 path dependency 추가, `cargo vendor` 병합, floe의 `PlatformProvider`/외부 함수 배선, 데몬 취소와 `AbortHandle` 연결. 어떤 floe 기능을 ProperTee로 스크립팅할지는 rust-floe 쪽 계획에서 정한다.

합계 약 **27 작업일**(M0~M9). M3와 M4는 사람이 둘이면 병렬 가능(M4의 `Run` 실행기는 인터프리터와 독립). M7의 글루·플레이그라운드 이식(JS)은 M5 이후 누구든 병렬로 할 수 있다.

---

## 6. 검증 전략

1. **Conformance 하네스**가 최종 심판. `.expected` 수정 금지, 136개 하드코딩 목록, 5회 반복으로 결정론 확인(`cargo test -- --test-threads=1`로 fixture 간 간섭 배제 후, 다시 병렬로도 통과해야 함). `SystemClock`과 `VirtualClock` 양쪽에서 돌린다.
2. **wasm conformance**: 같은 136개를 `web/test/wasm-conformance.mjs`가 Node로 글루 경유 실행. `cargo test`의 한 테스트가 `node`가 있으면 이 스크립트를 호출하고 없으면 skip한다. CI는 `cargo build --target wasm32-unknown-unknown`을 항상 돌린다.
3. **파스 트리 대조(M1)**: Java 쪽에 ANTLR 트리를 S-식으로 덤프하는 30줄짜리 테스트를 임시 추가하고 Rust AST 덤프와 diff. 우선순위·`not` footgun·동적 키·range 리터럴이 모두 여기서 걸러진다.
4. **차등 테스트**: `propertee2.jar`와 Rust 바이너리에 같은 `.tee`를 넣고 stdout/stderr/exit code를 비교하는 스크립트(`tools/diff-run.sh`). `ProperTee/README.md`의 예제, `propertee-java/sample/`, `propertee-js/sample/`, 플레이그라운드 샘플을 코퍼스로 쓴다(`test.tee` 포함).
5. **단위 테스트 이식**: Java `TeeFormatTest`, `BuiltinsTest`, `CoopRuntimeTest`, `ValidatorTest`, `ImportTest`, `MultiLimitTest`, `EngineSessionTest`, `DebugHandlerTest`, `ReplTest`, `DapTest`, `ShellTest` 순. JUnit 이름을 Rust 테스트 이름에 남겨 추적 가능하게 한다.
6. **스파이크 재현(M4)**: Java `docs/spike-findings.md`의 step 1~5를 Rust 테스트로 재현(ABCABCABC 30회, 오버랩 ~1x, 부작용 1회, blocking Err 시 fiber READY 복귀).
7. **async 회귀 가드**: 주요 `async fn`의 future 크기를 `size_of`로 단언하는 테스트(상태 기계 폭주 감지), jar 대비 fixture 전체 실행 시간(M3·M5 기록), `poll` 재귀 깊이별 스택 사용량 측정으로 호출 깊이 상한 값을 정한다.
8. **스트레스**: `multi`에 워커 500개 + `limit 50`, 재귀 깊이 5,000, 1 MiB 넘는 SHELL 출력, wasm에서 워커 500개(메모리 상한 확인).

---

## 7. 위험과 대응

| 위험 | 영향 | 대응 |
|---|---|---|
| colored 평가기의 비용(재귀 지점 `Box::pin` 할당, future 크기) | 실행 시간·메모리 | await 없는 가지는 동기 helper로 분리, future 크기 단언 테스트, M3에서 jar 대비 측정 후 `may_suspend` 동기 빠른 경로 추가 여부 결정. 실제 워크로드는 I/O 바운드 스크립트라 허용 범위 예상. |
| `poll` 재귀가 OS 스택을 씀 → 깊은 사용자 재귀에서 오버플로 | 크래시(Java는 StackOverflowError → 런타임 에러) | 네이티브는 큰 스택 전용 스레드, wasm은 `-zstack-size`, 호출 깊이 상한 + `Runtime Error` 변환, 스펙 이슈로 상한 명문화 제안. |
| 보조 스레드 완료 시점의 비결정성 | blocking 호출이 섞인 스크립트의 순서 | Java와 동일한 성질(바톤 재획득은 규칙대로). fixture는 blocking 결과 순서에 의존하지 않도록 이미 설계됨. |
| wasm 바이너리 크기(regex 포함) | 플레이그라운드 로딩 | M7 측정. `regex` feature off 변형, `regex-lite`, `opt-level = "s"`, 선택적 `wasm-opt`. |
| wasm에 시간·엔트로피·스레드·fs·net이 없음 | 코어가 std를 직접 부르면 panic | `Clock`/`PlatformProvider` 경유 강제, `cfg(not(wasm32))` 격리, CI grep + wasm32 빌드. |
| 브라우저 `fetch`의 CORS, `panic = "abort"` 트랩 | HTTP 샘플 실패, 인스턴스 소실 | propertee-js 플레이그라운드와 같은 제약(문서화). run마다 새 인스턴스. |
| Java 정규식 vs `regex` crate 기능 차이 | `MATCHES`/`REGEX_FIND` 패턴 호환 | 1차 `regex`, 컴파일 실패 메시지 형식 통일, `fancy-regex` feature 준비. 코퍼스에서 lookaround 사용 여부 조사. |
| UTF-16 vs 문자 단위 인덱싱 | 비-BMP 문자열에서 `LEN`/`SUBSTRING` 결과 차이 | 문자 단위로 결정·문서화, 스펙 저장소에 명시 제안. fixture는 ASCII라 영향 없음. |
| 숫자 표시 자릿수 소스 차이(`Double.toString` vs Rust 최단 표기) | 극단값 표시 불일치 | 양쪽 모두 "최단 왕복"이 목표라 일치 기대. `TeeFormatTest` 경계값 + 무작위 f64 10만 개 차등 테스트로 확인. |
| `DATE`/`TIME` 로컬 시간대(TZif 수제 파서) | 포맷·시간대 불일치 | 전환 테이블 + POSIX TZ footer까지 처리, Java 출력과 차등 테스트(시간 의존 fixture 64는 출력 형태만 검증). |
| 네이티브 HTTPS 미지원(순수 Rust TLS 부재) | `https://` 호출이 transport 실패 Result | 기본 플랫폼은 `http://`만. 호스트가 `PlatformProvider`로 교체. wasm은 `fetch`라 가능. 문서에 명시. |
| vendor 크기·버전 불일치 | 반입 zip 크기, floe와 crate 중복 | 외부 의존은 regex 계열 5개로 고정(약 6 MB 소스). `Cargo.lock` 버전을 floe/rust와 맞추고, 소비자에서 `cargo vendor` 재실행으로 병합. wasm도 crate 추가 0. |
| 디버거 핸들러가 바톤을 쥔 채 stdin 대기 | 의도된 freeze | 실행기 전체가 멈추고 만기 sleeper는 재개 시 `(wake_at, id)` 순으로 한꺼번에 깨어난다 — Java(절대 시각 기반)와 관찰 가능한 순서 동일. 테스트로 고정. |
| 스펙이 계속 전진(v0.25.0 이후) | 포팅 중 목표 이동 | 기준선을 `567419c`/v0.25.0으로 고정, M5 완료 후 Java CHANGELOG diff로 따라잡기. |

---

## 8. 결정된 사항과 잔여 확인 항목

### 8.1 결정됨 (사용자·착수 시)

| 항목 | 결정 | 계획 반영 |
|---|---|---|
| 소비처 (2026-10-15) | **CLI + rust-floe 임베딩**. TeeBox(Java)는 당분간 Java 런타임 유지. | §2.1, §3.7, M10. v1-API façade 미포팅(D5) 유지. |
| wasm (2026-10-16, 변경) | **목표에 포함** — 브라우저 플레이그라운드(propertee-js GitHub Pages 플레이그라운드의 Rust 엔진 대체). 10-15에는 비목표였음. | D1을 OS 스레드 모델에서 **async 태스크 + 단일 스레드 실행기**로 변경(§3.2), `Clock`/`HostFuture` 도입(§3.6), `propertee-wasm` crate·`web/`·M7 신설(§3.8), D6에 wasm-bindgen 불사용, D7에 ABI `unsafe` 예외, 합계 23→27일. |
| 폐쇄망 vendor 빌드 (2026-10-15) | **필요** | D6 순수 Rust 의존성 정책, `vendor/`·`.cargo/config.toml`·`build-linux.sh`·`build-wasm.sh`·`BUILD.md`를 M0에서 구성, HTTP는 TLS 없이 std 구현, wasm32 rust-std 컴포넌트 반입. |
| 기준선 (2026-10-19, 착수 시) | Java가 계획 작성 직후 0.35.0(스펙 v0.26.0, `FILE_LINES`, fixture 136개)으로 전진 — 코드를 쓰기 전이므로 **`e76ad86`(0.35.0)을 기준선으로 채택**. | 헤더, §1.1, §3.4 `FILE_LINES` 행, 하네스 136개. |
| 바이너리 이름 (2026-10-15) | **`propertee2`** | crate `propertee-cli`의 `[[bin]] name = "propertee2"`. 라이브러리 crate는 Java artifact와 같은 `propertee-core`. wasm 산출물은 `propertee.wasm`. |

### 8.2 잔여 (작업 중 확인하면 되는 항목)

1. **라이선스**: BSD-3-Clause(ProperTee 계열)로 가정. 다르면 `Cargo.toml`의 `license`만 바꾸면 된다.
2. **문자열 인덱싱 단위**(§3.4)와 **호출 깊이 상한**(§3.2)을 스펙 저장소에 올릴지, 런타임 문서에만 둘지 — M5 완료 시점에 결정.
3. **regex 버전 고정값**: floe/rust가 regex를 아직 쓰지 않으므로 propertee-rust가 먼저 고정하고 floe 쪽이 따른다.
4. **플레이그라운드 호스팅 위치**: propertee-js의 GitHub Pages를 wasm 엔진으로 교체할지, 이 저장소의 `web/`를 별도 Pages로 올릴지 — M9에서 결정. 코드 위치는 `web/`로 시작한다.
5. **wasm 디버거 범위**: 1차는 스냅샷 기반 step/continue/stop. 프레임 내 `eval`과 라인 브레이크포인트 UI는 플레이그라운드 요구가 생기면 추가.
6. rust-floe에서 ProperTee로 무엇을 스크립팅할지(M10) — rust-floe 계획 문서에서 다룬다.

---

## 9. 참고 경로

- 런타임 설계 정본: `../propertee2-java/docs/java25-vthread-runtime-design-ko.md`
- 값 계약: `../propertee2-java/docs/value-model-and-builtins.md`
- conformance 목록·호스트 주입 표: `../propertee2-java/docs/conformance-tests.md`
- import 설계: `../propertee2-java/docs/import-design-and-implementation-plan-ko.md`
- 스파이크 결과: `../propertee2-java/docs/spike-findings.md`
- 스펙: `../ProperTee/LANGUAGE.md`(EN) / `LANGUAGE.ko.md`, 문법 `../ProperTee/grammar/ProperTee.g4`
- 단일 루프 실행기의 선례(제너레이터 + `Date.now()` + BLOCKED 폴링 — Rust `Run::poll`의 구조적 참고): `../propertee-js/Scheduler.js`, `ThreadContext.js`
- 플레이그라운드 UI 원본(GitHub Pages, https://flatide.github.io/propertee-js/): `../propertee-js/docs/index.html` — 엔진 호출부 2646–2651·2852–2874, 디버그 제어 2894–2910, 가상 FS·HTTP 외부 함수 1536–1774
- Rust 프로젝트 관례(워크스페이스·vendor·릴리스 프로필·계획 문서 형식): `../rust-floe/`, `../floe/rust/`
- 폐쇄망 빌드 절차·크로스 빌드 설정의 원본: `../floe/rust/BUILD.md`, `../floe/rust/build-linux.sh`, `../floe/rust/.cargo/config.toml`
- 임베딩 소비자의 path dependency 예: `../rust-floe/Cargo.toml` `[workspace.dependencies]`
