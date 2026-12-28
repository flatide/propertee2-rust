# Conformance 테스트 목록 — propertee-rust

이 문서는 `propertee2-java`(0.58.0)의 `docs/conformance-tests.md`를 이 저장소에 맞게 옮긴 것이다.
fixture 목록과 스펙 배치별 설명은 Java 문서와 같고, 하네스·호스트 주입과 fixture 밖의 테스트는 Rust와
wasm 기준으로 고쳤다. 끝의 [Rust 차이](#rust-차이)는 Java 런타임과 의도적으로 다르게 동작하는 지점의
목록이다.

기준은 Java `conformance/Fixtures.java`와 같은 **198쌍** `.tee/.expected`다(31·79·104·155·156·170은 결번).
파일은 `../propertee2-java/propertee-core/src/test/resources/tests`에서 그대로 복사해
`crates/propertee-core/tests/fixtures/`에 두었고, `import` fixture가 쓰는 모듈 소스
`util/file.1.tee`·`util/file.2.tee`와 `shop/`의 넷도 함께 있다. `.expected`는 절대 고치지 않는다.

## 하네스

| 하네스 | 위치 | 실행 |
|---|---|---|
| 네이티브 | `crates/propertee-core/tests/conformance.rs` | `cargo test -p propertee-core --test conformance` |
| wasm (Node) | `web/test/wasm-conformance.mjs` | `sh build-wasm.sh` 후 `node web/test/wasm-conformance.mjs --repeat 5 --clock both` |

- **네이티브.** fixture 목록은 Java처럼 **하드코딩**한다(자동 발견이 아니다 — `all_fixtures_listed`가
  디렉터리와 목록이 어긋나면 실패한다). fixture마다 `#[test]` 하나(`f066_sort` 식 이름, 실시간 시계)가
  있고, `all_fixtures_virtual_clock`이 198개 전부를 `VirtualClock`으로 한 번 더 돌리며(SLEEP·monitor가
  wall time 없이 결정적으로 돈다), `all_fixtures_sliced_by_every_poll_budget`이 198개 전부를 poll 방식
  (`Engine::start`)으로 poll 예산 1–16에서 가상 시계로 돌려 예산이 출력을 바꾸지 않는지 보고,
  `check_agrees_with_the_run_on_every_fixture`(Java 0.54.0)가 `Engine::check`가 거부하는 fixture는 실행도 같은
  에러 한 줄로 거부됨을 본다 — 목록 검사 `all_fixtures_listed`까지 모두 202개 테스트다. 출력은 Java `Engine.run(source, props, platform)`과 같은
  버퍼 모드(`Engine::run`: 두 sink를 순서대로 합치고, 런타임 에러는 `Runtime error: <positioned>\n` 한 줄,
  `onerror` 핸들러가 이어지는 에러는 핸들러보다 먼저 같은 버퍼에 그 줄)이다.
  `PROPERTEE_CONFORMANCE_REPEAT=N`이면 run마다 N번 반복해 결정론을 확인한다. 한 fixture만:
  `cargo test -p propertee-core --test conformance f066_sort`. `regex` 기능 없이 빌드하면
  (`--no-default-features`) 그 기능이 필요한 다섯 개(`81_string_matching`, `141`–`144`)는 건너뛴다
  (`REGEX_FIXTURES`).
- **wasm.** 같은 198개와 같은 `.expected`를 `web/propertee.js` 글루와 `propertee.wasm`으로 Node에서
  돌린다. `--repeat N`, `--clock real|virtual|both`, `--only 01_variables_types,66_sort`,
  `--wasm <파일>`(기본 `dist/wasm/propertee.wasm`), `--smoke`(ABI·글루·플레이그라운드·엔진 검사만).
  `cargo test -p propertee-wasm`은 `node`와 `dist/wasm/propertee.wasm`이 있으면 이 하네스를
  `--smoke`와 `--repeat 5 --clock both`로 부른다(직접 빌드하지는 않는다; `PROPERTEE_WASM`으로 다른
  빌드를 지정). 글루·플레이그라운드·엔진 검사 하네스(`glue-run.mjs`, `playground-page.mjs`,
  `engine-checks.mjs`, `abi-fuzz.mjs` 등)는 [`BUILD.md`](../BUILD.md)의 검증 절에 있다.
- **CLI.** CLI는 호스트 주입이 없으므로 fixture 출력이 `.expected`와 다를 수 있다(-p가 필요한 34 등).
  CLI의 동치는 jar와의 차등 실행으로 본다: `tools/diff-run.sh crates/propertee-core/tests/fixtures`는
  같은 스크립트를 jar와 `propertee2`로 돌려 stdout·stderr·종료 코드를 비교한다(jar는 세 번 돌려 jar 자신의
  출력이 달라지는 스크립트를 가려낸다).

현재 결과(2026-12-28, 0.14.0 — 스펙 v0.48.0, Java 0.63.1을 따름; jar 0.63.1이나 릴리스 전에 그 소스로 만든, 클래스가 모두 같은
jar; load average 약 4–8):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance -- --test-threads=1`이
  202/202 통과(62 s; 버전 번호를 올리기 전의, 같은 코드).
- wasm: `node web/test/wasm-conformance.mjs --repeat 5`가 `dist/wasm/propertee.wasm`(0.14.0)으로 두 시계에서 검사
  396/396(1,980 run, 실시간 54 s와 가상 시계 9 s를 동시에), `--smoke` 84/84.
- CLI: `tools/diff-run.sh`가 그 jar와 release `propertee2`로, 그리고 jar 0.63.1과 `dist/`의 macOS 바이너리(0.14.0)로 `.tee`
  204개 모두 `SAME`. CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 313개가 jar에 대고도 통과하고(jar의 사용법에는
  `--lsp` 줄을 넣고 비교한다 — R-CLI-11), 기록 말뭉치 131개와 파서 참조 덤프 204개·묶음 넷이 jar와 같다. 테스트
  1,743개(doctest 25개는 debug에서, 나머지는 debug·release).
- 복사: 읽은 `FILE_LINES` 배열, 루프, 스레드의 값에 관한 무작위 프로그램 11,100개가 jar와 같다
  ([아래](#java-0631-읽은-file_lines-배열의-복사-138-갱신)).
- 언어 서버(R-CLI-11): 이웃 저장소의 `.tee` 909개를 무작위 지점에서 잘라 입력 중인 문서로 만들어 `dist/`의 macOS
  바이너리로 시드 둘 — 문서 판 12,557개, 요청 416,562개 — 을 돌려 에러 0. 에러 진단은 905개에서 `--check`와
  판정·메시지·위치까지 같다. 다른 4개는 아래 0.13.0 때와 같은 `shop/invoice.tee`의 사본들이다.

0.13.0 때의 결과(2026-12-24, 0.13.0 — 스펙 v0.47.0, Java 0.62.0을 따름; jar 0.62.0; load average 약 15–28):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance -- --test-threads=1`이
  198/198 통과(67 s; 버전 번호를 올리기 전의, 같은 코드).
- wasm: `node web/test/wasm-conformance.mjs --repeat 5`가 `dist/wasm/propertee.wasm`(0.13.0)으로 두 시계에서 검사
  388/388(1,940 run, 실시간 56 s와 가상 시계 16 s를 동시에), `--smoke` 84/84.
- CLI: `tools/diff-run.sh`가 jar 0.62.0과 release `propertee2`로, 그리고 `dist/`의 macOS 바이너리(0.13.0)로 `.tee` 200개
  모두 `SAME`. CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 313개가 jar에 대고도 통과하고(jar의 사용법에는
  `--lsp` 줄을 넣고 비교한다 — R-CLI-11), 기록 말뭉치 126개와 파서 참조 덤프 200개·묶음 넷이 그대로다. 테스트
  1,733개(doctest 25개는 debug에서, 나머지는 debug·release).
- 모듈의 import: 무작위 모듈 그래프의 스니펫 12,291개가 jar와 같다([아래](#spec-v0470-모듈의-import-200)).
- 언어 서버(R-CLI-11): 이웃 저장소의 `.tee` 892개를 무작위 지점에서 잘라 입력 중인 문서로 만들어 `dist/`의 macOS
  바이너리로 시드 둘 — 문서 판 12,326개, 요청 408,320개 — 을 돌려 에러 0. 에러 진단은 888개에서 `--check`와
  판정·메시지·위치까지 같다. 다른 4개는 네 저장소의 `shop/invoice.tee`로, 모듈로 연 문서의 import를 위의
  디렉터리에서 찾기 때문이다(`--check --module-root`로 그 디렉터리를 주면 같다).

0.12.0 때의 결과(2026-12-22, 0.12.0 — 스펙 v0.46.0, Java 0.61.0을 따름; jar 0.61.0; load average 약 5–25):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(11 s)과
  `--test-threads=1`(72 s) 모두 197/197 통과(버전 번호를 올리기 전의, 같은 코드).
- wasm: `node web/test/wasm-conformance.mjs --repeat 5`가 `dist/wasm/propertee.wasm`(0.12.0)으로 두 시계에서 검사
  386/386(1,930 run, 실시간 60 s와 가상 시계 22 s를 동시에), `--smoke` 83/83.
- CLI: `tools/diff-run.sh`가 jar 0.61.0과 release `propertee2`로, 그리고 `dist/`의 macOS 바이너리(0.12.0)로 `.tee` 195개
  모두 `SAME`. CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 312개가 jar에 대고도 통과하고(jar의 사용법에는
  `--lsp` 줄을 넣고 비교한다 — R-CLI-11), 기록 말뭉치 126개와 파서 참조 덤프 195개·묶음 넷이 그대로다. 두 목록 함수를
  옵션과 함께 무작위로 부른 36,000건도 CLI로 jar와 같다
  ([아래](#spec-v0460-list_dir-나열-옵션-종류와-숨김-항목-199-그리고-140-갱신)). 테스트 1,709개(debug·release).
- 언어 서버(R-CLI-11; 보여 주는 설명 말고는 0.11.1의 것): 이웃 저장소의 `.tee` 871개를 무작위 지점에서 잘라 입력 중인
  문서로 만들어 `dist/`의 macOS 바이너리로 시드 둘 — 문서 판 12,066개, 요청 400,040개 — 을 돌려 에러 0. 871개
  모두에서 에러 진단이 `--check`와 판정·메시지·위치까지 같다.

0.11.1 때의 결과(2026-12-19, 0.11.1 — 스펙 v0.45.0, Java 0.60.0을 따름; jar 0.60.0; load average 약 5–7):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.3 s)과
  `--test-threads=1`(49.8 s) 모두 196/196 통과(버전 번호를 올리기 전의, 같은 코드).
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.11.1)으로
  검사 384/384(1,920 run, 45 s), `--smoke` 83/83.
- CLI: `tools/diff-run.sh`가 jar 0.60.0과 release `propertee2`로, 그리고 `dist/`의 macOS 바이너리(0.11.1)로 `.tee` 194개
  모두 `SAME`. CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 312개가 jar에 대고도 통과하고(jar의 사용법에는
  `--lsp` 줄을 넣고 비교한다 — R-CLI-11), 기록 말뭉치 126개와 파서 참조 덤프 194개·묶음 넷이 그대로다. 테스트
  1,704개(debug·release).
- 언어 서버(R-CLI-11): 이웃 저장소의 `.tee` 871개를 무작위 지점에서 잘라 입력 중인 문서로 만들어, release 바이너리로
  시드 셋과 `dist/`의 macOS 바이너리로 시드 하나 — 문서 판 24,000여 개, hover·정의로 이동·포맷팅을 포함한 요청
  797,000여 개 — 를 돌려 에러 0. 871개 모두에서 `dist/` 바이너리의 에러 진단이 `--check`와 판정·메시지·위치까지
  같다. 포맷팅은 871개와 그 변형 26,130개에서 flatcode의 `format.rs`(고치지 않고 컴파일한 것)와 같은 글을 내고, 식별자
  29,785개에서 정의는 flatcode의 `symbols.rs`와 72곳 말고 같다(그 72곳은 서버가 더 아는 곳 — m9 (s) 1·5).

0.11.0 때의 결과(2026-12-18, 0.11.0 — 스펙 v0.45.0, Java 0.60.0을 따름; jar 0.60.0; load average 약 8–12):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.3 s)과
  `--test-threads=1`(49.7 s) 모두 196/196 통과(버전 번호를 올리기 전의, 같은 코드).
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.11.0)으로
  검사 384/384(1,920 run, 46 s), `--smoke` 83/83.
- CLI: `tools/diff-run.sh`가 jar 0.60.0과 release `propertee2`로, 그리고 `dist/`의 macOS 바이너리(0.11.0)로 `.tee` 194개
  모두 `SAME`. CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 312개가 jar에 대고도 통과하고(jar의 사용법에는
  `--lsp` 줄을 넣고 비교한다 — R-CLI-11), 기록 말뭉치 126개와 파서 참조 덤프 194개·묶음 넷이 그대로다. 테스트
  1,687개(debug·release).
- 언어 서버(R-CLI-11): 이웃 저장소의 `.tee` 871개를 무작위 지점에서 잘라 입력 중인 문서로 만들어, release 바이너리로
  시드 넷(하나는 fixture만)과 `dist/`의 macOS 바이너리로 시드 하나 — 문서 판 25,000여 개, 진단·시맨틱 토큰·자동완성·
  파라미터 안내 요청 228,000여 개 — 를 돌려 에러 0, 6 ms를 넘긴 요청 없음. 871개 모두에서 두 바이너리의 에러 진단이
  `--check`와 판정·메시지·위치까지 같다.

0.10.1 때의 결과(2026-12-18, 0.10.1 — 스펙 v0.45.0, Java 0.60.0을 따름; jar 0.60.0; load average 약 8–12):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.7 s)과
  `--test-threads=1`(52.3 s) 모두 196/196 통과.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.10.1)으로
  검사 384/384(1,920 run, 46 s), `--smoke` 82/82.
- CLI: `tools/diff-run.sh`가 jar 0.60.0과 release `propertee2` 0.10.1로 `.tee` 194개 모두 `SAME`, `dist/`의 macOS
  바이너리로는 193개가 `SAME`이고 하나(`126_multi_limit_cap`)는 jar 자신의 세 번이 서로 달라(부하) 판정하지 않았다가 다시
  돌려 `SAME`. CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 312개가 jar에 대고도 통과하고(새
  `progress_events_for_a_client_that_reports_progress`는 진행 보고를 청하지 않는 클라이언트의 흐름만 jar와 비교한다), 기록
  말뭉치 126개와 파서 참조 덤프 194개·묶음 넷이 그대로다. 테스트 1,653개(debug·release).
- DAP 진행 이벤트: `dist/`의 macOS 바이너리가 진행 보고를 청한 클라이언트에 `tests/dap.rs`의 기록과 같은 이벤트를 보낸다.

0.10.0 때의 결과(2026-12-18, 0.10.0 — 스펙 v0.45.0, Java 0.60.0을 따름; jar 0.60.0; load average 약 6–10):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.6 s)과
  `--test-threads=1`(49.6 s) 모두 196/196 통과(fixture 198이 늘었다).
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.10.0)으로
  검사 384/384(1,920 run, 45 s), `--smoke` 82/82.
- CLI: `tools/diff-run.sh`가 jar 0.60.0과 release `propertee2` 0.10.0으로 `.tee` 194개(fixture 192개와 모듈 2개) 모두
  `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0), `dist/`의 macOS 바이너리로도 194개 모두 `SAME`.
  CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 311개가 jar에 대고도 통과하고, 기록 말뭉치 126개와 파서
  참조 덤프 194개·묶음 넷이 그대로다. 테스트 1,651개(debug·release; 스레드 관찰자의 테스트 5개와 doctest 하나 포함).
- `PROGRESS`: 이 기능을 위해 쓴 스크립트 22개(값의 종류, 사본, 위치가 붙은 에러와 `onerror`, 멈춘·kill된·`limit`에
  기다리던 워커와 `onstop`, monitor 안의 monitor, 모듈, `FILE_LINES`, `SHELL`)가 `dist/`의 macOS 바이너리로 jar 0.60.0과
  같고(jar는 세 번), fixture 198과 함께 REPL 세 방식(`--show-result -i`, 줄 입력, 줄 입력+`--show-result`) 69건도 같다.
  디버거에서 멈춘 워커가 평가한 `PROGRESS`, `--check`, `--show-result`도 jar와 같다(클래스가 같은 작업 사본 jar로).

0.9.0 때의 결과(2026-12-18, 0.9.0 — 스펙 v0.44.0, Java 0.59.0을 따름; jar 0.59.0; load average 약 15–25):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.7 s)과
  `--test-threads=1`(50.7 s) 모두 195/195 통과(fixture 197에 다섯 줄이 늘었다). 같은 날 릴리스 전 트리에서는 11 s와
  52 s였다.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.9.0)으로
  검사 382/382(1,910 run, 44 s), `--smoke` 82/82.
- CLI: `tools/diff-run.sh`가 jar 0.59.0과 release `propertee2` 0.9.0으로 `.tee` 193개(fixture 191개와 모듈 2개) 모두
  `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0), `dist/`의 macOS 바이너리로도 193개 모두 `SAME`.
  CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 311개가 jar에 대고도 통과하고, 기록 말뭉치 126개와 파서
  참조 덤프 193개·묶음 넷이 그대로다. 테스트 1,641개(debug·release).
- 인코딩: jar의 `TextEncoding`에 대고 디코딩 20,000건·인코딩 20,000건·이름 84,624건(JDK의 모든 charset 이름과 별칭을
  그대로·대문자·소문자·섞어서, 열한 이름의 근접 오답 — 공백, `_`/`-` 바꿈, 전각, `ſ`·`ı`·`İ`·`K`(켈빈) — 와 무작위
  이름 20,000개)이 모두 같았다(jar와 이 런타임 모두 받는 이름은 열한 이름의 대소문자 변형 167건). 처음에는 Java 작업
  사본으로 빌드한 jar(클래스 파일이 0.59.0 jar와 같고 MANIFEST의 버전만 다르다)와, 릴리스 때 0.59.0 jar와 다시 비교했다.

0.8.0 때의 결과(2026-12-17, 0.8.0 — 스펙 v0.43.0, Java 0.58.0을 따름; jar 0.58.0; load average 약 10–15):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(11.3 s)과
  `--test-threads=1`(58.1 s) 모두 195/195 통과(fixture 197이 늘었다). 같은 날 릴리스 전 트리에서는 10.9 s와
  53.5 s였다.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.8.0)으로
  검사 382/382(1,910 run, 47 s), `--smoke` 82/82.
- CLI: `tools/diff-run.sh`가 jar 0.58.0과 release `propertee2` 0.8.0으로 `.tee` 193개(fixture 191개와 모듈 2개)
  모두 `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0), `dist/`의 macOS 바이너리로도 193개 모두 `SAME`.
  CLI·REPL·디버거·`--check`·`--show-result`·DAP 테스트 311개(`tests/cli.rs`·`repl.rs`·`check.rs`·`dap.rs`·
  `dap_vscode.rs`)가 jar에 대고도 통과한다. 릴리스 전 트리에서 fixture 191개 전부를 REPL로 세 가지 —
  `--show-result -i F.tee`, `F.tee`의 줄들을 REPL 입력으로, 같은 입력을 `--show-result`로 — 돌린 573건이 jar와
  byte 단위로 같았다(jar는 두 번씩 돌려 jar 자신이 달라지는 경우를 가렸는데 없었다). 기록 말뭉치 126개가 그대로이고,
  파서 참조 덤프 193개와 묶음 넷이 0.58.0 jar의 것과 같다.
- 인코딩(0.57.0 jar에 대고, 아래 v0.43.0 절): 변환표 다섯 개의 1·2바이트 입력과 BMP 글자 전부, 무작위 디코딩·인코딩·
  이름 83,904건, 무작위 스크립트 447개.

0.7.0 때의 결과(2026-12-17, 0.7.0 — 스펙 v0.42.0, Java 0.56.0을 따름; jar 0.56.0; load average 약 10–15):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.9 s)과
  `--test-threads=1`(65.0 s) 모두 194/194 통과(fixture 196이 늘었다). 같은 날 릴리스 전 트리에서는 10.6 s와
  48.6 s였다.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.7.0)으로
  검사 380/380(1,900 run, 51 s), `--smoke` 81/81.
- CLI: `tools/diff-run.sh`가 jar 0.56.0과 release `propertee2` 0.7.0으로 `.tee` 192개(fixture 190개와 모듈 2개)
  모두 `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0), `dist/`의 macOS 바이너리로도 192개 모두 `SAME`. CLI·REPL
  시나리오와 `--check`·`--show-result` 테스트 258개가 jar에 대고도 통과한다. 기록 말뭉치 126개가 그대로이고, 파서
  참조 덤프 192개와 묶음 넷이 0.56.0 jar의 것과 같다.

0.6.1 때의 결과(2026-12-12, 0.6.1 — Java 0.55.0을 따름; jar 0.55.0):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.4 s)과
  `--test-threads=1`(47.5 s) 모두 193/193 통과(Java 0.54.0의 `--check` 검사가 하나 늘었다).
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.6.1)으로
  검사 378/378(1,890 run, 43 s), `--smoke` 81/81.
- CLI: `tools/diff-run.sh`가 jar 0.55.0과 release `propertee2` 0.6.1로 `.tee` 191개(fixture 189개와 모듈 2개)
  모두 `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0), `dist/`의 macOS 바이너리로도 191개 모두 `SAME`. CLI·REPL
  시나리오와 `--check`·`--show-result` 테스트 258개가 jar에 대고도 통과한다. 기록 말뭉치 126개와 파서 참조 덤프
  191개도 그대로다.

0.6.0 때의 결과(2026-12-05, 0.6.0 — 스펙 v0.41.0; jar 0.53.0):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.5 s)과
  `--test-threads=1`(50.1 s) 모두 192/192 통과.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.6.0)으로
  검사 378/378(1,890 run, 44 s), `--smoke` 81/81.
- CLI: `tools/diff-run.sh`가 jar 0.53.0과 release `propertee2` 0.6.0으로 `.tee` 191개(fixture 189개와 모듈
  2개) 모두 `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0). 배포용 `dist/propertee2-macos-arm64`로도 191개 모두
  `SAME`이다.

0.5.1 때의 결과(2026-12-01, 0.5.1; Java `634443f`로 빌드한 jar):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.1 s)과
  `--test-threads=1`(47.2 s) 모두 188/188 통과.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.5.1)으로
  검사 370/370(1,850 run, 43 s), `--smoke` 81/81.
- CLI: `tools/diff-run.sh`가 그 jar와 release `propertee2` 0.5.1로 `.tee` 187개(fixture 185개와 모듈 2개)
  모두 `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0). 배포용 `dist/propertee2-macos-arm64`로도 187개 모두
  `SAME`이다.

0.5.0 때의 결과(2026-12-01, 0.5.0; jar 0.52.0):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.1 s)과
  `--test-threads=1`(46.6 s) 모두 187/187 통과.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.5.0)으로
  검사 368/368(1,840 run, 43 s), `--smoke` 81/81.
- CLI: `tools/diff-run.sh`가 jar 0.52.0과 release `propertee2` 0.5.0으로 `.tee` 186개(fixture 184개와 모듈 2개)
  모두 `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0). 배포용 `dist/propertee2-macos-arm64`로도 186개 모두
  `SAME`이다.

0.4.0 때의 결과(2026-11-30, 0.4.0; jar 0.51.0):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(10.4 s)과
  `--test-threads=1`(45.1 s) 모두 186/186 통과.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.4.0)으로
  검사 366/366(1,830 run, 41 s), `--smoke` 81/81.
- CLI: `tools/diff-run.sh`가 jar 0.51.0과 release `propertee2` 0.4.0으로 `.tee` 185개(fixture 183개와 모듈 2개)
  모두 `SAME`(`JAVA-NONDETERMINISTIC`·`TIMEOUT` 0). 배포용 `dist/propertee2-macos-arm64`로도 185개 모두
  `SAME`이다.

0.3.0 때의 결과(2026-11-29 14:33–14:41, 0.3.0의 마지막 코드; jar 0.50.0):

- 네이티브: `PROPERTEE_CONFORMANCE_REPEAT=5 cargo test -p propertee-core --test conformance`가 병렬(6.2 s)과
  `--test-threads=1`(25.1 s) 모두 178/178 통과.
- wasm: `node web/test/wasm-conformance.mjs --repeat 5 --clock both`가 `dist/wasm/propertee.wasm`(0.3.0)으로 검사
  350/350(1,750 run, 21 s), `--smoke` 80/80(그 뒤 플레이그라운드가 엔진을 찾는 순서의 검사가 더해져 81/81).
- CLI: `tools/diff-run.sh`가 jar 0.50.0과 release `propertee2` 0.3.0으로 `.tee` 177개(fixture 175개와 모듈 2개)
  모두 `SAME`(jar 3회와 바이너리 1회씩; `JAVA-NONDETERMINISTIC`·`TIMEOUT` 0). 배포용 `dist/propertee2-macos-arm64`로도
  177개 모두 `SAME`이다.

## 동치 정책

- **`.tee` → `.expected`는 byte-for-byte 일치.** 에러 메시지 문자열과 위치(`line L:C`, 줄과 열 모두
  1부터 — 스펙 v0.37.0 전에는 열을 0부터 셌다)까지 같아야 한다.
- 인터리빙 규칙은 Java `coop.Scheduler`와 같다(단일 바톤, `lastRunId`보다 큰 첫 READY, 없으면 최소 id
  READY, SLEEP 기상은 `(wakeTime, id)` 순). 따라서 v1 대비 순서가 달라진 fixture를 분기할 일이 Java와
  똑같이 없다.
- **타이밍/틱 민감 fixture:** `19_thread_sleep`, `20_thread_monitor`, `56_monitor_reads_result`,
  `132_monitor_thread_info`. 실시간 시계와 가상 시계 양쪽에서 5회 반복으로 재검증했다.
- [Rust 차이](#rust-차이)의 항목은 어느 fixture에도 나타나지 않는다(fixture는 재귀·중첩이 얕고, 정규식을
  BMP 밖 문자에 쓰지 않으며, JVM이 죽는 입력을 담지 않는다). 172개는 수정 없이 통과한다.

## 실행에 호스트 주입이 필요한 테스트

두 하네스가 Java `ConformanceTest.engineFor`와 같은 세팅을 한다 — 네이티브는 `conformance.rs`의
`engine_for`/`props_for`, wasm은 `wasm-conformance.mjs`의 `cfg`(run 설정)와 `host`(호스트 객체).

| 테스트 | 필요 세팅 | 네이티브 | wasm |
|---|---|---|---|
| `34_builtin_properties` | `-p` 프로퍼티 `{width:100, height:200, name:"test"}` | `Engine::run`의 props | `cfg.props` |
| `86_props_object` | 프로퍼티 `{a:40, b:2}` (`.expected`만 끝 개행 없음 — 파일 사정이라 비교 때 개행 하나를 무시) | props | `cfg.props` |
| `41_result_pattern` | 외부 함수 `GET_BALANCE`, `DIVIDE_SAFE` | `register_external` | `host.external` |
| `71_async_external` | 외부 함수 `SLOW_FETCH`, `SLOW_COMPUTE`, `SLOW_TIMEOUT` | `register_external_async`(바톤 반납 계약) | `host.external`(Promise로 응답) |
| `72_shell`, `78_task_basic`, `80_task_unique_ids` | TaskRunner 없음 — `SHELL() requires a host-provided TaskRunner in this environment` | `Engine` 기본값 `UnsupportedTaskRunner` | 같은 기본값 |
| `83_type_env` | ENV | 기본 플랫폼(`DefaultPlatform`) | `host.env` = `process.env` |
| `85_file_io`, `124_read_json_file`, `125_read_file_write_json`, `138_file_lines`, `140_list_dir_pattern`, `196_list_dir_patterns`, `197_file_encodings`, `199_list_dir_options` | 새 임시 디렉터리를 `testDir` 프로퍼티로 주입 | `DefaultPlatform` + 임시 디렉터리 | Node `fs` 위의 `host.fs` + 임시 디렉터리 |
| `73_keyword_ignore` | `if` 숨김 | `set_hidden_keywords(["if"])` | `cfg.hidden` |
| `74_function_ignore`, `112_load_reject_dead_branch` | `SHELL` 무시 | `set_ignored_functions(["SHELL"])` | `cfg.ignored` |
| `111_thread_ignored_function` | `blocked_fn` 무시 | `set_ignored_functions(["blocked_fn"])` | `cfg.ignored` |
| `130_args` | `_ARGS` = `["alpha", "beta", "42"]` | `set_args` | `cfg.args` |
| `133_import_modules` | `ModuleResolver`: `util.file` latest → 2, exact `.1` → 1, 소스 id `fixture:util/file.<N>.tee` | 클로저 리졸버(`set_module_resolver`) | `host.resolveModule`(동기) |
| `200_nested_imports` | `ModuleResolver`: `shop/*.tee`, `shop.text` latest → 2, exact `.1` → 1, 소스 id `fixture:shop/<이름>.tee` | 클로저 리졸버(`set_module_resolver`) | `host.resolveModule`(동기) |

> `31_*`는 v1에서 **skip**(번호 결번)이었고 여기도 비운다. `79_task_cancel`과 `104`도 Java 목록에
> 없다(`104_user_function_shadowing`은 v0.12.0에서 은퇴). `155`·`156`은 스펙 v0.36.0에서 지웠다(아래).

## spec v0.7.0 breaking 배치 (87-92)

ProperTee 이슈 #1/#2/#5/#6/#7의 breaking 변경을 검증하는 신규 fixture와, 구의미론에 의존해 **갱신된**
기존 fixture:

| fixture | 검증 내용 |
|---|---|
| `87_short_circuit` | `and`/`or` 좌→우 short-circuit: 우변 미평가(부수효과 스킵), HAS_KEY 가드 관용구 (#2) |
| `88_error_condition_not_boolean` | 비불리언 `if` 조건 → `Condition requires a boolean value` (#1) |
| `89_error_loop_condition_not_boolean` | 비불리언 `loop` 조건 → 동일 에러 (#1) |
| `90_slice_count` | `SLICE(arr, start, count)` — 제3인자가 count(클램프 포함), SUBSTRING과 동형 (#6) |
| `91_error_random_single_arg` | `RANDOM(max)` 단일 인자 폐지 → `RANDOM() requires zero or two arguments` (#5) |
| `92_error_len_non_collection` | 비컬렉션 `LEN` → `LEN() requires a string, array, or object argument` (#7) |

갱신된 기존 fixture: `11_arrays`(SLICE count 의미론 — expected 1줄 변경), `28_error_not_boolean`
(short-circuit로 에러 메시지가 좌변 타입만 언급), `64_time_functions`(`RANDOM(10)` → `RANDOM(0, 9)`,
출력 불변).

## spec v0.8.0 null 리터럴 (93-96)

ProperTee 이슈 #4(first-class `null`)를 검증하는 신규 fixture. 설계 원칙은 "**no implicit null**" —
언어 자체는 null을 만들지 않고(인자 생략·bare return은 여전히 `{}`), null은 리터럴 또는 JSON/호스트
데이터로만 유입된다. spec v0.41.0부터 `null`은 일곱 번째 타입이 아니라 빈 객체를 달리 적은 것이어서, 아래 네
fixture의 기대 출력이 그에 맞게 바뀌었다(192·193이 새 규칙을 본다 — [아래](#spec-v0410-null은-빈-객체-192-195-그리고-93-96180-갱신)):

| fixture | 검증 내용 |
|---|---|
| `93_null_literal` | 리터럴·`TYPE_OF`→`"object"`·동등성 행렬(`null==null` true, `null=={}` true, `null==0` false)·컨테이너 표시(`[ 1, null, 'a' ]`)·문자열 연결·no-implicit-null(`noop()`은 `{}`로 쓰이고 `null`과 같음) |
| `94_json_null_roundtrip` | `JSON_PARSE`↔`JSON_FORMAT` 무손실 왕복(`{"a":null,"b":{},"c":[1,null]}`) — 읽어 온 `null`과 `{}`는 같은 값이지만(`a == b` true) 쓰이는 모양은 그대로 |
| `95_error_null_condition` | 조건 위치의 null → `Condition requires a boolean value. Got object` (`{}`와 같은 메시지; v0.41.0 전에는 `Got null`) |
| `96_error_null_member` | null에는 멤버가 없어 읽으면 `Property 'name' does not exist` (`{}`와 같음) |

갱신된 기존 fixture: `84_json`(`JSON_PARSE("null")` 결과 비교가 `== {}` → `== null`, expected 불변).

## spec v0.9.0 elseif (97-98)

ProperTee 이슈 #3(Lua 스타일 `elseif`)을 검증하는 신규 fixture. 체인 하나에 `end` 하나; 첫 `true`
가지가 이기고 이후 조건은 평가·타입검사되지 않으며, `if` 숨김이 체인 전체를 막는다:

| fixture | 검증 내용 |
|---|---|
| `97_elseif` | 다분기 체인(성적 A/B/C/F)·첫 매치 승리(부수효과로 이후 조건 미평가 증명)·else 없는 체인(무매치 통과)·elseif 본문 안 중첩 if |
| `98_error_elseif_condition` | elseif 조건의 비불리언 → `Condition requires a boolean value. Got number` (elseif 조건 위치 지목, v0.7.0 #1 엄격성 재활용) |

## spec v0.10.0 Result 승격 (99-103)

FAIL/UNWRAP/OK/ERR/IS_RESULT와 genuine-Result 브랜드(ProperTee `docs/design-draft-result-handling.md`
§10)를 검증하는 신규 fixture. 호스트 주입 불필요(전부 PURE + multi):

| fixture | 검증 내용 |
|---|---|
| `99_fail` | `if not res.ok then FAIL(...)` 승격 패턴·OK/ERR 왕복·에러 위치가 FAIL 호출 지점(line:col) |
| `100_unwrap` | ok 경로 언래핑·2인자 컨텍스트 접두(`msg + ": " + value`)·에러 위치가 UNWRAP 호출 지점 |
| `101_result_brand` | 브랜드 생성(OK)·전파(할당/PUSH)·위조 리터럴 false·JSON_PARSE 래퍼는 genuine·왕복 후 소멸·JSON_FORMAT byte 불변·ERR 구조화 value·IS_RESULT 무인자 false |
| `102_error_unwrap_nonresult` | 위조 리터럴에 UNWRAP → `UNWRAP() requires a Result` |
| `103_fail_thread` | multi 워커 안 FAIL → `[THREAD ERROR]` + `{status:"error"}` 수집·런 계속·수집 항목이 genuine |

## spec v0.11.0 함수 이름 해석 → v0.12.0 대문자 네임스페이스 예약 (105-106)

v0.11.0은 이름 해석 순서(호스트 차단 → 스크립트 함수 → 빌트인/외부)를 확정했고
`104_user_function_shadowing`이 이를 고정했으나, **v0.12.0이 전부-대문자 함수 정의 자체를 금지**하면서
104는 은퇴(전제 소멸; 번호 결번은 31 전례). `75_range_step_eval_once`의 헬퍼도 `STEP`→`step_fn`으로
갱신(.expected 불변 — "STEP"은 출력 문자열). 호스트 주입 불필요:

| fixture | 검증 내용 |
|---|---|
| `105_error_reserved_function_name` | `function LEN(...)` → 정의 시점 에러 + 정의 위치(line:col) 지목·앞 문장은 실행됨(정의문이 순차 실행되는 것도 함께 고정) |
| `106_function_name_case` | 혼합/소문자 이름(`Foo`/`getBALANCE`/`get_balance`) 정의 합법·ALL-CAPS 빌트인 호출 불변 |

## spec v0.21.0 monitor 스레드 정보와 SHELL 1라인 tail (132)

| fixture | 검증 내용 |
|---|---|
| `132_monitor_thread_info` | monitor 안에서 genuine Result의 `value`가 `{id,key,functionName,state,returnValue,shell}`(스펙 v0.45.0부터 `state` 뒤에 `progress` — [아래](#spec-v0450-스레드의-진행-상황-progress-198))로 투영되고, SHELL 호스트 필드가 없을 때 `{}`를 사용하며, `multi` 종료 뒤에는 원래 worker 반환값만 남는지 검증 |

실제 프로세스의 bounded polling, PID/스레드 metadata 전달, 최신 출력 보존은 fixture가 아니라 Java
`ShellTest`를 옮긴 `tests/builtins_shell.rs`·`tests/multi_shell.rs`·`tests/task_simple.rs`가 검증한다.
fixture는 런타임 사이에 공통인 portable 계약만 고정한다.

## spec v0.22.0 worker 디버깅 (host-API tests)

문법과 일반 실행 stdout이 바뀌지 않으므로 fixture는 추가하지 않는다. worker의 `debug`, 논리 thread
ID/name, worker 고정 stepping, worker `quit`의 전체 run 승격, monitor 제외는 Java `DebugHandlerTest`를
옮긴 `crates/propertee-core/tests/interp_debug_handler.rs`와 CLI의 `tests/repl.rs`·`tests/dap.rs`·
`tests/dap_vscode.rs`가 검증한다.

## spec v0.23.0 import와 함수 전용 module (133)

| fixture | 검증 내용 |
|---|---|
| `133_import_modules` | 무버전 latest와 exact version 해석, import 시 top-level 미실행, 명시적 init과 내부 helper, module global 상태, 인자·반환 deep-copy, worker의 module snapshot 읽기 |

두 하네스 모두 같은 `133_import_modules.tee/.expected`와 `util/file.1.tee`·`util/file.2.tee`를 쓴다.
파일 시스템 자체의 latest/fallback/containment는 CLI resolver 테스트(`crates/propertee-cli/tests/
file_module_resolver.rs`, Java `FileModuleResolverTest`)가 따로 검증하고, 이 fixture는 host가
resolver를 주입하는 portable language/runtime 계약만 고정한다.

## spec v0.24.0 `WORDS`·공백 집합·빈 `SPLIT` 구분자 (134-135)

| fixture | 검증 내용 |
|---|---|
| `134_words_whitespace` | `WORDS`의 연속 공백 분리·빈 결과(`[]`)·6개 공백 문자 전부로 분리, `TRIM`이 같은 6자를 양끝에서만 제거, 그 밖의 문자(U+0000/0001/001F 제어 문자, U+0085, U+00A0, U+1680, U+2000, U+2028, U+3000, BOM U+FEFF)는 `TRIM`·`WORDS` 모두 텍스트로 취급, `SPLIT`이 앞·중간·뒤 빈 필드를 유지하고 `JOIN`으로 원문 복원, 리터럴(정규식 아님)·왼쪽부터 겹치지 않는 구분자 매치 |
| `135_error_split_empty_delimiter` | `CHARS`로 문자 분리 후 `SPLIT("abc", "")` → `SPLIT() requires a non-empty delimiter` |

VT·FF와 그 밖의 제어/비 ASCII 문자는 소스에 그대로 넣지 않고 `ch(hex)` 헬퍼
(`UNWRAP(JSON_PARSE("\"\\u" + hex + "\""))`)로 만들며, 그런 문자가 든 결과는 `LEN`으로만 출력해
`.expected`를 ASCII로 유지한다.

## spec v0.25.0 `TO_NUMBER` 10진수 표기 (136-137)

| fixture | 검증 내용 |
|---|---|
| `136_to_number_numerals` | 부호·앞자리 0·소수부(`.5`, `5.` 포함)·지수 표기의 변환 결과, 정수 범위 경계(`9007199254740991`, 범위 밖 `±9007199254740993` → 가장 가까운 소수 `±9007199254740992`; 스펙 v0.33.0 전에는 32비트 경계), 정밀도를 넘는 자릿수의 반올림과 지수 표시(`1.2345678901234568e+29`), 언더플로(`1e-999` → `0`), 앞뒤 6개 공백 문자 무시. 거부되는 표기(16진수·8진수·2진수 접두사, 타입 접미사, 16진 부동소수점, `NaN`, `Infinity`, 자릿수 구분자, 중간 공백, 지수나 소수점만 있는 표기, 빈 텍스트, 공백뿐인 텍스트)와 범위를 넘는 `1e999`는 각각 쓰레드 에러 Result로 받아 메시지를 출력 |
| `137_error_to_number_hex` | 앞뒤 공백이 있는 `" 16 "` 변환 후 `TO_NUMBER("0x10")` → `TO_NUMBER() cannot convert '0x10' to number` |

에러가 나는 경우는 `multi` 워커로 실행해 런을 끝내지 않고 메시지를 모은다(fixture 65·67과 같은
방식). 에러 메시지에는 인자가 그대로 들어가므로 비 ASCII 숫자(`"１２"`)나 6개 밖의 공백 문자(U+00A0,
BOM, C0 제어 문자 등)를 둘러싼 경우는 `.expected`를 ASCII로 유지하려고 fixture에서 빼고, Java
`BuiltinsTest.toNumberNumerals`를 옮긴 `tests/builtins_test.rs`의 `to_number_numerals`가 같은 목록으로
검사한다.

## spec v0.26.0 `FILE_LINES` 쓰이는 만큼 읽히는 배열 (138-139)

| fixture | 검증 내용 |
|---|---|
| `138_file_lines` | (85처럼 `testDir` 주입) 키-값 루프와 값 루프의 스트리밍(헤더 `continue`, `break`), `LEN`, `TYPE_OF`·인덱스·`SLICE`·`SORT`·`JOIN`·`CONTAINS`·표시·`JSON_FORMAT`·`==`·`IS_RESULT`가 `UNWRAP(READ_LINES(path))` 배열과 동일, 아직 읽지 않은 값의 복사본 독립성(요소 할당), 읽은 배열에 넣은 객체도 함께 복사됨(대입·함수 인자·루프), 함수 인자로 전달, `multi` 워커가 스냅샷 값과 setup에서 만든 값을 각자 스트리밍, 호출 뒤 `APPEND_FILE`한 줄은 기존 배열에 없고 새 호출에는 있음, `\r\n`·`\r`·빈 줄·끝 줄바꿈 없는 마지막 줄·빈 파일 |
| `139_error_file_lines_missing` | 없는 파일의 `FILE_LINES("/no/such/dir/users.csv")` → 호출 시점 런타임 에러 `FILE_LINES() cannot read '/no/such/dir/users.csv': no such file` (Result가 아님) |

파일이 호출 뒤 바뀐 경우(잘림·삭제·다시 쓰기·스크립트 자신의 `WRITE_FILE`), 잘못된 UTF-8, 줄 길이
상한, 통째 사용 상한, BOM 제거, 호스트 경계(`return`·`Outcome::result()`·외부 함수 인자)의 평범한
배열화, 워커 20개가 공유하는 값, 루프 반복 상한은 에러 메시지에 임시 경로가 들어가거나 상한 설정이
필요해 Java `FileLinesTest`를 옮긴 `tests/interp_file_lines.rs`·`tests/value_lines.rs`·
`tests/builtins_files.rs`가 검사한다.

## spec v0.27.0 `LIST_DIR` 이름 패턴과 `LIST_DIR_NAMES` (140, v0.28.0 갱신)

| fixture | 검증 내용 |
|---|---|
| `140_list_dir_pattern` | (85처럼 `testDir` 주입) `LIST_DIR_NAMES`의 이름순 정렬(점으로 시작하는 이름 포함 — 스펙 v0.46.0부터 `{"hidden": true}`로)과 항목별 `{name, type}`(파일 `"file"`, 디렉터리 `"dir"`, v0.28.0), glob `*`(앞의 `.`도 맞음)·`?`·`{a,b}`·`[ab]`·`[!.a-c]`·`\[`(글자 그대로)·맞는 것 없음(빈 배열), 같은 패턴의 `LIST_DIR`(파일 크기, 디렉터리 size 0), 빈 패턴·`/`가 든 패턴·닫히지 않은 `[`의 에러 Result 메시지 |

심볼릭 링크(`LIST_DIR`: 파일·디렉터리를 가리키는 링크는 그 대상으로, 깨진 링크·순환 링크·접근할 수
없는 대상을 가리키는 링크는 `"link"`; `LIST_DIR_NAMES`: 모든 링크가 `"link"`), 읽을 수 없는 디렉터리와
항목을 확인할 수 없는(실행 권한이 없는) 디렉터리, 이유를 앞에 붙인 에러 메시지, `list_dir(path)`만 구현한
호스트 provider의 기본 메서드는 링크를 만들거나 권한을 바꿔야 하고 메시지에 임시 경로가 들어가므로 Java
`interp/ListDirTest`를 옮긴 `tests/builtins_listdir.rs`가 검사한다(Java가 함께 보는 v1 façade의 provider는
옮기지 않았다). glob이 받아들이는 패턴과 거부하는 패턴(문법 에러 문구 포함), 이름마다의 매치 여부는 JDK
25에 직접 물어 얻은 답으로 `tests/host_glob.rs`(`tests/glob/answers.rs`)가 검사한다. macOS의 JDK는 glob을
정준 등가(`Pattern.CANON_EQ`)로 맞추고 Linux의 JDK는 그러지 않으므로, 기본 플랫폼도 대상마다 그 JDK를
따른다(`host::Glob::new`). 2026-11-17 jar 0.47.0과의 차등 실행(macOS): 무작위 패턴 19,997개를 `LIST_DIR_NAMES`와
`LIST_DIR`로(약 2,780만 번의 이름 판정), JDK의 `Pattern`에 직접 물은 패턴 410,168개(판정 45,513,087번), 모든
종류의 항목이 든 디렉터리의 두 목록(375줄), 파일 빌트인의 에러(스크립트 124개, 1,431줄 — `ENOENT`·`EACCES`·
`ENOTDIR`·`EISDIR`·`EEXIST`·`ELOOP`·`ENAMETOOLONG`·`EPERM`·`EROFS`·잘못된 UTF-8)가 R-HOST-4·R-HOST-9–13의 갈래
말고 모두 같았다.

## spec v0.29.0 정규식 매치 객체와 `REGEX_FIND_ALL` (141-144)

`REGEX_FIND`가 배열 대신 매치 객체 `{match, position, groups, named}`를 돌려주므로 `81_string_matching`의
`REGEX_FIND` 부분은 `.match`와 `.groups.N`을 읽도록 고쳐졌다(출력은 그대로).

| fixture | 검증 내용 |
|---|---|
| `141_regex_find_object` | 매치 객체 전체 출력(키 순서 `match`·`position`·`groups`·`named`), 1부터 세는 `position`, 이름 붙은 그룹이 `groups`에도 번호로 들어가고 `named`는 패턴 순서, `SUBSTRING(s, position, LEN(match)) == match`, 참여하지 않은 그룹은 `groups`와 `named`에서 `{}`, 그룹 없는 패턴은 `[]`·`{}`, 빈 매치의 위치(끝은 `LEN + 1`), 매치 없음 `{}` |
| `142_regex_find_all` | 여러 매치의 위치·그룹·이름, 첫 원소와 `REGEX_FIND`의 동등성, 매치 없음 `[]`, 겹치지 않는 매치(겹침을 세는 `FIND`와 비교), 빈 매치 뒤 한 위치 전진(`"baaac"`에 `a*` → 1·2·5·6), `^`는 문자열 맨 앞에서만, 매치마다 따로 정해지는 참여하지 않은 그룹 |
| `143_error_regex_find_old_index` | v0.28.0식 `res.2` → `Property '2' does not exist` (조용히 다른 값을 읽지 않음) |
| `144_error_regex_invalid_pattern` | 닫히지 않은 그룹 → `REGEX_FIND_ALL() invalid regex pattern: ([a-z]` (두 런타임 같은 메시지) |

BMP 밖 문자(Java는 한 글자, JavaScript는 UTF-16 반쪽 둘)와 끝 줄바꿈 앞의 `$`는 런타임마다 다르게
매치되므로(스펙 §Regular expressions) fixture로 고정하지 않는다. 필드·이름 순서와 세 정규식 함수의 에러
메시지는 Java `builtin/BuiltinsTest`를 옮긴 `tests/builtins_test.rs`가, jar의 매치 객체를 기대값으로 담은
패턴·입력 말뭉치와 차등 실행에서 나온 경우들은 `tests/builtins_regex.rs`가 검사한다(남는 차이는 R-BI-1).

## spec v0.30.0 자릿수 반올림, `TRUNC`, 서식 출력 (145-151)

| fixture | 검증 내용 |
|---|---|
| `145_round_digits` | 네 함수의 양수·음수 방향, `digits` 없는 `TRUNC`(정수), 음수 자릿수, 보이는 숫자 기준(`FLOOR(0.29, 2)` → `0.29`, `ROUND(1.005, 2)` → `1.01`, `0.1 + 0.2`), 자릿수가 닿지 않는 자리·수보다 큰 단위, 정수인 소수 `digits`, `digits`가 있으면 소수라 overflow 없음, 올림이 자리를 늘리는 경우, 범위를 넘는 결과 `Infinity`, 0으로 반올림된 값의 부호 없음 |
| `146_round_ties` | 동점은 0에서 먼 쪽(`ROUND(-2.5)` → `-3`, `ROUND(0.125, 2)` → `0.13`), 동점 바로 아래(`0.49999999999999994`), 대칭 `ROUND(-x, d) == -ROUND(x, d)`, `digits` 없는 결과의 정수 범위 경계(소수가 담는 가장 큰 동점 `4503599627370495.5`, 범위 끝 `9007199254740991.0`) |
| `147_error_round_args` | 정수가 아닌 `digits`(소수·문자열), 세 번째 인자, 인자 없음, 수가 아닌 `n`, `TRUNC`의 overflow — thread 결과로 한꺼번에 |
| `148_format` | `{}`의 값 종류별 표기, `.Nf`(반올림·끝자리 0·지수 없음·부호 없는 0), 폭과 정렬(수 오른쪽·나머지 왼쪽·가운데·자르지 않음), `0`과 `,`, `{{`·`}}`, `Infinity`·`NaN`, 반환값 타입 |
| `149_printf` | 한 줄 출력, `{}` 반환, `PRINT(FORMAT(...))`와 같은 출력, thread 안의 `PRINTF` |
| `150_error_format` | 문자열이 아닌 서식, 값 개수 불일치(단수·복수), 알 수 없는 서식·위치 자리 표시·닫히지 않은 `{`·짝 없는 `}`, 수 전용 서식에 문자열, 정렬과 함께 쓴 `0`, `PRINTF` 이름의 에러, 최상위 `PRINTF` 실패(위치 없음) |
| `151_error_math_args` | `SUM`·`MAX`·`MIN`·`ABS`·`FLOOR`·`ROUND`의 인자 에러 — JavaScript 런타임이 이번에 맞춘 메시지 |

148–150은 v0.31.0에서 숫자 모양으로 다시 썼고(아래), 145는 v0.36.0에서 범위를 넘는 결과를 `Infinity`
대신 에러로 고쳤다. 위 표의 설명은 v0.30.0 때의 내용이다. `5e-324` 근처의 최단 자릿수는 플랫폼마다 다를
수 있어(스펙 §Number display) 자릿수 반올림 fixture에 넣지 않는다. 보이는 자릿수(Java
`value/DecimalDigits`)는 Java `DecimalDigitsTest`를 옮긴 `tests/value_digits.rs`가, 함수마다의 결과·결과의
종류(정수인지 소수인지)·에러는 Java `BuiltinsTest`의 새 테스트를 옮긴 `tests/builtins_math.rs`·
`tests/builtins_format.rs`와 jar로 돌린 스크립트 말뭉치 `tests/numbers/`가 검사한다.

## spec v0.31.0 숫자 모양, `TEXT`, `ALIGN_*` (148-150 고침, 152-154)

148–150은 v0.30.0의 `{:spec}` 대신 숫자 모양으로 다시 썼다.

| fixture | 검증 내용 |
|---|---|
| `148_format` | `{}`의 값 종류별 표기, `{모양}`(`0`·`#`·`,`·`.`·`%`, 반올림, 끝자리 0, 부호 없는 0, 지수 없음), `{{`·`}}`, `Infinity`, 반환값 타입 |
| `149_printf` | 한 줄 출력, `{}` 반환, `PRINT(FORMAT(...))`와 같은 출력, thread 안의 `PRINTF` |
| `150_error_format` | 문자열이 아닌 서식, 값 개수 불일치(단수·복수), v0.30.0 서식 `{:.2f}`·위치 `{1}`·잘못된 모양·공백·왼쪽부터 보고·닫히지 않은 `{`·짝 없는 `}`, 모양 자리 표시에 문자열, `PRINTF` 이름의 에러, 최상위 `PRINTF` 실패(위치 없음) |
| `152_text` | `0`과 `#`, 정수 부분을 자르지 않음과 최소 한 자리, 부호 뒤 0 채우기, 쉼표(채운 0 포함), `%`의 정확한 100배, `ROUND`와 같은 반올림, 부호 없는 0(`#`에 `-0.4` 포함), 큰 수, 정수와 소수, `Infinity`·`NaN`(`%` 포함), 4,096자 모양, `TEXT`와 `{모양}`이 같음 |
| `153_align` | 세 가지 정렬, 값 종류별 표기, 자르지 않음, 너비 0과 정수인 소수 너비, 화면 칸(한글·한자·가나·전각·이모지·전각 공백 2칸, 결합 문자와 분해된 한글 중성·종성 0칸, W이기도 한 결합 문자 U+3099와 보충 평면의 U+E0100 0칸, 반각 가나 1칸, 짝 없는 서로게이트 1칸), `LEN`과의 차이, 한글이 든 표 |
| `154_error_text_align` | `TEXT`의 인자 개수·문자열이 아닌 모양·잘못된 모양(빈 모양, `.2f`, `0.`, `.00`, `0#`, `0.#0`, `,0`, `0,`, `#,##0,`, `0%%`, 글자)·수가 아닌 값·모양을 먼저 검사함, `ALIGN_*`의 인자 개수와 너비(음수·999 초과·소수·문자열) |

너비 표는 Java `value/DisplayWidth`의 유니코드 16.0 표 그대로다(`value/width.rs`). Java
`DisplayWidthTest`를 옮긴 `tests/value_width.rs`가 표의 경계와, 모든 code point의 칸 수를 jar의
`LEN(ALIGN_RIGHT(c, 3)) - LEN(c)`와 비교해 고정한다. `153_align`의 `LEN("😀")`(2)과
`SUBSTRING("😀", 1, 1)`(짝 없는 서로게이트 하나, 한 칸)은 문자열이 UTF-16 code unit을 세야 맞으므로, 0.2.0이
그렇게 세면서(R-VAL-1은 없어졌다) 이 fixture도 통과한다.

## spec v0.32.0 JSON에 없는 수 (155-156, v0.36.0에서 삭제)

`155_error_json_nonfinite`와 `156_error_write_json_nonfinite`는 `JSON_FORMAT`·`WRITE_JSON_FILE`이
`Infinity`·`NaN`에서 실패하는지 검사했다. 스펙 v0.36.0부터 스크립트는 이런 수를 만들 수 없다고 보아 Java가
두 fixture를 지웠고 여기에도 없다(두 런타임 모두 double 범위를 넘는 소수 리터럴은 Infinity로 읽으므로 실제로는
닿는다 — R-VAL-7, R-BI-6, R-CLI-9). 쓰는 쪽의 방어 검사는 남아 있어, Rust API로 직접 만든 값으로
`tests/builtins_json.rs`(Java `BuiltinsTest.jsonFormatRejectsNonFinite`, `TeeFormatTest`의 두 테스트,
HTTP 본문)와 `tests/value_format.rs`가 검사한다 — 기대값은 지운 두 fixture와, 같은 값에 0.47.0 jar의
클래스가 내는 문구다.

## spec v0.33.0 정수 범위 ±9,007,199,254,740,991 (157, 그리고 77·107–110·114·115 등 갱신)

| fixture | 검증 내용 |
|---|---|
| `157_integer_range_builtins` | 32비트를 넘는 `SUBSTRING`·`SLICE` 위치가 끝에 맞춰짐(이전 Java는 값이 돌아 빈 결과), `RANDOM`이 범위 끝까지의 경계를 받음, `MILTIME`이 정수, 범위 안의 JSON·`TO_NUMBER` 정수와 범위 밖의 가장 가까운 소수, `TEXT`의 범위 끝 — 그리고 곱셈·뺄셈·데이터에서 온 정수·`MILTIME() * 1000000`·`ROUND`·`SUM`의 중간 합계 넘침, `RANDOM`의 범위 밖 경계와 `min > max`를 thread 결과로 한꺼번에 |

32비트 경계를 고정하던 fixture는 새 경계로 옮겨졌다: `107_integer_limits`(범위 끝, 대칭, 테라바이트 합계,
소수는 범위를 넘어 계산), `108`·`109`·`110`·`115`(새 에러 문구), `77_range_int_overflow`(범위 끝의 정수
범위 배열), `114_number_identity`(정수인 소수는 범위를 넘어도 넘치지 않음), `136`·`146`·`147`·`152`.

정수는 범위 안의 `i64`다(`Value::Int`, `value::MAX_INTEGER`). 호스트가 넘기는 정수(범위 안은 정수, 밖은
가장 가까운 소수 — `Value::from_long`)는 Java `InterpreterTest`를 옮긴 `tests/interp_interpreter.rs`의
`host_longs_are_integers_inside_the_range`가, 32비트를 넘는 파일 크기와 시각은
`tests/builtins_listdir.rs`의 `sizes_and_times_past_32_bits_are_integers`가 검사한다.

## spec v0.34.0 위치와 인덱스는 범위 안의 정수 (158, 그리고 157 갱신)

| fixture | 검증 내용 |
|---|---|
| `158_error_positions` | `SUBSTRING`·`SLICE`의 끝을 넘는 위치는 덜 나올 뿐임(길이 0, 끝 다음 위치, `2.0` 같은 정수인 소수 포함), 구분자가 마지막 글자일 때 `SUBSTRING(s, p + 1)`은 `""` — 그리고 0·음수·소수·문자열 시작, 음수·소수 길이, `SLICE`의 0 시작과 음수 개수, 배열 인덱스 `1.5`의 읽기와 대입, 문자열 인덱스 `1.5`와 범위 밖을 thread 결과로 한꺼번에 |

`157_integer_range_builtins`는 음수 시작 대신 32비트를 넘는 시작(끝 너머이므로 빈 결과)을 쓴다. 에러 문구는
`tests/builtins_math.rs`의 `substring_and_slice_positions_are_integers_in_range`(Java
`BuiltinsTest.substringAndSlicePositionsAreIntegersInRange`)와 `tests/interp_interpreter.rs`의
`an_index_is_an_integer_when_reading_and_writing`이 검사한다.

## spec v0.35.0 `JSON_PARSE`가 거부하는 큰 수와 엄격한 JSON, 루프 상한 안내 (159-160)

| fixture | 검증 내용 |
|---|---|
| `159_json_parse_strict` | 표현할 수 없을 만큼 큰 수(`1e999`, `-1E400`, 310자리 정수)는 첫 번째 수와 위치(`value.rows.2.size`, `value."unit price"`)를 알리는 에러 Result — 작은 수는 `0`, 범위 밖 정수는 소수, 가장 큰 double은 그대로. JSON이 아닌 수(`01`, `.5`, `1.`, `1e`, `[1, 2e]` …), JSON 공백 네 개 밖의 공백(VT, FF, U+001C, NBSP, U+2002, U+3000, BOM), 문자열 안의 제어 문자, 잘못된 `\u` 이스케이프는 `ok: false`(문구는 런타임마다 달라 `ok`만 비교). 1000단계는 읽고 1001단계는 `Invalid JSON: nested more than 1000 levels deep at position N`(배열 1000, 객체 5000), 문자열 안의 괄호는 세지 않음 |
| `160_error_loop_limit_hint` | 루프 반복 상한 에러가 어떤 루프든 `loop ... infinite do`를 안내함 — 조건 루프, 값 루프, 키-값 루프(객체와 배열), 정확히 1000번은 통과 — thread 결과로 한꺼번에. `29_error_loop_limit`도 새 문구 |

Java `JsonParserTest`를 옮긴 `tests/value_json.rs`가 문구와 위치를 jar의 것으로 검사하고(텍스트 375개와 그
수의 종류, 생성한 텍스트 50,000개와 69,905개의 결과 요약), `tests/builtins_json.rs`가 `JSON_PARSE`·
`READ_JSON_FILE`의 에러 Result를, `crates/propertee-cli/tests/`가 같은 파서로 읽는 `-p`와 DAP 프레임을
검사한다.

## spec v0.36.0 수는 유한함, 배열을 받는 `SUM`·`MAX`·`MIN` (161-162, 그리고 145·148·151·152 갱신)

| fixture | 검증 내용 |
|---|---|
| `161_error_number_overflow` | 가장 큰 소수(`1.7976931348623157e+308`)는 여느 수처럼 계산되고, 그보다 큰 결과는 `+`·`-`·`*`·`/`·`SUM`·자릿수 있는 `CEIL`·`FLOOR`에서 `Number overflow: the result is too large to represent` — 연산자는 위치와 함께, 내장 함수는 위치 없이 — 음수나 수가 아닌 `SLEEP`은 호출 위치와 함께 에러, thread 밖에서는 실행을 끝냄 |
| `162_min_max_sum_lists` | `SUM`·`MAX`·`MIN`이 수와 수의 배열을 섞어 받음, 빈 배열의 `SUM`은 `0`, 조건에 맞는 값을 모아 `MIN`, 정수 합은 정수로 범위 끝까지 — 그리고 빈 목록·인자 없음(`requires at least one number`), 배열 안의 배열과 글자(`requires numeric arguments`), 정수 넘침 |

`145_round_digits`(가장 큰 소수의 반올림), `148_format`(`1e300`의 퍼센트), `152_text`(가장 큰 소수의
퍼센트도 끝까지), `151_error_math_args`(새 `MAX()` 문구)는 `Infinity` 대신 새 규칙을 쓴다. 호스트가 넣는
`Infinity`·`NaN`의 거부(프로퍼티, 외부 함수의 결과, `register_builtin`으로 등록한 빌트인의 결과)는
`tests/interp_interpreter.rs`의 `host_infinity_and_nan_are_refused`가 세션까지 검사한다(Java
`InterpreterTest`와 `FacadeTest`의 같은 이름 테스트; 세션이 거부를 미루는 것은 R-API-6).

## spec v0.37.0 `on error`, `otherwise`, 로드 시점 규칙 (163-177, 그리고 59개 갱신)

| fixture | 검증 내용 |
|---|---|
| `163_on_error` | 에러가 먼저 보고된 뒤 핸들러가 top-level 코드로 실행됨 — 핸들러 이름(spec v0.39.0까지는 `_ERROR`)의 `message`·`line`·`column`(1부터)·`source`, 에러 순간의 전역, 실패한 줄 아래에 정의된 함수 호출(같은 이름은 뒤쪽 정의), 내장 함수 에러의 호출 위치 |
| `164_on_error_handler_error` | 핸들러 안의 에러는 `[HANDLER ERROR]`로 보고되고 핸들러를 끝냄, 실행은 첫 에러로 실패, `UNWRAP`의 `message` 인자가 핸들러가 받는 `message`에 남음 |
| `165_on_error_normal_end` | 정상 종료와 top level의 `otherwise return`은 핸들러를 실행하지 않음 |
| `166_on_error_threads` | 워커의 에러는 항목으로 남고 핸들러를 실행하지 않음, `multi` 설정 단계의 에러는 실행함 |
| `167_on_error_otherwise_block` | `otherwise` 블록 안의 에러가 핸들러를 실행함, 핸들러 안의 `otherwise`(best-effort 한 단계) |
| `168_error_on_error_place` · `169_error_on_error_twice` · `170_error_on_error_name` | 로드 시점 거부: import 바로 뒤가 아닌 핸들러, 두 번째 핸들러, `error` 없는 `on` — 첫 문장 전에 (170의 메시지는 spec v0.39.0부터 `Expected 'error' or 'stop' after 'on'`) |
| `171_error_monitor_interval` | 범위 밖 monitor 간격은 설정 단계와 워커 전에 실행을 멈추고, 핸들러가 실행됨 |
| `172_otherwise` | 값·`continue`·`break`·`return`(값 있음/없음)·블록(이름 있음/없음) — 할당·`return`·식 문장 뒤에서; 정상적인 `false`·`0`·`""`·`[]`·`null`은 실패가 아님; fallback은 실패할 때만 계산; fallback Result는 한 겹만 벗김(`ERR("a") otherwise OK(OK(1))`), 이어 쓰기; 블록이 변수를 설정; 식 문장 뒤 블록은 그냥 끝남; 요소 대상의 자리는 fallback 뒤에 계산 |
| `173_otherwise_threads` | 워커 항목에 `otherwise`; monitor에서 `"running"` 항목은 fallback, 끝난 항목은 thread information; monitor 본문의 `return`은 iteration만 끝냄; 설정 단계에서 바깥 루프의 `continue`는 모은 스레드를 시작하지 않고, 안쪽 루프의 `continue`는 설정 단계를 계속함 |
| `174_error_otherwise` | Result가 아닌 왼쪽(성공해도), 일반 `{"ok": false}` 객체, 왼쪽을 계산하다 난 에러(잡지 않음), 실패한 fallback Result, 변수를 설정하지 않은 블록·멤버 대상 뒤 블록·`return` 뒤 블록이 `end`에 닿음 — thread 결과로 한꺼번에 |
| `175_error_return_same_line` | `otherwise return` 다음 줄의 문장이 값이 되는 함정은 로드 시점에 거부 |
| `176_error_continue_in_function` | 함수 본문에 루프가 없는 `continue`(호출자의 루프에 작용하던 것)는 로드 시점에 거부 |
| `177_error_otherwise_set_in_call` | `otherwise` 블록은 변수를 직접(그 안의 `multi` setup 포함) 설정하고, 호출한 함수 안의 `::x` 할당은 해당하지 않음 |

기존 fixture 59개는 두 가지만 바뀌었다: 에러 열을 1부터 세고(39개), 내장 함수 에러가 호출 위치를 갖는다
(20개). 호스트 쪽 — 핸들러가 끝난 방식과 값(`EngineError::Handled`, `HandlerOutcome`), 보고 순서, 실패
보고자(`Engine::set_failure_reporter`), 세션 스니펫의 핸들러, 모듈의 에러가 가리키는 `source`, 읽을 수 없는 반환값,
`otherwise` 블록이 설정하는 변수 — 는 Java `interp/OnErrorTest`를 옮긴 `tests/interp_on_error.rs`가, 중지
시점(에러 전의 중지는 `EngineError::Aborted`이고 핸들러가 돌지 않음, 핸들러 중의 중지는
`HandlerOutcome::Stopped`로 실패에 남음)과 호스트 빌트인의 에러는 같은 파일에 옮긴 Java
`interpreter/FacadeTest`의 테스트가, 로드
시점 검사의 모서리는 `tests/parser_load_checks.rs`(jar의 `LoadChecks` 판정)가 검사한다. Java
`InterpreterTest`의 두 control-flow 누출 테스트처럼, 워커 함수나 monitor 본문의 루프 밖 `break`도 이제
로드 시점에 거부된다(`tests/interp_interpreter.rs`). CLI의 종료 코드·보고 순서·`--result-only`, REPL과
디버거 콘솔, DAP는 jar의 기록으로 `crates/propertee-cli/tests/`가 검사한다.

## spec v0.38.0 없을 수도 있는 데이터: 키를 따라가는 `HAS_KEY`, `GET` (178-180)

| fixture | 검증 내용 |
|---|---|
| `178_has_key_path` | 여러 키를 중첩된 데이터 안으로 따라감 — 객체 멤버, 배열 위치(1부터; 0·음수·범위 밖은 `false`), 문자열 키가 배열을 만남, 객체에서 정수 키는 그 숫자 이름의 멤버(`2 / 2`도 정수), `null`·`{}`를 담은 멤버는 있음, 숫자·문자열·불리언 안으로는 들어가지 않음(`a.s.1`은 문자인데도 `false`); `obj`가 배열, 변수 키, `and` 가드, Result 객체, 함수와 워커에서 전역 읽기 |
| `179_get` | genuine Result(`status`·`ok`·`value`)로 모든 종류의 값 — 숫자·문자열·불리언·`null`·`{}`·객체·배열 — 을 돌려줌; 없을 때 메시지는 처음으로 없는 단계의 자리(`b.c.d`, `users.3`, `users."1"`, `"unit price"."3"`); `otherwise`의 값·`continue`·블록(`err.message`); 돌아온 객체·배열을 바꿔도 원본은 그대로; 함수와 워커; `UNWRAP(GET(...), message)`는 실행을 멈춤 |
| `180_error_get_arguments` | 인자 에러는 데이터와 무관하게 런타임 에러 — 파싱하지 않은 JSON 텍스트·숫자·불리언이 `obj`, 불리언·소수·`null`·배열이 키(앞 키가 없어도), 키 없음 — thread 결과로 한꺼번에 (`HAS_KEY(null, "k")`는 spec v0.41.0부터 `false`라 빠졌다) |

기존 fixture는 바뀌지 않았다(`48_has_key`는 키 하나짜리 호출만 쓴다). Rust 쪽은 Java `Builtins.follow`를
그대로 옮겼다(`builtin/collections.rs`): 인자를 먼저 모두 검사하고, 배열에서는 Java처럼 `size()`로 센 뒤
범위 안의 위치에서만 `get(i)`으로 읽으므로 `FILE_LINES` 배열은 범위 밖 위치에서 읽히지 않는다. 자리 표기는
`JSON_PARSE`와 같은 `value::format::member`(Java `TeeFormat.member`, 0.50.0부터 public)이고, 정수 키는 표시
형태(`2.0`은 `2`, `-0.0`은 `0`, 10^21은 `1e+21`) 그대로다. Java `BuiltinsTest.hasKeyAndGetFollowKeys`는
`tests/builtins_test.rs`로 옮겼다.

같은 릴리스 묶음의 Java 0.48.0(`--show-shell`)과 0.49.0(`debug>`의 `:list`)은 CLI와 호스트 API만 바꾸고
fixture를 더하지 않았다. 각각 Java `ShellTest`·`CliTest`와 `ReplTest`·`DebugHandlerTest`·`ImportTest`의 새
테스트를 옮긴 `tests/task_live.rs`, `crates/propertee-cli/tests/cli.rs`, `crates/propertee-cli/tests/repl.rs`,
`tests/interp_debug_handler.rs`, `tests/interp_import.rs`가 검사하고, CLI 시나리오는 0.50.0 jar에 대고 돌려도
(`PROPERTEE2_CMD`) 같다.

## spec v0.39.0 스레드 멈추기: `STOP_THREAD`, `KILL_THREAD`, `on stop` (181-188)

Java 0.51.0(`085809a`)의 묶음이다. 구현은 릴리스 전의 작업 사본(코드와 테스트가 0.51.0과 같다)을 보고 했고,
0.51.0 jar가 fixture 181–188과 바뀐 170을 그대로 낸다.

| fixture | 검증 내용 |
|---|---|
| `181_stop_thread` | 실행 중인 스레드는 다음 멈춤 지점(`SLEEP`은 즉시)에서 `on stop` 블록을 거쳐 끝나고, 블록이 돌려준 값이 항목의 값(`status` `"stopped"`, `ok` false); `otherwise`는 멈춘 항목에 fallback; `limit` 아래 차례를 기다리던 스레드는 시작하지 않고 자리를 차지하지 않음(다음 대기 스레드가 들어옴); 정수 키는 그 숫자 이름의 스레드 |
| `182_kill_thread` | `KILL_THREAD`는 블록 없이 끝내고, 실행 중인 블록도 끝냄(값은 멈춤의 메시지; spec v0.39.0에서는 `{}`); 두 번째 `STOP_THREAD`는 아무것도 바꾸지 않음; 이미 끝난 스레드는 그대로 |
| `183_on_stop_scope` | 블록은 멈춘 순간의 함수 scope에서 실행(그 함수가 부른 호출의 지역 변수는 없음); 평소처럼 부른 함수는 블록을 실행하지 않고, 흐름이 블록에 닿아도 아무 일도 없음; 블록 안의 에러는 `[THREAD ERROR]`로 보고되고 항목은 `"stopped"`, 값은 멈춤의 메시지(spec v0.39.0에서는 `{}`) |
| `184_stop_nested_multi` | 자기 `multi` 블록에서 기다리는 스레드는 멈춤을 그 블록의 워커에 넘기고 그들이 끝난 뒤 끝남; 안쪽 watchdog은 마지막 iteration을 실행하고, 결과 변수는 설정되지 않음; 자기 자신을 멈춘 워커는 호출 직후에 끝남 |
| `185_stop_from_monitor` | monitor가 자기 블록의 워커를 멈춤; capture는 멈춘 항목을 `"stopped"`로, thread information의 `state`도 `"stopped"`로 보여 줌 |
| `186_error_stop_thread_arguments` | 블록에 없는 키, 정수가 아닌 숫자·객체 키, 키 없음은 워커의 런타임 에러; 모든 키를 먼저 확인하므로 잘못된 키가 하나라도 있으면 아무 스레드도 멈추지 않음; 메인 스레드의 `multi` 설정 단계에서는 런타임 에러 |
| `187_error_on_stop_place` · `188_error_on_stop_twice` | 로드 시점 거부: 함수 본문 끝이 아닌 `on stop`, 함수에 두 번째 `on stop` |

(spec v0.40.0에서 `on stop`은 `onstop`이 되었고 181·184는 그 이름으로 누가 멈췄는지를 본다.) 바뀐 기존 fixture는
`170_error_on_error_name` 하나였다: `on` 뒤에 `error`도 `stop`도 아닌 단어가 오면 `Expected 'error' or 'stop' after
'on'`(이전 `Expected 'error' after 'on'`). 그런 `on`은 자리를 따지지 않고 그 단어에서 거부됐다(이전에는 자리를
벗어난 `on foo`가 `on`에서 자리 에러로 보고됐다).

Rust 쪽은 Java의 구조를 그대로 옮겼다. 스케줄러(`coop/stop.rs`, Java `Fiber.stopRequest`·`Scheduler.requestStop`)는
파이버마다 요청된 가장 강한 멈춤과 이미 올린 멈춤을 두고, abort를 올리는 지점과 yield 뒤 바톤을 되찾는 순간에
`Signal::ThreadStop`을 올린다: `Stop`은 한 번(블록이 돈다), 그 뒤의 `Kill`은 한 번 더(블록을 끝낸다). 잠든 파이버는
바로 깨우고, 바톤 밖에서 기다리는 파이버는 그 호출이 걸어 둔 interrupt(`StopArm`, `SHELL`은 명령의 kill)만 실행한다.
인터프리터(`interp/multi.rs`의 `MultiRun`, Java `MultiRun`)는 블록의 워커를 키로 찾고, 차례를 기다리는 워커는 그
자리에서 끝내며, 실행 중인 워커가 돌리는 `multi` 블록의 워커에게 같은 종류의 멈춤을 넘긴다. 워커의 첫 스크립트
호출이 그 스레드의 함수이고(`multi.rs`의 `WorkerSlot::claim_entry`, `call.rs`가 부른다), 그 호출이 `ThreadStop(Stop)`으로 끝나면 프레임이 남아 있는
동안 `on stop` 블록을 돈다(`run_on_stop`, Java `runOnStop`). 호스트의 멈춤(스펙의 "From the host", Java
`Interpreter.stopThread`)은 `ThreadStopHandle`(`Execution::thread_stop_handle`, `SessionEval::thread_stop_handle`)로
옮겼다: 스레드 id로 끝나지 않은 워커를 찾고(Java `liveSlots`), 멈춤은 짧은 파이버로 바톤 위에서 한다
(`coop::BatonHandle::run_on_baton`, Java `Scheduler.runOnBaton`). Java façade의 스레드 리스너(`ThreadState.STOPPED`,
`ThreadObserver.stopped`)는 façade가 없어 옮기지 않았다 — 호스트는 스레드 id를 디버거의 `thread_id`나 monitor가
보는 thread information의 `id`로 안다(워커는 run 안에서 1부터 차례로 번호가 붙고, 세션에서는 스니펫을 넘어 이어진다).

fixture 밖은 Java `interp/StopThreadTest`(4개)와 `interpreter/FacadeTest`의 실행 전체 중단을 옮긴
`tests/interp_stop_thread.rs`(멈춘 스레드의 `SHELL` 명령이 띄운 프로세스까지 죽음, 호스트 함수는 끝까지 기다린 뒤
멈춤, import한 함수의 `on stop`, 로드 검사, 실행 전체의 중단은 `on stop`을 돌리지 않음; Rust의 비동기 외부 함수도
같음; Java `FacadeTest.aHostStopsOrKillsOneWorker`를 옮긴 호스트의 멈춤; 디버거가 붙들고 있는 멈춤보다 quit과
중단이 이김 — R-API-1), 스케줄러 규칙을 고정하는 `tests/coop_stop.rs`(잠든 파이버를 바로 깨움, `Stop`은 한 번·그 뒤의 `Kill`은 다시,
끝난 파이버는 거절, yield 뒤 다음 문장 전에 멈춤, 바톤 밖의 대기는 돌아온 뒤 멈추고 걸어 둔 interrupt가 돎),
`tests/parser_load_checks.rs`의 `extra_the_handlers_place_and_name`·`extra_on_stop_place`(jar의 `LoadChecks` 판정
48건; 파서 말뭉치 `tricky`의 v39 입력과 함께 jar와 같음), CLI·REPL의 바뀐
메시지와 `on stop` 거부(`crates/propertee-cli/tests/`)가 검사한다. `tests/task_kill_scope.rs`는 새 jar의 `killTask`
(`destroyTree`)처럼 셸이 띄운 프로세스까지 죽는 것을 고정한다(R-CONC-2).

## spec v0.40.0 한 단어 `onerror`·`onstop`, 이름이 일어난 일을 받음, `STOP_THREAD(keys, [reason])` (189-191, 그리고 170 삭제)

Java 0.52.0(`088ac7d`)의 묶음이다. 구현은 릴리스 전의 작업 사본을 보고 했고, 그 사본의 코드·문법·fixture는
0.52.0과 같다(커밋을 다시 비교했다). fixture 190은 그 뒤 Java `a23a476`(런타임 변경 없음)에서 넓어졌고, 191은
릴리스 뒤의 Java `634443f`(스레드 함수와 `onstop` 블록이 끝나는 곳도 멈춤 지점, 아직 릴리스 전)에서 더해졌다.

| fixture | 검증 내용 |
|---|---|
| `189_handler_names` | `onerror 이름`이 에러(`message`·`line`)를 받고 핸들러가 부른 함수에 넘길 수 있음; 런타임은 `_ERROR`를 설정하지 않음(스크립트의 변수 그대로); `on`·`error`·`stop`·`config.on`은 평범한 이름; `onstop 이름`의 `message`는 `Stopped by the monitor`; 이름 없는 `onstop`도 실행됨 |
| `190_stop_thread_reason` | 키 배열 하나로 여러 스레드를 멈춤(실행 중·중첩 블록에서 기다리는 중·`limit` 아래 기다리는 중); 이유가 `onstop` 이름의 `message`이고, 블록이 값을 돌려주지 않은 항목(블록 없는 함수, 시작 전에 멈춘 스레드, kill된 스레드)의 값이며, 중첩 블록의 워커에도 그대로 전해짐; 문자열이 아닌 이유(`404`)는 `PRINT`가 쓰는 대로; `otherwise`의 `err.message`가 그 이유; 실행 중인 `onstop` 블록을 다른 이유의 `KILL_THREAD`가 끝내도, 블록 안의 에러로 끝나도 항목 값은 블록이 실행되던 `STOP_THREAD`의 메시지 |
| `191_stop_thread_at_return` | 스레드 함수가 끝나는 곳도 멈춤 지점: 마지막 문장이나 `return`에서 스스로 요청한 멈춤(`return STOP_THREAD(...)`, `otherwise return STOP_THREAD(...)`, `if` 안의 `return`, 부른 함수가 돌려준 `STOP_THREAD`, `return KILL_THREAD(...)`)이 `stopped`로 끝나고 돌려준 값은 버려짐; `onstop` 블록은 `return`이 남긴 scope에서 실행; 내장 함수를 스레드 함수로 띄운 `thread a: STOP_THREAD("a", ...)`도 같음; `onstop` 블록이 끝나는 곳도 멈춤 지점이라 블록이 `return [KILL_THREAD(...), 5]`로 스스로 KILL하면 돌려준 값은 버려지고 STOP의 메시지가 남음; 멈춤을 요청한 문장에서 이어서 난 에러(`[STOP_THREAD(...), 1 / 0]`)는 그 에러로 끝남 |

`170_error_on_error_name`(`on` 뒤의 다른 단어)은 삭제했다: 이제 파서의 문법 에러이고,
`tests/interp_on_error.rs`의 `the_two_word_forms_are_syntax_errors`(Java `OnErrorTest.theTwoWordFormsAreSyntaxErrors`)가
`on error do`·`on stop do`·`on test do`를 본다. 다른 fixture는 표기만 바뀌었다 — `on error do` → `onerror e do`
(`_ERROR` → `e`), `on stop do` → `onstop do` — 그리고 기대 출력이 바뀐 것은 메시지(168·169·187·188:
`'onerror'`·`'onstop'`)와 이름으로 받은 멈춘 이유(181·184)다. 여러 키를 따로 넘기던 호출(181·182·183·186)은 키
배열이 되었고, 멈춘 항목의 값이 `{}` 대신 멈춤의 메시지가 되어 181·182·183·185의 기대 출력이 바뀌었으며, 186은 빈
배열·배열 안의 잘못된 키·세 번째 인자 에러를 더 본다. `KILL_THREAD`가 끝낸 `onstop` 블록과 에러로 끝난 블록,
`return {}`으로 끝난 블록 뒤의 값도 멈춤의 메시지다(KILL이면 블록이 실행되던 `STOP_THREAD`의 메시지): Java
0.52.0의 `runOnStop`이 `stopValue`를 비우고 `stoppedValue`가 메시지를 주며, 182(`c stopped Stopped by thread
'boss'`)와 183(`stopped Stopped by thread 's'`)의 기대 출력이 그렇다. 스펙의 "What it can do"·"Ending it" 문단은
처음에 `{}`라고 적었다가 이렇게 고쳐졌고(ProperTee `e2eb419`), Java `a23a476`이 190에 그 경우 — 이유 `"first"`의
`STOP_THREAD` 뒤에 이유 `"second"`의 `KILL_THREAD`가 끝낸 블록, 0으로 나눈 블록 — 를 더해 모든 런타임에 고정했다
(둘 다 `stopped first`). 이 런타임은 처음 받은 메시지를 지키므로 그대로 같다.

191은 릴리스 뒤에 정한 규칙이다(ProperTee `284d0c7`, Java `634443f`, propertee-js `661c3f0`). Java는 멈춤을 문장을
끝낸 뒤(`exec(s); coop.yield_()`)와 루프 반복·대기에서만 보았으므로, 스레드가 스스로 요청한 멈춤이 다음 멈춤
지점보다 먼저 함수를 떠나면 사라졌다: `return STOP_THREAD("me", "giving up")`, `otherwise return STOP_THREAD(...)`,
조건에서 멈춘 뒤 블록의 `return`, 멈춤을 돌려준 함수를 `return`한 경우가 `"done"`(`ok` true, 이유도 `onstop`
블록도 없음)으로 끝났고, `thread a: STOP_THREAD("a")`도 `"done"`이었다(0.5.0의 Rust도 같았다). 이제 스레드 함수의
끝(Java `Scheduler.stopPoint()`)과 내장 함수 스레드 호출의 끝, `onstop` 블록의 끝도 멈춤 지점이다. 다른 스레드·
monitor·호스트의 멈춤은 차례를 넘겨받은 직후 보므로 원래 사라지지 않았다. 멈춤을 요청한 문장에서 이어 난 에러는
그 에러로 끝난다.

Rust 쪽:

- **파서.** 문법이 바뀌어(`K_ON` → `K_ONERROR`·`K_ONSTOP`, 새 규칙 `stopHandler`, 두 핸들러의 `name=ID?`) ANTLR이
  만든 파서의 상태·결정·규칙 번호가 밀렸다. `parser/parse.rs`는 옛·새 생성 파서(`ProperTeeParser.java`)를 번호를
  지우고 줄 단위로 맞대어 만든 대응표로 상태 253개를 옮겼고(어긋난 짝이 생기는 `errorHandler`만 손으로 다시 씀),
  결정 번호는 7 이상이 +2, 규칙 번호는 5 이상이 +1이다. 새 상태 8개(`statement`의 대안 하나, 두 핸들러의 이름)는
  생성 파서를 따라 손으로 옮겼고, 새 `parse.rs`가 부르는 상태가 새 생성 파서의 `setState` 261개와 정확히 같음을
  확인했다. `atn_data.rs`는 `tools/ast/gen_atn.py`로 다시 만들었고, lexer의 토큰 번호(`K_ONERROR` 50, `K_ONSTOP`
  51, `K_OTHERWISE` 52, …)와 오류 메시지의 어휘 표(`atn.rs`)를 맞췄다. AST는 두 핸들러가 함께 쓰는 `Handler`
  (`name: Option<Ident>`)와 `StmtKind::OnError`/`OnStop`이다.
- **로드 검사.** 메시지만 바뀌었다(`'onerror' must come right after the imports`, `A script can have only one 'onerror'`,
  `'onstop' must come at the end of a function`, `A function can have only one 'onstop'`); `on` 뒤 단어 검사는 없다.
- **인터프리터.** `onerror` 뒤의 이름은 핸들러 직전에 전역으로 묶인다(Java `bindLocal`, 최상위 코드의 현재 scope);
  `_ERROR`는 더 묶지 않는다. `onstop` 뒤의 이름은 블록이 시작할 때 함수의 지역으로 묶이는 `{message}`다.
  `STOP_THREAD`/`KILL_THREAD`는 Java `doStopThread`의 검사 순서를 따른다(블록 밖 → 인자 없음 → 3개 이상 → 빈 배열 →
  키 종류 → 없는 키); 이유는 `PRINT`처럼 표시한 글이고, 없으면 `Stopped by thread 'k'`·`Stopped by the monitor`,
  호스트의 멈춤은 `Stopped by the host`다. 메시지는 슬롯에 처음 것만 남고(Java `stopMessage`), 중첩 블록의
  워커에는 이유가, 없으면 `Stopped because thread 'k' was stopped`가 간다. 항목의 값은 Java `stoppedValue`대로
  블록이 돌려준 값이고, 블록이 값을 돌려주지 않았거나 빈 객체 `{}`를 돌려주었으면 메시지다(`return ""`·`return []`은
  그 값 그대로; Java는 빈 map만 본다).
- **검사.** fixture 밖은 Java `OnErrorTest`의 새 테스트 두 개와 바뀐 기대값(`tests/interp_on_error.rs`,
  `tests/interp_stop_thread.rs` — 호스트의 멈춤은 `Stopped by the host`), 0.52.0 jar의 판정으로 다시 채운
  `tests/parser_load_checks.rs`(97건)·`tests/parser_errors.rs`, 0.52.0 jar에 대고 돌린 CLI·REPL 시나리오
  (`PROPERTEE2_CMD`; 위치가 밀린 한 줄 입력과, 이름이 된 `on`·이어쓰기를 여는 `onerror`를 새로 고정)가 본다.
  파서 말뭉치(`tools/ast`)에는 v40 입력 — v37·v39 입력 가운데 핸들러가 있는 것의 새 표기(이름 없음·있음) 200개와
  새 입력 92개, 모든 키워드를 핸들러 이름 자리에 둔 입력 — 을 더했고, 무작위 생성기는 같은 난수로 새 표기를 낸다.
- **멈춤 지점 (Java `634443f`).** `CoopHandle::stop_point`(Java `Scheduler.stopPoint()`: 중단 검사 없이 이 fiber의
  멈춤만 본다)를 세 곳에서 부른다: `call_user`에서 스레드 함수의 본문이나 `return` 뒤, 프레임을 내리기 전(그래서
  `onstop` 블록이 `return`이 남긴 scope에서 실행되고 돌려준 값은 버려진다); `run_on_stop`에서 블록의 본문이나
  `return` 뒤(블록이 스스로 요청한 `KILL_THREAD`가 블록을 끝내고, 돌려준 값은 버려진다); 워커에서 `invoke_named`
  뒤(내장 함수가 스레드 함수인 경우).

## spec v0.41.0 `null`은 빈 객체 (192-195, 그리고 93-96·180 갱신)

Java 0.53.0(`227e36d`)의 묶음이다(스펙은 ProperTee `00c5f54`). `null`은 일곱 번째 타입이 아니라 빈 객체 `{}`를
JSON처럼 적은 것이다: `{}`에서 되는 것은 `null`에서도 같은 답으로 되고, 쓰이는 모양만 다르다(표시·문자열 연결·
JSON이 `null`로 쓰고, 대입·인자·반환·컨테이너를 거쳐도 그 모양이 남는다). Java에서는 `JsonNull.NULL`이 항목 없는
불변 `Map`이 되어 `instanceof Map`인 곳이 모두 받아들이고, 표시·JSON·복사·대입만 `JsonNull`을 따로 본다.
194·195는 스펙 변경 없이, 이 런타임과 Java가 이미 하던 것 가운데 JavaScript 런타임이 어긋났던 것을 고정한다.

| fixture | 검증 내용 |
|---|---|
| `192_null_empty_object` | `null == {}`·`TYPE_OF`→`"object"`·`LEN` 0·`KEYS`/`VALUES`/`ENTRIES` `[]`·`HAS_KEY` false·`GET`은 없음·loop 0번; 표기는 대입·인자·반환·컨테이너를 거쳐도 `null`(표시·문자열 연결·`JSON_FORMAT`); 컨테이너 안에서도 같음(`[null] == [{}]`, `CONTAINS`); 언어가 만드는 값은 `{}`(return 없음·bare return·생략 인자·`MERGE`·`REMOVE_KEY`); 멤버를 쓰면 그 자리(변수·객체 멤버·배열 요소·계산된 키·함수 인자·전역)에 보통 객체가 생기고 복사본은 그대로; 멤버 단위 복사의 JSON 왕복; 스레드 값 `null`과 `null`을 돌려준 `onstop` 블록(멈춤의 메시지가 남음) |
| `193_error_null_as_object` | `{}`에서 실패하는 것은 `null`에서도 같은 메시지로 실패 — 산술(`Got object + number`), 관계 연산(`Got object and number`), 없는 멤버 읽기, 없는 멤버를 지나는 쓰기, 배열이 필요한 함수(`PUSH`), `otherwise`(`the value on its left is an object`) — thread 결과로 한꺼번에 |
| `194_value_text` | 스펙 변경 없음: `TO_STRING`이 주는 글은 `PRINT`가 쓰는 글 — 배열·객체도; 문자열 연결이 그 글을 씀; 계산된 키 `obj.$k`·`obj.$(expr)`는 값의 글이 키(`true`, `[ 1, 'b' ]`, `{}`, `null`, `{ "k": 1 }`, `1.5`, 정수로 떨어지는 소수는 `2`) |
| `195_error_operand_types` | 스펙 변경 없음: 연산자 타입 에러 메시지(`Addition … Got array + number`, `Arithmetic operator '-' requires numeric operands`, `Relational operator '>' requires number operands. Got array and number`, `Unary minus …`, `Logical NOT …`, `Logical OR …`), `Cannot iterate over number`, 배열 함수(`PUSH`·`POP`·`JOIN`·`CONCAT`)의 `requires an array argument`, 정의되지 않은 변수를 계산된 키로 쓰면 변수 에러, 숫자의 계산된 키는 `Property '[ 1 ]' does not exist` — thread 결과로 한꺼번에 |

갱신된 fixture: 93–96(위 [spec v0.8.0](#spec-v080-null-리터럴-93-96) 절)과 180(`HAS_KEY(null, "k")`가 `false`가 되어
`HAS_KEY(true, "k")`로 바뀜). 194와 195는 Rust가 고치기 전부터 통과했고, 195는 `null`의 타입 이름(`Got number
and object`)만 새 규칙을 따른다.

Rust 쪽:

- **값.** `Value::Null`은 호스트 API로 그대로 둔다(Java도 `JsonNull.NULL`을 같은 객체로 둔다). `type_name()`은
  `"object"`, `is_object()`는 참이고, `object_view()`가 객체의 handle을, `null`이면 읽기용 새 빈 객체를 준다 —
  handle이 없으므로 `as_object()`는 `None`이다. 객체를 받는 곳(Java의 `instanceof Map`)은 이것을 쓴다:
  `KEYS`·`VALUES`·`ENTRIES`·`MERGE`·`REMOVE_KEY`(`builtin/args.rs`의 `object`), `HAS_KEY`·`GET`, `LEN`, 루프
  (`Iterable::of`), `SHELL`의 옵션·문맥(`SHELL("cmd", null)`, `SHELL(null, "cmd")`, `SHELL_CTX(cwd, null)`), HTTP
  옵션의 `headers`(`{"headers": null}`이면 헤더가 없고 `header`로 넘어가지 않는다 — Java 0.53.0과 같음), 멈춘
  항목의 값(`onstop` 블록이 `null`을 돌려주면 메시지). 표시·JSON·복사는 `Value::Null`을 스칼라처럼 다뤄 원래대로
  `null`을 쓰고 넘긴다.
- **동등성.** `shallow_equal`이 `Value::Null`과 빈 `Value::Object`를 같다고 본다(Java `valuesEqual`의 두 `Map`
  비교). `CONTAINS`는 배열의 잠금을 쥔 채 스칼라만 비교하므로(`contains_scalar`), `null` 바늘은 컨테이너를 먼저
  만나면 그 원소를, 객체 바늘은 `null` 원소도 잠금을 푼 뒤 `values_equal`로 비교한다 — 다른 컨테이너를 잠근 채
  객체를 잠그지 않는다.
- **멤버 쓰기.** Java `assign`의 `Held`를 옮겼다(`interp/exec.rs`): 대입 사슬의 뿌리를 찾을 때(동적 스코프로 찾은
  프레임, 전역 — 승격된 내장 속성 포함)와 중간 단계의 멤버를 읽을 때(객체의 키, 배열의 위치) 그 값이 `null`이면
  자리를 기억하고, 마지막 컨테이너가 `null`이면 키를 만든 뒤 그 멤버 하나를 담은 보통 객체를 그 자리에 둔다. 자리는
  마지막 키를 평가하기 전에 정해지므로, 그 키를 평가하다 변수를 다시 대입하거나 컨테이너를 바꿔도 Java처럼 처음
  자리에 쓴다(계산된 키는 한 번만 평가되고, 객체의 키 글은 자리를 기억할 때 값에서 다시 만든다). 워커·monitor의
  `::` 쓰기 금지와 에러 순서는 그대로다.
- **메시지.** `type_name()`을 쓰는 메시지가 모두 `object`를 말한다(`Got object`, `requires a number, got object`);
  `otherwise`의 `needs_result`에서 `null` 특례를 뺐다.
- **검사.** Java `JsonNullTest`를 `tests/value_null.rs`로 옮겼고, `null`을 따로 보던 기대값(`TYPE_OF`, 동등성,
  `FORMAT`의 `got object`, fixture 메시지 표의 `HAS_KEY`와 새 `PUSH`·`POP`·`JOIN`·`CONCAT` 메시지)을 고쳤다.
  `tests/numbers/`의 jar 기록 다섯 개(`align`, `format_strings`, `math_range`, `positions`, `text_invalid`)는 인자의
  `TYPE_OF`를 찍으므로 0.53.0 jar로 다시 기록했다(세 번 같은 출력; 바뀐 줄은 `null`의 타입 이름뿐). REPL은 여전히
  `null`을 echo하고 `{}`는 하지 않으며, `-p null`은 객체가 아니라고 거부한다(Java와 같음). DAP 서버는 본문이
  `null`인 메시지를 Java처럼 빈 메시지로 읽어 건너뛴다(Java 0.52.0은 그 캐스트에서 죽었다;
  `dap::a_null_message_is_skipped`는 0.53.0 jar에 대고도 통과한다). wasm 엔진이 JavaScript 호스트의 JSON에 답하는
  메시지(`cfg must be a JSON object, got null` 등)는 언어의 타입 이름이 아니라 JSON의 `null`로 적는다
  (`codec::kind`).

## spec v0.42.0 `LIST_DIR` 이름 패턴 여러 개 (196)

Java 0.56.0(`fb7d54a`)의 묶음이다(스펙은 ProperTee `52c0c20`). 문법은 바뀌지 않았다. `LIST_DIR`·
`LIST_DIR_NAMES`의 `pattern`에 `,`나 `;`로 나눈 패턴 여러 개를 넣을 수 있고, 항목은 그중 하나에라도 맞으면
한 번, 이름순으로 남는다.

| fixture | 검증 내용 |
|---|---|
| `196_list_dir_patterns` | (85처럼 `testDir` 주입) `,`·`;`로 나눈 패턴의 `LIST_DIR`(type·size)와 `LIST_DIR_NAMES`; 여러 패턴에 맞는 항목도 한 번, 이름순; 구분자 옆의 공백은 어느 패턴에도 속하지 않고, 그 밖의 공백(패턴 맨 앞, `\ `)은 이름의 글자; `{...}` 안의 `,`는 여전히 대안이고 `;`는 글자, `[...]` 안에서는 둘 다 글자; `\,`·`\;`는 그 글자; 맞는 것 없는 패턴은 아무것도 더하지 않음; 비어 있는 패턴(`*.txt,`, `;*.txt`, `*.txt, ,*.png`, `,`)은 `pattern holds an empty pattern: <전체>`, 형식이 틀린 패턴은 그 하나만 이름(`invalid pattern [a-: Missing ']`, `{a,b: Missing '}`), `/`는 전체를 이름 |

Rust 쪽:

- **`host::NamePattern`**(`host/name_pattern.rs`)이 Java `host/NamePattern`을 옮긴 것이다: `split`(구분자는
  역슬래시 뒤나 `[...]`·`{...}` 안이 아닐 때만 — glob이 읽는 대로 역슬래시는 다음 글자를 가져가고, 집합은 첫 `]`까지,
  중괄호는 중첩되지 않는다; 구분자 옆의 공백 U+0020만 버린다), `new`(패턴마다 이 플랫폼의 `Glob::new`), `matches`
  (어느 하나라도). 빌트인의 패턴 검사(`builtin/files.rs`의 `pattern_problem`), `PlatformProvider`의 기본
  `list_dir_matching`, 기본 플랫폼의 목록(`host/default/listing.rs`)이 모두 이것을 쓴다.
- **`*`(macOS).** Java 0.56.0의 `DirListing`은 패턴을 `Files.newDirectoryStream(dir, glob)`에 넘기지 않고
  `NamePattern`을 필터로 쓰므로, 매처를 만들지 않던 `*`도 이제 매처를 거친다. 정준 등가로 맞추는 macOS에서는
  한 글자로 합쳐지는 형태가 없는 묶음(`x` + U+0301 등)이 든 이름이 `LIST_DIR(d, "*")`에서 빠진다(`LIST_DIR(d)`에는
  나온다; 0.55.0 jar는 둘 다 나열했다). Rust도 그 지름길을 뺐다 — Java CHANGELOG에는 없는 변화지만 jar를 따른다
  (`builtins_listdir.rs`의 `the_pattern_is_matched_as_the_platforms_jdk_does`). Linux의 매처에서 `*`는 모든 이름에
  맞으므로 달라지는 것이 없다.
- **검사.** Java `NamePatternTest`를 `tests/host_name_pattern.rs`로 옮기고(탭·NBSP, 중첩된 중괄호, 중괄호 안의 집합,
  BMP 밖 글자를 더함), `ListDirTest`의 두 테스트를 `tests/builtins_listdir.rs`로 옮겼다(기본 플랫폼과 목록만 주는
  provider가 같은 결과; 그 provider가 여러 패턴으로 거름). 0.56.0 jar와의 비교(macOS, 2026-12-17): 무작위 패턴
  200,003개에서 Java `NamePattern.split`과 Rust `split`의 결과가 같았고, 특수 문자가 든 이름 20개짜리 디렉터리에
  무작위 패턴 6,015개를 `LIST_DIR_NAMES`(그중 860개는 `LIST_DIR`도)로 돌린 6,875줄이 CLI에서 같았다(빈 패턴 에러
  2,262, 형식 에러 1,864, 빈 `pattern` 642, `/` 2, 둘 이상 맞음 371). 파서 참조는 0.56.0 jar로 다시 만들었고
  fixture 190개의 덤프와 묶음 셋은 그대로, 196의 덤프가 새로, fixture를 표본으로 쓰는 `adversarial`이 바뀌었다.

## spec v0.43.0 파일 인코딩 (197)

Java 0.57.0(`00b2dfb`)의 묶음이다(스펙은 ProperTee `99b48c5`). 문법은 바뀌지 않았다. `READ_FILE`·`READ_LINES`·
`FILE_LINES`·`WRITE_FILE`·`WRITE_LINES`·`APPEND_FILE`가 파일의 인코딩을 마지막 인자로 받고(`READ_LINES`에서는
`start`·`count`가 있든 없든 마지막 자리의 문자열이 인코딩), 그 사이에 바꾸거나 빼는 것이 없다.

| fixture | 검증 내용 |
|---|---|
| `197_file_encodings` | (85처럼 `testDir` 주입) 같은 텍스트가 EUC-KR로 18바이트, UTF-8로 23바이트; 쓴 인코딩으로 읽으면 내용 그대로(대소문자 무관, `CP949`·`ms949`로도); `READ_LINES`의 인코딩은 언제나 마지막 인자(`READ_LINES(p, "EUC-KR", 1)`은 start 에러); `FILE_LINES`; UTF-8을 이름으로 줘도 같음; 다른 인코딩의 파일은 깨진 텍스트로 읽지 않고 처음 유효하지 않은 줄을 밝힘(`line 1 is not valid UTF-8`, 인코딩은 스크립트가 쓴 대로 — `ascii`); `READ_LINES`는 돌려줄 줄만 봄; ISO-8859-1은 어떤 파일이든 읽고 바이트 그대로 씀; windows-1252의 `€`, ISO-8859-1·ASCII에 없는 글자는 쓰지 않음(`'€' (U+20AC) is not in ISO-8859-1`, 파일은 그대로, 새 파일은 생기지 않음); CP949에만 있는 한글(`똠`); `WRITE_LINES`·`APPEND_FILE`(`😀`는 `U+1F600`); 줄 끝은 모든 인코딩에서 `\n`·`\r\n`·`\r`; BOM은 UTF-8의 것; JSON 파일은 UTF-8; ASCII가 ASCII의 바이트가 아닌 인코딩(`UTF-16`, `UTF-16LE`, `UTF-32`)이나 없는 이름(`no-such-encoding`, `""`)은 `unsupported encoding`이고 아무것도 쓰지 않음; v0.44.0부터 목록에 없는 인코딩(`Shift_JIS`, `GBK`, `ISO-8859-15`, `windows-1251`)과 여섯의 다른 이름(`euckr`, `ks_c_5601-1987`, `latin-1`, `ISO8859-1`, `windows-949`, `utf_8`)도 `unsupported encoding` |

Rust 쪽:

- **`value::encoding`**(`value/encoding.rs`)이 Java `value/TextEncoding`을 옮긴 것이다: `TextEncoding::of`(스펙의 이름
  열한 개, ASCII 대소문자 무관 — 스펙 v0.44.0; 0.8.0까지는 JDK의 이름과 별칭 52개와 `CP949`였다; `CP949`는 Java처럼
  Windows 코드 페이지), `decode`(처음 유효하지 않은 바이트가 있는 줄 —
  `\r\n`은 한 줄 끝), `encode`(처음 쓸 수 없는 글자 — 짝 없는 반쪽도; 메시지는 그 반쪽을 담은 문자열 값),
  `Mismatch`(호스트 provider가 UTF-8이 아닌 파일을 이것으로 알리면 빌트인이 스펙의 문구로 바꾼다). 이 런타임은
  여섯 개만 안다(0.8.0까지는 R-HOST-14였고, 스펙 v0.44.0부터는 모든 런타임이 그렇다). 변환표는 JDK에서 뽑는다: `tools/encodings/GenTables.java`가 KS X 1001 표(EUC-KR)와
  windows-1252의 0x80–0x9F를 `value/encoding/tables.rs`로 쓰고, 그 전에 나머지 — CP949는 EUC-KR에서 0xA2E8을 뺀 것,
  EUC-KR에 없는 한글 8,822자를 코드 포인트 순으로 리드 바이트 0x81–0xC6에, 0xC9·0xFE 행을 U+E000–U+E0BB로 — 가
  JDK의 `x-windows-949`와 같은지, 인코더가 디코더의 역인지 JDK에 대고 확인한다. 단위 테스트가 다섯 인코딩의 1·2바이트
  입력 전부와 BMP 글자 전부의 결과를 JDK에서 계산한 체크섬과 맞춘다.
- **줄 읽기.** `value/lines.rs`의 `Scanner`가 Java `LineReader`처럼 바이트를 줄로 나눈 뒤 줄마다 디코딩하고,
  `FILE_LINES`와 새 `window`(Java `LineReader.window`, `READ_LINES`의 창: 시작 앞의 줄은 디코딩하지 않고 지나가고, 창을
  채우면 더 읽지 않는다)가 함께 쓴다. 기본 플랫폼의 `read_lines`는 그 창을 파일 스트림에 대고(Java
  `Files.newInputStream`), `read_file`은 전체 바이트를 UTF-8로 엄격히 디코딩한다 — 그래서 잘못된 UTF-8은
  `Input length = 1`이 아니라 `line N is not valid UTF-8`이고, `READ_LINES`는 창 밖의 줄 때문에 실패하지 않는다.
  예전 `Files.lines` 재현(8,192바이트 디코드 창)은 없앴다. CLI가 스크립트·모듈·`:load`·DAP 프로그램을 읽는 것은 Java
  CLI처럼 여전히 `Files.readString`이다(`host::default::read_string`, `Input length = 1`).
- **쓰기.** UTF-8은 provider의 `write_file`·`append_file`로, 다른 인코딩은 먼저 바이트로 바꾼 뒤(실패하면 아무것도
  쓰지 않는다) 새 `PlatformProvider::write_bytes`로 쓴다. 그 기본 구현은 Java처럼 파일을 직접 쓴다.
- **wasm.** 다른 인코딩의 쓰기는 새 호스트 op `file.writeBytes`(`ABI.md`), 읽기는 `file.readAt`이다. UTF-8 읽기도
  이제 `file.readAt`의 바이트를 엔진이 디코딩한다(`file.read`를 보내지 않는다). 플레이그라운드의 파일은 바이트이고,
  함수 설명과 File I/O 예제(17)는 propertee-js `e32d3c8`의 것이다.
- **검사.** Java `TextEncodingTest`를 `tests/value_encoding.rs`로, `FileEncodingTest`를 `tests/builtins_encoding.rs`로
  옮겼다(v1 façade 쪽 절반은 옮길 대상이 없다). `FILE_LINES`의 인코딩은 `tests/value_lines.rs`, 플랫폼의 새 UTF-8 규칙은
  `tests/host_platform.rs`, 페이지의 바이트 파일 시스템은 `playground-page.mjs`(fixture 197을 페이지 호스트로)가 본다.
  0.57.0 jar와의 비교(macOS, 2026-12-17): jar의 `TextEncoding`에 대고 무작위 디코딩 40,000건·인코딩 40,000건·이름
  3,904건이 R-HOST-14(Java만 아는 charset 이름 2,076건) 말고 모두 같았고, 무작위 스크립트 450개(문법 에러 3개 제외)를
  두 CLI로 돌린 출력 3,472줄과 남은 파일 1,765개가 같았다. `READ_LINES`의 창 규칙(앞 줄을 디코딩하지 않음, 64 KiB를 넘는
  줄, 잘린 문자)과 디렉터리·없는 파일의 에러도 jar와 같다. 파서 참조는 0.57.0 jar로 다시 만들었고 fixture 191개의 덤프와
  묶음 셋은 그대로, 197의 덤프가 새로, `adversarial`이 바뀌었다.

## spec v0.44.0 인코딩 목록을 닫음 (197)

ProperTee `fe4d11b`(v0.44.0)와 propertee2-java Release 0.59.0(`9067cf2`)의 묶음이다(구현은 커밋 전의 작업 사본을 보고
했고, 커밋된 코드·테스트·fixture는 그 사본과 같으며 jar는 MANIFEST의 버전만 다르다). 문법은 바뀌지 않았고 fixture도 늘지 않았다: v0.43.0이 런타임에 맡겼던 "더 알 수도 있다"를 없애, 인코딩은
여섯, 이름은 표의 열한 개(`UTF-8`/`UTF8`, `US-ASCII`/`ASCII`, `ISO-8859-1`/`LATIN1`, `windows-1252`/`CP1252`, `EUC-KR`,
`CP949`/`MS949`)뿐이고 대소문자는 ASCII의 것이다. 그 밖의 이름은 모르는 이름과 같은 `unsupported encoding`이다.

| fixture | 검증 내용 |
|---|---|
| `197_file_encodings` | 위 v0.43.0 절의 내용에 다섯 줄을 더했다: 다른 인코딩(`Shift_JIS`, `GBK`, `ISO-8859-15`, `windows-1251`)과 여섯을 가리키는 다른 이름(`euckr`, `ks_c_5601-1987`, `latin-1`, `ISO8859-1`, `windows-949`, `utf_8` — `latin-1`과 `utf_8`은 JDK 별칭도 아니다)이 읽기·쓰기 모두 `unsupported encoding`이고, 그 뒤에도 쓰인 파일이 없다 |

Rust 쪽은 `value::encoding`의 이름표를 JDK 별칭 52개와 `CP949`에서 스펙의 열한 개로 줄인 것이 전부다(Java처럼
`a\u017Fcii`·`lat\u0131n1` 같은, 유니코드 대소문자 변환으로만 글자가 되는 문자는 글자가 아니다). 변환표와 디코딩·인코딩은
그대로다. Java `TextEncodingTest`의 새 `noOtherEncodingAndNoOtherNameIsTaken`을 `tests/value_encoding.rs`로 옮겼고,
플레이그라운드의 `READ_FILE` 설명(영·한)은 propertee-js `51597e2`의 것이다. 이로써 R-HOST-14가 없어졌다.

## spec v0.45.0 스레드의 진행 상황 `PROGRESS` (198)

ProperTee `8eae220`(v0.45.0)와 propertee2-java Release 0.60.0(`4b424af`)의 묶음이다(구현은 커밋 전의 작업 사본을 보고
했고, 커밋된 코드·테스트·fixture는 그 사본과 같으며 jar는 MANIFEST의 버전만 다르다). 문법은 바뀌지 않았다. 워커는 전역을 쓸 수 없고 값은 끝날 때 오므로, monitor는 워커가 도는지와 그 `SHELL`
명령의 마지막 줄만 볼 수 있었다. `PROGRESS(value)`는 어떤 값이든 부른 스레드의 진행 상황으로 앞의 것 대신 보관하고
(사본으로) `{}`를 돌려준다. 인자는 정확히 하나다(아니면 `PROGRESS() requires a value argument`). monitor는 워커의 것을
스레드 정보의 `progress`(`state` 뒤, 준 적이 없으면 `{}`, 워커가 끝난 뒤에도 남음)로 읽는다. monitor 본문의 `PROGRESS`는
그 블록을 실행하는 스레드의 것이라 바깥 블록의 monitor에 넘어가고, `multi` 밖에서는 메인 스레드의 것이며 그것을 읽는
monitor는 없다. `PROGRESS`는 인터프리터가 디스패치하는 이름이라 호스트 함수로 등록할 수 없다.

| fixture | 검증 내용 |
|---|---|
| `198_progress` | 워커의 진행 상황은 주기 전에는 `{}`, 그 뒤에는 마지막으로 준 값의 사본(나중에 바꾼 변수는 반영되지 않음); 스레드 정보의 키 순서 `id, key, functionName, state, progress, returnValue, shell`; 블록 뒤의 항목은 평소의 Result; `thread d: PROGRESS(...)`처럼 스레드의 함수 자체가 `PROGRESS`여도 됨; 인자가 없거나 둘이면 위치가 붙은 런타임 에러; monitor가 도는 워커의 진행 상황을 보고 멈춘 뒤에도 그 값을 봄; 안쪽 monitor의 `PROGRESS`가 그 블록을 실행하는 워커의 것이 되어 바깥 monitor가 읽음; `multi` 밖에서는 `{}`를 돌려줄 뿐 |

Rust 쪽(`interp/multi.rs`, Java `doProgress`): 워커 슬롯(`Slot`)에 `progress`를 두고, 실행 문맥에 `progress_slot`(Java
`progressSlot`)을 더했다 — 워커는 자기 슬롯, monitor는 블록이 시작할 때 그 블록을 실행하는 문맥에서 읽은 슬롯(그래서
monitor 안의 monitor도 같은 스레드의 것), 메인 스레드는 없음. `PROGRESS`는 `call.rs`의 동기 디스패치에서 받아 값을 복사해
슬롯에 두고(메인 스레드에서도 복사는 한다 — Java처럼), monitor의 캡처(`monitor_collection`)가 그 사본을 다시 복사해 스레드
정보에 넣는다(`observation.rs`). `INTERPRETER_DISPATCHED_NAMES`는 여덟 개가 되었다. 호스트는 Java
`Interpreter.ThreadObserver`를 옮긴 `interp::ThreadObserver`(`Engine::set_thread_observer`)로 워커가 알려질 때(`created`)와 끝날
때(`ended`: `Done`·`Error`·`Stopped`·`Aborted`), 그리고 모든 `PROGRESS`(`progress`, 메인 스레드는 0)를 받는다 — Java는 이
관찰자를 v1 façade에서만 쓰지만, 사용자 요청으로(flatcode 같은 호스트가 쓰도록) 옮겼다. Java와 달리 `ThreadInfo.parent`는
그 블록을 실행하는 스레드다(Java는 늘 0). Java `FacadeTest.progressReachesTheHostListener`의 시나리오는
`tests/interp_thread_observer.rs`가 이 API로 검사한다(끝나는 방식 전부, 부모, 중단된 실행, 세션도). 테스트: Java `ProgressTest`를 옮긴
`tests/interp_progress.rs`(import한 함수, monitor 안의 monitor, 결과 변수 없는 블록), 등록 거부 목록(`tests/interp_interpreter.rs`,
`tests/builtins_test.rs`); 스레드 정보를 통째로 찍는 `tests/multi_shell.rs`의 `projection_shape_and_one_line_tail`은
기대값에 `"progress": {}`가 더해졌다(스펙이 말하는, 객체 전체를 찍는 monitor의 경우다). 플레이그라운드의 `PROGRESS`
설명은 영문이 propertee-js `0f5649b`의 것이고 한글은 이 저장소에서 옮겼다. 파서 참조는 198의 덤프를 새로 만들고
저장된 묶음 넷을 다시 만들었다(`adversarial`만 표본으로 쓰는 fixture를 따라 바뀌었다 — Java 작업 사본으로 빌드한 jar;
0.60.0 jar는 클래스가 같고 덤프도 같다).

## spec v0.46.0 `LIST_DIR` 나열 옵션: 종류와 숨김 항목 (199, 그리고 140 갱신)

ProperTee `106b3ee`(v0.46.0)와 propertee2-java Release 0.61.0(`740ae18`)의 묶음이다. 문법은 바뀌지 않았다.
`LIST_DIR(path, [pattern], [options])`와 `LIST_DIR_NAMES(path, [pattern], [options])`가 그 항목들 가운데 무엇을 나열할지
정하는 객체를 마지막 인자로 받는다: `type`은 `"file"`·`"dir"`·`"link"` 중 하나나 쉼표로 구분한 여러 개이고 나열 결과의
`type`과 견준다(`LIST_DIR`는 링크를 따라가고, `LIST_DIR_NAMES`에서는 모든 링크가 `"link"`), `hidden`은 불리언이다.
**동작이 바뀐다:** 이름이 점으로 시작하는 항목은 `{"hidden": true}`일 때만, 패턴과 상관없이 나열된다. 그래서
`140_list_dir_pattern`은 이제 `{"hidden": true}`로 묻고, 기대 출력은 그대로다.

| fixture | 검증 내용 |
|---|---|
| `199_list_dir_options` | (85처럼 `testDir` 주입) 옵션이 없으면 숨김 항목이 빠지고 `{"hidden": true}`면 나열되며 점으로 시작하는 패턴도 마찬가지; `type` 하나와 쉼표로 구분한 여러 개(공백은 무시), 패턴과 함께, 패턴 없이 두 번째 인자로; 빈 객체는 옵션이 없는 것과 같음; 없는 종류·없는 옵션의 error Result 메시지; 객체가 아닌 옵션, 문자열이 아닌 `type`, 불리언이 아닌 `hidden`은 런타임 에러(에러 줄의 순서가 실행마다 달라지지 않도록 스레드를 하나씩 실행: `limit 1`, 2026-12-24) |

Rust 쪽(`builtin/files.rs`의 `Listing`, Java `Builtins.Listing`): 인자가 둘이고 둘째가 객체(`null`과 Result 포함)면 그것이
옵션이다. 네 번째부터는 무시한다. 순서는 경로·패턴의 타입, 옵션이 객체인지, 그리고 옵션을 넣은 순서대로 값의 타입 —
여기까지는 앞에 못 쓰는 것이 있어도 런타임 에러다 — 이고, 그다음에 첫 문제(패턴, 그다음 옵션 순서대로 없는 종류나
옵션)가 error Result가 된다. 거르는 일은 내장 함수가 provider의 목록을 받은 뒤에 한다: `PlatformProvider`는 숨김 항목까지
모두 나열하고(계약은 그대로), 그래서 `list_dir`만 구현한 provider도 옵션을 따른다. 종류 앞뒤의 공백은 Java의
`replaceAll("^ +| +$", "")`처럼 뺀다 — `$`는 글 끝의 줄바꿈 앞에도 맞으므로 `"file \n"`의 공백도 빠지고, 줄바꿈이 남아
없는 종류가 된다(`without_spaces_around`).

검사: Java `ListDirTest`의 새 테스트(두 함수에서의 링크, 목록만 주는 provider; v1 provider를 거친 것은 façade가 없어
빼고)를 `tests/builtins_listdir.rs`로 옮기고, 인자의 순서와 메시지, 못 쓰는 값들, 링크·FIFO·읽을 수 없는 디렉터리가 섞인
트리의 두 목록을 더했다 — 기대값은 같은 트리와 같은 provider로 돌린 0.61.0 jar의 출력이다. jar와의 차등 실행(macOS,
2026-12-22): 인자의 구석(종류·옵션·객체의 여러 모양, 공백과 줄바꿈, 에러의 순서) 125줄과, 파일·디렉터리·링크·숨김 항목이
든 디렉터리에서 두 함수를 무작위 경로·패턴·옵션으로 부른 36,000건(시드 24개)이 CLI로 같았다. stderr의 스레드 에러 줄은 같은
줄이 순서만 다를 때가 있는데, 같은 스크립트를 되풀이하면 jar도 Rust도 그 순서가 달라지고(목록을 읽는 동안 다른 스레드가 이어
돈다) 가장 흔한 순서는 서로 같다. 파서 참조는 0.61.0 jar로 다시 만들었다:
fixture 가운데 140의 덤프가 바뀌고 199의 덤프가 새로 생겼으며, 저장된 묶음은 fixture를 표본으로 쓰는 `adversarial`만
바뀌었다. 플레이그라운드의 설명(영·한)과 짧은 설명, 샘플 17은 이 저장소에서 썼다 — propertee-js의 플레이그라운드는
v0.45.0에 멈춰 있고 이 저장소의 것이 그 자리를 잇는다.

2026-12-24에 propertee2-java `399210f`를 따라 199의 마지막 `multi`에 `limit 1`을 넣었다(기대 출력은 그대로). 파일 함수는
인자 검사까지 다른 스레드와 나란히 돌므로 세 에러 줄의 순서가 실행마다 달랐고, 아무 문제가 없어도 테스트가 실패할 수
있었다: 이 저장소에서는 25회 묶음 36개 가운데 3개가 실패했고, 고친 뒤에는 0개다(wasm은 두 시계로 200회씩 같음). 파일·셸·호스트
함수나 `SLEEP`을 스레드에서 쓰는 다른 fixture 25개는 30회씩 되풀이해도 달라지지 않는다. 같은 날 `thread` 문의 호출이 실패하는
경우 — 모르는 함수, 너무 많은 인자, `FAIL`, 내장 함수의 에러, 문장 뒤에 바뀐 인자, 모듈 안의 문장 — 를 무작위 스크립트
240개(스레드 에러 1,123건)로 jar와 비교해 모두 같음을 보았고, 스레드의 함수가 호스트 함수인 경우까지 `tests/multi_thread_call.rs`로
고정했다(기대값은 0.61.0 jar의 출력; 호스트 함수 스크립트 여섯은 wasm 엔진에서도 같다).

## spec v0.47.0 모듈의 import (200)

ProperTee `23b9f40`(v0.47.0)과 propertee2-java Release 0.62.0(`aa74fe7`)의 묶음이다. 문법은 바뀌지 않았다. 전에는
import된 소스가 import를 가질 수 없었다(`Imported module '…' cannot contain import statements`). 이제 모듈도 자기
소스의 맨 앞에서 다른 모듈을 몇 단계든 import하고, alias는 그 import를 쓴 소스의 것이다. run에는 모듈·버전마다
인스턴스가 하나뿐이라 누가 import하든 같은 전역을 쓴다. 모두 첫 문장 전에 찾고 파싱하고 검사하며, 에러는 import를 쓴
모듈의 소스와 위치로 나온다. 돌아서 자기에게 오는 import는 거부한다:
`Circular import: report -> util.config -> report`.

| fixture | 검증 내용 |
|---|---|
| `200_nested_imports` | 모듈이 다른 모듈을 import; Entry와 모듈이 같은 모듈 인스턴스와 전역을 함께 씀(양쪽에서 쓰고 읽음); 다른 버전은 다른 모듈; 같은 alias가 소스마다 다른 모듈; 모듈 사이의 인자·반환 deep-copy; worker와 모듈 안의 중첩 `multi`가 다른 모듈을 거쳐 읽는 전역의 snapshot(Entry가 import하지 않은 모듈 포함); import된 소스들의 top-level 미실행; Entry가 모듈의 alias를 쓰면 `Unknown module alias` |

두 하네스 모두 Java와 같은 `shop/settings.tee`·`shop/invoice.tee`·`shop/text.1.tee`·`shop/text.2.tee`를 쓴다.

Rust 쪽(`interp/modules.rs`, Java `ModuleLoader`·`ModuleInstance`·`Interpreter.resolveModules`): import를 적힌 순서대로 깊이
우선으로 읽되 Java의 재귀 대신 명시적 스택을 쓴다(R-VAL-13). 모듈 자신의 검사(구문, 로드 시점 규칙, 함수 이름)가 그
모듈의 import보다 먼저다. resolver의 답은 `ModuleRequest`마다, 인스턴스는 identity(`util.file.2`)마다 하나를 두므로
resolver는 같은 요청을 run마다 한 번만 받는다 — 버전 없는 요청과, 그것이 고른 버전을 적은 요청은 둘이다. 호출은 자기가
있는 소스의 alias에서 모듈을 찾고(`call.rs`의 `resolve_call_module`), run이 모든 모듈의 전역을 갖고 있어 `multi`는 다른
모듈만 import한 모듈의 것까지 snapshot을 뜬다. 세션(REPL, `Engine::session`)에서는 나중에 import한 모듈이 이미 있는
모듈과 인스턴스를 함께 쓰고, 같은 alias로 다시 import하면 지금 내용과 빈 전역으로 새로 읽으며 그 모듈만 쓰던 모듈도
함께 새로 읽는다. 세션의 다른 모듈은 다시 읽은 모듈의 새 인스턴스를 쓰고, 옛 버전을 쓰던 것은 그 버전에 남는다. 그래서
세션의 모듈끼리는 서로를 쓰게 될 수도 있어, alias는 인스턴스를 약한 참조로 가리킨다.

검사: Java `ImportTest`의 새 테스트를 `tests/interp_import.rs`로 옮기고, 옛 버전에 남는 모듈, 서로 쓰게 되는 세션의 모듈,
import 1,500단계의 사슬을 더했다. `Engine::check`는 `tests/engine_check.rs`(모듈 안의 import 에러, 자기를 import하는 모듈),
CLI는 `tests/check.rs`(순환), `tests/dap.rs`의 `breakpoints_in_a_module_only_a_module_imports`(도는 동안 바꾼 중단점까지; jar에
대고도 통과), `tests/lsp.rs`의 `a_module_that_imports_others`, wasm은 `run_tests.rs`(resolver가 받는 요청, 모듈 안의 에러)가
본다. jar와의 차등 실행(2026-12-24; 처음 7,761개는 릴리스 직전의 작업 사본으로 빌드한, 클래스가 같은 jar로, 나머지는
0.62.0 jar로): 무작위 모듈 그래프 4,100벌 — 모듈 7–14개, 버전, 같은 모듈을 함께 쓰는 여러 길, 순환, 없는·깨진 모듈, 겹친
alias — 의 스니펫 12,291개를, 그 사이에 모듈의 내용을 바꾸고 버전을 더하고 지우며 `Engine::check`·`Engine::run`·세션으로
돌려 출력, 에러의 문구와 위치, resolver가 받은 요청의 순서까지 모두 같았다(코드 사본에 결함을 하나씩 넣은 다섯 가지 —
다시 묶지 않음, 바꾼 모듈까지 남김 등 — 는 모두 이 비교에 걸린다). 파서 참조는 200과 `shop/`의 덤프 다섯이 새로 생기고
`adversarial`만 표본으로 쓰는 fixture를 따라 바뀌었다.

## spec v0.48.0 루프는 컬렉션의 복사본을 돈다 (201-204, 그리고 66 갱신)

ProperTee `b347aea`·`aa68980`(v0.48.0)과 propertee2-java Release 0.63.0(`588c153`), 그리고 fixture 66에 줄을 더한
`348f7c7`의 묶음이다. 문법은 바뀌지 않았다. **동작이 바뀐다:** 루프는 시작할 때 뜬 깊은 복사본을 돈다. 전에는 바깥 배열이나
객체만 복사해서, 본문이 뒤 원소의 안을 고친 것(`a.2.x = 9`)은 루프 변수에 보이고 원소를 통째로 바꾼 것(`a.3 = 9`)은 보이지
않았다. 이제 둘 다 보이지 않는다. 변수는 그 자리에서 바뀌고 루프가 끝난 뒤에도 바뀐 채이며, 지금의 원소는 키로
읽는다(`a.$i`). 스펙은 문자열의 정렬 순서도 처음으로 적었다: 문자 코드 순서이고, 이 런타임은 전부터 그랬다.

Java 0.63.0은 스펙 변경 없이 하나를 더 고쳤다: 스레드의 값은 결과에 복사되어 담긴다. 전에는 같은 전역을 돌려준 두 스레드가
값 하나를 함께 가져서, `r.a.value.1 = 99` 뒤에 `r.b.value`도 바뀌었다.

| fixture | 검증 내용 |
|---|---|
| `201_thread_values` | 같은 전역을 돌려준 스레드마다 값이 따로임(`onstop`이 돌려준 멈춘 스레드의 값, genuine Result, 중첩된 블록까지); 결과 변수가 없는 블록은 앞 블록의 결과를 건드리지 않음 |
| `202_thread_turns` | 스레드의 차례가 끝나는 곳: `if`·루프·호출한 함수 안의 문장마다, 그리고 그것을 담은 문장 뒤; 반복 하나는 그 자체로 차례가 아님; `limit`에서 기다리던 스레드의 자리; 멈춤 지점과 `onstop`; monitor가 함께 멈춘 스레드들이 끝나는 순서 |
| `203_loop_over_changed_collection` | 루프 중에 원소를 대입하거나 컬렉션을 통째로 바꿔도 루프는 시작할 때의 원소를 돎(배열·객체·멤버, 함수가 바꾼 전역, 같은 배열을 도는 안쪽 루프); 내장 함수가 준 배열은 원소의 복사본을 가짐 |
| `204_loop_goes_over_a_copy` | 뒤 원소의 안을 고친 것도 루프에 보이지 않음(깊이와 상관없이, 리터럴 안의 변수, 함수가 고친 전역, 바깥 루프의 변수가 가진 배열, 스레드 안); 키로 원소를 하나씩 고치기; 배열에 더해도 루프가 길어지지 않음 |
| `66_sort` | 문자열은 문자 코드 순서(숫자 글자, 대문자, 소문자, 악센트, 한글), `SORT_BY`도 같음; 대소문자를 가리지 않는 정렬은 `LOWERCASE` 키로 |

`202`·`203`·`66`은 고치기 전의 Rust도 통과했다. `201`과 `204`가 새 동작이다.

Rust 쪽: 루프(`interp/exec.rs`의 `collection_loop`)는 컬렉션을 `Value::into_copy`로 복사하고 — 루프만 가진 값(리터럴, 함수의 결과)은 그
자체가 복사본이라 더 복사하지 않는다 — 원소를 하나씩 꺼내 루프 변수에 넣는다. 그래서 지나간 원소와 본문이 그 변수에 넣은 것은
다음 반복에서 놓인다. 아직 읽지 않은 `FILE_LINES` 배열은 전처럼 흘려 읽는다. 스레드의 값(`interp/multi.rs`)은 결과에 넣기
직전에 복사하고, `onstop`이 돌려준 값도 같다.

검사: 별칭 말뭉치 `tests/alias/`를 0.63.0 jar로 다시 돌려 기대값 23개가 바뀌었다(모두 루프이거나 `multi` 결과). 처음부터 인자
없이 기록되어 에러만 보던 `mt_args_alias`에 인자를 주어 다시 기록했고, 읽어 들인 `FILE_LINES` 배열의 스크립트 둘을 더했다.
`tests/interp_loops.rs`는 Java `LoopMemoryTest`(지나간 원소를 붙들지 않음)와 호스트의 내장 함수가 루프 중에 컬렉션을 바꾸는
경우를, `tests/value_cycles.rs`의 새 테스트는 자기 자신을 담은 값을 도는 루프와 돌려주는 스레드를 본다(R-VAL-10). jar와의
차등 실행(2026-12-26): 루프 본문이 컬렉션을 바꾸고 스레드가 전역을 돌려주는 무작위 프로그램 6,900개(스니펫 약 136,000개, 그 가운데 에러가
23,000개 넘음)를 조각마다 세션으로 돌려 출력과 에러가 모두 같았다(0.13.0 엔진은 300개 중 117개가 다르다). 이모지·한글·결합 문자를 섞은 무작위 문자열 배열
1,500개의 `SORT`·`SORT_DESC`·`SORT_BY`·`SORT_BY_DESC`도 같다. 파서 참조는 새 fixture 넷과 `66_sort`의 덤프, 그리고 fixture를
표본으로 쓰는 `adversarial`만 바뀌었다.

### Java 0.63.1: 읽은 `FILE_LINES` 배열의 복사 (138 갱신)

Java 0.63.1(`73e4c89`, 릴리스 `79d4ff3`)이 고친 것이다(스펙 변경 없음). 읽어 들인 `FILE_LINES` 배열의 복사는 배열만의
것이어서, 스크립트가 거기에 넣은 객체를 복사본들이 함께 가졌다: `lines.1 = {"n": 1}`, `other = lines`, `other.1.n = 2` 뒤에
`lines.1.n`이 2였다. 함수가 고친 인자, 루프 변수, 호스트 함수가 받은 값, 실행 결과도 같았고, `y.1.all = x` 뒤에는 배열이
자기 자신을 담을 수 있었다. 이제 다른 배열처럼 안까지 복사한다(`LazyLines.copy`, `Values.materialize`). 아직 읽지 않은 배열은
전처럼 읽는 방법만 나눠 가진다.

Rust 쪽: `value/mod.rs`에서 읽은 `FILE_LINES` 배열만 따로 다루던 길을 없앴다. 세 복사(`deep_copy`, `into_copy`,
`materialize`)가 모두 보통 배열과 같은 순회를 탄다. `materialize`는 읽지 않은 배열을 만나면 풀을 놓고 읽은 다음 그 자리에서
순회를 잇는다.

검사: `138_file_lines`(Java에서 복사)와 그 파서 참조, Java `FileLinesTest`의 새 테스트를 옮긴
`tests/interp_file_lines.rs`의 `what_is_put_into_it_is_copied_with_it`, 복사하는 길마다 보는 `value/mod.rs`의 단위 테스트.
별칭 말뭉치는 이 수정이 든 jar로 다시 돌려 셋이 바뀌었고(`fl_loop_loaded_objects_prop`, 그리고 이름에서 `shallow`를 뺀
`fl_loaded_copy_prop`·`fl_loaded_param_prop`) 셋을 더했다(`fl_loaded_copied_everywhere_prop`, `fl_loaded_holds_unread_prop`,
`fl_loaded_into_itself_prop`). 스크립트가 자기 자신을 담은 값을 만들 수 없게 되어 `tests/value_cycles.rs`는 호스트의 내장 함수가
그런 값을 만든다(R-VAL-10). jar와의 차등 실행(2026-12-28): 무작위 프로그램 11,100개(스니펫 약 203,000개)의 출력과 에러가 모두
같다. 그 가운데 5,400개는 그런 배열을 대입·멤버·인자·반환·스레드·스냅샷·내장 함수·호스트 함수·세션 결과로 복사하고 호스트가
받은 값을 고치는 프로그램이다. 고치기 전의 Rust는 그 가운데 900개를 돌려 305개가 달랐다.

## 카테고리별 목록 (v1 유래 84 fixtures)

### 코어 언어 (순서 안정)
`01_variables_types` `02_arithmetic` `03_comparisons_logic` `04_if_else`
`05_condition_loop` `06_value_loop` `07_keyvalue_loop` `08_break_continue`
`09_functions` `10_recursion` `11_arrays` `12_objects` `13_strings`
`14_scope` `15_nested_loops` `33_complex_expressions` `35_object_computed_keys`
`36_function_with_loops` `39_escape_strings` `42_global_prefix` `44_global_prefix_thread`

### 스레드 / multi / monitor (대부분 결과를 블록 뒤에서 PRINT → 순서 안정)
`16_thread_basic` `17_thread_results` `18_thread_global_snapshot` `19_thread_sleep`
`20_thread_monitor`(⚠️틱) `21_thread_no_result` `22_thread_calling_thread`
`30_thread_local_scope` `37_thread_with_loops` `38_many_threads` `40_multi_after_multi`
`46_thread_error_result` `47_spawn_outside_multi` `49_multi_result_collection`
`50_multi_dynamic_spawn` `51_multi_auto_keys` `55_thread_status_field`
`56_monitor_reads_result`(⚠️틱) `57_dynamic_thread_keys` `61_duplicate_auto_key`
`69_thread_isolation`

### 에러 (메시지까지 일치 필요)
`23_error_type_mismatch` `24_error_undefined_var` `25_error_undefined_func`
`26_error_div_zero` `27_error_null_access` `28_error_not_boolean`
`29_error_loop_limit` `32_error_monitor_assign` `43_global_prefix_error`
`45_global_prefix_thread_error` `52_multi_duplicate_key_error`
`58_dynamic_key_digit_error` `59_dynamic_key_type_error` `60_dynamic_key_duplicate`
`63_range_step_zero` `67_sort_errors`

### 빌트인 / 기능 (pure 의미)
`34_builtin_properties` `48_has_key` `53_len_on_maps` `54_map_positional_access`
`62_range_array` `64_time_functions` `65_keys` `66_sort` `68_cow_semantics`
`70_debug_statement` `75_range_step_eval_once` `76_range_tiny_float_bound`
`77_range_int_overflow` `81_string_matching` `82_map_extensions` `83_type_env`
`84_json` `85_file_io` `86_props_object`

### 호스트 게이트 / 외부
`41_result_pattern` `71_async_external` `72_shell`
`73_keyword_ignore` `74_function_ignore`
`78_task_basic` `80_task_unique_ids`

v0.13.0 이후 배치(107–131: 정수 범위·숫자 표시·`multi ... limit`·monitor 스냅샷·`FIND`·파일 JSON·
`_ARGS` 등)는 목록만 Java `Fixtures.java`와 같고 위 표에 따로 적지 않았다 — `conformance.rs`의
`FIXTURES`가 전체 목록이다.

## fixture가 아닌 회귀 테스트

Java 문서가 "v1에서 가져오지 않는 테스트"로 따로 둔 스케줄링 검증(`SleepNestingTest`,
`CooperativeNestingTest` — `x = f()`·`a + f()`·`return f()`·중첩 `multi` setup 안의 SLEEP 오버랩 ~1x,
async 직전 선행 부작용 1회)은 Rust에서도 fixture가 아니라 테스트로 둔다: Java `docs/spike-findings.md`의
1–5번 검사를 실행기 수준에서 다시 하는 `tests/coop_spike.rs`, Java `CoopRuntimeTest`의
`tests/coop_runtime.rs`, 같은 성질을 인터프리터 수준에서 보는 `tests/multi_coop.rs`, fixture의 스케줄링
모양을 재현하는 `tests/coop_fixture_shapes.rs`. Java 단위 테스트를 옮긴 파일은 대개 첫 줄에 원본
클래스 이름을 적어 두었다(`BuiltinsTest` → `tests/builtins_test.rs`, `TeeFormatTest` →
`tests/value_format.rs`, `ReplTest` → `crates/propertee-cli/tests/repl.rs` 등).

jar의 출력을 기대값으로 저장해 둔 말뭉치 테스트(스크립트마다 jar를 3번 돌려 같은 출력만 담았다; 0.2.0에서
모두 0.47.0 jar로 다시 만들었고, 0.3.0에서 `tests/alias/`·`tests/strings/`·`tests/numbers/`의 스크립트 126개를
0.50.0 jar로 다시 돌려 저장된 출력과 byte 단위로 같음을 확인했다(2026-11-29). 0.63.0에서 루프와 `multi` 결과가
복사로 바뀌어 `tests/alias/`의 24개를 그 jar로 다시 기록했다(2026-12-26)):

- `tests/alias_parity.rs`와 `tests/alias/`(스크립트 114개와 import 모듈 3개): 값의 별칭 — 읽기는 살아 있는
  컨테이너를 넘기고, 저장은 복사하고(`Values.deepCopy`), 루프는 컬렉션의 복사본을 돈다(스펙 v0.48.0). 별칭
  형태마다 테스트 하나, 모두 34개. 0.1.0 개발 중에는 이것을 포함한 별칭 스크립트 242개를 네이티브와 wasm
  빌드로 jar와 비교해 모두 같았다.
- `tests/strings_parity.rs`와 `tests/strings/`: 문자열 길이·위치(`LEN`, `s.$i`, `SUBSTRING`, 연결)와 대소문자
  변환을 문자열 값의 모든 표현(ASCII, 짧은·긴 비 ASCII 텍스트와 그 단위 색인, 쌍의 반쪽을 담은 문자열)에서. BMP
  밖 문자와 쌍의 반쪽은 0.2.0부터 jar로 만든 말뭉치 `str_pairs`가 고정한다(반쪽을 자르고 다른 순서로 다시
  잇기, 같음과 정렬, 키).
- `tests/builtins_math.rs`·`tests/builtins_format.rs`와 `tests/numbers/`(스크립트 12개): 자릿수 반올림,
  `RANDOM`·`SUBSTRING`·`SLICE`의 경계, `SUM`·`MAX`·`MIN`, 결과의 종류(정수인지 소수인지), `FORMAT`·`PRINTF`·
  `TEXT`의 모양, `ALIGN_*`의 칸 수. `tools/diff-run.sh crates/propertee-core/tests/numbers`로 jar와 다시 비교할
  수 있다.
- `tests/host_glob.rs`와 `tests/glob/answers.rs`: `LIST_DIR` 패턴의 문법·매치·에러 문구를 JDK 25에게 직접
  물어 얻은 답(정준 등가가 없는 Linux의 매처와 있는 macOS의 매처 모두).
- `tests/parser_reference/`: 파서의 트리·위치·첫 구문 에러와 로드 시점 판정(`tools/ast/README.md`).

W4b와 W4b-2b에서 더한 그 밖의 회귀 테스트:

| 파일 | 검증 내용 |
|---|---|
| `tests/value_cycles.rs` | 자기 자신을 담은 값(R-VAL-10): 모든 순회가 런타임 에러(빌트인과 값 API에서는 위치 없이, 스크립트에서는 그 호출이나 문장의 위치와 함께), `Debug`는 표시를 붙여 한 번만, 전역이 그 값을 담고 있는 동안의 `multi`는 실패; `SORT_BY`는 키를 보기 전에 배열의 복사에서 거절하고, `CONTAINS`·`JOIN`은 컨테이너 원소를 배열의 잠금 밖에서 훑는다 |
| `tests/coop_head_start.rs` | 워커의 빠른 blocking 빌트인(`ENV`, `FILE_EXISTS`)이 jar와 같은 곳에서 재개되고, 느린 작업은 형제를 먼저 돌린다(R-CONC-7; 빠른 경우는 통계적이라 몇 번의 빗나감을 허용하고, 기준에 못 미친 20회 묶음은 두 번까지 다시 돈다) |
| `tests/task_kill_scope.rs` | `SimpleTaskRunner::kill_task`가 jar의 `killTask`(spec v0.39.0부터 `destroyTree`)처럼 작업의 `/bin/sh`와 그 셸이 띄운 프로세스를 죽인다(R-CONC-2) |
| `tests/interp_drop_shell.rs` | `Step::Done` 전의 `finish`, drop한 `Execution`·`SessionEval`이 중단으로 끝나고 SHELL 작업을 kill하며, 세션 latch는 건드리지 않는다(R-API-4) |
| `tests/interp_block_on_stack.rs` | `Execution::block_on`이 엔진 전용 스레드에서 돌아, 2 MiB 스레드에서 불러도 깊은 재귀(호스트가 올린 깊이 상한, 단계마다 블록 40겹)가 위치가 붙은 깊이 에러로 끝난다 |
| `tests/interp_debug_reentry.rs` | 정지 중에 `Session::set_debug_handler`를 핸들러 안이나 다른 스레드에서 불러도 jar처럼 동작한다(이전에는 멈춰 버렸다) |
| `tests/interp_session_parse.rs` | `Session::parse` + `Session::eval_parsed`가 `Session::eval`과 같은 파싱을 쓴다(REPL이 입력마다 한 번만 파싱) |
| `src/parser/memo_tests.rs` | 프로세스 전체 풀에서 데운 예측 메모가 차가운 메모와 같은 트리·에러·결정을 낸다(R-IMPL-1) |
| `crates/propertee-cli/tests/fd_limit.rs` | CLI가 HotSpot처럼 `RLIMIT_NOFILE` soft 한도를 올린다(R-CLI-8) |
| `crates/propertee-cli/tests/os_errors.rs` | OS 에러 문구가 jar와 같다: 모듈 루트와 `FILE_LINES`의 `<path>: <strerror>`(ELOOP 접미사 포함), 0.2.0부터 Result를 돌려주는 파일 빌트인의 `<strerror>: <path>`(Java `FileErrors.message`) |
| `tests/value_encoding.rs` | Java `TextEncodingTest`(0.57.0, 이름은 0.59.0 — 스펙 v0.44.0): 이름(스펙의 열한 개를 ASCII 대소문자 무관으로, `CP949`·`MS949`는 Windows 코드 페이지, 다른 인코딩과 여섯의 JDK 별칭·공백 붙은 이름은 받지 않음, 유니코드 대소문자로만 글자가 되는 `ſ`·`ı`는 글자가 아님), 줄을 밝히는 디코딩 에러, 글자를 밝히는 인코딩 에러(짝 없는 반쪽도), ISO-8859-1의 왕복, `READ_LINES`의 창(1–7바이트씩 주는 원천, 창 밖의 줄은 보지 않음, BOM은 남김) |
| `tests/builtins_encoding.rs` | Java `FileEncodingTest`(0.57.0)의 CLI provider 쪽: 디스크의 바이트, 실패한 쓰기는 아무것도 쓰지 않음, `FILE_LINES`의 런타임 에러, 없는 파일·디렉터리, UTF-8의 엄격한 읽기, 문자열이 아닌 인코딩, 다른 인코딩은 provider의 `read_at`·`write_bytes`로만 가고 UTF-8은 텍스트 메서드로 감; trait의 기본 `write_bytes` |
| `src/value/encoding.rs`의 `every_short_input_and_every_character_as_the_jdk` | 다섯 인코딩의 1·2바이트 입력 전부(디코딩)와 BMP 글자 전부(인코딩)가 JDK와 같다 — `tools/encodings/GenTables.java`가 JDK에서 계산한 체크섬과 비교 |
| `crates/propertee-cli/tests/read_limits.rs` | 크기를 모르는 원천(`/dev/zero`)의 `READ_FILE`·`READ_JSON_FILE`과 CLI의 스크립트 읽기가 Java의 배열 한계에서 `Required array size too large`로 멈춘다 — 메모리 감시 아래 실제 한계로(R-HOST-4; `READ_LINES`·HTTP 본문·콘솔·DAP 헤더는 작은 한계를 쓰는 단위 테스트) |
| `tests/coop_clock.rs`의 `jvm_reference_systemv_ids` | JDK의 `SystemV/*` id 13개가 JDK의 오프셋과 전환 시각을 따른다(R-TIME-1) |
| `src/value/mod.rs`의 풀 테스트 | 해제한 컨테이너의 셀을 붙잡아 두는 스레드별 풀(R-VAL-11): 다시 쓴 셀은 이전 내용을 하나도 넘기지 않고, 아직 누가 쥔 컨테이너는 붙잡지 않으며, 종류별 16,384개를 넘지 않고, 같은 작업을 되풀이하면 같은 상태로 돌아오고, blocking 보조 스레드에는 풀이 없다 |
| `crates/propertee-wasm/src/run_tests.rs`의 `a_pause_reads_no_file_lines_array` | wasm 디버거의 멈춤이 아직 읽지 않은 `FILE_LINES` 배열을 읽지 않는다(R-WASM-5) |
| `web/test/glue-run.mjs`의 `the default host.http decodes a body as the jar does` | 글루의 기본 `fetchHttp`가 응답 본문을 jar처럼 디코딩한다: 맨 앞의 U+FEFF를 남기고, 잘못된 UTF-8은 `jstring.rs`의 JDK 25 벡터 그대로(R-WASM-2) |
| `web/test/glue-run.mjs`의 `asks for no content coding` | 글루의 기본 `fetchHttp`가 스크립트가 `Accept-Encoding`을 정하지 않으면 `Accept-Encoding: identity`를 보낸다(R-WASM-2) |
| `web/test/glue-run.mjs`의 `restarts its timeout when the head arrives and at every body chunk` | 글루의 기본 `fetchHttp`가 타임아웃을 교환 전체에 한 번 재지 않고 응답 머리가 오면, 그리고 본문 조각마다 다시 시작한다: 첫 기다림은 응답 머리까지(연결·업로드·리다이렉트 포함), 그 뒤로는 첫 본문 조각까지와 조각 사이를 하나씩 잰다(R-WASM-2) |

`tests/multi_coop.rs`의 `an_abort_between_polls_lets_each_worker_run_at_most_one_statement`는 두 poll 사이의
중단 뒤 워커마다 문장을 많아야 하나 더 실행한다는 Java 규칙을 고정한다(R-WASM-8). 이 테스트 파일들은
Java에 대응하는 단위 테스트가 없다.

0.2.0에서 더한, Java에 대응하는 테스트가 없는 회귀 테스트:

| 파일 | 검증 내용 |
|---|---|
| `tests/interp_stack.rs`의 스택 가드 테스트 | 호스트가 올린 깊이 상한이나 작은 스택에서 넘쳤을 재귀가 닿은 깊이를 이름 삼은 깊이 에러로 끝나고, poll 방식 진입점은 스택 예산으로 같은 보호를 받으며, 가장 깊은 호출에서도 디버거가 평가할 자리가 남는다(R-VAL-2) |
| `crates/propertee-cli/tests/rust_specific.rs`의 `heavy_recursion_ends_with_the_depth_error` | 블록 120겹 안의 재귀가 jar라면 스택이 넘칠 곳에서 64단계의 깊이 에러로, 4 MiB 스택에서는 더 얕은 깊이 에러로 끝난다 — 스크립트 모드, REPL과 그 디버거, DAP에서(R-VAL-2) |
| `tests/builtins_regex.rs`의 `documented_gaps`, `characters_outside_the_bmp`, `half_a_character`, `last_match_anchor` | 정규식의 남은 차이를 jar의 값을 곁에 두고 고정한다 — UTF-16 단위로 센 `position`, 쌍의 반쪽 사이를 찾는 Java의 검색, crate가 U+FFFF로 보는 반쪽, 반쪽이 든 패턴까지(R-BI-1) |
| `tests/strings_parity.rs`의 `halves_as_object_keys_are_their_question_marks`, `a_half_in_an_error_message_is_its_question_mark` | 쌍의 반쪽이 객체 키와 에러 메시지에서 `?`가 되는 차이를 jar의 출력을 곁에 두고 고정한다(R-VAL-5) |
| `tests/strings_parity.rs`의 `a_string_longer_than_java_s_longest_is_an_error` | 결과가 2,147,483,647단위를 넘을 `REPLACE`(긴 대체 문자열, 빈 대상)와 `JOIN`이 그 호출 위치의 `String is too long: …` 런타임 에러이고, 워커에서는 `[THREAD ERROR]`와 `error false`로 run이 계속된다 — 64K 단위 문자열로, 기가바이트를 할당하지 않고(R-VAL-12) |
| `tests/builtins_files.rs`의 `a_path_holding_half_a_character_is_an_error` | 반쪽이 든 경로가 jar처럼 죽지 않고 Java `InvalidPathException`의 문구로 된 에러이며(`FILE_EXISTS`는 false, `FILE_LINES`는 런타임 에러) 아무것도 쓰지 않는다(R-HOST-4) |
| `tests/host_glob.rs` | glob의 문법·매치·에러 문구를 JDK 25의 답으로 고정한다 — 정준 등가 없는 Linux의 매처와 있는 macOS의 매처 모두, 깊이 중첩된 클래스와 그룹까지(R-HOST-9–13) |
| `tests/builtins_listdir.rs`의 provider·플랫폼 테스트 | Java `ListDirTest`를 넘는 것: `list_dir`만 구현한 provider에서 기본 `list_dir_matching`이 이름마다 Java의 `Path.of`대로 맞추고 provider의 순서를 지키며 `*`도 매처를 거치는 것, 세 빌트인이 provider의 어느 메서드를 부르는지, 이유를 앞에 붙이는 provider 에러, 이름에 NUL이 든 항목(R-HOST-4), 두 목록의 UTF-16 정렬, 모든 종류의 항목, 플랫폼 JDK의 매처(macOS의 정준 등가), 그리고 나열 옵션(스펙 v0.46.0)의 종류·숨김 항목·못 쓰는 값·에러의 순서 — 기대값은 같은 provider·디렉터리로 돌린 jar의 출력 |

0.3.0에서 더한, Java에 대응하는 테스트가 없는 회귀 테스트(CLI·REPL 시나리오의 기대값은 0.50.0 jar로 확인했고, 나머지는
같은 규칙을 프로세스 안에서 검사한다):

| 파일 | 검증 내용 |
|---|---|
| `tests/builtins_test.rs`의 `has_key_and_get_follow_keys` 뒷부분 | Java 테스트를 넘는 자리 표기: 빈 키 `""`, 음수 키, 10^21과 `-0.0` 같은 소수 키의 표시 형태, 객체에서 `2.0` 키, 배열 안의 배열 |
| `tests/task_live.rs`의 `both_streams_and_silent_commands`, `pieces_then_lines_keep_every_byte_in_order` | stdout과 stderr를 합치지 않은 명령의 두 스트림이 각각 줄 단위로 나감, 아무것도 찍지 않는 명령은 줄바꿈도 내지 않음, UTF-8이 아닌 바이트는 그대로; 64 KiB를 넘는 줄의 조각 뒤에 오는 줄들까지 모든 바이트가 순서대로 한 번씩 |
| `crates/propertee-cli/tests/cli.rs`의 `show_shell_edge_cases` | `--show-shell`에서 실패하는 명령, `SHELL_CTX` 문맥으로 돈 명령, 마지막 줄에 줄바꿈이 없는 출력, 아무것도 찍지 않는 명령 |
| `crates/propertee-cli/tests/repl.rs`의 `list_at_the_debug_prompt_edge_cases`, `list_at_the_debug_prompt_in_an_i_script` | 실행 중에 바뀐 파일(읽었을 때의 소스를 보여 줌), CRLF 파일, 짧은 파일의 처음, `:list  all `·`:l\tall`·`:lall`·`:listall`(뒤의 셋은 명령이 아님), 모듈 함수 안으로 들어간 step, 워커의 멈춤, 디버거에서 입력한 함수; `-i` 스크립트의 브레이크포인트 표시와 그 뒤의 `:debug` |
| `crates/propertee-cli/tests/repl.rs`의 `list_at_the_debug_prompt_numbers_as_wide_as_the_source_s_last_line` | 120줄 소스: 처음, 브레이크포인트 98·101 근처, 끝의 창 모두 번호가 세 자리 폭(소스 마지막 줄 번호의 폭, Java `printLines`) |
| `crates/propertee-cli/tests/repl_loop.rs`의 `list_at_the_debug_prompt_over_a_fake_frame` | 가짜 프레임의 소스로 `:list`의 창·표시·`all`, 다른 소스(모듈)에서는 표시 없음, 빈 소스, 사용법 에러 — 프로세스 안에서, 위 시나리오와 같은 규칙 |

0.6.0에서 더한 `--check`의 테스트(Java 0.54.0이 `EngineCheckTest`·`CheckTest`로 옮겨 갔다; Java가
`ConformanceTest`에 더한 `checkAgreesWithTheRunOnEveryFixture`는 `tests/conformance.rs`의
`check_agrees_with_the_run_on_every_fixture`다):

| 파일 | 검증 내용 |
|---|---|
| `tests/engine_check.rs` | `Engine::check`가 fixture 전부에서 `Engine::start`와 같은 판정(둘 다 통과, 또는 같은 에러로 거부)을 내고, 아무것도 실행하지 않으며(호스트 함수·스레드·루프), 실행해야만 드러나는 에러는 보지 않고, import의 에러(없는 모듈, 중복 별칭, 버전 표기, 모듈의 구문 에러·모듈 안의 import 에러·순환·로드 시점 규칙·대문자 함수 이름·막힌 함수, resolver 없음)와 호스트 제한(죽은 가지 안의 것도)을 실행과 같은 문구로 낸다 |
| `crates/propertee-cli/tests/check.rs` | `propertee2 --check`: 실행될 스크립트는 실행하지 않는다(`PRINT`·`SHELL`·파일 쓰기·스레드 없음, 스크립트 뒤의 인자·`-p`·`--show-shell`은 무관); 거부될 스크립트마다 stderr가 같은 스크립트를 실행했을 때 찍힌 것과 byte 단위로 같고 종료 코드 1, stdout은 비어 있다; 읽을 수 없는 스크립트와 모듈 루트, 기본 모듈 루트와 `--module-root`, 순환 import, 실행해야만 드러나는 에러, 사용법 에러 |

Java 0.55.0(`85cf487`)의 `--show-result` 테스트(Java `CliTest`의 `showResult…` 넷을 옮기고 경계를
더했다; 모두 jar에 대고도 돈다):

| 파일 | 검증 내용 |
|---|---|
| `crates/propertee-cli/tests/cli.rs`의 `show_result_*` | 출력 뒤에 `--result-only`와 같은 결과 줄(최상위 `return`, `result` 전역, `{}`, 문자열); stderr 진단은 그대로; 런타임 에러로 끝난 실행은 옵션이 없을 때와 byte 단위로 같음; `onerror` 핸들러가 돌려준 값을 덧붙임; `--show-shell`과 함께, 스크립트 뒤에서는 `_ARGS`; 사용법 에러(스크립트 없음, `-i`·`--result-only`·`--check`와 함께)와 `-h`; JSON으로 쓸 수 없는 결과는 출력 뒤 stderr에 거절, 읽을 수 없는 결과(`FILE_LINES` 파일이 지워짐)는 런타임 에러로 stdout에, 구문 에러·없는 모듈·없는 스크립트 |
| `crates/propertee-cli/tests/rust_specific.rs`의 `show_result_refuses_a_handler_value_json_cannot_hold` | R-CLI-9를 `--show-result`에서: 핸들러 값의 Infinity를 stderr에 거절(jar는 `NotJsonException`으로 죽음) |

Java 0.58.0(`8c31a6f`)의 디버거 쪽 CLI 테스트(Java `ReplTest`·`DapTest`·`CliTest`·`EngineSessionTest`의 새
경우를 옮기고 경계를 더했다; `interp_engine_session.rs`·`rust_specific.rs`·`repl_loop.rs`·`dap_fake.rs`·
`src/dap.rs`의 단위 테스트 말고는 모두 jar에 대고도 돈다 — 0.58.0부터 `tests/dap.rs`와 `tests/dap_vscode.rs`도 jar에
대고 돌린다). 값을 `PRINT`의 표시형으로 기대하던 REPL·디버거·DAP 테스트의 기대값은 0.58.0 jar의 출력으로 바꿨다:

| 파일 | 검증 내용 |
|---|---|
| `tests/interp_engine_session.rs`의 `result_is_the_last_snippets_as_a_host_reports_a_run` | Java `resultIsTheLastSnippetsAsAHostReportsARun`: `Session::result`는 마지막 스니펫의 최상위 `return`, 없으면 `result` 전역, 없으면 `{}`이고 에코 값이 아니다; `return`은 그 스니펫의 것(다음 스니펫·실패한 스니펫에는 없다); 구문 에러로 거부된 스니펫은 앞 스니펫의 결과를 남긴다(Java의 `eval`은 `runSnippet` 전에 파싱한다) |
| `crates/propertee-cli/tests/repl.rs`의 `values_are_echoed_as_json`, `the_debugger_shows_values_as_json_too`, `a_value_json_cannot_hold_is_shown_as_print_shows_it` | Java `valuesAreEchoedAsJson`·`theDebuggerShowsValuesAsJsonToo`: 에코·`:globals`·`:vars`·`debug>`의 에코·`f returned`가 JSON(이스케이프한 문자열, 한글·이모지 그대로), `PRINT`는 그대로; Infinity가 든 값은 표시형(Java `Main.show`) |
| `crates/propertee-cli/tests/repl.rs`의 `show_result_*` | Java `showResultFollowsEachScriptTheSessionRuns`: `-i`·`:run`·`:debug`·`:load` 뒤 `:run`의 결과 줄이 에코 대신 나옴(`{}`도), 핸들러가 돌려준 값, 핸들러 없는 실패는 아무것도 덧붙이지 않음, 입력한 식은 그대로 에코; 다음 스크립트에는 앞 스크립트의 `return`이 없음; JSON으로 쓸 수 없는 결과는 stderr에 거절하고 세션은 계속, 읽을 수 없는 결과는 런타임 에러 |
| `crates/propertee-cli/tests/cli.rs`의 `show_result_goes_with_interactive`, `show_result_usage`, `dap_is_an_option_like_the_others` | Java `showResultGoesWithInteractive`와 새 사용법 줄; `--show-result`는 `--result-only`·`--check`와만 함께 쓸 수 없음(새 문구); `--dap`은 다른 옵션처럼 파싱(앞뒤의 모르는 옵션·잘못된 `-p`는 사용법 에러, `-h`는 도움말, 다른 모드의 검사보다 먼저) |
| `crates/propertee-cli/tests/dap.rs`의 `values_are_shown_as_json`, `show_shell_*`, `show_result_*` | Java `valuesAreShownAsJson`·`showShellSendsCommandOutputAsStderrEvents`·`showResultFollowsTheOutput`: 변수·`evaluate`·`(return) f`가 JSON(Infinity는 표시형); `--show-shell --dap`은 명령 출력을 `stderr` output 이벤트로(`noDebug`와 디버거 모두, 옵션 없이는 없음); 64 KiB가 넘는 줄이 문자 가운데서 잘려도 문자를 온전히 보냄; `--show-result --dap`은 출력 뒤에 결과 줄, 핸들러 값, 실패 뒤에는 없음, Infinity는 `stderr`에 종료 코드 1, 읽을 수 없는 결과는 런타임 에러 |
| `crates/propertee-cli/src/dap.rs`의 단위 테스트 | Java `ShellOutput.flush`가 마지막 세 바이트 안에서 리드 바이트를 찾는 규칙(모자란 문자만 기다림, 잘못된 바이트는 그대로 보냄)과 flush 하나가 이벤트 하나 |
| `crates/propertee-cli/tests/rust_specific.rs`의 `show_result_refuses_a_handler_value_json_cannot_hold_in_a_session` | R-CLI-9를 REPL과 `--dap`에서: 핸들러 값의 Infinity를 stderr(DAP는 `stderr` 이벤트)에 거절하고 세션은 계속(jar의 REPL은 죽고, DAP 스크립트 스레드는 `exited` 전에 죽음) |

0.11.0에서 더한 `--lsp`(R-CLI-11)의 테스트와, 0.11.1에서 더한 hover·정의로 이동·포맷팅의 테스트(Rust에만 있다 —
`tests/lsp.rs`는 jar에 대고는 건너뛴다):

| 파일 | 검증 내용 |
|---|---|
| `crates/propertee-cli/tests/lsp.rs` | 실제 바이너리의 stdio로: 초기화 전의 요청(-32002), `initialize` 응답(capabilities·legend·serverInfo) 전체, 두 번째 `initialize`·모르는 메서드·`shutdown` 뒤의 요청, 열리지 않은 문서에 대한 요청(`null`), 종료 코드(`shutdown` 뒤 `exit` 0, 없이 `exit`·입력 끝 1); 문서가 바뀔 때마다의 진단(구문 에러, 로드 시점 거부, 없는 대문자 함수의 경고와 제안, UTF-16 위치, 닫히지 않은 문자열, 닫을 때 비움), 부분 변경; import(문서 디렉터리, `--module-root`, `initializationOptions.moduleRoot`, 없는 모듈, 모듈의 구문 에러가 그 `import`에, 모듈이 import한 모듈의 에러는 그리로 이어지는 `import`에, 모듈인 문서의 import는 위의 디렉터리에서); 시맨틱 토큰 전체; 자동완성(내장 함수의 설명, 키워드, 문서의 함수·전역, 함수 안의 파라미터, 주석 안), 함수 파라미터 안내(문자열·위치 레이블, 한국어); hover(내장 함수의 짧은 설명 — 파라미터·반환·실패·예 — 과 범위, 함수의 파라미터와 위의 주석, 전역 변수의 바인딩 줄, 모듈 함수, import의 모듈 파일, 키워드는 `null`, 평문과 Markdown), 정의로 이동(함수, 변수, 별칭, 모듈 함수는 모듈 파일에서, import의 이름은 모듈 파일, 내장 함수는 `null`, 편집기에 열려 고쳐진 모듈은 그 글에서, `Location`과 `LocationLink`); 포맷팅(공백만 고치는 편집, 이미 된 문서는 `[]`, 탭·`tabSize`·`insertFinalNewline`, 렉서가 멈추는 문서는 `null`); locale이 없는 클라이언트는 환경(`LC_ALL`, `LC_MESSAGES`, `LANG`)의 언어; 사용법 에러 |
| `crates/propertee-cli/src/lsp/*.rs`의 단위 테스트 | 위치 변환(UTF-16, `\r\n`·`\r`, 런타임의 줄·열, 줄바꿈 수, 경로와 `file://` URI), 문서 구조(함수·본문·import, 깨진 머리, 닫히지 않은 본문, 식별자의 역할, 범위별 이름, 소수), 토큰 분류와 상대 인코딩, 자동완성이 원하는 것, 시그니처(열린 호출, 중첩, 모양 고르기), 진단; 포맷팅(flatcode 테스트의 배치 여섯 가지, 블록·괄호·공백, 탭, `;`, 렉서가 멈추는 곳, 최소 편집, `\r\n`을 가르지 않는 편집); 정의와 hover(flatcode 테스트의 경우들, 런타임의 스코프 — `multi` 설정은 함수의 지역 변수를 보고 monitor는 못 봄, 호출한 쪽의 이름은 정의 없음, 사용 뒤의 바인딩, `::`, 루프·`otherwise`의 이름 —, 정의·hover가 없는 곳, 문서 주석, Markdown 이스케이프, 내장 함수 hover의 꼴 — 파라미터의 열, 반환·실패·예, 한국어, Markdown) |
| `crates/propertee-cli/src/args.rs`의 `lsp_takes_a_module_root_only` | `--lsp`는 `--module-root`만 받고, 다른 옵션·스크립트와는 사용법 에러, `-h`·`-v`는 여전히 바로 동작 |
| `crates/propertee-core/src/parser/lexer.rs`의 `pieces_*` | `parser::pieces`가 렉서가 건너뛰는 것까지 빈틈없이 자르고, 읽지 못하는 글 뒤에도 이어 가며, fixture 전부에서 렉서와 같은 토큰 |
| `crates/propertee-core/src/builtin/docs.rs`의 단위 테스트, `web/test/playground-page.mjs` | 호스트 없이 부를 수 있는 이름마다 설명이 하나씩; 시그니처의 모양과 파라미터; 짧은 설명(hover)이 두 언어 모두 시그니처의 파라미터를 다 적고, `CALL → VALUE`인 예는 엔진으로 돌려 그 값; 코어의 설명이 플레이그라운드 페이지(패널과 `FN_BRIEF`)에서 만든 그대로 |

---

## Rust 차이

Java 런타임(propertee2-java 0.50.0)과 **의도적으로** 다르게 동작하는 지점이다. 값(어떤 컨테이너를 공유하고
어디서 복사하는지까지)·에러 메시지·위치·출력 포맷·평가 순서는 이 목록 밖에서는 jar와 byte 단위로 같다(차등
테스트로 확인). 항목마다 무엇이 다른지, Java는 어떻게 하는지, Rust는 어떻게 하는지, 언제 드러나는지를 적었다.
"jar로 확인"은 jar와 `propertee2`를 같은 스크립트로 돌려 본 결과다. 기준 jar는 macOS arm64에서 돌렸다. 0.2.0(jar
0.47.0)에서 다시 확인한 것은 모두 2026-11-17에 OpenJDK 25.0.4.1(Homebrew)에서 했고, 항목에 그렇게 적었다. 날짜가
그보다 앞선 확인은 0.1.0 때 jar 0.35.0으로 한 것이다: 2026-10-20 22:20 전의 것은 그때의 기준 JDK인 OpenJDK
25.0.3(Homebrew)에서, 그 뒤의 것(W4b-2b 재검증)은 그 자리에 설치된 25.0.4.1에서 했다. 25.0.4.1은 JVM 자신의 문구
몇 개가 25.0.3과 다르다: 거부된 연결의 메시지에 ` (connect failed)`를 붙이고(R-HOST-1), `User-Agent`에 자기
버전을 쓰고(R-HOST-2), tz 데이터 2026b를 가진다(R-TIME-1). 0.3.0(jar 0.50.0)은 `HAS_KEY`·`GET`, `--show-shell`,
`debug>`의 `:list`만 바꾸었으므로, 그것에 닿거나 0.3.0 검증에서 새로 드러난 항목만 2026-11-29에 같은 JDK의
0.50.0 jar로 다시 확인했고 그 날짜를 적었다(R-VAL-5, R-CONC-3, R-HOST-7, R-DBG-1, R-CLI-1, R-CLI-2). 가장 중요한
항목은 `crates/propertee-core/src/interp/mod.rs`의 crate 문서에 영어로 요약되어 있고, 두 목록은 서로 맞아야
한다.

유지 규칙: 항목 하나에 bullet 하나, id(`R-영역-번호`)는 바꾸지 않는다. 항목이 없어지면 id를 지우지 말고
그 이유를 한 줄로 남기며("없어짐 (0.2.0): …"; W4b 때 없어진 것은 "폐지"라고 적었다), 새 항목은 그 영역의
다음 번호를 쓴다. 아직 고치는 중인 결함은 여기 적지 않는다(결함이지 의도된 차이가 아니다).

### 공통

- **R-GEN-1 JVM이 죽거나 멈추는 곳.** jar가 잡히지 않은 JVM 예외(`StackOverflowError`, `OutOfMemoryError`,
  `InvalidPathException`, `NullPointerException`, `DateTimeException`, `IllegalArgumentException`,
  `NumberFormatException`, `StringIndexOutOfBoundsException`, `TeeFormat$NotJsonException`)로 스택 트레이스를 찍고
  종료 코드 1로 죽는 입력에서, Rust는 평범한 런타임 에러·에러 Result·사용법 에러를 내거나 그냥 성공한다. 해당
  항목: R-VAL-2, R-VAL-3, R-VAL-7, R-VAL-10, R-VAL-12, R-VAL-13, R-BI-5, R-BI-6, R-TIME-2, R-HOST-4, R-HOST-10, R-HOST-11, R-HOST-12, R-HOST-13,
  R-CLI-7, R-CLI-9, R-DBG-2, R-DAP-2. 깨진 JSON 숫자와 `-p`(R-VAL-4, R-CLI-4)에서 jar가 `NumberFormatException`으로
  죽던 것은 Java 0.44.0이 에러로 바꿔 차이가 없어졌다(같은 예외로 죽는 무한대 범위 경계는 R-VAL-7). 값의 표시·JSON·동등 비교·JSON 파싱·해제와 깊은 복사(모든 저장, 인자, 스냅샷,
  `materialize`)는 명시적 스택으로 돌아 깊이에 제한이 없다. Java의 재귀 `Values.deepCopy`는 수만 단계에서
  스택이 넘친다(`a = [a]` 반복: `Values.java:133`의 `StackOverflowError`, 종료 코드 1 — 2026-11-17 jar
  0.47.0에서 3회 모두 35,000–36,000단계 사이; 0.1.0 때 jar 0.35.0은 JIT에 따라 27,000–36,000). Rust는 그 사슬도
  끝까지 만들지만 반복마다 사슬 전체를 복사하므로 오래 걸린다(40,000단계에 약 55 s, load average 약 11;
  R-VAL-11). 그 밖의 극단: `FILE_LINES` 배열이 파일을 표본으로 읽다 0바이트를 읽으면 `the file was truncated
  while it was being read` 에러다(Java의 `readFully`는 끝없이 돈다). `FILE_LINES`의 줄 수는 `usize`로 세므로
  2^31-1줄을 넘어도 맞다(Java의 `int`는 넘친다). jar가 죽는 위의 경우들은 최상위의 이야기다. `multi` 워커
  안에서는 jar가 죽지 않고 run이 계속된다(종료 코드 0): Java 0.47.0의 워커는 중단과 디버거 quit 말고는 본문의
  모든 실패를 그 스레드의 에러로 받아, `RuntimeException`(`InvalidPathException`, `IllegalArgumentException`,
  `DateTimeException`)이면 `[THREAD ERROR] Runtime Error: <Java의 메시지>`를, `StackOverflowError`·
  `OutOfMemoryError` 같은 `Error`면 `[THREAD ERROR] Runtime Error: StackOverflowError`,
  `Runtime Error: OutOfMemoryError: Java heap space`처럼 타입 이름을 찍고(둘 다 위치 없음) 결과의 `status`를
  `error`로 둔다(0.46.x까지는 `Error`가 워커의 가상 스레드만 끝내 JVM 트레이스를 남기고 `status`가 `running`으로
  남았다). Rust의 워커는 최상위와 같은 것을 받으므로 결과가 jar와 다르다: NUL이 든 경로의 파일 빌트인은 에러
  Result라 워커가 그 Result를 값으로 `done`이 된다(jar는 `[THREAD ERROR] Runtime Error: Nul character not
  allowed: <path>`, `status` `error`). 너무 큰 범위는 Rust `[THREAD ERROR] Runtime Error at line 2:9: Range is too
  large: more than 2147483647 elements`, jar `[THREAD ERROR] Runtime Error: OutOfMemoryError: Java heap space`이고,
  너무 긴 문자열은 Rust `[THREAD ERROR] Runtime Error at line 4:13: String is too long: more than 2147483647 UTF-16
  code units`, jar `[THREAD ERROR] Runtime Error: OutOfMemoryError: Overflow: String length out of range`이고(R-VAL-12),
  (호스트가 만든) 자기 자신을 담은 값은 Rust `… The value contains itself`, jar `… StackOverflowError`다. 무한대(double 범위를 넘는
  소수 리터럴)를 자릿수 반올림에 주면 Rust `… at line 3:12: Number overflow: the result is too large to represent`,
  jar `[THREAD ERROR] Runtime Error: Range [0, -1) out of bounds for length 8`(R-BI-6)이고, 범위 경계로 쓰면 Rust
  `… Range bounds must be finite numbers`, jar `[THREAD ERROR] Runtime Error: Infinite or NaN`이다(R-VAL-7). Rust의
  한계가 더 높거나
  없는 곳 — 단계마다 깊게 중첩된 재귀(R-VAL-2), 40,000단계 `a = [a]` 사슬 — 은 Rust에서 성공(`done`)하고 jar에서는
  `… StackOverflowError`다. R-TIME-2의 `TZ`는 Rust에서 최상위처럼 그 오프셋이고(`done`) jar에서는
  `[THREAD ERROR] Runtime Error: Invalid ID for offset-based ZoneId: GMT+19:00`이다. TimSort 규약 위반(R-BI-5)은
  둘 다 `[THREAD ERROR]`를 찍지만 Rust의 메시지에는 호출 위치가 붙는다(`Runtime Error at line 7:16: Comparison
  method violates its general contract!`; jar는 위치 없이). `monitor` 반복은 0.47.0에서도 Java가 `TeeError`만
  잡는다: `RuntimeException`이면 아무것도 찍지 않고 중간 틱을 멈추고(마지막 틱은 돌고 또 조용히 실패한다),
  `StackOverflowError`면 monitor의 가상 스레드가 JVM 트레이스와 함께 끝나 마지막 틱도 없다. Rust는 자기 런타임
  에러를 Java가 `TeeError`를 다루듯이 다룬다 — `[MONITOR ERROR]`를 찍고 중간 틱을 멈추고 마지막 틱을 돈다 — 그리고
  에러 Result는 그냥 값이다(1,000 ms 워커 옆 100 ms monitor의 `SORT_BY` 규약 위반: 둘 다 `tick`을 두 번 찍고,
  Rust만 stderr에 `[MONITOR ERROR] Runtime Error at line 14:9: Comparison method violates its general
  contract!`를 두 번 찍는다). jar로 확인(2026-11-17): 워커와 monitor의 경우 각각 3회 같음, 너무 큰 범위는 힙을
  256 MiB로 줄인 jar(`-Xmx256m`)로. 영향: jar가 죽거나 멈추던 스크립트, 그리고 같은 실패를 `multi` 워커나
  `monitor` 안에서 만나 jar가 끝까지 도는 스크립트(결과와 stderr가 다르다).

### 언어와 값 (R-VAL)

- **R-VAL-1 문자열 단위.** 없어짐 (0.2.0): 문자열의 길이와 위치를 Java처럼 UTF-16 code unit으로 세고(스펙
  v0.29.0, fixture `153_align`), 쌍의 반쪽(짝 없는 surrogate)을 담은 문자열도 그대로 다룬다. 남는 것은 R-VAL-5(객체
  키와 에러 메시지), R-BI-1(정규식), R-HOST-4(경로), R-API-5(호스트가 읽는 텍스트)에 있다.
- **R-VAL-2 호출 깊이 상한.** 사용자 함수 호출은 Java 0.47.0처럼 64단계까지 중첩될 수 있고
  (`interp::MAX_CALL_DEPTH`), 65번째가 될 호출은 그 호출 위치의 런타임 에러
  `Function calls exceeded maximum depth (64). Check for a function that calls itself without end.`다. 깊이가
  import한 모듈 함수와 `multi` 워커로 이어지고(워커는 그 `multi` 블록의 깊이에서 시작한다) `onerror` 핸들러는
  0에서 시작하는 것까지 같다. 그래서 0.1.0의 차이 — Rust의 상한(네이티브 5,000, wasm 128)과 상한이 없던 Java의
  `StackOverflowError` — 는 없어졌고, 남는 것은 Java의 스택이 64단계 전에 넘치는 곳과 Rust의 스택 가드다. 재귀
  호출이 단계마다 아주 깊게 중첩된 곳에 있으면 jar는 64단계 전에 스택이 넘친다. `return 1 + f(n - 1)`을 감싼
  `if` 블록이 62겹 이하이면 `f(63)`이 끝나지만, 약 64겹부터는 JIT와 부하에 따라 일부 실행이, 80겹이면 모든
  실행이 `StackOverflowError`로 끝난다(최상위는 스택 트레이스와 종료 코드 1, 워커는
  `[THREAD ERROR] Runtime Error: StackOverflowError`, R-GEN-1). 2026-11-17에 jar를 세 번씩 돌려 넘친 횟수는 load
  average 약 37에서 60·62겹 0/3, 64겹 2/3, 66겹 1/3, 68·70겹 2/3, 80겹 3/3이었고, 검증 라운드에서 load average 약
  50일 때 60겹 0/3, 64겹 1/3, 66·68겹 2/3, 70·80겹 3/3, 약 37일 때 64·66겹 2/3, 70겹 3/3이었다. Rust는 어느 경우나
  64단계까지 간다. Rust의 블로킹 진입점은 엔진 전용 스레드(기본 64 MiB, `Engine::set_stack_size`; CLI는
  `PROPERTEE_STACK_MB`)에서 돌아, 파서가 받는 가장 깊은 중첩에서도 64단계에 닿는다(블록 125겹 안의 호출 64단계에
  릴리스 빌드 약 3.5 MiB, 디버그 빌드 약 15.7 MiB; 2026-11-17 aarch64 macOS). 그 스레드는 남은 스택도
  검사하므로, 스택이 작거나(CLI의 최소 `PROPERTEE_STACK_MB=4`) 호스트가 상한을 올렸으면
  (`Engine::set_max_call_depth`) 넘쳤을 재귀가 같은 에러로, 닿은 깊이를 이름 삼아 끝난다(블록 120겹 안의 재귀는
  4 MiB 스택의 릴리스 빌드에서 `… maximum depth (32) …`; Java라면 스택이 넘친다). poll 방식 진입점은 스택
  예산을 주어야 같은 보호를 받는다([embedding.md](embedding.md)). wasm 엔진은 R-WASM-3. 영향: 단계마다 블록이
  수십 겹 중첩된 재귀(jar가 죽던 것이 64단계까지 가거나 깊이 에러로 끝난다)와 깊이 상한을 바꾼 임베딩.
- **R-VAL-3 구문 중첩 상한.** 파서 규칙 중첩이 400단계(`parser::MAX_RULE_DEPTH`)를 넘으면 그 토큰에서
  `syntax error at L:C - input is nested too deeply (more than 400 levels)`다(`at_eof`는 false). 문장 수준에서
  괄호 198겹, 단항 연산자(`-`, `not`) 396개, 블록·배열·호출 132겹, 객체 99겹까지다. 왼쪽 결합 체인
  (`(a + b) + c`, `(a.b).c`, 대입 대상 `a.b.c`)은 연산자 하나가 한 단계라 문장 수준에서 `+` 398항(멤버
  397개)까지이고 중첩 구문 안에서는 더 적다. 스펙 v0.37.0의 구문도 같은 식으로 센다: 문장 수준에서 `otherwise`
  체인 198개, 중첩된 `otherwise` 블록 99겹, 핸들러 안의 블록 131겹, 중첩된 핸들러 132겹이다(132겹의 핸들러는
  파서가 받지만 로드 시점 검사가 `A script can have only one 'onerror'`로 거부한다;
  [`tools/ast/`](../tools/ast/README.md)).
  에러는 너무 깊어지는 연산자에서 난다. Java는 스택이 넘칠 때까지 파싱한다: CLI의 기본 JVM 스택에서 괄호 약
  4,300겹, 단항 마이너스 약 5,900개(`not` 약 8,800개), `if` 약 3,200겹, 호출 약 2,400겹, 배열 약 2,350겹을
  파싱하고 실행하며, 그보다 깊으면 `StackOverflowError`다. 체인은
  길이 제한 없이 파싱하지만(파서가 반복문이다) 약 5,000항의 `+`(`and`는 약 4,000항)를 평가하다 스택이
  넘친다. 예(jar로 확인): 450항짜리 `+` 체인은 jar에서 `450`, Rust에서 구문 에러(종료 코드 1)다. 이 상한이
  파서의 최악 스택을 디버그 빌드 1 MB, 릴리스 약 200 KB 아래로 묶는다(상한이 없을 때는 20,000항 체인을 해제하다
  프로세스가 죽었다). 상한이 묶는 것은 스택이지 거부하는 비용이 아니다: 바깥 결정의 ALL(*) 예측(배열
  리터럴의 범위/목록 결정, 호출의 SLL 내다보기)이 파서가 상한에 닿기 전에 중첩 전체를 내다보므로, 더 깊은 입력을
  거부하는 시간과 메모리는 중첩 깊이에 비례한다(한 단계에 힙 약 12 KB). 0.1.0의 릴리스 빌드, 2026-10-20 최종
  검증(load average 약 2): `x = ` + `[` 16,000개 + `]` 16,000개는 0.31 s·186 MiB, 100,000개는 2.0 s·1.2 GiB,
  1,000,000개(2 MB 파일)는 46.5 s·8.1 GB, `PRINT(` + `LEN(` 100,000개는 2.9 s·1.3 GiB다. 0.2.0의 파서(스펙
  v0.37.0의 ATN)로 2026-11-17에 다시 재면 메모리는 같고(16,000개 187 MiB, 100,000개 1.18 GiB, `PRINT(` + `LEN(`
  100,000개 1.3 GiB) 시간은 0.46 s, 5.4 s, 8.3–8.8 s였다 — 다른 작업으로 load average가 약 10인 8코어
  기계에서다. wasm에서는(0.1.0) 50,000개가 4.9 s·386 MiB이고 약 500,000단계에서 4 GiB 선형 메모리가 바닥나
  트랩이 난다. 내다보기를 깊이에서 끊으면 jar와 같은 에러가 바뀌므로 고치지 않았다: 예측의 에러는 상한 너머에
  있을 수 있다(`x = [` + `[` 300개 + `1` + `]` 300개 + ` 5]`는 배열 300겹이 상한을 넘는데도 둘 다
  `syntax error at 1:608 - no viable alternative at input '[[[…'`다 — 2026-11-17 jar로 확인). jar는 이런
  입력에서 더 느리다(0.1.0 때 load average 약 25에서 `[` 16,000개는 8.9 s 뒤 `StackOverflowError`, 50,000개는
  300 s에도 끝나지 않았다). 믿을 수 없는 입력을 파싱하는 임베더는 입력 크기를
  제한해야 한다. 알려진 실제 스크립트 692개의 최대 AST 깊이는 12다. 영향: 생성된 코드의 아주 긴 식.
- **R-VAL-4 잘못된 JSON.** 없어짐 (0.2.0): Java 0.44.0(스펙 v0.35.0)의 `JsonParser`가 JSON을 RFC 8259대로만
  읽고 깨진 숫자·`\u` 이스케이프·깊은 중첩을 Rust와 같은 위치의 `Invalid JSON: …` 에러로 돌려주며 중첩은 둘 다
  1000단계까지다(`json::MAX_DEPTH`) — JSON 패키지가 `JSON_PARSE` 스크립트로 텍스트 779,550개, 파서 API로
  2,118,565개, `-p` 652개를 jar와 비교해 모두 같았다(2026-11-17).
- **R-VAL-5 객체 키와 에러 메시지의 짝 없는 surrogate.** 0.2.0부터 문자열 값은 짝 없는 surrogate(쌍의 반쪽)를
  Java처럼 그대로 담는다 — `CHARS`·인덱스·`SUBSTRING`이 잘라 낸 반쪽, JSON의 `\u` 이스케이프로 만든 반쪽 모두.
  객체 키와 에러 메시지는 평범한 텍스트라 반쪽이 출력에서처럼 `?`가 된다. 그래서 반쪽만 다른 두 키는 Rust에서 한
  키로 합쳐진다: 서로 다른 반쪽 `h`, `l`로 `o.$h = 1`, `o.$l = 2` 뒤의 `PRINT(o, LEN(o), KEYS(o).1 == h,
  HAS_KEY(o, "?"), HAS_KEY(o, h), JSON_FORMAT(o))`는 jar에서 `{ "?": 1, "?": 2 } 2 true false true
  {"?":1,"?":2}`, Rust에서 `{ "?": 2 } 1 false true true {"?":2}`다(JSON의 `{"\ud800": 1, "\udc00": 2}`도 같다).
  에러 메시지도 그렇다: `FAIL(h)` 뒤 `onerror e` 핸들러의 `e.message == h`는 jar에서 true, Rust에서 false다(찍히는 출력
  `?`는 같다). 백슬래시 뒤에 BMP 밖 문자가 오는 JSON의 에러도 그렇다: `r = JSON_PARSE("[\"\\😀\"]")`의 `Invalid
  JSON: bad escape \? at position 4`에서 jar의 메시지는 `😀`의 앞쪽 반쪽을 담고(`CONTAINS(r.value, h)`가 true)
  Rust의 메시지는 `?`를 담는다(찍히는 출력과 `LEN`은 같다). 0.3.0의 `HAS_KEY`·`GET`도 키를 객체 키로 찾으므로
  같다: 반쪽 `h`를 키로 넣은 `o`에서 `HAS_KEY(o, "?")`와 `GET(o, "?").ok`가 jar에서 false, Rust에서 true다(다른
  반쪽 `l`로 찾은 `HAS_KEY(o, l)`과 `GET(o, l)`도 그렇다). 없는 단계를 알리는 `GET`의 메시지도 에러 메시지라, `r
  = GET({}, h)`의 `GET() "?" does not exist`에서 `CONTAINS(r.value, h)`는 jar에서 true, Rust에서 false다(찍히는
  출력과 `LEN`은 같다; jar 0.50.0으로 확인, 2026-11-29). 나열 옵션의 메시지도 같다(spec v0.46.0): `LIST_DIR(p,
  {"type": h})`의 `unsupported type '?'`와 반쪽을 이름으로 한 옵션의 `unsupported option '?'`에서 `CONTAINS(r.value,
  h)`가 jar에서 true, Rust에서 false다(jar 0.61.0, 2026-12-22). 스레드의 키도 결과 객체의 키라 같다(spec v0.39.0):
  반쪽 `h`를 키로 준 `STOP_THREAD(h)`는 키가 `"?"`인 스레드를 멈추고(jar는 `STOP_THREAD() no thread '?' in this
  multi block` 에러), `STOP_THREAD("?")`는 반쪽을 키로 만든 스레드를 멈춘다(jar는 같은 에러; 2026-11-30 확인).
  jar로 확인(UTF-16 패키지와 이 문서, 2026-11-17;
  `strings_parity::halves_as_object_keys_are_their_question_marks`,
  `a_half_in_an_error_message_is_its_question_mark`, `value_json`이 고정한다). 영향: 쌍의 반쪽을 키나 에러
  메시지로 쓰는 스크립트, 깨진 UTF-16을 키에 담은 JSON.
- **R-VAL-6 NaN 비교.** 스펙 v0.36.0부터 스크립트는 NaN을 만들 수 없다: `0 / 0`은 `Division by zero`, 넘치는 소수
  연산은 `Number overflow: the result is too large to represent`이고, double 범위를 넘는 소수 리터럴은 두
  런타임 모두 Infinity로 읽지만(R-VAL-7) 그것으로 하는 산술(`x - x`, `x * 0`)도 이 에러다. 프로퍼티·외부 함수의
  결과·호스트 빌트인의 결과에 든 NaN은 들어오는 곳에서 거부된다. 그래도 호스트가 실행 중인
  상태에 직접 써 넣은 값은 두 런타임 모두 검사하지 않으므로(Rust `Session::set_global`, 멈춘 디버거 프레임의
  `globals()`·`locals()`; Java `Session.globals().put`) 그런 NaN에서만 이 차이가 남는다. Java는 박싱된 값을 먼저
  동일성으로 비교하므로 같은 NaN 객체만 자신과 같고, Rust는 숫자에 정체성이 없어 비트 패턴이 같은 NaN을 같다고
  본다: 따로 넣은 두 NaN `y`, `w`의 `y == w`, `[y] == [w]`는 jar에서 false, Rust에서 true다(0.1.0 때 스크립트가
  만든 NaN으로 jar로 확인; 자기 자신과의 비교, 복사본, `CONTAINS([y], y)`는 같다). 그런 NaN의 산술은 이제 둘 다
  `Number overflow` 에러다. 컨테이너는 Rust에서도 정체성이 있어 자기 자신과의 비교는 읽지 않고 같다(통째로
  쓰기에 너무 큰 `FILE_LINES` 배열도). 영향: NaN을 세션 전역에 직접 넣는 호스트(스펙이 금하는 일이다).
- **R-VAL-7 범위 배열의 극단값.** 원소가 2,147,483,647개를 넘는 범위(`[1..3000000000]`)는 범위 리터럴 위치의
  `Range is too large: more than 2147483647 elements`, 메모리를 잡지 못하면
  `Range is too large: not enough memory for N elements`다. Java는 원소를 하나씩 더하다 `OutOfMemoryError`로
  죽는다(최상위는 스택 트레이스와 종료 코드 1, `multi` 워커는
  `[THREAD ERROR] Runtime Error: OutOfMemoryError: Java heap space`, R-GEN-1 — 2026-11-17 힙을 256 MiB로 줄인
  jar로 확인; 수 패키지의 차등 실행에서도 `1.8e308`개짜리 범위 셋이 그랬다). 경계나 간격이 무한대인 범위는
  Rust에서 범위 리터럴 위치의 `Range bounds must be finite numbers`·`Range step must be a finite number`이고, jar는
  `BigDecimal.valueOf`의 `NumberFormatException: Infinite or NaN`(`Ranges.build`, `Ranges.java:50`)으로 죽는다(워커
  에서는 `[THREAD ERROR] Runtime Error: Infinite or NaN`). 스크립트가 무한대를 만드는 길은 double 범위를 넘는 소수
  리터럴(`1` 뒤에 0 400개와 `.0`)뿐이다: Java의 `DecimalAtom`이 `Double.parseDouble`로 검사 없이 읽고, Rust도
  같다(`PRINT`는 둘 다 `Infinity`). 2026-11-17 jar로 확인: `[1..x]`, `[x..1]`, `[1..2, x]`. NaN인 경계나 간격은
  스크립트가 만들 수 없고, 호스트가 실행 중인 상태에 직접 써 넣은 값(R-VAL-6)으로만 생긴다.
- **R-VAL-8** (폐지: W4b 값 모델. 복사본은 Java `LazyLines.copy()`처럼 읽는 방법(경로와 파일 식별 정보)만
  공유하고 파일을 스스로 읽고 검사한다. 65 MB 파일의 `y = x; y == x`도 jar처럼 too-large 에러이고, 읽지 않은
  값의 `[lines of <path>]` 표기도 Java와 같다 — jar로 확인.)
- **R-VAL-9** (폐지: W4b 값 모델. 참조 의미론에서 Java의 `assign`·`resolveContainer`·`readMember`·`setMember`
  순서를 그대로 옮겨, `a.$(f()).x = 1`이 jar처럼 키를 평가하기 전에 가져온 컨테이너에 쓴다 — jar로 확인.)
- **R-VAL-10 자기 자신을 담은 값.** 저장이 모두 깊은 복사라서 스크립트는 그런 값을 만들 수 없고, 실행 중인 컨테이너에 직접
  쓰는 호스트(`register_builtin`의 인자, `Session::globals()` 등)만 만들 수 있다. Java가 읽어 들인 `FILE_LINES` 배열을 얕게
  복사하던 0.63.0까지는 스크립트도 만들었다(`x = FILE_LINES(f)`, `x.1 = {}`, `x.1.k = x`). 그런 값을 훑는
  모든 연산(표시, JSON, `==`, 깊은 복사나 `materialize`, `String.valueOf`)은 런타임 에러
  `The value contains itself`(`value::CONTAINS_ITSELF`)다(값 API와 빌트인에서는 위치 없이, 스크립트에서는 스펙
  v0.37.0대로 그 호출이나 문장의 위치와 함께: `Runtime Error at line 6:1: The value contains itself`). Java는
  스택이 넘친다(잡히지 않은 `StackOverflowError`, 종료 코드 1 — 위 세 문장 뒤의 `PRINT(x)`를 2026-11-17에도 그때의 jar로
  확인). `multi` 워커 안에서는 Java 0.47.0이 그 워커를 `[THREAD ERROR] Runtime Error: StackOverflowError`로
  실패시키고, Rust의 워커는 이 에러로 끝난다(R-GEN-1). 훑지 않는 연산(동일성 비교, `LEN`)은 Java와 같다. 전역 변수가 그런
  값을 담고 있는 동안의 `multi`는 스냅샷(전역 변수마다 깊은 복사)에서 같은 에러이고, 루프는 시작할 때, 스레드는 값을
  돌려줄 때 그 값을 복사하므로(스펙 v0.48.0, Java 0.63.0) 루프는 첫 반복 전에, 스레드는 돌려주면서 이 에러가 된다(jar는
  스냅샷과 루프에서 스택이 넘치고, 스레드는 `StackOverflowError`로 실패하며, `onstop`이 그런 값을 돌려준 스레드의 항목은
  `running`인 채로 남는다 — 0.63.0 jar로 확인). 그런
  값은 해제되지 않는다(참조 계수). 자기 자신을 담은 호스트 프로퍼티와 디버거 step 반환값은 복사하지 않고
  공유한다. Rust의
  `Debug`는 그 값을 한 번만 보이고 `{<cycle>}` / `[<cycle>]` 표시를 붙인다.
- **R-VAL-11 성능: 깊고 좁은 구조의 복사.** 출력은 같고 시간만 다르다. 작은 컨테이너의 사슬을 거듭 복사하면
  (`a = [a]` 반복, 60–70단계 사슬을 루프에서 복사, `p = p.next`로 걷기) jar보다 상수 배 느리다. 최종 트리를
  2026-10-20(20:48–20:58) macOS arm64에서 release CLI와 jar(JDK 25)를 번갈아 5회 돌린 중앙값(load average
  1.6–2.4)으로 deep10k 3.4배, wide60 3.9배, wide70 4.1배(복사 2,000번 대신 40,000번이면 4.7배), bo4000은 객체
  1.3배·배열 1.5배이고, 그 밖의 복사 측정은 0.7–1.5배(list10k 1.3배, push_obj5k 1.4–1.5배), 깊은 복사를
  되풀이하지 않는 측정은 jar 시간의 0.2–0.6배다. W4b-2 성능 라운드가 이 복사를 1.7–2.1배 빠르게 했다(같은
  측정에서 풀이 없는 트리는 deep10k 6.0배, wide60 8.2배, wide70 8.5배, bo4000 2.1배·2.8배): 스레드마다 해제한
  컨테이너의 셀과 작은 원소 버퍼(원소 1–3개)를 상한이 있는 풀에 붙잡아 두었다가 다음에 만드는 컨테이너에
  쓰고(종류별 셀 16,384개와 같은 수의 버퍼, 스레드마다 약 9 MiB, wasm32는 약 절반; 스레드가 스스로 만든 것보다
  많은 셀은 붙잡지 않으므로 다른 곳에서 만든 값만 해제하는 스레드는 하나도 붙잡지 않고, 엔진의 blocking 보조
  스레드에는 풀이 없으며, 스레드가 끝나면 해제된다), 복사 순회와 해체도 가벼워졌다. 전에는 복사한 컨테이너마다
  malloc/free가 두 쌍 들고 macOS 26의 `free`가 블록마다 0을 채웠다. 남는 것은 복사하고 버리는 컨테이너마다
  안전한 Rust의 `Arc<RwLock>` 핸들에 드는 원자 연산 약 6개(잠금과 풀기, 자식 별칭의 clone과 drop, 셀을 채우고
  비우는 `Arc::get_mut`)와 순회 자체다 — JVM은 bump 할당과, 죽은 복사본을 들여다보지 않는 young generation
  수집을 쓴다. 더 줄이려면 복사 자체를 줄이거나(인터프리터의 저장 복사 생략) 다른 핸들 표현이 필요하다. 복잡도와
  복사 횟수는 jar와 같다. Linux는 재지 않았다. 남는 배수는 받아들인다(W4b-2b 리드 결정 14).
  `CONTAINS(배열, x)`와 `JOIN`은 원소 벡터를 복사하지 않고 배열을 제자리에서 읽는다(W4b-2b 수정 라운드):
  `CONTAINS`는 스칼라 needle을 그 타입에 맞춘 한 번의 훑기로 비교하고 `JOIN`은 스칼라 원소를 배열의 잠금 안에서
  표시하며, 둘 다 컨테이너 원소는 잠금을 놓은 뒤 훑는다. 결과와 에러는 그대로다: 전후 차등 비교 6,500개(NaN과
  -0.0을 포함한 스칼라, 중첩 컨테이너, 읽지 않은·읽은·없는·다시 쓴 `FILE_LINES` 배열, 자기 자신을 담은 값)에서
  다른 것은 `SORT_BY`의 25개(sem/F2)뿐이고 모두 jar와 같다. 2026-10-20 load average 1.8–2.0에서 번갈아 5회 돌린
  중앙값, jar 시간의 배수로 전(W4b-2 병합 트리) → 후(최종 트리): 정수 10^6개에 `CONTAINS` 10번 8.6 → 0.38,
  문자열 10^6개 6.5 → 0.22, 정수 1,000개에 10,000번 4.2 → 0.26, 배열 needle로 30만 개 혼합 배열 2.5 →
  1.3(컨테이너 원소마다 일반 비교를 한다), 객체 needle로 객체 10만 개 1.0 → 0.84, 정수 10^6개 `JOIN` 10번 2.2 →
  0.71, 문자열 10^6개 `JOIN` 0.88 → 0.60, 객체 10만 개 `JOIN` 0.91 → 0.38, 소수 20만 개 `JOIN` 5번 1.6 →
  1.3(소수 표시) — 수정 라운드가 load average 9–11에서 잰 것도 같은 모양이다. wasm(Node 25, 3회 중앙값, 수정
  라운드의 빌드): 정수 10^6개에 `CONTAINS` 10번 256 → 5 ms, 정수 10^6개 `JOIN` 10번 552 → 204 ms. 이 항목의
  수치는 모두 0.1.0 때 잰 것이다 — 0.2.0에서 값 모델은 정수가 `i64`가 된 것 말고 바뀌지 않아 다시 재지 않았다.
- **R-VAL-12 문자열 길이의 상한.** 결과가 UTF-16 code unit 2,147,483,647개(Java `Integer.MAX_VALUE`)보다 길어질
  문자열은 만들지 않고, 그 연산 위치의 런타임 에러 `String is too long: more than 2147483647 UTF-16 code units`를
  낸다. 문자열 둘(또는 문자열과 스칼라)의 `+`, `REPLACE`, `JOIN`의 구분자, `TEXT`, 긴 텍스트의
  `UPPERCASE`·`LOWERCASE`, `WRITE_LINES`·`WRITE_JSON_FILE`이 쓸 텍스트는 아무것도 만들기 전에 길이를 재고,
  컨테이너의 표시(`+`, `TO_STRING`, `PRINT`), `JSON_FORMAT`, `FORMAT`·`PRINTF`, `JOIN`의 원소는 상한을 넘길 조각을
  붙이기 전에 멈춘다(그 앞까지 쓴 것은 메모리를 차지한다 — Java의 `StringBuilder`도 같다). jar는 같은 곳에서
  `OutOfMemoryError`로 죽는다: 최상위에서는 스택 트레이스와 종료 코드 1(`Overflow: String length out of range`,
  `Required length exceeds implementation limit`, `Required array length 2147483639 + N is too large`,
  `Requested array size exceeds VM limit`), `multi` 워커에서는 `[THREAD ERROR] Runtime Error: OutOfMemoryError:
  <메시지>`를 찍고 `status`가 `error`인 채 run이 계속된다(R-GEN-1). Rust의 워커는 `[THREAD ERROR] Runtime Error at
  line L:C: String is too long: …`다. jar의 실제 한계는 조금 낮다: Latin-1 문자만 든 문자열은 2,147,483,645단위까지
  되고(HotSpot의 배열 한계: 2,147,483,646단위부터 `Requested array size exceeds VM limit`), 다른 문자가 든 문자열은
  UTF-16 배열이라 2^30(1,073,741,824)단위에 못 미친다. Rust는 문자와 상관없이 2,147,483,647단위까지 만들므로 그
  사이의 길이는 Rust에서 되고 jar에서 죽는다: `"x"`나 `"é"`를 거듭 두 배로 하면 둘 다 31번째에서 멈추지만,
  `"가"`는 jar가 30번째·Rust가 31번째, `"😀"`는 jar가 29번째·Rust가 30번째에서 멈춘다. 원래 상한이 있는 파일
  읽기(R-HOST-4), `SHELL` 출력(스트림마다 1 MiB), HTTP 본문(2,147,483,639바이트)은 이 검사와 상관없다. 값을
  인용하는 에러 메시지는 재지 않는다. 2026-11-18 jar 0.47.0으로 확인: 거듭 두 배(최상위와 워커, `"x"`·`"é"`·`"가"`·
  `"😀"`), `REPLACE(s, "", s)`와 긴 대체 문자열의 `REPLACE`(최상위와 워커), `JOIN`, `WRITE_LINES`,
  2,147,483,639–2,147,483,647단위의 문자열, 검증 라운드가 생성한 프로그램 하나
  (`strings_parity::a_string_longer_than_java_s_longest_is_an_error`가 고정한다). 이 상한을 두기 전(검증 라운드가 본
  3584a2c)에는 네이티브 Rust가 그런 문자열을 계속 만들었다: 2,147,483,648단위를 찍으며 최대 8.6 GB를 썼고, 더 두
  배로 하면 약 17.4 GB에서 `SIGTRAP`(종료 코드 133)으로 죽었다.
- **R-VAL-13 import 사슬의 길이.** 모듈이 다음 모듈을 import하기를 되풀이한 사슬(스펙 v0.47.0)에 Rust는 길이 제한이
  없다: import를 재귀가 아니라 명시적 스택으로 읽는다(`interp/modules.rs`의 `load`). Java의 `ModuleLoader`는 재귀라 3,000단계는
  되고 4,000단계에서 잡히지 않은 `StackOverflowError`로 죽는다(2026-12-24, 0.62.0, 메인 스레드, 3회 같음).
  Rust는 CLI로 20,000단계까지 확인했다. 시간은 두 런타임 모두 파일 resolver가 import마다 디렉터리를 나열하느라 모듈 수의 제곱에
  비례한다(1,000개 약 1.3 s). 영향: 모듈 수천 개가 한 줄로 이어진 스크립트.

### 빌트인 (R-BI)

- **R-BI-1 정규식 엔진.** `MATCHES`/`REGEX_FIND`/`REGEX_FIND_ALL`은 Java `java.util.regex` 문법을 Java 파서를
  옮긴 코드로 파싱해(그래서 Java 문법 에러가 먼저, Java 메시지 그대로 `<FN>() invalid regex pattern: <pattern>`)
  Rust `regex` crate로 실행한다(선형 시간, 역추적 없음). crate에 대응이 없는 구성 — 전방·후방 탐색, atomic 그룹,
  possessive 수량자, 역참조(`\1`, `\k<n>`), `\X`, `\b{g}`, `\N{name}`, `(?c)` 아래의 클래스 — 는
  `<FN>() unsupported regex pattern: <pattern> (<feature> is not supported)` 런타임 에러다(예, jar로 확인:
  `MATCHES("abc", "a(?=b)")`는 jar에서 true, Rust에서 lookahead 에러). `REGEX_FIND_ALL`은 같은 매치의 텍스트가
  앞에 올 수도 있는 `\G`(`a*\Gb`, `(?:\Ga)*`)도 `… (\G after an optional part is not supported)`로 거부한다
  (`MATCHES`·`REGEX_FIND`는 받는다; jar는 `REGEX_FIND_ALL("aaa", "(?:\Ga)*")`에서 매치 4개). Unicode
  블록(`\p{InBasicLatin}`, `blk=`, `block=`)은 Java의 블록 표로 지원한다. 중첩 상한: 250겹을 넘는 그룹·클래스,
  502겹을 넘는 클래스 술어(한 단계에서 교집합과 합집합이 약 250개를 넘게 번갈아 나올 때; Java는 스택이 넘칠
  때까지, 약 20,000까지 받는다), crate의 중첩 상한을 넘는 패턴은 `… (nesting this deep is not supported)`,
  컴파일 결과가 10 MB를 넘는 패턴은 `… (a pattern this large is not supported)`다. 지원되지만 의미가 다른
  곳(전부 `jregex.rs`에 적고 `tests/builtins_regex.rs`의 `documented_gaps`·`characters_outside_the_bmp`·
  `last_match_anchor`가 jar의 값과 함께 고정한다): 패턴이나 그 대안의 마지막이 아닌 `$`·`\Z` 뒤의 것은 `$`가
  멈춘 끝 줄바꿈 뒤에서 매치된다(`a$\n`는 매치하지 않고, `REGEX_FIND("ab\n", "$\z")`는 jar에서 위치 4, Rust에서
  3; 패턴이나 대안 끝의 `$`는 정확하다); 빈 문자열과 매치할 수 있는 그룹의 반복에서 Java `Loop`의 마지막 빈
  반복을 재현하지 않아 그 그룹의 캡처가, 뒤의 대안을 거치면 전체 매치까지 다를 수 있다
  (`REGEX_FIND("aa", "(a|)*")`의 `groups`는 jar `[ '' ]`, Rust `[ 'a' ]`); 선택적인 부분이 없는 반복 그룹 안의
  그룹은 Java가 되돌린 반복에서 잡은 것을 남긴다(`REGEX_FIND("a,b,", "(?:(\w),)*\w,")`의 그룹 1은 jar `b`,
  Rust `a`); 매치가 자기 텍스트를 지나 입력 끝에서 만나는 `(?m)^`는 매치하고(`(?m)\R^`를 `a\n`에; 매치가 입력
  끝에서 시작할 때의 `^`는 0.2.0부터 Java처럼 매치하지 않아 `MATCHES("", "(?m)^")`는 둘 다 false다),
  U+0085·U+2028·U+2029는 `(?m)` 앵커의 줄 끝이 아니다; `\b`·`\B`는 글자나 숫자 뒤의 결합 문자를 단어 문자로
  보는 Java 규칙을 따르지 않는다(분해된 `á`의 `REGEX_FIND_ALL("áb", "\b")`: jar 위치 1·4, Rust 1·2·3·4; 남은 퍼즈
  차이 중 가장 흔하다); 속성 표는 crate의 Unicode 버전을 따르고 스크립트 이름은 느슨하게 맞춘다. `position`은
  0.2.0부터 Java처럼 UTF-16 code unit을 센다. 남는 것은 BMP 밖 문자와 쌍의 반쪽이다: Java는 한 쌍의 두 반쪽 사이
  자리에서도 매치를 찾는다(그 앞의 빈 매치 뒤 한 자리, 그리고 패턴에 따라 매치를 찾는 모든 곳) — 거기서 빈
  매치(`REGEX_FIND_ALL("😀", "x*")`의 위치: jar 1·2·3, Rust 1·3)나 반쪽짜리 매치(`REGEX_FIND("a😀", "\B.$")`: jar
  `{ "match": '?', "position": 3, … }`, Rust `{}`)를 찾은 뒤로는 다른 곳에서 검색을 잇는다; 검사할 문자열에 든
  반쪽은 crate에게 U+FFFF로 보인다(jar에서는 `\p{Cs}`와 `\uD83D`가 거기 맞고 Rust에서는 아니며, `\p{Cn}`과 U+FFFF는
  그 반대다); 반쪽이 든 패턴은 Java의 문법 검사 뒤에 `<FN>() unsupported regex pattern: ? (an unpaired surrogate is
  not supported)`다(`MATCHES("x" + h, h)`는 jar에서 true).
  Java가 지수 시간 역추적으로 사실상 멈추는 패턴도 Rust는 멈추지 않는다. crate가 Java의 가장 왼쪽 매치와 대안
  순서를 지키도록 모든 패턴과 모든 대안 묶음에 매치할 수 없는 대안을 하나씩 덧붙이는데(0.2.0; 없으면
  `REGEX_FIND("yxaac11", "a|.aa")`가 jar의 `xaa` 대신 `a`를, `REGEX_FIND("aabab", "a+ab|a+bab")`가 jar의 `aab`
  대신 `aabab`를 냈다), 그 대가로 crate의 거꾸로 찾기가 꺼진다: 매치가 없는 끝 고정 패턴이 1.2 MB 입력에서
  0.3 µs에서 250 µs가 되고 다른 패턴은 많아야 1.8배 느려진다(정규식 패키지의 측정, `Cargo.lock`에 고정된 regex 1.12.3 /
  regex-automata 0.4.14 / regex-syntax 0.8.10에서만 확인). 차등 실행(정규식 패키지, 2026-11-17): 381,869건
  (`REGEX_FIND` 181,397, `REGEX_FIND_ALL` 181,075, `MATCHES` 19,397) 중 318,829건이 byte 단위로 같고, 212건은 같은
  에러, 45,077건은 Rust가 지원하지 않는 구성의 거부, 1,372건은 위에 적은 갈래, 16,367건은 그때 위치를 문자로 센
  차이(R-VAL-1, 0.2.0에서 없어졌다), 12건은 Java가 반쪽 문자에 매치한 것이었고 설명되지 않는 것은 없었다. UTF-16
  패키지의 차등 실행(2026-11-17; 0.2.0 release 바이너리로 다시 돌린 수)에서는 BMP 밖 문자를 섞은 무작위 문자열에
  빈 문자열에 매치하지 않는 패턴을 쓴 24,000줄이 모두 같았고, 쌍의 반쪽을 담은 문자열의 4,000줄 중 3,997줄이
  같았으며(나머지는 결합 문자 옆의 `\b`), 빈 문자열에 매치할 수 있는 패턴(`""`, `x*`, `\b`, `a?`, `(?:.)?`, `\B`)은
  4,000줄 중 1,700줄만 같았다(나머지는 모두 반쪽 사이를 찾는 위의 갈래). 영향: 고급 정규식 구성을 쓰는 스크립트,
  BMP 밖 문자에 쓰는 정규식.
- **R-BI-2 `regex` 기능을 끈 빌드.** 임베딩에서 `propertee-core`를 `default-features = false`로(`regex` 없이)
  빌드하면 `MATCHES`/`REGEX_FIND`/`REGEX_FIND_ALL`은 인자를 검사한 뒤 `<NAME>() is not available in this
  environment` 런타임 에러를 낸다(Result가 아니다 — 포팅 계획은 Result라고 했다). CLI·wasm 엔진은 `regex`를
  켠다.
- **R-BI-3 대소문자 표.** `UPPERCASE`/`LOWERCASE`는 Rust의 Unicode 17 표를 쓴다. Java 25(Unicode 16)의
  ROOT 로캘 변환과 110만 개 code point 전부에서 같고, Unicode 17에 새로 생긴 56자(U+A7CE–A7D5,
  U+16EA0–16ED3)만 Rust가 변환하고 Java는 그대로 둔다. 그리스어 마지막 시그마는 Java 규칙대로다. 변환은 로캘과
  무관하다(ROOT). jar는 JVM 기본 로캘로 `toUpperCase()`/`toLowerCase()`를 부르므로 기본 로캘이 터키어나
  아제르바이잔어면 점 있는 i와 점 없는 i를 쓰고(`UPPERCASE("i")`는 `İ`, `LOWERCASE("I")`는 `ı`), 리투아니아어면
  위 점을 더하거나 뺀다(`LOWERCASE("Ì")`는 세 글자 `i̇̀`, `UPPERCASE("i̇")`는 `I`) —
  `-Duser.language=tr`·`az`·`lt`로 jar 확인. JVM 환경에서 오는 차이라 흉내 내지 않는다(JVM이 기본 로캘을 정하는
  방법은 R-CLI-2). 마지막 시그마 규칙에는 0.1.0부터 있던 작은 차이가 하나 있다: Java의 옛 break iterator는
  U+FFFF를 텍스트의 끝 표시로 읽으므로, `𐐷`, U+FFFF, `𐐷-Σ`로 된 문자열의 `LOWERCASE`에서 `Σ`가 jar에서는 `ς`,
  Rust에서는 `σ`다(UTF-16 패키지의 차등 실행에서 11줄, 2026-11-17).
- **R-BI-4 `RANDOM` 수열.** Java는 `RANDOM()`에 `Math.random()`을, `RANDOM(min, max)`에
  `ThreadLocalRandom.nextLong(min, max + 1)`을 쓴다(0.43.0). Rust는 builtin 레지스트리마다(run과 세션마다 하나)
  처음 쓸 때 한 번 시드하는 splitmix64 생성기를 쓴다(네이티브: std `RandomState`의 키, wasm32의 코어: run의 시계;
  wasm 엔진은 `RANDOM`을 호스트의 `random` import로 시드하는 같은 생성기로 바꾼다 — 글루는
  `crypto.getRandomValues`). `RANDOM()`은 64비트 무작위 값의 위 53비트로 만든 `[0, 1)`의 소수이고(`Math.random`과
  같은 격자), `RANDOM(min, max)`는 범위의 모든 정수가 같은 확률로 나오는 정수다(나머지 편향이 없도록 마지막 온전한
  배수를 넘는 값은 다시 뽑는다; 범위가 2^53을 넘어도 정수를 건너뛰지 않는다). 인자 검사와 에러는 Java와 같고
  수열만 다르다. Java도 시드를 정할 수 없으므로 수열에 기대는 스크립트는 없어야 한다.
- **R-BI-5 `SORT_BY`의 비교 규약 위반.** 숫자와 문자열 키가 섞인 `SORT_BY`가 TimSort 규약을 깨면 Rust는 그
  호출 위치의 런타임 에러 `Comparison method violates its general contract!`를 낸다(스펙 v0.37.0대로 빌트인의
  에러에 호출 위치가 붙는다: `Runtime Error at line 7:5: …`). Java는 최상위에서 `IllegalArgumentException`으로
  죽고, `multi` 워커 안에서는 둘 다 `[THREAD ERROR]`를 찍지만 jar의 메시지에는 위치가 없다(Java의 워커가 잡은
  `RuntimeException`이라서; R-GEN-1). 최상위에서 jar가 죽는 다른 경우들도 워커에서는 결과가 다르다(R-GEN-1).
  Java에서 스크립트 밖 예외인 이런 실패(최상위에서 jar가 죽고 Rust는 런타임 에러를 내는 경우들)가 `monitor` 반복
  안에서 나면 Rust는 `[MONITOR ERROR] Runtime Error at line L:C: …`를 찍고, Java는 아무것도 찍지 않고 남은 틱을
  멈춘다(`TeeError`만 잡으므로; `StackOverflowError`는 monitor의 스레드를 끝낸다: R-GEN-1). 정렬 순서 자체는
  `java.util.TimSort` 포팅이라 같다. 2026-11-17 jar로 확인(최상위, 워커, monitor 각각 3회).
- **R-BI-6 무한대의 자릿수 반올림.** `ROUND`/`FLOOR`/`CEIL`/`TRUNC(x, digits)`의 `x`가 무한대면(스크립트는 double
  범위를 넘는 소수 리터럴로 만든다 — R-VAL-7) `digits`가 0이든 음수든 Rust는 그 호출 위치의
  `Number overflow: the result is too large to represent`이고(자릿수 반올림이 넘칠 때 스펙 v0.36.0이 정한 에러),
  jar는 자릿수를 다루다 `StringIndexOutOfBoundsException: Range [0, -1) out of bounds for length 8`로 죽는다(최상위는
  스택 트레이스와 종료 코드 1, 워커는 `[THREAD ERROR] Runtime Error: Range [0, -1) out of bounds for length 8`).
  수 패키지가 API 수준에서 만난 Java 예외 188건이 이것이다 — 스크립트로는 닿지 않는다고 보았지만 이 리터럴로
  닿는다. `digits` 없는 `CEIL(x)`·`FLOOR(x)`(`Integer overflow`), `TEXT(x, "0.00")`, 끝나지 않는 `SLEEP(x)`는 둘이
  같다. 2026-11-17 jar로 확인(검토 R1과 리드의 탐침, 무한대 리터럴로 한 연산 30가지 중 27가지가 같다).

### 동시성·중단·시간 (R-CONC)

- **R-CONC-1 중단과 호스트 작업.** run이 중단되면(`AbortHandle::abort`) blocking·호스트 작업(blocking 외부
  함수, 파일, HTTP, SHELL, 호스트 future)에 막혀 있던 논리 스레드가 즉시 `Err(Signal::Abort)`로 깨어나 중단으로
  끝난다 — 네이티브에서는 보조 스레드의 작업이 떨어져 나가 계속 돌고 결과는 버려지며, 호스트 future는
  drop된다. Java는 fiber를 BLOCKED로 두었다가 호스트 호출이 돌아온 뒤 바톤을 다시 잡을 때 중단한다. 어떤
  연산에도 걸려 있지 않은 채 pending인 fiber는 자기 waker를 기다리는데, 이것은 Java와 같다. 중단된 run이 새 일을
  시작하지 않는 것도 Java 0.46.1과 같다: 중단 뒤에 시작하는 `SLEEP`과 blocking·호스트 호출은 바로 중단으로
  끝나고, 중단 뒤에 시작하는 `multi` 워커(`limit`으로 차례를 기다리던 워커 포함)는 문장을 하나도 실행하지 않는다
  (0.1.0 때는 Java의 `abort()`가 sleeper 큐를 한 번만 비워 그런 `SLEEP`이 끝까지 잤다). 영향: 임베딩의
  취소·타임아웃이 Java보다 빨리 끝난다.
- **R-CONC-2 중단 시 SHELL 프로세스 종료.** run의 모든 중단 — `Execution`·`SessionEval`의 abort handle, 세션
  latch, W4b부터는 끝나지 않은 채 drop된 run(R-API-4), 그리고 `multi` 워커에서의 디버거 quit — 은 실행 중인
  SHELL 작업을 kill한다(`builtin/shell.rs`가 run의 abort handle에 kill을 등록한다). 워커의 디버거 quit은
  호스트 중단처럼 run을 중단하므로(`CoopHandle::abort_run`) 호스트 작업에 막힌 형제 워커도 바로 끝난다. Java는
  막힌 fiber를 interrupt하지 않고(코어와 CLI의 `Thread.interrupt()`는 catch 뒤 플래그를 되돌리는 것뿐이다)
  `DebugQuit`은 스케줄러에 중단 표시만 하므로, 중단된 jar run은 막힌 형제가 돌아오고 SHELL 프로세스가 끝날
  때까지 기다리며 프로세스는 끝까지 돈다. 출력은 같고 시간과 부수효과가 다르다(REPL로 확인: jar는 2.16 s 뒤
  SHELL이 쓴 파일이 남고, Rust는 0.38 s에 끝나며 파일이 없다; `a_worker_quit_kills_a_sibling_shell_and_ends_at_once`,
  `an_abort_kills_the_shells_of_blocked_workers`가 고정). kill의 범위는 jar의 `killTask`와 같다: spec v0.39.0의
  jar부터 `destroyTree`로 작업의 `/bin/sh`와 그 아래 프로세스 트리 전체에 SIGKILL을 보내고(`sh -c "a; b"`는 `a`를
  셸의 자식으로 돌리는데, 셸만 죽이면 그것이 살아남았다), `SimpleTaskRunner::kill_task`·`shutdown`도 그렇게 한다.
  jar의 `SimpleTaskRunner.killTask`와 같은 답을 낸다(3회 모두: 하위 셸도, 죽은 셸도 더 실행하지 않고, 종료 코드
  137; 0.50.0 jar는 셸만 죽여 하위 셸이 끝까지 돌았다). std는 자기 자식에게만 신호를 보낼 수 있으므로 트리를
  읽고(Linux는 `/proc`, 그 밖은 `ps` — macOS에서 kill 한 번에 10–30 ms가 더 든다) 자손과 셸에게 `/bin/sh`의 `kill`
  하나로 Java의 순서대로(자손 먼저) 신호를 보낸다. 그동안 러너는 셸을 거두지 않아 셸의 pid가 다른 프로세스의 것이
  될 수 없다. 자손이 없으면 셸만 바로 죽인다. 읽은 뒤에 생겨난 프로세스, 트리를 떠난 프로세스(셸이 기다리지 않고
  끝난 백그라운드 작업)는 Java처럼 닿지 않는다. 읽어 둔 자손의 pid는 Java와 달리 시작 시각을 확인하지 않고 신호를
  받는다(Java `destroyForcibly`는 시작 시각이 같을 때만 신호를 보낸다; 몇 ms 사이에 pid가 다시 쓰일 일은 드물다). `/bin/ps`나 `/bin/sh`를 띄울 수 없으면 셸만 죽인다(0.50.0까지의 범위). 프로세스 그룹 전체를 죽이면 SHELL 자식이 터미널의 foreground 프로세스
  그룹에서 빠져 Ctrl-C가 닿지 않으므로 그렇게 하지 않는다(CLI는 시그널을 전달할 수 없다, R-CLI-5;
  `tests/task_kill_scope.rs`가 고정). 다른 스레드가 `STOP_THREAD`·`KILL_THREAD`로 멈춘 워커의 `SHELL` 명령도 같은
  kill로 끝나는데(spec v0.39.0), 이것은 Java도 같다. Java `Shell.run`의 `InterruptedException` 경로(`killTask` 뒤
  `Result.error("interrupted")`)에 해당하는 것은 없다(blocking 호출에 취소 지점이 없다; jar도 interrupt하지
  않는다). 영향: 오래 걸리는 SHELL을 중단하는 호스트·REPL.
- **R-CONC-3 `FILE_LINES` 읽기와 바톤.** 스트리밍 루프 밖에서 인터프리터가 직접 하는 `FILE_LINES` 읽기(멤버
  접근, 표시, `==`, pure 외부 함수나 최상위 `return`이 받는 복사본)는 pure 빌트인의 읽기처럼 바톤을 쥔 채
  읽는다(Java는 `ioGate`로 읽을 때마다 바톤을 놓는다). 스트리밍 루프는 바톤 밖에서 읽는다: 읽기 전 검사와
  파일을 건드리는 `next_line`마다 `coop.blocking`을 거치는데(인라인 모드 제외), 한 번 놓는 것이 `next_line`
  전체이고 Java는 64 KiB 청크마다 놓는다. `multi` 안의 인터리빙만 달라질 수 있고, 루프 쪽은 64 KiB보다 긴
  줄에서만 다르다. 0.3.0의 `HAS_KEY`·`GET`도 pure 빌트인이라 배열을 세고 읽는 동안 바톤을 쥔다: 0.3.0 검증에서
  워커들이 `FILE_LINES` 배열을 `HAS_KEY`·`GET`으로 읽는 생성 프로그램 237개가 `[THREAD ERROR]` 줄의 순서만 달랐다
  (stdout·종료 코드·정렬한 stderr는 같고, 그중 94개는 jar 자신의 실행마다 순서가 바뀐다; jar 0.50.0, 2026-11-29).
- **R-CONC-4 시간 경합.** Java의 비동기 타이머 스레드를 "즉시 깨우는 타이머"로 흉내 낸다: 바톤을 쥔 동안
  만기된 sleeper는 다음 선택 때 한꺼번에 READY가 되고(round-robin), 바톤이 비어 있으면 가장 이른
  `(deadline, id)` sleeper 하나가 먼저 받는다. SLEEP 기상과 워커 사건이 수 ms 안에서 경합하는 스크립트는 jar
  자체의 출력이 실행마다 달라지는데, Rust는 그 경합을 한쪽으로 정한다. 가상 시계(`VirtualClock`)에서는
  `Run::poll`이 sleeper 말고는 run을 움직일 것이 없을 때만 `Clock::advance_idle`을 부르므로 blocking·호스트
  작업이 가상 시간을 쓰지 않는다(fixture 132 — SHELL 워커와 `monitor 1000` — 가 그래서 Java 순서대로다). 영향:
  수십 ms 이내의 타이밍에 기대는 스크립트(어느 런타임에서도 이식성이 없다).
- **R-CONC-5 성능: 번갈아 도는 워커의 깊은 재귀.** `multi` 워커들이 번갈아 깊이 재귀하면 재개 한 번의 비용이
  호출 깊이에 비례한다. 다른 워커가 READY인 문장 경계마다 바톤이 넘어가고, 재개된 fiber는 뿌리부터 중첩된 future
  사슬 전체(사용자 호출 한 단계에 boxed future 약 5개)를 다시 poll하므로 재개 한 번이 O(깊이), 재귀 하나가
  O(깊이²)다. jar는 멈춘 virtual thread를 O(1)로 재개한다. 출력은 같고 시간만 다르다. 0.2.0부터 호출 깊이가 Java
  0.47.0처럼 64단계로 묶이므로 이 비용도 묶인다: 워커 4개가 각자 깊이 60의 재귀(단계마다 문장 하나)를 400번 돌면
  Rust 0.41–0.48 s, jar 0.88–0.93 s였고(load average 5–6), 16개의 바쁜 루프가 코어 8개를 모두 차지한 동안(load
  average가 34까지 올랐다)에는 Rust 0.88–0.98 s, jar 0.89–1.02 s로 비슷했다. 워커 하나가 1,600번 돌면 각각 Rust
  56–64 ms, jar 115–130 ms와 Rust 152–176 ms, jar 501–558 ms였다(2026-11-17 21:40–21:48, 8코어 macOS arm64, 스크립트가
  `MILTIME`으로 잰 `multi` 블록의 시간). 병렬 빌드 옆에서는 Rust 쪽 시간이 훨씬 많이 는다: load average 15–40(같은 날
  20:25)에서 같은 스크립트가 Rust 3.6–4.0 s, jar 1.8–2.5 s였다(워커 하나는 Rust 0.4–0.8 s, jar 1.3–2.3 s). Rust의
  시간이 기계의 부하를 더 탄다. 호스트가 상한을 올리면
  (`Engine::set_max_call_depth`) 시간은 0.1.0 때처럼 깊이의 제곱으로 는다: 0.1.0에서 워커 4개가 각자
  `f(N)` = `f(N - 1) + 1`을 돌면 N = 1000 / 2000 / 3000 / 4000에서 Rust 120 ms / 481 ms / 1.14 s / 1.98 s, jar
  0.35.0은 57 / 107 / 140 / 162 ms였다(2026-10-20, load average 약 3). 문장 하나의 비용도 깊이에 비례한다(같은
  0.1.0 측정에서 워커 두 개가 루프 문장 50,000개를 돌 때 호출 깊이 1 / 10 / 100에서 Rust 16 / 50 / 384 ms, jar
  251 / 243 / 259 ms) — 깊이 약 50 아래에서는 Rust가 빠르다. async tree walk의 본성이라(고치려면 stackful 네이티브
  fiber가 필요하다) 문서로 남기고 고치지 않는다.
- **R-CONC-6 SLEEP 마감 시각의 넘침.** 없어짐 (0.2.0): Java 0.42.0의 `Scheduler.wakeAt`도 마감 시각을
  `Long.MAX_VALUE`에서 자르므로(Rust와 같다) `SLEEP(9223372036854775807.0)`과 `SLEEP(9007199254740991)`은 둘 다
  끝나지 않는다(2026-11-17 jar로 확인).
- **R-CONC-7 blocking 작업의 짧은 선행 시간.** 네이티브에서 다른 fiber가 READY일 때 blocking 호출(`ENV`,
  `FILE_*`, `READ_*`, `SHELL`, `HTTP`, blocking 외부 함수)은 먼저 보조 스레드에 최대 200 µs를 준다: 그 안에
  끝난 작업은 바톤을 한 번 넘기고 바로 READY가 되고(wasm32와 같은 순서), 더 오래 걸리는 작업은 전처럼 바톤을
  놓고 BLOCKED가 된다. Java는 빠른 작업을 바톤을 놓은 fiber 자신의 virtual thread에서 즉시 돌리므로 그 순서를
  재현한다(W4a CONC-5 스크립트, 2026-10-20 8코어, CPU만 쓰는 프로세스를 최대 24개 옆에 띄운 경우를 포함한 load
  average 7–37에서 릴리스 빌드 실행의 98.6–98.9%, 디버그 빌드의 96.9–98.3% — 전에는 20회 중 0–3회). 이 순서는
  보조 스레드가 200 µs 안에 CPU를 받아야 나오므로, CPU 과다 할당이 이어지는 동안에는 20회 묶음이 0–10회로
  떨어지기도 한다(최종 검증에서 부하를 준 릴리스 테스트 실행 240회 중 3회, 수정 라운드에서 디버그 묶음 640개 중
  3개). 약 50–200 µs 걸리는 작업은 jar의 순서 자체가 경합이고 Rust는 빠른 작업의 순서를
  고른다. 비용: 작업이 그 시간을 넘기면 형제가 최대 200 µs 늦게 시작한다. 보조 스레드는 run마다가 아니라
  프로세스 전체의 미리 데운 풀이다(유휴 스레드 최대 16개, 각 5 s; run마다 하나를 미리 띄운다).

### 시간대 (R-TIME)

- **R-TIME-1 시간대 결정.** `DATE`/`TIME`의 시간대는 `TZ`, 없으면 `/etc/localtime`(Linux는 Debian의
  `/etc/timezone`을 먼저; TZif v1–v4와 footer 규칙을 직접 파싱), 그것도 없으면 UTC다. JVM은 `/etc/localtime`을
  zone id로 매핑하고, `/usr/share/zoneinfo`에 일치하는 파일이 없는 사본이면 GMT로 간다. JVM이 zone id로 모르는
  `TZ` 값(`EST5EDT,M3.2.0,M11.1.0` 같은 POSIX 문자열, 절대·상대 경로, macOS의 대소문자 변형, `posixrules`)은
  JVM이 시작 때 libc가 준 오프셋으로 고정하고, Rust는 시점마다 계산한다(TZif 파일을 직접 읽거나 POSIX 규칙을
  계산) — "지금"만 쓰는 `DATE`/`TIME`에서는 프로세스가 도는 동안 DST 전환을 지나야만 다르다. 오프셋은 분 단위로
  반올림한다(초가 있는 옛 지방 평균시만 해당: 1900년 서울 +8:27:52는 508). POSIX `TZ` 문자열은 glibc 방식(3글자
  이상의 이름, 또는 영숫자·`+`·`-` 3자 이상의 `<…>`, RFC 8536 v3 규칙 시각)으로 읽으므로 macOS libc(옛 tzcode)가
  받는 일부 손으로 쓴 문자열은 macOS의 JVM과 다르게 풀린다. 캐시: `SystemClock`은 `DATE`/`TIME` 때마다 `TZ` 환경
  변수를 읽고 서로 다른 값마다 프로세스에서 한 번만 해석해 둔다(`coop/tz.rs`, 최대 16개) — JVM이 기본 zone을 한
  번 정하는 것과 같다. 그래서 zone 파일을 나중에 고친 것은 둘 다 보지 못하지만, 임베딩 호스트가 실행 중에 `TZ`를
  바꾸면 Rust는 다음 호출부터 새 zone을 쓰고 JVM은 처음 zone을 유지한다. 규칙의 출처도 다르다: Rust는 운영체제의
  tz 데이터베이스(TZif 파일)를 읽고, JVM은 자기가 아는 zone id의 규칙을 JDK에 든 `lib/tzdb.dat`에서 가져온다.
  그래서 두 데이터베이스의 판이 다르면 그 zone의 `DATE`/`TIME`이 다르다(2026-10-20: JDK 25.0.3은 2026a(그날 저녁
  그 자리에 설치된 25.0.4.1은 2026b), macOS는 2026d라 `TZ=Africa/Casablanca`와 `Africa/El_Aaiun`이 jar에서는 두
  JDK 모두 +01, Rust에서 +00 — jar로 확인; 2026-11-17 25.0.4.1의 jar 0.47.0에서도 같다). 운영체제의 tz
  데이터베이스에는 더 없는 JDK의 `SystemV/*` id 13개는
  예외다: `coop/tz.rs`가 JDK의 오프셋과 규칙을 그대로 가지고 있어 어느 OS에서나 jar를 따른다(25.0.4.1에서도 13개
  모두 같다; W4b-2b 수정 라운드; `tests/coop_clock.rs`가 13개를 JDK의 전환 시각으로 고정한다). 세 글자 id(`EST`,
  `JST`, `PST` 등 `ZoneId.SHORT_IDS` 28개)는 같은 zone으로 풀지만, jar가 프로세스에서 처음 `DATE`/`TIME`을 부를
  때(워커에서도) stderr에 한 번 찍는
  `WARNING: Use of the three-letter time zone ID "EST" is deprecated and it will be removed in a future release`는
  찍지 않는다(`Clock`에는 stderr 경로가 없다). 둘 다 JVM 환경에서 오는 차이라 흉내 내지 않는다.
- **R-TIME-2 ±18:00을 넘는 오프셋.** `TZ=GMT+19`, `GMT+23:59`, `ABC-19`처럼 ±18:00을 넘고 24시간 미만인
  오프셋에서 Java의 `DATE()`/`TIME()`은 `java.time.DateTimeException: Invalid ID for offset-based ZoneId:
  GMT+19:00`이다(최상위는 스택 트레이스, 워커는 `[THREAD ERROR] Runtime Error: Invalid ID for offset-based
  ZoneId: GMT+19:00`; 2026-11-17에도 jar로 확인). `Clock` 계약에 에러 경로가
  없어 Rust는 그 오프셋으로 계산한다. 24시간 이상의 오프셋은 둘 다 UTC다.

### 호스트: HTTP·파일·환경·SHELL (R-HOST)

- **R-HOST-1 네이티브 HTTPS 없음.** 기본 플랫폼(`DefaultPlatform`)의 HTTP는 std만으로 만든 HTTP/1.1 클라이언트라
  `http://`만 된다(순수 Rust TLS 의존을 넣지 않는다는 결정, D6). `https://`도 URL·메서드·헤더 검사 뒤 TCP
  연결까지는 Java처럼 하므로 연결 거부·알 수 없는 호스트·타임아웃 메시지는 같고(기준 JDK 25.0.3의 jar로 확인:
  `HTTP_GET("https://127.0.0.1:1/")`은 둘 다 `HTTP request failed: Connection refused`), 연결된 뒤에는 `ok`
  false, status 0, body `HTTP request failed: https is not supported by the default platform`이다(Java는 TLS
  handshake를 한다). JDK의 다른 프로토콜은 Java와 같다: `jar:` URL은 핸들러의 절대 spec 규칙과 관찰된 두
  `url:jar:` NullPointerException 텍스트를, `file`·`ftp`·`jmod`·`jrt`·`mailto`는 각 연결 생성자의 검사와 그
  밖에는 Java의 `ClassCastException` 텍스트를 내고, 모르는 프로토콜은
  `HTTP request failed: unknown protocol: <p>`다(jar로 확인: `ftp`·`file`·`mailto`·`jrt`·`jar`·`gopher` URL이
  같다). HTTPS가 필요한 임베더는 `PlatformProvider::http_request`를 직접 구현하고([embedding.md](embedding.md)),
  wasm 엔진은 `fetch`라 https가 된다(R-WASM-2). CLI에서는 대안이 없다. 연결 거부 문구는 0.1.0의 기준
  JDK(OpenJDK 25.0.3)의 것이다. 2026-10-20 22:20에 그 자리에 설치된 OpenJDK 25.0.4.1은 — 0.2.0의 jar 확인은 모두 이
  JDK에서 했다 — 거부된 연결의 메시지 끝에 ` (connect failed)`를 붙이므로, 그 JDK의 jar는 `http://`·`https://`의
  모든 거부된 연결(`127.0.0.1`, `localhost`, `[::1]`, `0.0.0.0`; `HTTP_GET`·`HTTP_POST`·`HTTP`, 타임아웃이 있든
  없든)에 `HTTP request failed: Connection refused (connect failed)`를 찍는다(jar로 확인: 3회 모두; 2026-11-17 jar
  0.47.0에서도 같다). Rust와 글루의
  `fetchHttp`는 25.0.3의 `HTTP request failed: Connection refused`다. `No route to host`, `Connect timed out`,
  알 수 없는 호스트, `Connection reset`, `Read timed out`은 두 JDK에서 같다. JDK의 문구라 흉내 내지 않는다:
  25.0.4.1 이후의 jar와 직접 비교하면 닫힌 포트에 연결하는 스크립트마다 이 차이가 보인다. 그런 호출을 담은
  저장된 jar 출력은 25.0.3에서 기록한 `web/test/engine-checks.mjs`의 `HTTP_JAR`뿐이다(역시 25.0.3에서 기록한
  별칭 말뭉치에는 그런 호출이 없고, conformance fixture는 Java 저장소의 기대 출력 파일 그대로라 역시 없다).
- **R-HOST-2 HTTP 요청 헤더.** `User-Agent`는 `ProperTee/<버전>`이다(Java는 `Java/<JDK 버전>` — 기준 JDK에서
  `Java/25.0.3`, 25.0.4.1에서 `Java/25.0.4.1`; 스크립트가 정한 값이 이기고 헤더 위치는 Java와 같다).
  `Connection: close`를 보내고 keep-alive 연결 캐시가 없어 요청과 리다이렉트마다 새 연결을 연다(Java는
  `keep-alive`). 그래서 서버가 보는 연결 수가 다르고, 재사용한 연결이 끊겼을 때 Java가 한 번 재시도하는 일이
  없다(먼저 keep-alive 응답을 준 불안정한 서버에서 Java는 실패하고 Rust는 성공할 수 있다).
- **R-HOST-3 HTTP 세부 동작.** IPv6 zone id는 숫자면 Java처럼 scope id가 되고, 인터페이스 이름은 시스템
  리졸버로 풀며 모르는 이름이나 scope 0이면 호스트를 풀지 못한다(Java는 `NetworkInterface` 조회와
  `deriveNumericScope`). `0.0.0.0`·`::`에는 그대로 연결한다(Java는 `InetAddress.getLocalHost()`로 바꾼다 —
  std에 `gethostname`이 없다). 메서드 대문자화는 로캘과 무관하다(Java는 터키어·아제르바이잔어·리투아니아어
  로캘에서 다르다, 예: `options`). 응답 헤더 순서는 Java `HashMap` 순회 순서를 흉내 내며(작은 표에서 9개가 한
  버킷에 모일 때의 resize 포함), 서로 다른 헤더 이름이 48개를 넘고 한 버킷에 9개 이상 충돌해 트리가 되는
  경우만 다르다. Content-Length보다 더 읽는 Java `MeteredStream`의 동작은 이미 버퍼에 있거나 소켓 읽기 한 번에
  온 바이트에 대해서는 재현하고, `BufferedInputStream.available()`의 타이밍은 근사한다.
- **R-HOST-4 경로와 큰 파일.** `LIST_DIR`·`LIST_DIR_NAMES`에 FIFO를 주면 Rust는 바로 에러 Result
  `Not a directory: <경로>`를 낸다. jar의 `Files.newDirectoryStream`은 디렉터리를 `open(O_RDONLY)`으로 연 뒤
  `fdopendir`하므로 쓰는 쪽이 FIFO를 열 때까지 막혔다가 같은 에러를 낸다(jar로 확인: 0.1.0 때 3회 모두 막힘,
  2026-11-17 jar 0.47.0도 막혔다가 writer가 열자 `Not a directory: ff`) — 쓰는 쪽이 없으면 jar 스크립트는 끝나지
  않는다. JDK 구현에서 오는 차이라 흉내 내지 않는다. NUL이 든 경로는 `Nul character not allowed: <path>`
  에러(Result를 돌려주는 파일 빌트인은 에러 Result, `FILE_LINES`는 런타임 에러)이고 `FILE_EXISTS`는 false다(Java는 잡히지
  않은 `InvalidPathException`으로 죽는다 — 2026-11-17에도 jar로 확인). 호스트 provider가 이름에 NUL이 든 항목을
  돌려주면(기본 `list_dir_matching`이 패턴을 맞추려고 이름마다 경로를 만들 때) Rust는 그 문구의 에러 Result를
  내고, Java는 `Engine.run` 밖으로 같은 예외를 던진다(`builtins_listdir::a_nul_in_a_providers_name_is_an_error_not_a_crash`;
  기대값은 같은 provider로 돌린 jar의 출력). 쌍의 반쪽이 든 경로도 그렇다: jar는 잡히지 않은
  `InvalidPathException: Malformed input or input contains unmappable characters: <path>`로 죽고(종료 코드 1), Rust는
  그 문구의 에러를 낸다(Result를 돌려주는 빌트인은 에러 Result, `FILE_EXISTS`는 false, `FILE_LINES`는 런타임 에러;
  `a_path_holding_half_a_character_is_an_error`). 반쪽이 든 내용은 둘이 같다: 쓰기 빌트인은 아무것도 쓰지 않고
  에러 Result `Input length = 1`이다. `multi`
  워커 안에서는 워커가 `[THREAD ERROR] Runtime Error: Nul character not allowed: <path>`로 실패하고, Rust의
  워커는 에러 Result를 값으로 `done`이 된다: R-GEN-1). 2 GiB를 넘는 파일의 `READ_FILE`은
  `Required array size too large` 에러다(Java는 `OutOfMemoryError`; 버퍼는 Java처럼 파일 크기만큼 미리 잡고,
  잡지 못하면 abort가 아니라 `out of memory` 에러다). 크기를 모르는 원천(크기를 0으로 알리는
  FIFO·파이프·`/dev/zero` 같은 문자 장치)과 읽는 동안 자라는 파일도 Java의 배열 한계 (`Integer.MAX_VALUE - 8` =
  2,147,483,639바이트, 파일 크기가 더 크면 그 크기; `host::default::MAX_ARRAY_SIZE`)에서 같은 에러로 멈춘다:
  `READ_FILE`·`READ_JSON_FILE`은 그만큼 읽은 뒤, HTTP 응답 본문(끝을 알 수 없는
  본문, chunked, 큰 `Content-Length`, 끝나지 않는 trailer 줄)은
  `HTTP request failed: Required array size too large`로 끝난다. CLI에서는 읽기마다 그 읽기의 다른 에러와 같은
  길로 끝난다: 스크립트 읽기(`propertee2 /dev/zero`)는
  `propertee2: cannot read <file>: Required array size too large`를 찍고 종료 코드 1로, DAP 프로그램 읽기는 그
  줄을 `stderr` 출력으로 보내고 `exited`(코드 1)로 끝난다. `-i`·`:load`·`:run`·`:debug`·`:list`는 같은 줄을 찍고
  REPL이 계속된다(입력이 끝나면 종료 코드 0) — 거기서의 다른 읽기 에러와 같다(디렉터리를 주면 jar도 그렇다).
  모듈은 일반 파일일 때만 읽으므로(FIFO나 장치는 둘 다 `Module '<m>' is not a regular file`) 2 GiB를 넘는 파일만
  한계에 닿고, 그것은 런타임 에러 `Cannot read module '<m>': Required array size too large`다. 한계를 넘는 REPL
  입력 줄은 `propertee2: Required array size too large`로 REPL을, DAP 헤더 줄은
  `propertee2: --dap: Required array size too large`로 DAP 서버를 끝낸다(종료 코드 1). 디버거 콘솔의 입력 줄이
  한계를 넘으면 콘솔은 다른 읽기 에러 때처럼 멈춘 실행을 재개하므로(Java의 `debugSession`도 `IOException`이면
  돌아간다) 스크립트의 나머지가 부작용까지 실행된 뒤 REPL의 다음 읽기가 세션을 끝낸다(`PRINT("before")`,
  `debug`, `PRINT("after")`의 `propertee2 -i dbg.tee < /dev/zero`: `before`, `debug at line 2:1`, `after`,
  그다음 `propertee2: Required array size too large`, 종료 코드 1). jar는 거의 같은 곳에서 잡히지 않은
  `OutOfMemoryError`로 죽는다(종료 코드 1 — jar로 확인): `/dev/zero`의 `READ_FILE`과 CLI의 파일
  읽기(`:load /dev/zero`)는 `Files.readAllBytes`의 `Requested array size exceeds VM limit`,
  `/dev/zero`에서 입력을 읽는 REPL, 디버거 콘솔 프롬프트는
  `Required array length 2147483639 + 9 is too large`(그래서 jar는 `after`를 찍지 않는다), 3 GiB 모듈은
  `Files.readString`의 `Required array size too large`다. 그래서 끝없는 원천이 기계의 메모리를 다 쓰지 않는다.
  `READ_LINES`(스펙 v0.43.0부터 Java `LineReader.window`)는 2,147,483,639바이트보다 긴 줄에서 에러 Result
  `line N is longer than 2147483639 bytes`다(Java `LineReader`의 검사가 뜻하는 것). jar는 거기 닿지 못한다: `LineReader.append`가 길이를 `int`로 계산해서, 1 GiB를 넘으면 `line.length * 2`가
  넘쳐 버퍼를 읽기 단위(64 KiB)씩만 늘리며 매번 통째로 복사하고, 2 GiB 가까이에서는 `lineLen + n`이 넘쳐 검사를
  지나 `ArrayIndexOutOfBoundsException`으로 죽는다(`READ_LINES("/dev/zero", 1, 1)`: jar 0.57.0은 20분 동안 6.5 GB를
  쓰고 종료 코드 1, Rust는 0.8초에 위 에러 Result — 2026-12-17 확인. Java 쪽 결함이라 따르지 않는다).
  남는 차이: 개수 없이 부른 `READ_LINES`가 짧은 줄을 끝없이 받으면(`yes`를 파이프로 받은 `/dev/stdin`) Rust는
  메모리가 찰 때까지 줄을 모으고(끝없는 HTTP trailer 줄도 같다), jar는 힙 한계(`-Xmx`, 기본은 물리 메모리의
  1/4)에서 죽는다. 0.56.0 jar까지 있던 `READ_LINES`의 차이 둘은 Java 0.57.0이 `Files.lines` 대신
  `Files.newInputStream` 위의 `LineReader.window`로 읽으면서 없어졌다: 요청한 줄 너머의 잘못된 바이트를 알아차리는
  시점(8,192바이트 디코드 창 — 이제 둘 다 돌려줄 줄만 디코딩한다)과, FIFO를 두 번 열어 첫 writer가 보낸 것을 버리던
  jar의 동작(이제 둘 다 한 번 열어 끝까지 읽는다: `mkfifo ff`에 `printf 'a\nb\nc\n' > ff` 한 번이면
  `READ_LINES("ff")`는 둘 다 `[ 'a', 'b', 'c' ]` — jar 0.57.0으로 확인, 2026-12-17).
- **R-HOST-5 환경 변수.** `ENV`는 실행 시점의 프로세스 환경을 읽는다(Java는 JVM 시작 때의 사본). 임베딩
  호스트가 실행 중에 환경을 바꿀 때만 다르다.
- **R-HOST-6 SHELL 실행 실패 메시지.** `/bin/sh`를 띄우지 못할 때의 메시지는 macOS JDK 25에서 관찰한
  `Cannot run program "/bin/sh" (in directory "<cwd>"): Exec failed, error: N (<strerror>) `(끝 공백 포함)를
  모든 Unix에서 쓴다. Linux JDK의 문구와는 다를 수 있다. exec 전에 자원이 바닥나면(예: 열린 파일 수 한도 120에서
  `SHELL` 150개를 동시에) jar는 JDK spawn helper의 문구를 내고, 그 문구는 실행마다 다르다:
  `Cannot run program "/bin/sh": ` 뒤에 `Bad file descriptor, error: 24 (Too many open files) ` 또는
  `Failed to exec spawn helper: pid: <pid>, signal: 6, error: 0 (none) `가 오고
  `Possible reasons:`·`Possible solutions:` 아홉 줄이 붙는다(jar 8회 중 7회와 1회). Rust는 이때도
  `Exec failed, error: 24 (Too many open files) `다. exec 자체가 실패하면(예: 2 MB 명령의
  `Argument list too long`) 둘이 같다. JDK에서 오는 차이라 흉내 내지 않는다.
- **R-HOST-7 SHELL 프로세스 기다리기.** `SimpleTaskRunner`의 시간 제한 없는 대기는 `try_wait`를 1–20 ms
  간격으로 확인하고 출력 파이프가 닫히면 일찍 깬다(Java는 블로킹 reaper를 쓴다 — std의 `Child::wait`는 kill이
  기다리는 동안 독점 접근이 필요하다). 시간 제한이 있는 대기는 Java의 50 ms 잠-확인 루프 그대로다. 비용: 짧은
  `SHELL` 하나에 약 3.3 ms. 내놓았거나 종료했거나 runner가 drop될 때 아직 도는 자식은 백그라운드 스레드가
  거둬 좀비가 되지 않는다(Java에서는 JVM reaper가 한다). stdin 파이프는 Java처럼 프로세스가 끝날 때까지 열려
  있다. 시간만 다르다. 하나 더: 셸이 끝난 뒤에도 출력 파이프를 쥔 백그라운드 자식의 출력은, Rust에서는 언제나
  셸이 끝난 뒤 500 ms 안에 쓴 만큼 결과에 들어가고 `--show-shell`에도 보인다. jar는 JVM의 첫 `SHELL` 호출에서만
  셸이 끝나자마자 파이프를 닫아 그것을 잃는다(자식의 `echo`는 EPIPE로 실패한다). 두 번째 호출부터는 Rust와 같다:
  `SHELL("echo start; (sleep 0.1; echo late) &")`의 값은 jar의 첫 호출에서 `start`, 그다음 호출들과 Rust에서는
  `start` 다음 줄에 `late`다. 이 첫 호출의 차이는 jar 안의 경쟁이라 따르지 않는다(0.3.0 검증에서 찾음, jar 0.50.0으로
  확인, 2026-11-29). 영향: 출력을 쓰는 백그라운드 작업을 남기고 끝나는 명령.
- **R-HOST-8 musl 빌드의 오류 문구.** musl 정적 Linux 빌드는 musl과 문구가 다른 errno 72개에 glibc의
  `strerror` 문구(glibc JDK에서 jar가 찍는 것)를 쓴다(`host/default/nio.rs`의 `glibc_text`; x86, x86_64, arm,
  aarch64, riscv, s390x, loongarch64만). 그 문구는 Java의 `UnixException`이 만드는 메시지에 그대로 들어간다: CLI와
  `FILE_LINES`의 `<path>: <strerror>`, 그리고 0.2.0부터 Result를 돌려주는 파일 빌트인이 이유를 앞에 붙여 찍는
  `<strerror>: <path>`(Java `FileErrors.message`, 스펙 v0.27.0). glibc 표에 없는 코드(41, 58, 133 초과 — 시스템
  호출이 돌려주지 않는다)는 여전히 musl의 `No error information`이고 glibc는 `Unknown error N`이다. musl
  JDK(Alpine)에서는 jar 자신이 musl 문구를 찍는다. 그중 11개 문구는 glibc 호스트에서 확인하지 못했다(glibc
  Linux에서 `cargo test -p propertee-core --lib nio`가 확인한다). 파일 패키지의 jar 비교(2026-11-17)는 macOS에서만
  했다: Linux의 glibc·musl 문구, `ENOTDIR`와 `EACCES`가 겹치는 경로에서 어느 쪽이 먼저인지, `chattr +i`로 만든
  `EPERM`, UTF-8이 아닌 파일 이름(Java의 `sun.jnu.encoding`)은 Linux에서 아직 보지 않았다(m9-decisions (d)3·4).
- **R-HOST-9 `LIST_DIR` 패턴 안의 `\p{…}`·`\N{…}`.** `LIST_DIR`·`LIST_DIR_NAMES`의 패턴은 Java의 glob
  매처(`getPathMatcher("glob:" + pattern)`: `sun.nio.fs.Globs.toUnixRegexPattern`이 바꾼 식을
  `java.util.regex.Pattern`이 컴파일한 것)를 옮긴 `host::Glob`이 맞춘다 — 받아들이는 패턴, 거부하는 패턴과 그
  문구, 이름마다의 매치 여부가 jar와 같다(macOS에서는 macOS JDK처럼 정준 등가로, 그 밖에서는 Linux JDK처럼 그것
  없이; 정규식 엔진은 쓰지 않는다). 이 항목과 R-HOST-10–13은 glob이 말하는 것과 다르게 읽히거나 Java가 끝까지
  가지 못하는 패턴이다. 역슬래시로 끝나는 범위 뒤에 온 `\p{…}`, `\P{…}`, `\pL`, `\N{…}`(`[A-\\p{Lu}]` 같은
  패턴)은 Java의 식에서 유니코드 속성이나 문자 이름이 되어 jar는 거기에 맞는 이름을 나열하고, Rust는 그 표를
  옮기지 않아 늘 에러 Result다(`Unknown character property name {…}`, `Unknown Unicode property {…}`,
  `Unknown character name [name]`). 파일 패키지의 종단 간 비교에서 다른 22개가 모두 이 갈래였다.
- **R-HOST-10 결합 문자가 많이 붙은 패턴(macOS).** 정준 등가로 맞출 때 클래스 밖의 문자 하나에 결합 문자가
  12개를 넘게 붙은 패턴은 jar에서 `OutOfMemoryError: Pattern too complex`로 run이 끝나고(종료 코드 1), Rust에서는
  그 패턴의 문법 에러를 담은 에러 Result다(`Pattern too complex`).
- **R-HOST-11 정준 형태가 아주 많은 묶음(macOS).** 정준 형태가 50,000개를 넘는 문자 묶음이 든 패턴은 Rust에서
  에러 Result(`Pattern too complex`)이고, jar는 그런 패턴을 컴파일하느라 결합 문자 8개에서 10.7 s가 걸리고
  9개부터는 끝나지 않는다.
- **R-HOST-12 Java의 스택보다 깊은 패턴 중첩.** Java는 패턴을 재귀로 파싱하다 스택이 다하는 곳(클래스나 그룹
  수천 겹)에서 `Stack overflow during pattern compilation`을 내고, 빌트인의 검사를 지난 패턴도 디렉터리 스트림이
  몇 프레임 더 깊은 곳에서 다시 컴파일하다 잡히지 않은 `PatternSyntaxException`으로 run을 끝낼 수 있다. Rust에서는
  클래스와 그룹이 상한 없이 중첩된다: glob의 클래스 안에 중첩된 클래스는 닫히지 않으므로 둘 다 에러지만(`[A-[]`를
  100–3,000번 중첩하면 둘 다 `Unclosed character class`), 그만큼 깊이 중첩된 그룹은 Rust에서 닫혀 있으면 받아들여
  맞추고 닫히지 않았으면 `Unclosed group`이다.
- **R-HOST-13 매치할 때의 아주 긴 패턴.** Java는 이름을 재귀로 맞추므로 `*` 30,000개의 패턴은
  `StackOverflowError`로 run을 끝내고(종료 코드 1) `*a*a*a*…b`는 지수 시간이 걸린다. Rust는 둘 다 끝까지 맞춘다.
  확인(파일 패키지, 2026-11-17, jar 0.47.0): `LIST_DIR_NAMES`·`LIST_DIR`로 디렉터리 네 개에 무작위 패턴 19,997개
  (약 2,780만 번의 이름 판정; jar를 죽이는 3개는 따로 두었다)를 돌려 R-HOST-9의 22개 말고 모두 같았고, JDK의
  `Pattern`에 직접 물은 410,168개 패턴·45,513,087번의 판정(플래그 없이와 `CANON_EQ`로)과 JDK의 문법 에러 문구
  26가지도 R-HOST-9–13의 갈래 말고 모두 같았다.

- **R-HOST-14 파일 인코딩은 여섯 개.** 없어짐 (스펙 v0.44.0): 0.8.0까지 이 런타임은 여섯 인코딩을 JDK의 이름과 별칭
  52개와 `CP949`로 받고, Java 0.57.0·0.58.0은 JDK의 charset 중 ASCII를 ASCII로 쓰는 것을 모두(백 개쯤) 받았다.
  스펙 v0.44.0이 목록을 닫아 두 런타임 모두 여섯 인코딩을 스펙의 이름 열한 개로만 받는다(이 절 위의 v0.44.0 절).

### 디버거와 임베딩 API (R-DBG, R-API)

- **R-DBG-1 디버거 안의 평가는 세상을 멈춘 채 돈다.** 멈춘 곳에서 평가하는 코드(`debug>`에서 `:` 명령이 아닌
  입력, DAP
  `evaluate`, `DebugFrame::eval`)는 인라인 coop handle에서 돌며 다른 논리 스레드에 바톤을 넘기지 않는다:
  `yield`는 중단만 확인하고, `SLEEP`은 스레드를 재우거나 가상 시계를 건너뛰고, blocking 빌트인과 호스트
  작업은 그 자리에서 끝까지 돈다. 스레드나 monitor를 시작할 `multi`는 그 multi 문 위치의 런타임 에러
  `multi cannot run while the program is paused in the debugger`다. 이 에러는 multi의 `limit`와 monitor 간격
  검사(스펙 v0.37.0부터 둘 다 setup 전에 한다), setup 단계가 돈 뒤에 나므로 그 출력과 에러는 jar와 같고, 워커
  id를 받기 전에 난다(`rust_specific::debugger_eval_rejects_a_multi_that_would_start_threads`가 고정한다). 스레드도
  monitor도 없는 `multi`는 jar처럼 돌고 빈 결과 컬렉션을 대입한다. Java는 평가 코드가 멈춰 있는 동안 다른 fiber를
  돌리므로 그런 multi의 스레드와 monitor도 돌린다. 영향: 디버거에서 SLEEP·multi를 부르는 경우, 그리고 워커의
  `debug>` 프롬프트에서 루프나 blocking 빌트인, 또는 블록이나 그 자리에서 부른 함수 안의 `debug` 문(`if true then
  debug end`, `debug`가 든 함수의 호출)을 실행하는 경우 — Rust에서는 그것이 바톤을 넘기지 않고 돌아 그동안 다른
  워커가 돌지 않고, jar에서는 다른 워커가 돌며 그 워커들은 자기 `debug` 문을 멈추지 않고 지나간다. 0.2.0의 검증
  라운드가 jar의 REPL과 비교한 세션 1,050개 중 다른 59개는 모두 이 항목의 차이였고, 0.3.0 검증의 세션 710개 중
  다른 3개는 블록·함수 안의 `debug`라는 세 번째 경우였다(jar 0.50.0으로 확인, 2026-11-29).
- **R-DBG-2 monitor 안의 중첩 multi에서 quit.** `monitor` 반복 안에 중첩된 `multi`의 워커에서 디버거
  quit하면 Rust는 run을 중단으로 끝낸다(`EngineError::Aborted`; REPL은 `propertee2: Run aborted`를 찍고
  계속). Java는 monitor의 virtual thread가 잡히지 않은 `DebugQuit`으로 죽고 REPL도 잡히지 않은 `AbortError`로
  종료 코드 1로 죽는다(REPL로 확인).
- **R-DBG-3 표시할 수 없는 값.** `:vars`, `:globals`, 에코, `f returned` 줄에서 값을 표시할 수 없으면(예: 파일을
  읽을 수 없게 된 `FILE_LINES` 배열) 콘솔에 `Runtime error: …` 줄을 찍고 계속한다. Java는 예외가 핸들러 밖으로
  나가 그 정지 지점에서 run이 실패한다.
- **R-API-1 평가 중의 중단.** `DebugFrame::eval`이 도는 동안 run이 중단되면 eval은 핸들러에
  `EvalError::Runtime("Run aborted")`를 돌려주고, 핸들러가 돌아온 뒤 중단이 run을 푼다. Java는 `AbortError`가
  핸들러를 뚫고 나간다. spec v0.39.0부터 평가한 코드가 그 스레드의 멈춤(`STOP_THREAD`·`KILL_THREAD`, 그 코드가
  스스로 부른 것도)을 만나도 같다: eval은 `Thread stopped`(`Thread killed`)를 돌려주고, 그 뒤의 eval도 실패하며,
  핸들러가 돌아오면 멈춤이 이어진다 — 그 사이 run이 중단되면 중단이, 핸들러가 quit하면 quit이 이긴다(Java는
  중단을 스레드의 멈춤보다 먼저 본다). `DebugFrame::unwinding`이 그때 true여서, CLI의 `debug>` 콘솔은 그 자리에서
  정지를 끝낸다: jar의 콘솔이 멈춤의 예외로 빠져나가는 것과 같아, 남은 입력은 run 뒤의 프롬프트가 읽는다
  (`crates/propertee-cli/tests/repl.rs`의 `a_stop_met_by_code_evaluated_at_the_debug_prompt_ends_the_break`가 jar와
  같은 기록으로 고정).
- **R-API-2 panic하는 호스트 코드.** 네이티브에서 panic한 외부 함수는 `Result.error(<panic 메시지>)`가 되고,
  `register_builtin`으로 등록한 호스트 빌트인의 panic은 그 호출 위치의 런타임 에러 `<panic 메시지>`라 스크립트의
  `onerror`가 받는다(Java가 외부 함수와, 0.46.0부터 호스트 빌트인의 `RuntimeException`을 다루는 방식). 그 밖의
  `blocking` 작업(예: 플랫폼 메서드) 안의 panic은 보조 스레드에서
  잡았다가 fiber가 바톤을 다시 잡을 때 다시 던진다(`resume_unwind`; 중단된 run이면 중단이 이긴다 — Java의
  `finally { reacquire }`). Java는 같은 지점에서 `RuntimeException`을 다시 던진다. Rust에서 에러는 값으로
  전달되고 panic은 호스트의 버그다. wasm은 `panic = "abort"` 빌드라 그 run이 트랩으로 끝난다.
- **R-API-3 세션.** 세션은 한 번에 스니펫 하나만 돈다: 실행 중에 `start_eval`을 또 부르면
  `Another snippet of this session is still running` 에러다. `Session::globals()`는 스니펫 사이의 상태다(poll로
  돌리는 스니펫이 도는 동안에는 비어 있고, 그동안의 `set_global`은 사라진다). 세션의 import에서 alias 충돌이 여럿일
  때 고르는 에러의 차이는 없어졌다: Java도 스펙 v0.47.0부터 import 순서대로 본다(전에는 `Map.copyOf` 순서라 정해져
  있지 않았다).
- **R-API-4 끝나지 않은 run.** `Execution::finish`를 `Step::Done` 전에 부르거나 끝나지 않은 `Execution`·
  `SessionEval`을 drop하면 run을 중단하고(세션 latch가 아니라 그 run 자신의 abort handle이라 세션은 계속 쓸 수
  있다; `on_abort` 콜백이 돌고 실행 중인 SHELL 작업은 kill된다) 버린다. `finish`는 `EngineError::Aborted`를
  돌려준다. wasm32에서 동기 `Engine::run`은 호스트를 기다리는 run을 중단한다. Java에는 해당하는 것이 없다
  (`Coop.run`은 모든 fiber가 끝날 때까지 막힌다).
- **R-API-5 Rust API의 세부 규칙.** 스크립트에는 보이지 않고 임베더만 보는 것: 쌍의 반쪽을 담은 문자열을 호스트는
  Java의 UTF-8 인코더가 쓰는 텍스트(반쪽마다 `?`)로 읽는다 — `Value::as_str`와 `Display`(외부 함수가 받은 인자도),
  `PRINT`의 줄, 에러 메시지, HTTP 요청 — 반면 Java 호스트는 그 `String`의 UTF-16 단위를 그대로 받는다. 정확한
  단위는 `Value::as_text()`의 `Text::utf16()`이 준다(예: 외부 함수가 받은 `SUBSTRING("😀", 1, 1)`의 `as_str()`은
  `"?"`, `utf16()`은 `0xD83D` 하나다). 반쪽이 든 경로나 내용은 플랫폼 provider에 닿지 않는다(파일
  빌트인이 그 전에 에러로 끝난다 — R-HOST-4). 기본 플랫폼의 파일 에러는
  Java의 예외를 흉내 낸 `io::Error`라 `raw_os_error()`가 `None`이다. 경로가 있는 에러(`host::default::path_error`)는
  그 파일을 담은 `host::FileError`를 품는다(Java의 `FileSystemException`): `to_string()`은 Java의
  `getMessage()`(`<path>` 또는 `<path>: <strerror>`)이고, 스크립트가 받는 문구는 `host::file_error_message`가 이유를
  앞에 붙인 것이다(`No such file or directory: <path>`). 열린 파일의 읽기·쓰기 에러(`host::default::io_error`)는
  경로 없는 문구다. EPERM의 `ErrorKind`는 `Other`다: Java에서 `AccessDeniedException`이 아니므로 std처럼
  `PermissionDenied`로 두지 않는다(EACCES만 `PermissionDenied`). 스크립트의 문구는 둘 다
  `Operation not permitted: <path>`다(`chflags uchg`로 만든 EPERM을 2026-11-17 jar로 확인). `BuiltinsConfig`의
  `file_lines_load_limit`·`file_lines_max_line`을 0으로 주면 기본값(64 MiB / 16 MiB)이다(`Engine::set_file_lines_limits`는
  Java처럼 0 이하면 현재 값을 유지한다). `Async`로 등록한 빌트인을 `Builtins::invoke`로 동기 호출하면
  `'<name>' must be invoked through the Coop runtime`(Java `Builtins.call()`의 메시지)이다.
  `builtin::http::build_request`는 직렬화할 수 없는 본문(너무 크거나 읽을 수 없는 `FILE_LINES` 배열)을 에러
  Result로 돌려주고, 카탈로그는 Java의 위치 없는 런타임 에러를 유지하는 `try_build_request`를 쓴다.
- **R-API-6 세션이 거부하는 프로퍼티.** Infinity나 NaN이 든 프로퍼티(스펙 v0.36.0)를 받은 `Engine::start`·
  `Engine::run`·`Engine::execute`는 Java처럼 실행 전에 실패한다(`rates.2 is Infinity, which ProperTee numbers
  cannot represent`, 위치 없음). `Engine::session`은 실패할 수 없는 생성자로 두었으므로 그런 세션은 만들어지고,
  그 세션의 모든 평가가 같은 에러로 실패한다(`EngineError::Runtime`). Java의 `Engine.Session` 생성자는 그 자리에서
  던진다. 스크립트에는 보이지 않고, 세션을 만드는 시점에 에러를 기대한 임베더만 다르게 본다(m9-decisions (g)).
- **R-API-7 스레드 관찰자.** `Engine::set_thread_observer`(`interp::ThreadObserver`, 0.10.0)는 Java
  `Interpreter.ThreadObserver`를 옮긴 것이다. Java는 그것을 v1 façade만 달고(`Engine`에는 없다), 이 런타임은 엔진에
  단다. 부르는 때와 값은 같다: 블록이 워커를 모두 알릴 때(`created`), 워커가 끝날 때 한 번(Java `completed`·`error`·
  `stopped`가 `ended`의 `ThreadEnd` 하나로; Java가 `error`로 알리는 중단과 디버거 quit은 `Aborted`), `PROGRESS`마다
  (`progress`, 메인 스레드는 0). 다른 것 둘: `ThreadInfo.parent`는 그 블록을 실행하는 스레드(monitor 본문이면 그
  블록을 실행하는 스레드)인데 Java의 `created`는 `parentId`로 늘 0을 받는다. 그리고 관찰자가 받는 값(`progress`의 값,
  `ended`의 `Done`·`Stopped` 값)은 관찰자만의 사본이다 — Java는 런타임이 보관한 사본과 엔트리 값 자체를 넘기므로
  관찰자가 그 안의 `FILE_LINES` 배열을 읽으면 스크립트의 것도 읽힌다(0.10.0의 Rust도 그랬다, m9-decisions (q) 9).
  스크립트에는 보이지 않는다(m9-decisions (q) 2).

### CLI·REPL·DAP (R-CLI, R-DAP)

- **R-CLI-1 버전 문자열.** `propertee2 --version`은 `propertee2 0.3.0 (macos|gnu|musl-static|<os>)`이다(Java는
  `propertee2 0.50.0`; jar로 확인, 2026-11-29). 번호는 이 crate의 버전이고 괄호 안은 빌드 종류다(그 밖의
  대상에서는 OS 이름, `std::env::consts::OS`). REPL 배너도 같은 번호를 쓴다(빌드 종류 없이).
- **R-CLI-2 인코딩과 로캘.** 출력은 항상 UTF-8이다. Java는 로캘 문자셋으로 인코딩하므로 `LANG=C`에서 비 ASCII를
  `?`로 찍는다. 명령줄 인자도 항상 UTF-8로 디코딩한다(JDK 런처는 `sun.jnu.encoding`을 쓴다: macOS와 UTF-8
  로캘에서는 UTF-8이지만 Linux에서는 로캘 문자셋, 예: `LANG=C`면 ASCII). 인자·REPL stdin·DAP 본문은 JDK의 UTF-8
  디코더와 같은 대체 규칙으로 읽는다. REPL의 `:list`와 `debug>`의 `:list`(0.3.0)가 찍는 줄 번호도 로캘과
  상관없이 ASCII 숫자다. jar는 `String.format("%Nd…")`로 찍으므로 JVM 기본 로캘의 숫자를 쓴다(`ar_EG`는 `١`,
  `fa_IR`은 `۱`, `mr_IN`은 `१`; `th_TH`와 `ko_KR`은 ASCII — jar로 확인, `debug>`의 `:list`는 jar 0.50.0으로
  2026-11-29). JVM 환경에서 오는 차이라 흉내 내지 않는다(JVM은 기본 로캘을 macOS에서는 `LANG`이 아니라 시스템의
  언어·지역 설정에서, Linux에서는 로캘 환경 변수에서 가져온다).
- **R-CLI-3 `PROPERTEE_STACK_MB`.** Rust에만 있는 설정: 엔진 전용 스레드를 포함한 모든 인터프리터 스레드의
  스택을 MiB로 정한다(기본 64, 최소 4). 1–3은 stderr에 `propertee2: PROPERTEE_STACK_MB=<v> is below the minimum
  of 4 MiB; using 4`를 찍고 4 MiB, 잘못된 값(0, 숫자가 아닌 값)은 `propertee2: ignoring PROPERTEE_STACK_MB=<v>
  (not a positive number of MiB); using 64`를 찍고 64 MiB를 쓴다. 기본 64 MiB는 깊이 상한 64에 넉넉하다. 스택이
  작으면 단계마다 깊게 중첩된 재귀가 64단계 전에 같은 깊이 에러로, 닿은 깊이를 이름 삼아 멈춘다
  (`Function calls exceeded maximum depth (N). …`; R-VAL-2).
- **R-CLI-4 `-p`의 깨진 JSON.** 없어짐 (0.2.0): Java 0.44.0도 `-p`의 깨진 JSON을 사용법 에러로 거부한다 —
  `propertee2: -p value is not valid JSON: Invalid JSON: …`와 사용법 텍스트, 종료 코드 2로 둘이 같다(표현할 수
  없을 만큼 큰 수는 `propertee2: -p value: props.a is a number too large to represent`, 종료 코드 2; `-p` 652개를
  jar와 비교해 모두 같았다, 2026-11-17).
- **R-CLI-5 시그널.** SIGINT·SIGTERM·SIGHUP을 받으면 JVM은 128+n(130, 143, 129)으로 정상 종료하고, Rust
  프로세스는 그 시그널로 죽는다(시그널 핸들러에는 unsafe 코드나 libc가 필요하다). 셸의 `$?`는 같고,
  `WIFSIGNALED`를 보는 부모 프로세스만 차이를 본다.
- **R-CLI-6 터미널의 미리 입력한 Ctrl-D.** 터미널에서 완성된 줄과 Ctrl-D를 한 번에 붙여 넣으면 Java REPL은
  입력 끝을 삼키고 `pt>`에서 계속 기다리고(`StreamDecoder`가 `available() > 0`인 동안 읽고, macOS는 대기 중인
  VEOF를 센다), Rust REPL은 터미널 줄을 한 번에 하나씩 읽어 끝난다(pty에서 3회 모두 재현). 고치려면
  `ioctl(FIONREAD)`가 필요하다. 파이프와 파일 입력은 입력 끝이 유지되므로 같다.
- **R-CLI-7 특수한 경로.** REPL의 `:load`/`:run`/`:debug`/`:list` 경로에 NUL이 있으면 Java는
  `InvalidPathException`으로 죽고(종료 코드 1, 이후 아무것도 돌지 않는다), Rust는 `propertee2: cannot read
  <path>: Nul character not allowed: <path>`를 찍고 계속한다(`rust_specific::absurd_repl_paths_are_ordinary_errors`).
  `-i`의 스크립트 경로가 `/`로 정규화되면(`-i /`, 최상위 디렉터리에서 `-i ../..`) Java는 모듈 루트가 null이라
  `NullPointerException`으로 죽고, Rust는 `/`를 모듈 루트로 써서 `cannot read /: Is a directory`를 찍고 REPL을
  계속한다. `moduleRoot` 없이 `program`이 `/`인 DAP launch도 Java는 NPE 메시지로 실패하고 Rust는 launch에
  성공한 뒤 읽기 에러로 종료 코드 1이다.
- **R-CLI-8 열린 파일 수 한도.** HotSpot의 `MaxFDLimit`처럼 CLI는 시작할 때 `RLIMIT_NOFILE`의 soft 한도를
  올린다(Linux: soft = hard, macOS: min(hard, 0x100000)) — 동시에 도는 `SHELL`이 디스크립터를 다 쓰지 않고, 자식이
  올린 한도를 물려받는다. macOS에서 시작 한도 13가지 조합에 jar와 같음을 쟀다. 64비트 macOS와 일반 리소스
  번호를 쓰는 64비트 Linux에서만 하고, 다른 Unix 대상은 물려받은 한도를 그대로 둔다. HotSpot의 macOS 대안
  (`setrlimit`가 거부하면 `OPEN_MAX`)은 소스대로 구현했지만 관찰할 수 없었다. CLI의 유일한 `unsafe` 예외가 이
  호출이다(`rlimit.rs`).
- **R-CLI-9 `--result-only`에서 핸들러가 돌려준 Infinity.** `--result-only`로 돈 run이 실패하면 결과는 `onerror`
  핸들러가 돌려준 값인데, 그 값에 Infinity가 들어 있으면(스크립트가 그런 수를 만드는 길은 double 범위를 넘는 소수
  리터럴뿐이다 — R-VAL-7) jar는 stderr에 `Runtime error: …` 줄을 찍은 뒤 그 값을 검사 없이 JSON으로 쓰다 잡히지
  않은 `TeeFormat$NotJsonException: JSON cannot represent Infinity`(`Main.run`, `Main.java:171`)로 죽는다(종료 코드
  1). Rust는 같은 첫 줄 뒤에, 끝까지 간 run의 결과를 거절할 때와 같은 줄
  `propertee2: the result is Infinity, which JSON cannot represent`를 찍는다(종료 코드 1; 중첩된 값이면
  `propertee2: the result contains Infinity at result.2, which JSON cannot represent`). 핸들러 없이 끝까지 간
  run의 결과(최상위 `return x`)는 둘 다 그 거절 줄이다. 예: `onerror do` / `return 1<0 400개>.0` / `end` /
  `q = 1 / 0`(2026-11-17 jar로 확인; `crates/propertee-cli/src/script.rs`). `--show-result`(Java 0.55.0)도 같은
  값을 덧붙이므로 같다: 출력과 `Runtime error:` 줄은 stdout에 그대로 나오고, 그 뒤 jar는 죽고 Rust는 거절 줄을
  stderr에 찍는다(2026-12-11, 0.55.0과 코드가 같은 Java 작업 트리로 빌드한 jar로 확인). Java 0.58.0부터
  `--show-result`가 도는 REPL 세션(`-i`·`:run`·`:debug`)과 `--dap`도 같다: jar의 REPL은 `Repl.evalAndReport`에서 같은
  예외로 죽고(종료 코드 1, 뒤의 입력은 돌지 않는다), DAP 서버는 스크립트 스레드가 죽어 `exited`·`terminated`
  이벤트를 보내지 않는다. Rust는 REPL에서 거절 줄을 stderr에 찍고 세션을 계속하며, DAP에서는 그 줄을 category
  `stderr`의 output 이벤트로 보낸 뒤 실패의 종료 코드 1로 끝난다(2026-12-17 jar 0.58.0으로 확인; 핸들러 없이 끝까지
  간 스크립트의 결과는 둘 다 거절 줄이다).
- **R-CLI-10 `--check`.** 없어짐 (Java 0.54.0): 0.6.0에서 Rust에만 있던 옵션(2026-12-05 사용자 요청)을
  propertee2-java 0.54.0(`622ce4b`)이 `Main.check`·`Engine.check`로 옮겨 가 사용법 텍스트까지 같아졌다. 0.6.0은
  CLI 테스트를 jar에 대고 돌릴 때 jar의 사용법에 이 옵션의 줄을 넣고 비교했는데, 이제 그 보정 없이 같다.
  `crates/propertee-cli/tests/check.rs`도 jar에 대고 돈다. fixture·생성 프로그램·말뭉치·망가뜨린 fixture 사본 2,653개에서
  Rust와 jar 0.54.0의 `--check`가 종료 코드·stdout·stderr까지 같았다(2026-12-05).
- **R-CLI-11 `--lsp`.** Rust에만 있는 옵션(2026-12-18 사용자 요청 — flatcode에서 쓰도록): stdin/stdout 위의 Language
  Server Protocol 서버(진단, 시맨틱 토큰, 자동완성, 함수 파라미터 안내, hover, 정의로 이동, 포맷팅; README의
  Editors). jar는 `propertee2: unknown option: --lsp`와 사용법, 종료 코드 2다. 사용법 텍스트에 이 옵션의 줄 다섯이
  늘어, CLI 테스트를 jar에 대고 돌릴 때는 jar의 사용법에 그 줄을 넣고 비교한다(`tests/common/mod.rs`의
  `with_our_usage`; `cli::usage_text_is_javas_and_lsp`는 그 줄을 빼면 Java의 텍스트임을 본다). 진단의 에러는
  `--check`와 같은 판정이고(`Engine::check`; 다만 모듈 루트를 주지 않고 `util/report.tee`처럼 모듈인 파일을 열면 그 import를
  문서의 디렉터리가 아니라 `util`이 들어 있는 디렉터리에서 찾는다 — `--check`에는 `--module-root`로 그 디렉터리를 준 것과 같다), 경고(없는 대문자 함수)는 플레이그라운드의 `pt_validate`와 같은
  검사(코어의 `parser::lint`)다. 포맷팅은 flatcode의 Format과 같은 글을 내고(flatcode의 `format.rs`를 그대로 컴파일한
  것과 대조), 정의로 이동은 런타임의 스코프 규칙을 따른다(m9 (s)). `tests/lsp.rs`는 jar에 대고는 건너뛴다.
- **R-DAP-1 응답 순서.** `continue`·`next`·`stepIn`·`stepOut`의 응답은 언제나 스크립트를 재개하기 전에 보낸다.
  Java는 재개한 뒤 다른 스레드에서 응답하므로 다음 이벤트가 응답보다 먼저 올 수 있다. Rust는 Java가 낼 수
  있는 순서 중 가장 흔한 하나로 고정되어 대화 기록이 결정적이다.
- **R-DAP-2 깨진 프레임.** 숫자가 아니거나 범위를 넘는 `Content-Length`(`For input string: "abc"`), JSON이 아닌
  본문(Java의 파서와 같은 `Invalid JSON: …` 문구와 위치 — 0.2.0부터 둘 다 RFC 8259대로 읽는다), 객체가 아닌
  본문(`DAP message is not a JSON object` — 본문 `null`은 빈 객체라 Java 0.53.0처럼 `type`이 없는 메시지로
  건너뛴다), 그리고 응답에 되돌려 써야 할 `seq`나 `command`에 표현할 수 없을
  만큼 큰 수가 든 요청(`JSON cannot represent Infinity`)은 stderr 한 줄 `propertee2: --dap: <이유>`와 종료 코드
  1이다. Java는 같은 예외의 스택 트레이스와 종료 코드 1이다(`rust_specific::malformed_dap_frames_exit_one`;
  응답하지 않는 메시지에 든 그런 수는 둘 다 그냥 지나간다).
- **R-DAP-3 멈춘 상태의 disconnect.** 멈춘 동안 `disconnect`나 입력 끝이 오면 Rust는 출력을 닫고 멈춘 run을
  quit한 뒤(`DebugQuit`로 풀며 더는 문장을 실행하지 않는다) 바로 종료한다. Java는 데몬 스크립트 스레드를 JVM이
  끝날 때까지 막아 둔다. 둘 다 더는 아무것도 쓰지 않고 스크립트 코드도 돌지 않는다.
- **R-DAP-4 launch 인자의 소수.** launch 인자의 정수가 아닌 숫자는 `Double.toString`처럼 문자열로 바꾸되 Rust의
  최단 왕복 자릿수를 쓴다. JDK의 짝수 반올림과 두 자리 subnormal 규칙은 따르지 않는다(극단값 몇 개만 해당).
- **R-DAP-5 비정상적인 요청 순서.** program 없는 launch 뒤의 `setBreakpoints`처럼 Java가 NullPointerException으로
  실패하는 요청 순서에도 Rust는 정상 응답한다.
- **R-DAP-6 진행 이벤트.** `initialize` 인자에 `supportsProgressReporting: true`를 준 클라이언트(VS Code가 그렇다)에게
  Rust 서버는 스레드의 `PROGRESS`(스펙 v0.45.0)를 DAP 진행 이벤트로 보낸다(사용자 요청, 2026-12-18 — flatcode 같은
  호스트가 외부 런타임으로도 받도록). `PROGRESS`를 주는 스레드마다 진행 하나 `thread-<DAP 스레드 id>`(메인 스레드는
  `thread-1`, 워커 N은 `thread-<N+1>`): 첫 호출이 `progressStart`(제목은 블록의 결과 컬렉션에서의 키, 메인 스레드는
  `main`; monitor 본문의 호출은 그 블록을 실행하는 스레드의 것), 메시지가 바뀐 호출은 `progressUpdate`(같은 메시지는
  보내지 않는다), 스레드가 끝나면 `progressEnd` — 메인 스레드의 것과 아직 열린 것은 스크립트가 끝날 때(`exited` 앞).
  메시지는 값을 `PRINT`가 쓰는 대로 쓴 글이고, 이벤트는 스크립트 스레드에서 출력과 차례대로 나간다. 코어의
  `ThreadObserver`(R-API-7)로 만든다. Java 서버는 이런 이벤트를 보내지 않으며, 그 값을 주지 않은 클라이언트는 Rust
  서버에서도 jar와 같은 메시지 흐름을 받는다(`tests/dap.rs`의 `progress_events_for_a_client_that_reports_progress`가 두
  경우를 본다 — 앞의 것은 jar에 대고도).

### wasm 엔진·글루·플레이그라운드 (R-WASM)

- **R-WASM-1 호스트 요청 계약.** wasm 엔진에는 파일 시스템·환경·네트워크·프로세스가 없다. 파일·`ENV`·모듈
  해석은 동기 `call`(호스트가 바로 답한다), HTTP·외부 함수·디버거 정지는 비동기 `request`(Promise로 답하고,
  기다리는 동안 다른 논리 스레드는 돈다)로 호스트에 넘긴다(`crates/propertee-wasm/ABI.md`). 글루의 기본값:
  `host.fs`가 없으면 파일 연산은 `file I/O is not available in this environment`, `host.env`가 없으면 모든
  `ENV`가 unset, HTTP는 `fetch`(R-WASM-2), `host.resolveModule`이 없으면 `import`는 코어의 리졸버 없음 에러,
  SHELL은 코어 기본값 `UnsupportedTaskRunner`(Java 코어의 기본값과 같은 `SHELL() requires a host-provided
  TaskRunner in this environment`). 플레이그라운드의 SHELL/SHELL_CTX 흉내는 호스트 외부 함수라서 값이
  TaskRunner가 아니라 인터프리터의 Result 포장을 거친다. wasm32용 코어에는 작업 디렉터리가 없어 SHELL은
  컨텍스트의 `cwd`를 검사하지 않고 그대로 넘기며(runner가 정한다), `FILE_LINES`의 다시 쓰기 카운터는 주어진
  경로 그대로를 키로 쓴다. 값은 JSON으로 오간다(R-WASM-7). 호스트가 넘기는 JSON(cfg, 외부 함수의 답)도 코어의
  JSON 파서를 거치므로 RFC 8259대로만 읽고 1,000단계까지 중첩될 수 있다(0.1.0에서는 10,000단계). 호스트의 에러
  답은 `{"kind","message"[,"reason"]}`다: `kind`는 `io::ErrorKind`의 이름이고, 파일 연산(`file.*`)이면 `message`는
  실패한 경로이며 `reason`은 호스트가 고른 이유(C 라이브러리의 문구 — EPERM이면 `Operation not permitted`)다.
  엔진은 그것으로 기본 플랫폼처럼 Java의 문구를 만든다 — `No such file or directory: <path>`, 디렉터리를 읽으면
  `Is a directory`, 이유가 있으면 `<reason>: <path>`(스펙 v0.27.0; ABI.md §Calls). 그 전에는 wasm의 파일 에러가
  경로만 보였다. 글루의 `hostError(kind, path, reason?)`가 이 답을 만들고, Node `fs`의 에러는 그 경로를 보낸다
  (EPERM은 `Other`와 `Operation not permitted`; 하네스의 플랫폼은 `web/test/node-fs.mjs`). 글루와 `node-fs.mjs`가
  Java의 이유에 대응시키지 않은 Node 에러 코드(`ELOOP`, `EROFS`, `ENAMETOOLONG` 등)는 Node의 문구로 보이고(Java는
  `<strerror>: <path>`), 플레이그라운드의 파일 시스템에는 권한이 없다.
- **R-WASM-2 `fetch` 위의 HTTP.** 기본 `host.http`(`fetchHttp`)는 네이티브 플랫폼과 같은 규칙으로 Java
  `HttpURLConnection`처럼 요청을 만든다(그 뒤 fetch가 헤더를 더하고 순서를 바꾼다: 아래; 7개 메서드 — `PATCH`는
  `Invalid HTTP method: PATCH`; 헤더 검사와 Java 메시지; 제한 헤더 제거; 대소문자 무시 교체; 본문이 있으면 GET이
  POST가 되고 TRACE는 `http`에서만 거부(Java의 `getOutputStream0`가 `url.getProtocol()`을 보므로 `https`에서는
  Java도 연결하고, 글루의 요청 구성도 그렇다); `PUT`이 아니면 `application/x-www-form-urlencoded` 기본값; 본문은
  UTF-8). https가 된다. 응답 본문은 jar처럼 디코딩한다(Java의 `new String(bytes, UTF_8)`: 맨 앞의 U+FEFF를
  남기고, 잘못된 UTF-8은 JDK의 시퀀스 길이대로 하나의 U+FFFD — W4b-2b 재검증 전의 `Response.text()`는 맨 앞의
  U+FEFF를 버리고 WHATWG 규칙으로 바꿔 `ED A0 80`이 U+FFFD 세 개였다). 남는 차이: 응답 헤더 이름이 소문자로
  바뀌고 정렬되며 같은 이름은 `, `로 합쳐진다(`Set-Cookie`는 Java처럼 첫 값); 접힌(연속 줄) 헤더 값, Latin-1
  밖의 헤더 값, 본문이 있는 HEAD, 그리고 모든 TRACE 요청은 fetch가 거부한다(fetch:
  `'TRACE' HTTP method is unsupported.`, 본문이 있든 없든); 모든 타임아웃이 `Read timed out`이다 (Java는 연결
  중이면 `Connect timed out`); fetch는 http와 https 사이의 리다이렉트도 따라가고(Java는 따라가지 않는다) 다른
  리다이렉트도 자기 규칙으로 따라간다(아래); fetch는 Fetch 표준의 bad port 목록(1, 22, 25, 6000 등)에 연결하지
  않는다(Node에서 `HTTP request failed: bad port`, jar는 그 포트에 실제로 연결한다 — Node 25와 jar로 확인);
  `User-Agent`는 브라우저나 Node의 것이다. 브라우저에서는 CORS가 적용되고, 금지된 요청 헤더는 빠지고,
  `Set-Cookie`는 보이지 않고, 전송 실패는 `Failed to fetch`로 읽힌다. fetch 자체가 다르게 하는 것은
  Node(undici)에서 모두 보인다(W4b-2b 재검증 2회차에 jar로 확인, jar 3회 모두 같음: 미리 정한 응답을 주는 로컬
  서버의 89개 경우와 diff-lens `http_fuzz.py`가 만든 300개에서 네이티브는 389개 모두 jar와 바이트 단위로 같고,
  글루는 89개 중 1개·300개 중 41개가 같으며 — 응답 헤더 이름의 대소문자와 순서를 맞추면 42개·144개, 그 회차의 두
  변경 전후 모두 — 나머지 차이는 모두 아래 갈래다). 요청 헤더: fetch는 `accept-language: *`,
  `sec-fetch-mode: cors`, 자기 `user-agent`(`node`)를 더하고, `host`·`connection`을 먼저, 스크립트의 헤더를
  다음에, 자기 헤더를 소문자로 마지막에 보내며(Java: 스크립트의 헤더, 그다음 `User-Agent`, `Host`,
  `Accept: */*`, `Connection`), 본문 없는 `PUT`·`POST`에 `content-length: 0`을 붙인다(Java는 보내지 않는다).
  HTTP 토큰이 아닌 이름(`Headers.append: "Bad Name" is an invalid header name.`, 빈 이름도)과, Node에서는
  `Expect` 헤더(`expect header not supported`)를 거부한다(jar는 보낸다). 콘텐츠 코딩: fetch는 압축된(`gzip`,
  `deflate`, `br` 등) 본문을 풀고(Java는 바이트 그대로 넘긴다: 10자 텍스트를 gzip하면 jar의 `LEN`은 30), 코딩
  이름만 붙고 압축되지 않은 본문은 실패한다(`incorrect header check`). 그 회차부터 글루는 스크립트가
  `Accept-Encoding`을 정하지 않으면 `Accept-Encoding: identity`를 보내므로(전에는 Node의 fetch가
  `gzip, deflate`를 요청했다) 요청받을 때만 압축하는 서버는 jar에게처럼 답한다(풀린 `hello gzip`이 아니라
  `hello plain`). 늘 압축하는 서버나 코딩을 요청한 스크립트는 여전히 풀린 텍스트를 받는다. 타임아웃: 글루의 첫
  기다림 하나가 연결, 업로드, 모든 리다이렉트, 응답 머리 전체를 덮는다(fetch가 이를 한 번의 호출로 한다). 응답
  머리가 온 뒤에는 본문 조각마다 기다림을 따로 잰다(머리가 오면, 그리고 조각마다 타이머를 다시 시작한다; 그 회차
  전에는 타이머 하나가 교환 전체를 쟀다). Java는 연결을 따로 재고, 업로드는 재지 않으며, 읽기(응답 머리의 읽기
  포함)와 리다이렉트마다 새로 잰다. 그래서 천천히 오는 응답 머리, 리다이렉트 사슬, 업로드가 합쳐서 타임아웃보다
  오래 걸리면 jar와 네이티브 플랫폼은 끝내는데 글루는 `Read timed out`으로 실패한다. 1,000 ms 타임아웃에서 잰
  것(jar 3회, 네이티브, 글루 2회, 회마다 같음; 재검증 3·4회차): 상태 줄 뒤에 헤더 줄이 300 ms마다 오는 응답
  머리(5줄 1.5 s, 6줄 1.8 s), 응답마다 600 ms가 걸리는 응답 3개(`302` 두 번과 `200`)나 300 ms씩 걸리는 응답
  6개의 사슬(둘 다 약 1.8 s), 64 KiB를 50 ms마다 읽는 서버로 보내는 8 MiB `HTTP_POST`(약 7 s)는 jar와
  네이티브에서 성공하고 글루에서는 1 s 뒤 `HTTP request failed: Read timed out`이다. 100 ms씩 걸리는 응답 3개,
  700 ms 뒤에 오는 응답 머리, 300 ms마다 한 바이트씩 오는 본문(6바이트, 1.8 s; 그 회차 전에는 실패했다)은 셋 다
  성공하고, 1,300 ms 뒤에 오는 응답 머리는 셋 다 타임아웃이다. 몇 ms짜리 타임아웃은 fetch 자신의 일도 시간에
  들어가므로 jar에서는 끝나는데 글루에서는 만료될 수 있다(`"timeout": 1.5`는 1 ms). 글루는
  `redirect: 'follow'`를 그대로 쓴다: 브라우저는 `redirect: 'manual'`에 불투명한(opaque) 응답을 주고, Node에서만
  쓰는 경로는 Node와 브라우저를 다르게 만든다. 리다이렉트: 네이티브 플랫폼이 따르는 `HttpURLConnection`이 아니라
  fetch의 규칙이다 — `300`은 따라가지 않고(Java는 따라간다) `308`은 따라간다(Java는 그 응답을 돌려준다); `303`은
  `HEAD`가 아닌 모든 메서드를 `GET`으로 바꾼다(Java는 300–303에서 `POST`만 `GET`으로 바꾸고 그때 스크립트의
  헤더를 버리며, fetch는 남긴다); 연속 20번의 리다이렉트가 성공한다(jar는 20번째에
  `Server redirected too many times (20)`, fetch는 21번째에 `redirect count exceeded`); 상대 `Location`은 WHATWG
  URL 규칙으로 푼다(Java의 `new URL(base, location)`은 `/r/r302query`에 대한 `?q=2`를 `/r/?q=2`로 푼다);
  http(s)가 아닌 스킴의 `Location`은 실패하고(`URL scheme must be a HTTP(S) scheme`; Java는 리다이렉트 응답
  자체를 돌려준다), 해석할 수 없는 것은 `Invalid URL`이다(Java: `Invalid authority field: [bad`). 상태: `407`은
  `fetch failed`로 실패하고(jar는 본문과 함께 돌려준다), 최종 응답 앞의 중간 `1xx`는 `bad response`로
  실패하며(Java는 건너뛴다), Java가 HTTP/0.9 대체 경로로 읽는 상태 줄(`GARBAGE`, `http/1.1 200 OK`,
  `HTTP/1.1  200  OK`, `HTTP/1.1 2x0 OK`; jar: `ok` false, status -1)은 status 0의 실패다. 프레이밍: Java가 읽는
  응답을 fetch는 거부한다 — `Content-Length: abc`나 `-5`, `Content-Length` 두 개, `Content-Length`와 함께 온
  `Transfer-Encoding`, LF만 쓴 줄 끝, 콜론 없는 헤더 줄, 빈 줄로 끝나지 않는 응답
  머리(`Response does not match the HTTP/1.1 protocol (…)`, `other side closed`). 본문은 `Content-Length`에서
  자르고(Java의 `MeteredStream`은 더 읽는다, R-HOST-3: `Content-Length: 2`에 jar는 `longer body`, 글루는 `lo`),
  chunked 본문의 trailer는 버린다(Java는 헤더에 더한다). 실패 문구: Java에 자기 문구가 있는 곳도 fetch의
  것이다(`Unexpected end of file from server`·`Premature EOF` 대신 `other side closed`, `Bogus chunk size` 대신
  `Response does not match the HTTP/1.1 protocol (Invalid character in chunk size)`). 글루는 Node에서의
  리다이렉트와 `User-Agent` 말고는 나머지를 바꾸지 못한다(브라우저에서는 `Accept-Encoding`도 금지된 요청
  헤더라 브라우저가 정한다). jar의 HTTP가 필요한 호스트는 자기 `host.http`를 넘긴다(플레이그라운드는 흉내 낸다).
- **R-WASM-3 호출 깊이와 스택 예산.** 사용자 함수 호출 깊이는 네이티브·jar처럼 64다(`cfg.maxCallDepth`, 코어의
  `MAX_CALL_DEPTH`; 0.1.0에서는 128). 그런데 인터프리터의 재귀가 JavaScript 엔진의 콜 스택(V8 약 984 KB)을 쓰므로
  poll마다의 스택 예산(`cfg.stackBudget`, 기본 256 KiB의 선형 메모리 그림자 스택; V8 스택은 그 약 1.2–2.5배를 쓴다;
  0이면 끈다)이 단계마다 깊게 중첩된 재귀를 64 전에 같은 에러
  `Function calls exceeded maximum depth (N). Check for a function that calls itself without end.`(N은 닿은
  깊이)로 끝낸다. `if` 블록 10겹 안의 `x = f(n - 1)`까지는 64에서 멈추지만(예산으로는 디버그 run 79, Run 99단계까지
  간다), 더 깊게 중첩된 재귀는 일찍 멈춘다(Run / 디버그; if 블록과 loop는 `x = f(n - 1)`을 감싼다: if 블록 64겹
  21 / 16, 129겹 11 / 8, loop 129겹 5 / 5, 배열 리터럴 129겹 18 / 18 — `BUILD.md`의 표). 루프는 단계당 비용이
  if 블록보다 커서 loop 10겹 안의 `return 1 + f(n - 1)`은 53 / 46에서 멈춘다(2026-11-18). jar는 그런 재귀도
  블록이 62겹 이하면 64단계까지 가므로(약 64겹부터는 JIT와 부하에 따라 스택이 넘친다 — R-VAL-2) 그 사이의
  스크립트는 jar와 네이티브에서 끝나고 wasm에서는 이 에러다. V8 기본 스택(Node, Chrome 메인 스레드)에서는 측정한 모든 모양 — 파서가 받는 가장 깊은 중첩 안의 호출까지 — 이 V8 세 tier 모두에서 트랩 없이
  이 에러로 끝난다(tier마다 프로세스 24개, 기본값에서 2,520 run 중 트랩 0). 이 에러로 끝나는 가장 큰 예산은
  프로세스마다 몇 %씩 다르고(많아야 약 11%), 기본 256 KiB는 본 것 중 가장 낮은 값(if 블록 129겹, 디버그 run,
  `--no-liftoff`, 363 KiB)에 1.42배, `tests/interp_stack.rs`의 여섯 모양에는 2.06배 이상의 여유가
  있다(2026-11-17, UTF-16 패키지를 합치기 전의 빌드; 0.2.0의 `dist/wasm`에서는 단계당 그림자 스택이 35칸 중
  31칸 같고 두 모양이 조금 작아졌으며, 멈추는 깊이는 같다 — `BUILD.md`). 스택이 더 작으면 기본 예산이 너무 크다: V8 스택 500 KB(`node --stack-size=500`)에서는 기본
  예산이면 run 840개 중 192개(기본 tier)·312개(`--liftoff-only`)·264개(`--no-liftoff`)가 트랩된다
  (`engine trap: Maximum call stack size exceeded`). 160 KiB면 측정한 모든 모양이 거기서도 에러로 끝난다(2,520 run
  중 트랩 0; 여유 1.09배, 가장 낮은 값 175 KiB). Chrome 154(macOS)에서 트랩 없는 최대 예산은 메인 스레드에서
  487 KiB(객체 리터럴 97겹)라 기본값에 1.90배 여유가 있지만, 메인 스레드의 절반쯤 되는 스택을 받는 전용
  워커에서는 247 KiB(if 블록 129겹 또는 객체 리터럴 97겹, Run; 두 번 모두 같다)라 기본값이면 네 칸이 트랩된다
  (2026-11-17, `depth-probe.mjs` Part D 방식, UTF-16 병합 전의 0.2.0 엔진 빌드). 그래서 글루의 `stackBudget` 로드
  옵션은 기본이 `'auto'`라 브라우저 워커에서는 160 KiB(`SMALL_STACK_BUDGET`, 그 워커에서 1.54배 여유), 그
  밖에서는 엔진 기본값을 쓴다(run의 `cfg.stackBudget`이 우선하고,
  `stackBudget: undefined`(또는 `null`)나 바이트 수를 직접 줄 수도 있다). 그 예산에서는 `if` 블록 10겹 안의
  `x = f(n - 1)`이 62(Run)·49(디버그), `return 1 + f(n - 1)`이 59·47, loop 10겹 안의 `return 1 + f(n - 1)`이
  33·29에서 멈춘다. 다른 run의 poll 안에서 poll되는 run은 바깥 poll의 예산에도 묶여 한 단계쯤 더
  일찍 멈출 수 있다(ABI.md). Firefox·Safari의 스택은 재지 않았다. 측정: `BUILD.md`.
- **R-WASM-4 메모리 한계.** 인스턴스의 선형 메모리는 최대 4 GiB, 할당 하나는 최대 2 GiB다. 그보다 큰 값이
  필요하면 그 run이 트랩으로 끝난다(`memory allocation of N bytes failed`, 2 GiB를 넘으면
  `capacity overflow`). Java는 `OutOfMemoryError`, 네이티브 Rust는 기계의 메모리를 쓴다.
- **R-WASM-5 스냅샷 디버거.** wasm의 디버깅은 스냅샷 기반이다: step into/over/out, continue, quit,
  브레이크포인트(소스별 포함). 멈춘 프레임에서 식을 평가하는 기능은 없다(계획 §8.2-5). 디버그 run은 세션
  스니펫이므로 outcome에 `returnValue`/`hasExplicitReturn` 대신 세션 에코(`echo`)가 있다. 호스트가 멈출 때마다
  받는 스냅샷은 파일을 읽지 않는다: 아직 읽지 않은 `FILE_LINES` 배열은 어느 깊이에서든
  `"<lines of 'PATH', not read yet>"`로 보이고 읽지 않은 채 남으므로, 멈춤이 그 뒤의 실행을 바꾸지 않는다(jar의
  REPL 디버거도 멈출 때 아무것도 읽지 않는다). 이런 자리표시는 스냅샷에서 평범한 JSON 문자열이므로, 글자가
  자리표시와 똑같은 문자열 값과 구별되지 않는다: 플레이그라운드의 변수 패널은 그런 문자열 값도 컨테이너
  안에서까지 따옴표 없이 자리표시처럼 보여 준다(jar의 디버거는 컨테이너 안의 문자열에 따옴표를 붙인다 —
  `:globals`의
  `t = [ '<lines of 'a', not read yet>', 'y' ]`; ABI.md에 적었다). jar의 DAP는 클라이언트가 변수를 요청할 때
  그런 배열을 제자리에서 읽는다(`[ 'a', 'b' ]`): 그 뒤의 루프는 파일 대신 읽어 둔 줄을 돌고, 그사이 다시 쓴
  파일에도 실패하지 않는다. wasm 디버거에는 그런 읽기가 없어서 플레이그라운드의 변수 패널은 스크립트가 아직 읽지
  않은 배열의 줄을 보여 주지 못한다.
- **R-WASM-6 타이머와 시간대.** `SLEEP`은 JavaScript 타이머를 쓴다(약 1 ms 단위; 브라우저는 백그라운드 탭의
  타이머를 늦춘다). `DATE`/`TIME`은 호스트의 시간대(그 시점의 `getTimezoneOffset`)를 쓴다 — JVM 기본 zone에
  해당한다.
- **R-WASM-7 JavaScript와 오가는 숫자.** 호스트 함수·cfg·props의 숫자는 코어의 JSON 파서로 들어온다:
  `.`·`e`·`E` 없이 ±9,007,199,254,740,991 안이면 정수, 아니면 소수라서 JS `2.0`은 정수 `2`가 되고, 그 범위를
  넘는 JS 정수는 소수로 들어온다(코어가 Java 호스트의 범위 밖 `Long`을 받듯이). 범위 안의 정수는 양쪽으로
  정확히 오가고 정수로 남는다(0.1.0에서는 32비트였다). JS의 ±Infinity는 글루가 `±1e999`로 보내고 엔진이 Java의
  문구로 거부하며, JSON이 실을 수 없는 NaN은 글루가 같은 문구로 직접 거부한다: props는 첫 문장 전에 위치 없는
  런타임 에러 `p is Infinity, which ProperTee numbers cannot represent`로, 외부 함수의 답은
  `Result.error("F() result.2 is NaN, …")`가 된다(스펙 v0.36.0; 0.1.0에서는 ±Infinity가 들어오고 NaN은 `null`이
  됐다). 반대쪽으로, double 범위를 넘는 소수 리터럴로 만든 ±Infinity(R-VAL-7)는 `±1e999`로 쓰여 outcome, 외부
  함수의 인자, 정지의 스냅샷에 실리고, 글루는 두 모드 모두 그것을 ±Infinity로 읽는다
  (`run_tests.rs`의 `an_infinite_literal_crosses_as_1e999`). `undefined` 결과는 `{}`가 된다.
- **R-WASM-8 글루의 Stop.** 첫 poll 전에 `run.abort()`하면 아무 문장도 실행하지 않고(첫 문장도, 진입 정지도
  없다) outcome이 `aborted`다. Stop 뒤에도 논리 스레드가 다음 중단 검사 전에 문장 하나를 더 실행할 수 있다 —
  Java와 같은 규칙이다: 두 poll 사이에 온 중단은 poll 예산 때문에 멈춘 fiber를 바로 끝내지만, hand-off로 바톤을
  넘기고 기다리던 워커는 다음에 바톤을 받으면 문장 하나를 더 실행한다(Java의 `yield_`는 중단 검사 없이 바톤을
  다시 잡는다; jar도 워커의 디버거 quit 뒤 같은 모습을 보인다). 아직 시작하지 않은 워커는 Java 0.46.1처럼 본문
  앞의 중단 검사에서 끝나 아무 문장도 실행하지 않는다(0.1.0 때는 Java도 Rust도 한 문장을 실행했다). 그런 문장이
  만난 디버거 정지나 호스트 요청은 호스트를 부르지 않고 글루가 직접 답하므로(`quit` 또는 에러) Stop 뒤에는
  정지 화면도 호스트 작업도 없다 — 그래서 그런 디버그 run은 `aborted`가 아니라 `debugQuit`으로 끝난다
  (플레이그라운드는 둘 다 `Execution stopped.`로 보인다). poll 도중 호스트 콜백에서 부른 `setBreakpoints`는 그
  poll이 돌아올 때(poll 예산 5,000 step 이내) 적용된다. Java의 브레이크포인트 집합은 즉시 반영된다.
- **R-WASM-9 플레이그라운드 가상 FS.** 플레이그라운드의 가상 파일 시스템은 쓰기 때 없는 상위 디렉터리를
  만든다(원래 propertee-js 플레이그라운드와 같다; Java NIO는 실패한다). 샘플 `19_json_file`이 이에 기댄다.
- **R-WASM-10 플레이그라운드 결과 표시.** 64단계보다 깊게 중첩된 결과는 들여쓰기 대신 압축해서 보인다
  (들여쓰기는 깊이의 제곱으로 커진다). 두 형태 모두 `JSON_FORMAT`의 토큰과 스크립트의 키 순서를 쓰므로 압축
  형태는 jar의 `--result-only` 텍스트와 같다. 결과에 든 ±Infinity(double 범위를 넘는 소수 리터럴로만 생긴다 —
  R-VAL-7)는 `PRINT`처럼 `Infinity` / `-Infinity`로 보이는데, jar의 `--result-only`는 그런 결과를 거절한다(R-CLI-9).
  NaN은 결과에 생기지 않는다(스크립트는 NaN을 만들 수 없고 들어오는 NaN은 글루가 거부한다 — R-WASM-7). 변수
  패널은 맨 위의 문자열에
  따옴표를 붙이고(`s = 'plain'`) jar의 `:vars`/`:globals`는 그대로 찍는다(`s = plain`); 컨테이너 안의 문자열은 둘
  다 따옴표를 붙인다. 변수 패널의 빈 컨테이너는 W4b-2부터 jar의 `:vars`/`:globals`처럼 `[]`/`{}`로
  보인다(차이가 아니다).
- **R-WASM-11 글루의 객체 키 순서.** 기본(호환을 위해 남긴 평범한 디코딩)에서는 값 안의 객체가 `JSON.parse`의
  평범한 JS 객체로 호스트에 가므로 정수 같은 키(`"0"` … `"4294967294"`)가 오름차순으로 먼저 온다. ProperTee와
  jar는 삽입 순서를 지킨다. 그런 객체로 답하는 외부 함수는 스크립트에 그 순서를 넘기게 된다(`PRINT`, `KEYS`,
  `JSON_FORMAT`이 jar와 달라진다 — jar의 `callExternal`은 materialize한 `LinkedHashMap` 복사본을 넘기고 답을 깊이
  복사한다). `load(…, { ordered: true })` — 플레이그라운드의 모드 — 는 객체를 스크립트 순서의 Map으로 디코딩해
  jar와 같다. PT-JSON 텍스트(`outcome.resultJson`, `argsJson`, `snapshotJson`)는 두 모드 모두 순서를 지키고,
  호스트는 어느 모드에서든 Map으로 답할 수 있다.
- **R-WASM-12 플레이그라운드의 Stop과 일시 정지.** 플레이그라운드에서 멈춘 동안 Stop하면 디버그 세션 전체가
  끝난다(정지에 `quit`으로 답하고 run을 중단한다). jar REPL의 `:q`는 멈춘 스레드의 정지만 끝내므로 `multi`에서는
  다른 워커가 다음에 멈출 수 있다. 엔진은 `quit`으로만 답하는 호스트에게는 그 동작을 유지한다.

### 관찰되지 않는 구현 차이 (R-IMPL)

출력은 바뀌지 않지만 Java와 구현이 다른 곳이다.

- **R-IMPL-1 파서의 예측 메모.** SLL DFA 캐시는 전체 configuration 목록(바깥 문맥 깊이 포함)을 키로 하는
  순수 메모라 결과가 이전 파싱에 좌우되지 않는다. W4b부터 메모는 파싱이 끝나도 남는다(ANTLR의 JVM 전체 DFA처럼):
  파싱은 프로세스 전체의 풀에서 데워진 메모를 받는다(최대 4개를 두고, 131,072 항목(약 16 MB)을 넘은 메모는 그
  파싱이 끝날 때 버린다). 데워진 메모는 차가운 메모와 똑같이 답한다: 입력 94,098개(fixture, 참조 번들, 차등
  스위트, W4a 탐색 말뭉치 전부, 137 MB)가 새 메모와 앞선 입력 전부로 데운 메모에서 같은 트리·위치·에러·
  adaptivePredict 결정을 냈다. ANTLR의 정적 DFA는 바깥 문맥 깊이만 다른 configuration 집합을 한 상태로 보므로
  (말뭉치에서 약 50,000번, 모든 configuration의 끝남 여부는 늘 같았다) 같은 JVM의 이전 파싱이 에러 복구의 대안
  선택에 영향을 줄 수 있다는 이론상의 차이만 있다. 0.1.0에서 입력 96,332개, 0.2.0(스펙 v0.37.0의 문법)에서 입력
  139,792개(확장 말뭉치를 더해 1,665,276개)에서 차이가 없었다(입력별·공유 Java 캐시 모두; `tools/ast/`).
- **R-IMPL-2 정규식 컴파일 캐시.** 정규식은 builtin 레지스트리마다 한 번 컴파일해 둔다: 작은 프로그램(과 실패)
  64개, 큰 프로그램(컴파일 결과 256 KiB 초과) 4개까지이고, 차면 비운다. `\G`나 multi-line `^`가 든 패턴은
  `REGEX_FIND_ALL`의 이어지는 검색과 입력 끝에서 시작하는 매치를 위해 따로 컴파일한 프로그램까지 캐시 항목 하나에
  많아야 여섯 개다(0.2.0). Java는 호출마다 컴파일한다.
- **R-IMPL-3 JVM의 carrier 양보.** Java의 JVM 전용 양보(`Thread.yield()`를 checkpoint 1,024번마다,
  `-Dpropertee2.coop.slice`)는 없다(포팅 계획 §2.3): 실행기가 단일 스레드라 양보할 carrier가 없다.
