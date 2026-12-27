# propertee2 빌드 안내 (리눅스 서버 · 폐쇄망 반입 · wasm)

`sh build-linux.sh`는 ProperTee CLI `propertee2`를 GNU와 musl 두 형식으로 만든다:

- `dist/propertee2-linux-gnu` — **glibc 동적 빌드.** 빌드 머신과 같은 아키텍처(x86_64 머신이면 x86_64,
  aarch64 머신이면 aarch64)이고, 타깃 호스트의 glibc가
  빌드 머신과 같거나 새 버전이어야 한다(빌드·운영이 같은 배포판 계열이면 보통 충족).
  링크에 시스템 `cc`(gcc)가 필요하다. 리눅스 빌드 머신에서만 만들어진다.
- `dist/propertee2-linux-x86_64`, `dist/propertee2-linux-aarch64` — **완전 정적 musl ELF, 이식성
  기본값.** glibc 버전과 무관하게 어떤 x86_64 리눅스, 어떤 aarch64(arm64) 리눅스에서든 실행된다. rustc 내장
  `rust-lld`가 링크하므로 gcc 등 시스템 패키지가 전혀 필요 없고, 둘 다 어느 빌드 머신(macOS·Linux,
  x86_64·aarch64)에서나 교차 빌드된다. x86_64는 `static-pie`이고, aarch64는 위치 고정 정적 실행
  파일(ET_EXEC)이다 — Rust 1.97의 `aarch64-unknown-linux-musl` 타깃 사양에
  `static-position-independent-executables`가 없다.
- macOS에서 실행하면 개발용 `dist/propertee2-macos-<arch>`와 musl 정적 바이너리 둘을 만들고, gnu
  빌드는 건너뛴다(리눅스 빌드 머신이 필요하다).

두 스크립트 모두 cargo가 실제로 쓰는 target 디렉터리에서 산출물을 복사한다: `CARGO_TARGET_DIR`(절대
경로, 또는 저장소 루트 기준 상대 경로)이 있으면 그것을, 없으면 `cargo metadata`가 알려 주는 곳 —
`CARGO_BUILD_TARGET_DIR`이나 어느 cargo 설정 파일의 `build.target-dir`, 기본은 `target/` — 을 쓴다(그
경로에 JSON이 이스케이프하는 문자, 곧 역슬래시·따옴표·제어 문자가 있으면 빌드를 멈춘다). 호스트
바이너리도 `--target <호스트>`로 빌드하므로(`<target 디렉터리>/<호스트>/release`) 설정의
`build.target`이 그 빌드를 다른 대상으로 돌리지 못한다. 그래서 예전 빌드가 남긴 파일이 `dist/`로
복사되는 일이 없다(`node web/test/build-scripts.mjs`가 이 경우들을 검사한다). `build-linux.sh`는 `dist/`에 있던
바이너리를 지우고 새 파일로 복사한다 — macOS는 서명된 실행 파일의 바이트가 제자리에서 바뀌면 그 파일로 띄운
프로세스를 바로 죽이므로(SIGKILL, 종료 코드 137; 0.8.0까지는 이미 실행해 본 `dist/propertee2-macos-*` 위에 다시
빌드하면 그랬다) 덮어쓰지 않는다. 산출물은
체크아웃 위치와도, 빌드한 사람의 홈 디렉터리와도 무관하다. cargo는 이 체크아웃의 크레이트와 cargo의 레지스트리
캐시(`$CARGO_HOME/registry/src`)에 받아 둔 의존 크레이트를 절대 경로로 컴파일하므로, 그대로 두면 그 패닉 위치
문자열에 두 디렉터리가 박혀 크기와 해시가 머신마다 달라지고 빌드한 사람의 홈 경로가 배포된다. 그래서 스크립트는
대상별 RUSTFLAGS 환경 변수(`CARGO_TARGET_<TRIPLE>_RUSTFLAGS`)로 `--remap-path-prefix=<루트>=propertee-rust`와
`--remap-path-prefix=<CARGO_HOME>=cargo-home`(CARGO_HOME은 주어진 경로와 실제 경로 둘 다)을 넘겨 그 경로들을
고정된 이름으로 바꾼다. cargo는 이 변수를
`.cargo/config.toml`의 대상별 rustflags 뒤에 이어 붙이므로(환경 값은 설정 배열과 합쳐진다 — `cargo
build -v`로 `-zstack-size`·`+crt-static`가 그대로 있음을 확인) 설정 파일의 플래그를 반복하지 않는다.
단, 환경 변수 `RUSTFLAGS`나 `CARGO_ENCODED_RUSTFLAGS`가 있으면(빈 값이라도) cargo는 대상별 rustflags를 모두
버리고 그 값만 쓰므로 `-zstack-size`·`+crt-static`·리매핑·아래의 `-Wl,-S`가 말없이 빠진다(wasm은 그림자
스택이 1 MiB가 되고, 산출물에 체크아웃 경로가 박힌다). 그래서 두 스크립트는 그 변수가 있으면 빌드하지 않고
멈춘다 — 플래그를 더하려면 `CARGO_TARGET_<TRIPLE>_RUSTFLAGS`에 넣는다(스크립트가 리매핑을 그 앞에 붙인다).
macOS 링커(ld64)는 LC_UUID를 디버그 맵(오브젝트 파일의 절대 경로 — cargo의 `strip = "debuginfo"`는
링크 뒤에야 지운다)까지 넣어 계산하므로 macOS 빌드에는 `-C link-arg=-Wl,-S`도 넘긴다. 서로 다른 세
디렉터리(상대 `CARGO_TARGET_DIR` 포함)에서 빌드한 wasm·musl·macOS 바이너리가 각각 바이트 단위로 같았고,
`strings`에 절대 경로가 하나도 없었다(0.2.0). 0.3.0에서 `vendor/`를 뺀 뒤 다시 확인했다(2026-11-29): 다른
체크아웃 경로와 비어 있는 새 `CARGO_HOME`(크레이트 5개를 crates.io에서 새로 받음)에서 빌드한 wasm·musl·macOS
바이너리가 각각 바이트 단위로 같았고, 셋 다 `strings`에 로컬 경로가 없었다(의존 크레이트의 패닉 위치는
`cargo-home/registry/src/…`로 남는다). aarch64 정적 바이너리를 더할 때(2026-12-14) 다른 체크아웃 경로와 다른
`CARGO_TARGET_DIR`에서 `--musl-only`로 빌드한 두 musl 바이너리가 저장소의 것과 바이트 단위로 같았고, aarch64
바이너리의 `strings`에도 로컬 경로가 없었다. cargo가 그 변수를 공백으로 나누므로
체크아웃이나 CARGO_HOME 경로에 공백이 있으면 그 경로는 리매핑하지 못한다(경고를 내고 경로가 박힌 채 빌드한다). 패닉 위치 문자열에는 소스 파일의 줄
번호도 들어가므로, 주석만 고쳐도 줄이 밀린 파일이 있으면 해시가 바뀐다(크기는 거의 그대로) — 해시는 같은
소스끼리만 비교한다.

`sh build-wasm.sh`는 브라우저·Node용 엔진 `dist/wasm/propertee.wasm`과 의존성 없는 글루
`dist/wasm/propertee.js`를 만든다(wasm-bindgen 불사용, rust-lld 링크).

의존 크레이트는 순수 Rust 5개(regex 계열)이고 crates.io에서 받는다(버전과 체크섬은 `Cargo.lock`에 고정되어
있다). 처음 빌드할 때 내려받고, 그다음부터는 cargo의 캐시(`$CARGO_HOME/registry`)를 쓴다. 모든 스크립트는
`--locked`로 빌드한다. **폐쇄망에서는 빌드하지 않는다**: 인터넷 되는 머신에서 빌드한 실행 파일을 반입한다(B 절 —
floe2도 폐쇄망 밖에서 gnu 빌드해 반입한다).

## A. 빌드 (인터넷 되는 머신)

```sh
# 1) rustup - 사용자 로컬 설치, sudo 불필요
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"
# 프록시 환경이면 curl 전에: export https_proxy=http://<proxy>:<port>

# 2) 소스 받기와 빌드
git clone https://github.com/flatide/propertee2-rust.git
cd propertee2-rust
sh build-linux.sh
#   -> dist/propertee2-linux-gnu      (+ .sha256, 리눅스에서만, 빌드 머신의 아키텍처)
#   -> dist/propertee2-linux-x86_64   (정적, + .sha256)
#   -> dist/propertee2-linux-aarch64  (정적, + .sha256)
#   -> dist/THIRD-PARTY-NOTICES       (바이너리에 든 서드파티 코드의 라이선스 고지)
sh build-wasm.sh                     # 선택: 플레이그라운드 엔진
#   -> dist/wasm/propertee.wasm, dist/wasm/propertee.js (+ .sha256), dist/wasm/THIRD-PARTY-NOTICES
```

링크에 시스템 `cc`(gcc)가 필요한 gnu 단계는 gcc가 없으면 실패한다. 정적 바이너리만 필요하면
`sh build-linux.sh --musl-only`로 그 단계(x86_64와 aarch64 둘 다)만 실행한다(경로 리매핑, `dist/` 복사,
`.sha256`, `THIRD-PARTY-NOTICES`는 전체 빌드와 같다). 두 musl 타깃의 표준 라이브러리는 스크립트가 `rustup
target add`로 받는다(rustup 없이 설치한 툴체인이면 미리 있어야 한다). `cargo build --target
x86_64-unknown-linux-musl`(또는 `aarch64-unknown-linux-musl`)을 직접 돌리면 리매핑이 없어 바이너리에 로컬
경로가 박히고 `dist/`로 복사되지도 않는다. 스크립트는 PATH에서 처음 찾는 `cargo`·`rustc`로 빌드한다 —
`~/.cargo/bin`은 PATH에 cargo가 없을 때만 더한다.

## B. 폐쇄망 서버에 반입 (실행 파일만)

폐쇄망에서는 빌드하지 않고, A에서 만든 실행 파일을 반입한다. 반입할 것:

- 서버의 아키텍처(`uname -m`)에 맞는 정적 바이너리와 그 `.sha256` — x86_64면
  `dist/propertee2-linux-x86_64`, aarch64면 `dist/propertee2-linux-aarch64`. 완전 정적 musl 바이너리라 서버의
  glibc 버전과 무관하게 돈다(macOS에서도 교차 빌드된다). 또는 floe2처럼 `dist/propertee2-linux-gnu`와 그
  `.sha256` — 서버와 아키텍처가 같은 Linux 빌드 머신에서 만들고, 서버의 glibc가 빌드 머신과 같거나 새 버전이어야
  한다.
- `dist/THIRD-PARTY-NOTICES` — 바이너리에 든 서드파티 코드의 라이선스 고지. 바이너리와 함께 넘긴다.
- 플레이그라운드가 필요하면 `dist/wasm/`의 파일과 `web/playground/index.html`(배치는 아래 "플레이그라운드" 절).

`propertee2 --version`이 `propertee2 <버전> (<빌드 종류>)`를 찍으므로 어떤 반입분인지는 버전 번호로
식별한다. 서버에서는 아래 "확인"의 명령으로 체크섬과 실행을 확인한다.

## 확인

```sh
file dist/propertee2-linux-gnu         # ELF 64-bit ... dynamically linked
file dist/propertee2-linux-x86_64      # ELF 64-bit ... x86-64 ... static-pie linked
file dist/propertee2-linux-aarch64     # ELF 64-bit ... ARM aarch64 ... statically linked
(cd dist && sha256sum -c propertee2-linux-gnu.sha256)      # propertee2-linux-gnu: OK
(cd dist && sha256sum -c propertee2-linux-x86_64.sha256)   # propertee2-linux-x86_64: OK
(cd dist && sha256sum -c propertee2-linux-aarch64.sha256)  # propertee2-linux-aarch64: OK
./dist/propertee2-linux-x86_64 --version          # propertee2 <버전> (musl-static)
echo 'PRINT("hello", 1 + 2)' > /tmp/hello.tee
./dist/propertee2-linux-x86_64 /tmp/hello.tee     # hello 3
```

aarch64 서버에서는 `propertee2-linux-aarch64`로 같은 명령을 돌린다(다른 아키텍처의 바이너리는 `Exec format
error`로 실행되지 않는다).

`.sha256`에는 파일 이름만 들어 있어(바이너리와 함께 옮겨 그 옆에서 검사한다) `dist/` 안에서 검사한다 —
저장소 루트에서 `sha256sum -c dist/…`를 돌리면 파일을 찾지 못한다. gnu 바이너리가 타깃에서
`GLIBC_x.xx not found`로 죽으면 glibc가 빌드 머신보다 오래된 것이다 — 정적 바이너리를 쓴다.

## wasm 엔진과 플레이그라운드

`sh build-wasm.sh`가 만드는 것(ABI 명세: `crates/propertee-wasm/ABI.md`):

- `dist/wasm/propertee.wasm` — `crates/propertee-wasm`를 `wasm32-unknown-unknown`, profile
  `wasm`(opt-level s, fat LTO, `panic = "abort"`)으로 빌드한 것. 함수 이름 섹션은 기본으로 지운다
  (`PROPERTEE_WASM_KEEP_NAMES=1`이면 이름 섹션만 유지 — 트랩 스택에 함수 이름이 보인다).
  binaryen `wasm-opt`가 PATH에 있으면 `-Os`를 한 번 더 건다(선택 — 필수 도구가 아니다).
  `strip = "symbols"`가 모듈의 `target_features` 섹션까지 지우므로 스크립트가 모듈이 쓰는 기능(bulk-memory,
  bulk-memory-opt, call-indirect-overlong, multivalue, mutable-globals, nontrapping-float-to-int,
  reference-types, sign-ext — `KEEP_NAMES` 빌드에 남는 그 섹션과 같다)을 `--enable-…`로 넘긴다. wasm-opt는
  target 디렉터리의 따로 둔 파일에 쓰고, 성공할 때만 그것을 `dist/wasm`으로 복사한다: 실패하면(이 기능을
  모르는 오래된 binaryen 등) 빌드가 멈추고 `dist/wasm`은 그대로다. 이 경로는 binaryen이 없는 개발 환경이라
  실제 wasm-opt로는 돌려 보지 못했다 — 넘기는 인자와 실패 처리만 `build-scripts.mjs`가 가짜 wasm-opt로
  검사한다. wasm-opt가 없으면 cargo가 만든 모듈 그대로다(아래 크기와 해시).
- `dist/wasm/propertee.js` — 의존성 없는 ES module 글루(`web/propertee.js` 사본). 브라우저와
  Node에서 같은 파일이다.
- 각각의 `.sha256`. target 디렉터리는 위의 규칙을 따른다(`CARGO_TARGET_DIR`, 그 밖의 cargo 설정).
- `dist/wasm/THIRD-PARTY-NOTICES` — 모듈에 든 서드파티 코드(crates.io의 크레이트 5개, Rust 표준 라이브러리와
  그 크레이트들)의 라이선스 고지. `build-linux.sh`는 같은 파일을 `dist/`에 둔다(정적 musl 바이너리의 LLVM
  libunwind와 musl libc 항목 포함). 저장소 루트의 원본은 `tools/third-party-notices.py`가 `Cargo.lock`이 고정한
  크레이트의 라이선스 파일(cargo가 받아 둔 곳에서)과 Rust 툴체인의 `share/doc/rust/`(표준 라이브러리 고지)로
  만든다 — `Cargo.lock`, 버전, 툴체인이 바뀌면 다시 돌린다.
- `sh build-wasm.sh --probe` — V8 스택 깊이 측정용 `depth_probe.wasm`도 만든다(배포물 아님). 그 밖의
  인자는 아무것도 빌드하지 않고 `build-wasm.sh: usage: sh build-wasm.sh [--probe]`와 종료 코드 1로
  끝난다(`build-linux.sh`도 `--musl-only` 밖의 인자에 그렇다).

크기(Rust 1.97.1, wasm-opt 없음, 경로 리매핑 후라 어느 체크아웃에서나 같다). 2026-12-28에 스펙 v0.48.0과
읽은 `FILE_LINES` 배열의 깊은 복사를 옮긴 `dist/wasm`(버전은 0.13.0, sha256 `e6915a6a…`)을 잰 값이다(버전 문자열이 바뀌면 몇 바이트 달라진다). gzip 열은 `build-wasm.sh`가 찍는
값이다(`gzip -9 -c dist/wasm/propertee.wasm`: gzip이 헤더에 파일 이름을 넣으므로 다른 이름으로 재면 몇 바이트
다르고, `gzip -n`이면 15 B 작다):

| 빌드 | raw | gzip -9 |
|---|---|---|
| 기본(이름 섹션 제거) | 1,998,040 B | 695,983 B |
| 참고: 0.13.0(2026-12-24, sha256 `57dc3d45…`; 그 뒤로 루프와 스레드의 값이 복사로 바뀌었다) | 1,998,622 B | 696,144 B |
| 참고: 0.12.0(2026-12-22, sha256 `810df189…`; 0.13.0은 모듈의 import가 더해졌다) | 1,980,631 B | 692,227 B |
| 참고: 0.11.1(2026-12-19, sha256 `c7d4e68b…`; 0.12.0은 목록 함수의 옵션이 더해졌다) | 1,976,499 B | 689,869 B |
| 참고: 0.11.0(2026-12-18, sha256 `ba6fce1a…`; 0.11.1은 버전 문자열만 다르다) | 1,976,499 B | 689,866 B |
| 참고: 0.10.1(2026-12-18, sha256 `1702f398…`; 0.11.0은 렉서가 건너뛰는 조각도 내주고, 모르는 함수 검사가 코어로 옮겨 왔다) | 1,975,880 B | 689,081 B |
| 참고: 0.10.0(2026-12-18, sha256 `b8b22d71…`; 0.10.1은 관찰자에게 값의 사본을 준다) | 1,974,972 B | 688,503 B |
| 참고: 0.9.0(2026-12-18, sha256 `2cdd52e0…`; 0.10.0은 `PROGRESS`와 스레드 관찰자가 더해졌다) | 1,969,531 B | 686,326 B |
| 참고: 0.8.0(2026-12-17, sha256 `bf61dfae…`; 0.9.0은 인코딩 이름표가 줄었다) | 1,970,403 B | 686,607 B |
| 참고: 0.7.0(2026-12-17, sha256 `14349f49…`; 0.8.0은 인코딩 변환표가 약 48 KB를 더한다) | 1,922,099 B | 655,990 B |
| 참고: 0.6.1(2026-12-12, sha256 `92988127…`) | 1,917,771 B | 654,397 B |
| 참고: 0.6.0(2026-12-05, sha256 `23a4e40c…`) | 1,917,771 B | 654,445 B |
| 참고: 0.5.1(2026-12-01, sha256 `622a68bf…`) | 1,913,127 B | 652,877 B |
| 참고: 0.5.0(2026-12-01, sha256 `2e7a1557…`) | 1,912,518 B | 652,677 B |
| 참고: 0.4.0(2026-11-30, sha256 `9b7a8e8d…`) | 1,909,069 B | 651,784 B |
| 참고: 0.3.0(2026-11-29, sha256 `0978e48a…`) | 1,892,538 B | 646,776 B |
| 참고: `vendor/`를 빼기 전의 0.3.0 빌드(의존 크레이트의 패닉 위치가 더 짧았다) | 1,889,826 B | 646,574 B |
| 참고: 0.2.0(2026-11-18, c5940a3) | 1,886,904 B | 645,205 B |
| 참고: UTF-16 패키지를 합치기 전(문자열이 UTF-16 단위를 세기 전)의 기본 빌드 | 1,808,751 B | 621,231 B |
| 참고: `PROPERTEE_WASM_KEEP_NAMES=1`(이름 섹션 유지; UTF-16 패키지 전 wasm 패키지의 마지막 빌드, 그 기본 빌드 1,808,404 B) | 2,313,295 B | 693,385 B |
| 참고: 0.1.0(2026-10-20) | 1,702,104 B | 579,830 B |
| 참고: 0.1.0의 이름 섹션 유지 빌드 | 2,184,605 B | 648,099 B |
| 참고: 값 모델 변경 전 소스(리매핑) | 1,650,153 B | 561,826 B |
| 참고: 값 모델 변경 전 소스, 리매핑 없이(벤더 경로 문자열 65개에 체크아웃 경로가 박혀 크기가 경로 길이에 따라 다르다 — 116자 경로에서) | 1,656,785 B | 562,095 B |
| 참고: 인터프리터 1단계 빌드(리매핑 전) | 1,632,946 B | 552,668 B |
| 참고: 인터프리터가 `todo!()`이던 이전 빌드(리매핑 전) | 1,444,436 B | 484,705 B |

글루는 61,004 B(gzip 18,979 B; 순서를 지키는 값 디코딩, PT-JSON 파서, HTTP 본문의 Java식 UTF-8 디코딩 포함).
인스턴스 하나의 초기 선형 메모리는 16.4 MiB(`-zstack-size` 16 MiB 그림자 스택 포함). 인스턴스는 해제한
컨테이너의 셀과 작은 원소 버퍼를 다음에 만들 컨테이너에 쓰려고 붙잡아 둔다(R-VAL-11): 인스턴스가 스스로 만든
것보다 많이는 붙잡지 않고 많아야 약 4.5 MiB이며, 인스턴스와 함께 사라진다 — run마다 인스턴스를 만들면 run이
끝날 때, 한 인스턴스로 run을 여럿 돌리는 호스트에서는 인스턴스가 살아 있는 동안 남는다. 글루는 run마다 새
인스턴스를 만든다 — Node 25에서 `x = 1` 한 run이 인스턴스 생성·파싱·실행·폐기까지 중앙값 약 0.96 ms,
`10_recursion.tee`는 3.0 ms이고, 1,500회 반복해도 RSS가 거의 일정하다(67→69→68→68→68 MiB; 2026-11-17, 다른
작업으로 load average 6–10; 0.1.0 때는 덜 붐빌 때 0.8 ms와 2.2 ms).

**호출 깊이 한계와 스택 예산.** 인터프리터의 재귀는 중첩된 future poll이라 JS 엔진의 콜 스택(선형
메모리가 아니다)을 호출 단계마다 쓰고, 그 스택이 넘치면 인스턴스가 트랩된다. 두 가드가 그 전에 재귀를 위치가
붙은 `Function calls exceeded maximum depth (N). Check for a function that calls itself without end.` 런타임
오류(호출 위치, N은 닿은 깊이; 0.1.0의 문구는 `Maximum function call depth exceeded (N)`)로 끝낸다:

- 호출 깊이 **64**(`cfg.maxCallDepth`; `config.rs` `DEFAULT_MAX_CALL_DEPTH` = 코어의 `MAX_CALL_DEPTH`, Java
  0.47.0의 고정값이고 네이티브와 같다; 0.1.0에서는 128): 보통의 재귀는 여기서 N = 64로 멈춘다.
- poll마다의 스택 예산 **256 KiB**(`cfg.stackBudget`; `DEFAULT_STACK_BUDGET` = 코어의 wasm32
  `DEFAULT_POLL_STACK_BUDGET`): 사용자 함수를 부를 때마다 지역 변수의 주소(wasm32에서는 선형 메모리 그림자
  스택의 주소, 아래로 자란다)를 poll 진입점에서 잰 한계와 비교한다(`interp/stack.rs`, 네이티브 전용 스레드의
  가드와 같은 장치). V8은 호출 단계마다 그림자 스택의 약 1.2–2.5배를 자기 스택에 쓰므로(모양과 tier에 따라),
  그림자 스택을 묶으면 V8 스택도 묶인다. 단계마다 중첩이 깊은 재귀는 64 전에 여기서 더 작은 N으로 멈춘다.
  그림자 스택의 양이라 멈추는 N은 V8 tier와 스택 크기에 상관없이 같다(`cfg.stackBudget: 0`이면 가드가
  꺼진다). 다른 run의 poll 안에서 poll되는 run(ABI의 재진입)은 바깥 poll의 예산에도 묶여 더 엄격한 쪽에서
  멈춘다(ABI.md).

`node web/test/depth-probe.mjs --table N`으로 잰 값(Node v25.8.1, V8 기본 984 KB 스택; Chrome 154의 메인 스레드는
그보다 조금 넉넉했다 — 아래). 같은 빌드에서도 트랩 없는 최대 예산은 프로세스마다 다르므로(아래), 모든 칸은 세
tier(기본·`--liftoff-only`·`--no-liftoff`)마다 프로세스 24개씩 가운데 가장 나쁜 값이다(2026-11-17, `--table 8`은
20:23–20:30에 load average 17–34, `--table 16`은 20:33–20:57에 load average 13–35). Part B는 두 가드를 끄고 트랩
없이 끝나는 최대 `f(n)`을, Part D는 깊이 한계를 풀고 트랩 없이 깊이 오류로 끝나는 최대 예산(4 KiB 단위)과
기본값의 결과를 잰다. 그림자 스택 열은 Part S가 넓은 두 예산(512·2,048 KiB, `node --stack-size=7000`) 사이에서
잰 값이다 — 그림자 스택의 양이라 tier와 프로세스에 상관없고, wasm 패키지의 마지막 빌드에서 다시 잰 Part S도
35칸 모두에서 `--table 8`과 `--table 16`의 두 측정에서 나온 값과 같았다. 이 표는 UTF-16 패키지를 합치기 전의
빌드로 잰 것이다. 0.2.0의 `dist/wasm`으로 다시 잰 Part S(2026-11-17의 3584a2c와 2026-11-18의 마지막 빌드 c5940a3이
같은 값)는 35칸 중 31칸이 같고, loop + if + `{"a": [f(n - 1)]}`(nested)가 1,553 / 1,744 B, loop 129겹이
54,237 / 62,915 B로 조금 작아졌다. 그 두 모양도 기본값에서 같은 깊이(64 / 64, 5 / 5)에서 멈추고(Part D), 모든
모양이 기본값에서 트랩 없이 끝나는지는 `engine-checks.mjs`가 그 빌드에서 다시 확인했다(기본 tier). 중첩 모양은
재귀 호출을 한 구문으로 파서가 받는 한계까지 감싼 것이다(if 블록과 loop 모양은 `x = f(n - 1)`을 감싼다 — 같은
겹수라도 감싼 식과 구문에 따라 단계당 비용이 다르다: 아래):

| 모양 | 가드 없이 트랩 전 최대 n (Run / 디버그) | 그림자 스택/단계 (Run / 디버그) | 트랩 없는 최대 예산 KiB (Run / 디버그) | 500 KB 스택에서 | 기본값에서 멈추는 깊이 N (Run / 디버그) |
|---|---|---|---|---|---|
| `return f(n - 1)` (direct) | 967 / 875 | 688 / 752 B | 651 / 631 | 327 / 323 | 64 / 64 |
| `return 1 + f(n - 1)` (binary) | 772 / 693 | 848 / 912 B | 619 / 599 | 323 / 311 | 64 / 64 |
| `x = f(n - 1)` (assign) | 937 / 839 | 720 / 784 B | 647 / 619 | 331 / 323 | 64 / 64 |
| loop + if + `{"a": [f(n - 1)]}` (nested) | 363 / 317 | 1,568 / 1,761 B | 547 / 527 | 279 / 275 | 64 / 64 |
| `g(g(f(n - 1)))` (arg) | 415 / 396 | 1,392 / 1,456 B | 551 / 543 | 283 / 283 | 64 / 64 |
| `if f(n - 1) >= 0` (cond) | 668 / 607 | 976 / 1,040 B | 615 / 599 | 319 / 311 | 64 / 64 |
| if 블록 10겹 안의 `x = f(n - 1)` | 170 / 133 | 2,643 / 3,347 B | 423 / 419 | 219 / 219 | 64 / 64 |
| if 블록 64겹 | 31 / 24 | 12,999 / 17,096 B | 379 / 383 | 191 / 199 | 21 / 16 |
| if 블록 129겹(파서 한계) | 15 / 12 | 25,369 / 34,193 B | 371 / 363 | 175 / 199 | 11 / 8 |
| loop 129겹 | 10 / 9 | 56,174 / 65,536 B | 551 / 507 | 275 / 251 | 5 / 5 |
| 괄호 194겹 | 937 / 839 | 720 / 784 B | 647 / 619 | 331 / 323 | 64 / 64 |
| 단항 `-` 389개 | 12 / 12 | 58,254 / 58,254 B | 663 / 663 | 331 / 331 | 5 / 5 |
| 배열 리터럴 129겹 | 27 / 27 | 15,124 / 15,271 B | 399 / 399 | 191 / 191 | 18 / 18 |
| 객체 리터럴 97겹 | 36 / 36 | 11,651 / 11,651 B | 407 / 407 | 203 / 203 | 23 / 23 |
| 호출 인자 129겹 `g(g(…))` | 12 / 12 | 35,747 / 35,747 B | 419 / 419 | 207 / 211 | 8 / 8 |
| `f(n - 1) + 1 + …` 392항 | 12 / 12 | 62,915 / 62,915 B | 679 / 683 | 371 / 371 | 5 / 5 |
| 멤버 체인 129겹 | 15 / 15 | 33,465 / 34,193 B | 495 / 495 | 231 / 231 | 8 / 8 |
| import한 모듈 함수의 binary 재귀 | 772 | 848 B | 619 | 323 | 64 |

**프로세스마다 다른 값.** 트랩 없는 최대 예산은 프로세스에 따라 몇 %씩 다르고, 낮은 프로세스는 거의 모든
모양에서 함께 낮다. 위 측정에서 기본 tier는 35칸 중 28칸이 프로세스마다 달랐고(가장 낮은 값이 가장 높은 값보다
8.6% 아래), `--no-liftoff`는 24개 중 한 프로세스가 31칸에서 많아야 10.6% 낮았으며, `--liftoff-only`는 프로세스
사이의 차이가 없었다. 500 KB 스택에서는 세 tier 모두 차이가 없었고, Part B(가드 없이 트랩 전 최대 n)는 105칸
중 10칸이 많아야 5.1% 달랐다. 원인은 0.1.0 때도 증명하지 못했다: 프로세스 전체의 상태이므로, 깊은 재귀가 돌 때
함수마다 어느 tier의 어떤 코드가 있는지(기본 tier의 동적 승격과 그 백그라운드 컴파일, baseline tier가 메모리
압박에 비웠다가 가장 깊은 곳에서 다시 컴파일하는 Liftoff 코드)로 보인다. 그래서 아래의 여유는 본 것 중 가장
낮은 값에 대해 적는다.

그래서 예산은 **256 KiB**: 가장 나쁜 값(if 블록 129겹, 디버그 run, `--no-liftoff`의 한 프로세스) 363 KiB에
1.42배(다른 프로세스들은 371 KiB), `interp_stack.rs`의 여섯 모양에는 2.06배 이상(가장 작은 값 527 KiB)의
여유다. 그 예산 안에서 여섯 모양이 모두 149단계 이상 가고(direct의 Run은 380), if 블록 10겹 안의 `x = f(n - 1)`도
79(디버그)·99(Run)단계까지 가므로 깊이 한계 64가 보통 재귀의 한계다 — 네이티브와 같은 N이다. 루프는 단계당
비용이 if 블록보다 크다: loop 10겹 안의 `return 1 + f(n - 1)`은 기본 예산에서 53(Run)·46(디버그)에서 멈춘다(if
블록 10겹 안의 같은 식은 64·64; 2026-11-18, 0.2.0의 마지막 `dist/wasm`). 더 깊게 중첩된
재귀만 64 전에 예산에서 멈춘다(Run / 디버그: if 블록 64겹 21 / 16, 129겹 11 / 8, loop 129겹 5 / 5, 단항
`-` 389개 5 / 5, 배열 리터럴 129겹 18 / 18, 객체 리터럴 97겹 23 / 23, 호출 인자 129겹 8 / 8, 392항 합 5 / 5,
멤버 체인 129겹 8 / 8; jar는 if 블록이 62겹 이하면 64단계까지 가고, 약 64겹부터는 JIT와 부하에 따라 스택이
넘친다 — R-VAL-2, R-WASM-3). 측정한 모든 모양이 Run·디버그 run·import 경유로, 세 tier 모두에서 트랩 없이
오류로 끝난다(기본값에서 2,520 run 중 트랩 0; `engine-checks.mjs`는 기본 tier에서 모든 모양의 Run과 디버그 run,
`multi` 워커를 매번 검사한다). 0.1.0에서는 가장 깊은 단계에서 문장마다 디버거로 멈춰도(브레이크포인트를 모든
줄에), 그리고 `multi` 워커 안의 재귀도 마찬가지임을 확인했다(한도를 넘은 워커만 스레드 오류).

V8 스택을 500 KB로 줄이면(`node --stack-size=500`) 기본 예산 256 KiB에서는 run 840개 중 192개(기본 tier)·
312개(`--liftoff-only`)·264개(`--no-liftoff`)가 트랩된다 — 위 표의 500 KB 열이 256보다 작은 모양이다. 그런
호스트는 `cfg.stackBudget`을 낮춘다 — **160 KiB**면 측정한 모든 모양이 500 KB 스택의 세 tier에서 오류로
끝난다(2,520 run 중 트랩 0; `engine-checks.mjs`가 매번 검사). 여유는 1.09배(가장 낮은 값 175 KiB: if 블록 129겹,
Run, `--no-liftoff`)로 프로세스 사이의 차이와 비슷하다. 브라우저 워커가 그런 경우다. Chrome 154(macOS)에서 Part D의
모양(17가지 × Run·디버그, 그리고 바이너리·모듈 경유: 35칸)을 한 프로세스씩 잰 값(2026-11-17, 리드가 브라우저
자동화로; UTF-16 병합 전의 0.2.0 엔진 빌드, 1,808,751 B)은 이렇다. 메인 스레드(단순 JS 재귀 깊이 11,193)는 트랩
없는 최대 예산이 487 KiB(객체 리터럴 97겹, Run·디버그)라 기본 256 KiB에 1.90배 여유가 있고, 멈추는 깊이는 위
표의 Node 값과 같다. 전용 워커(단순 JS 재귀 깊이 6,243 / 5,317, 두 번)는 메인 스레드의 절반쯤 되는 스택을 받아
247 KiB(if 블록 129겹 Run, 객체 리터럴 97겹 Run; 두 번 모두 같다)이고, 256 KiB 아래로 내려가는 칸이 넷이다(if
블록 64겹 디버그 251, if 블록 129겹 Run 247, 객체 리터럴 Run 247, 객체 리터럴 디버그 251 KiB) — 엔진 기본값이면
워커에서 트랩이 난다. 160 KiB는 거기에 1.54배 여유가 있고, 글루의 기본값으로는 두 곳 모두 트랩이 없었다. (0.1.0
엔진은 2026-10-20에 메인 515–519 KiB, 워커 267 KiB였다.) 그래서 글루는
기본으로(`stackBudget` 로드 옵션의 기본값 `'auto'`) 브라우저 워커(`WorkerGlobalScope`)에서 이
160 KiB(`SMALL_STACK_BUDGET`)를, 그 밖(메인 스레드, Node)에서는 엔진 기본값을 쓴다 — 트랩을 걸기보다 일찍 깊이
오류로 끝나는 편이 낫다. 그 예산에서는 if 블록 10겹 안의 `x = f(n - 1)`이 64가 아니라 62(Run)·49(디버그)에서
멈추고(Node의 500 KB 스택에서도, Chrome 워커에서도), 같은 블록 안의 `return 1 + f(n - 1)`은 59·47, loop 10겹 안의
`return 1 + f(n - 1)`은 33·29에서 멈춘다(2026-11-18, 0.2.0의 마지막 `dist/wasm`).
바이트 수를 직접 줄 수도 있고, `stackBudget: undefined`(또는 `null`)면 워커에서도 엔진 기본값이다(run의 cfg
값이 언제나 우선). 엔진의 기본값 256 KiB는 그대로다. 스택이 큰 호스트는 예산과 깊이 한계를 함께 올릴 수
있다. 0.1.0 때 잰 것: opt-level 3·2·z는 단계당 스택을 줄이지 못했고(s가 가장 낫거나 같다), 선형 메모리의
16 MiB 그림자 스택은 그 자체로는 6,000–25,000단계를 버티므로 한계가 아니며, 가드 비용(호출마다 주소 비교 하나,
poll마다 스레드 로컬 하나)은 측정 오차 안이었다(아래 검증 절).

**poll 예산.** 기본 **5,000 step**(문장과 루프 반복, `cfg.pollBudget`, `config.rs` `DEFAULT_POLL_BUDGET`).
`poll-budget-probe.mjs`(Node 25, 워밍업 후; 2026-11-17 0.2.0 엔진, 다른 작업으로 load average가 6–10인 상태에서
3회): fixture 코드 한 step은 중앙값 1.5–2.0 µs, p90 4.1–4.7 µs(정규식·파일 I/O·`TEXT`는 42 µs까지) — 그래서 poll
한 번이 fixture 같은 코드에서 7–10 ms(p90 20–24 ms), 루프 위주 코드에서 0.5–2.3 ms(p95 6.7 ms 이하)다. Stop은
run을 0.09–1.64 ms 안에 끝낸다(30회). 0.1.0의 엔진을 덜 붐빌 때(load average 약 2) 재면 step 중앙값 1.0–1.1 µs,
p90 1.5–1.6 µs, 루프 위주 코드의 poll 0.4–1.7 ms, Stop 0.03–0.24 ms였다. 예산은 시간이 아니라 step을 센다: 큰
배열의 SORT 한 번이나 `a = PUSH(a, x)`처럼 매번 배열을 복사하는 루프는 step 하나가 길다.

**메모리 부족.** 인스턴스 하나의 선형 메모리는 최대 4 GiB다. 할당이 실패하면 전역 할당자
(`abi.rs`)가 `pt_host.panic`으로 `memory allocation of N bytes failed`를 알리고(std의 OOM 경로는
panic hook을 부르지 않는다), 이어지는 트랩의 메시지가 된다 — 그 run만 끝난다. `pt_alloc`은 줄 수
없는 크기(2 GiB 초과, 또는 메모리를 그만큼 늘릴 수 없을 때)에 트랩 대신 0을 돌려준다.
`PROPERTEE_WASM_HEAVY=1 node web/test/engine-checks.mjs`가 이 경로를 실제로 검사한다(최대 RSS 약 4.2 GB,
0.6 s; 2026-11-17).

**HTTP.** 글루의 기본 `host.http`(`fetchHttp`)는 요청을 Java `HttpURLConnection`처럼 만든다
(네이티브 플랫폼과 같은 규칙: 7개 메서드, 헤더 이름·값 검사와 Java 메시지, 제한 헤더 제거,
대소문자 무시 교체, 본문이 있으면 GET→POST·`http`에서 TRACE 거부(Java처럼 `https`에서는
연결한다)· `application/x-www-form-urlencoded` 기본값, 본문은 UTF-8 바이트). 스크립트가
`Accept-Encoding`을 정하지 않으면 `Accept-Encoding: identity`를 더한다(Java는 보내지 않고 압축된
본문을 바이트 그대로 넘기는데, fetch는 풀어 버린다). 타임아웃은 응답 머리가 오면, 그리고 본문
조각마다 다시 시작하므로 머리 뒤에는 조각마다 기다림을 따로 잰다(Java가 읽기마다 재듯이). 그러나
첫 기다림 하나가 연결, 업로드, 모든 리다이렉트, 응답 머리 전체를 덮는다(fetch가 이를 한 번의
호출로 한다). Java는 연결을 따로 재고, 업로드는 재지 않으며, 읽기(응답 머리의 읽기 포함)와
리다이렉트마다 새로 재므로, 천천히 오는 응답 머리, 리다이렉트 사슬, 업로드가 합쳐서 타임아웃보다
오래 걸리면 jar와 네이티브 플랫폼은 끝내는데 글루는 `Read timed out`으로 실패한다(1,000 ms
타임아웃에서: 헤더 줄이 300 ms마다 와 1.5 s 걸리는 응답 머리, 600 ms씩 걸리는 응답 3개의
리다이렉트 사슬, 서버가 약 7 s에 걸쳐 읽는 8 MiB 업로드). 글루는 `redirect: 'follow'`를 그대로
쓴다(브라우저는 `redirect: 'manual'`에 불투명한 응답을 주고, Node에서만 쓰는 경로는 Node와
브라우저를 다르게 만든다). `engine-checks.mjs`가 로컬 서버로 jar 출력과 바이트 단위로
비교한다(서버가 본 요청은 고른 필드만). 남는 차이는 fetch 자체에서 온다: 응답 헤더 이름이
소문자·정렬, 같은 이름 헤더가 `, `로 합쳐짐, fetch가 더하는 요청 헤더(`accept-language`,
`sec-fetch-mode`, `user-agent`; 본문 없는 `PUT`·`POST`의 `content-length: 0`)와 그 순서, 접힌
헤더 값·Latin-1 밖 헤더 값·`Expect`·토큰이 아닌 헤더 이름은 fetch가 거부, fetch는 TRACE를 아예
보내지 못함, `Content-Encoding`을 풂, Fetch 표준의 리다이렉트 규칙(`300`은 따르지 않고 `308`은
따름, `303`은 `HEAD` 밖의 모든 메서드를 `GET`으로, 20번까지), `407`·중간 `1xx`·Java가 읽는 느슨한
프레이밍은 실패, `Connect timed out`도 `Read timed out`, 그 밖의 실패 문구는 fetch(Node에서는
undici)의 것, 브라우저에서는 실패 원인이 `Failed to fetch`. 모두 `ABI.md`와 편차 목록(R-WASM-2)에
있다. jar의 HTTP가 필요한 호스트는 자기 `host.http`를 넘긴다.

**값 중첩.** JSON 텍스트는 모든 대상에서 1,000단계까지 읽는다(`json::MAX_DEPTH`, 스펙 v0.35.0; 0.1.0에서는
10,000단계, 그 전 wasm32는 2,000단계). 호스트가 브리지로 넘기는 JSON(cfg, 외부 함수의 답)도 같은 파서를 거치므로
1,000단계까지다. 파서가 중첩을 네이티브 스택에 두지 않으므로 이 상한은 스택 때문이 아니라 명세 때문이다.
`depth-probe.mjs` Part C는 1,000단계 배열·객체를 JSON_PARSE, 표시, `==`, JSON_FORMAT, 복사, 멤버 쓰기, 함수 호출,
external, 디버그 스냅샷, outcome, 해제까지 거치게 하고(2026-11-17: 288 run 모두 통과; 1,001단계의 JSON_PARSE는
에러다), Part A는 값 해제·동등 비교·표시·JSON·ABI 인코딩·materialize가 200만 단계를 넘어도 안전함을 본다(0.1.0의
Part C는 10,000단계 값으로 돌았다).

### 검증 (Node 25)

```sh
node web/test/wasm-conformance.mjs --smoke           # ABI·글루·validate·핸들 수명·플레이그라운드 연동, 인터프리터가 있으면 엔진 검사(engine-checks.mjs)까지
node web/test/wasm-conformance.mjs --repeat 5 --clock both   # 198 fixture × 5회, 실시간·가상 시계
node web/test/playground-samples.mjs                 # 플레이그라운드 샘플 26개 vs 참조(jar) 출력 (--clock virtual도)
node web/test/playground-page.mjs                    # 엔진을 찾는 순서(저장소·배포 배치에서 실패하는 요청 없음), 페이지 스크립트의 Run/Debug/Step/Stop 연동, 결과·변수 패널의 키 순서(jar 비교), multi에서 Stop 한 번, 세션 뒤 변수 패널 비움, 읽지 않은 FILE_LINES 배열의 표시, SHELL 모의의 키 순서, 키워드 강조(onerror·onstop·otherwise 포함, on은 이름)와 키워드 바, 1부터 세는 위치, 핸들러가 이어 돈 실패를 한 번만 보이기, 가상 저장소의 모듈이 import하는 모듈
node web/test/engine-checks.mjs                      # 호출 깊이 한계·스택 예산(모든 재귀 모양, 500 KB 스택의 SMALL_STACK_BUDGET)·깊은 값·poll 예산과 Stop·디버거 스텝·fetch 어댑터·호스트를 거친 키 순서(jar 비교)·재진입한 pt_run_new
node web/test/abi-fuzz.mjs --seeds 50                # ABI 무작위 호출 순서(시드 재현): 트랩 없음·반환 코드·결정성·라운드 동일성·누수 없음(살아 있는 힙 바이트, 계속 자라지 않는 메모리; --leak BYTES: 음성 대조)
node web/test/glue-run.mjs                           # 글루 poll 루프(모의 엔진): sleep·yield·요청·abort·트랩·MessageChannel 경로, 값 텍스트·ordered(Map) 디코딩·parsePtJson/hostJson·stackBudget 옵션·setBreakpoints 검사·줄 앞의 U+FEFF·기본 fetchHttp의 본문 디코딩(맨 앞의 U+FEFF, 잘못된 UTF-8은 JDK 규칙)·`Accept-Encoding: identity`·응답 머리와 본문 조각마다 다시 시작하는 타임아웃
node web/test/depth-probe.mjs                        # 측정: A 값 중첩, B 가드 없는 사용자 재귀, C 깊은 값 경로, D 스택 예산 (S 단계당 그림자 스택: --part s; --table N: 위의 표 — 세 tier·두 스택마다 프로세스 N개의 최솟값, --raw/--report로 여러 번을 합친다)
node web/test/poll-budget-probe.mjs                  # 측정: step 비용, 예산별 poll 시간, Stop 지연
node web/test/width-table.mjs                        # 출력 창의 폭 표(엔진의 width.rs에서 만든다; --write면 index.html에 넣는다 — playground-page.mjs가 같은지 검사)
node web/test/build-scripts.mjs                      # build-wasm.sh·build-linux.sh가 cargo가 만든 것을 dist/로 복사하는지(target 디렉터리 설정 방식별, build.target; 가짜 cargo build, 컴파일 없음), 리매핑·THIRD-PARTY-NOTICES·dist 안에서 검사되는 .sha256, RUSTFLAGS 거부, --musl-only, dist/의 바이너리를 덮어쓰지 않고 새 파일로, build-wasm.sh --probe(그 밖의 인자는 사용법 오류), PATH의 cargo 우선, 가짜 wasm-opt(기능 인자, 실패 시 dist/wasm 그대로)
cargo test -p propertee-wasm                         # 같은 smoke와 fixture를 cargo test로 (node·dist/wasm 없으면 skip)
```

`web/test/node-fs.mjs`는 실행하는 검사가 아니라 fixture 하네스(`wasm-conformance.mjs`)와 `engine-checks.mjs`가 run에
주는 파일 플랫폼(`host.fs`)이다: Node `fs` 위에서 기본 플랫폼(Java NIO)처럼 동작하고, 실패는 ABI.md §Calls대로 io
에러 종류와 실패한 경로로 답한다(EPERM은 `Other`와 이유 `Operation not permitted`). 그래서 이 하네스들이 wasm의
파일 에러 문구(`No such file or directory: <path>` 등)도 jar와 비교한다.

fixture 하네스와 샘플 하네스는 fixture 198개(`140_list_dir_pattern`·`196_list_dir_patterns`·`197_file_encodings`·`199_list_dir_options`에도 다른 파일
fixture처럼 `testDir`을 주고, `133_import_modules`·`200_nested_imports`에는 fixture의 모듈 파일을 읽는 `resolveModule`을 준다)·샘플 26개를 모두 전체 비교한다(샘플 결과는 `outcome.resultJson` 텍스트로 비교하므로 키 순서도 본다).
`--multi auto|prefix|full`(`PROPERTEE_WASM_MULTI`, 공용 목록 `web/test/stage2.mjs`)은 `multi`가 1단계 스텁이던
빌드용으로 남은 것이다: `auto`가 스텁을 감지하면 `multi`를 쓰는 fixture 43개·샘플 6개(그때의 fixture 136개
기준)를 첫 `multi`까지만 검사한다 — 지금 빌드에서는 `auto`가 전체 비교를 고른다.

측정 결과(2026-12-28, 스펙 v0.48.0과 읽은 `FILE_LINES` 배열의 깊은 복사를 옮긴 `dist/wasm`의 엔진(버전 0.13.0); load average 약 4–7; 두 시계를 동시에 돌림):
fixture 198개 × 5회 × 실시간·가상 시계 = 1,980 run에서 검사 396개가 모두 일치했고 실시간 54 s, 가상 시계 10 s가 걸렸다.
샘플 26개, smoke 84개, `playground-page.mjs` 28개, `glue-run.mjs` 27개, `engine-checks.mjs` 18개, `abi-fuzz.mjs --seeds 20`,
`build-scripts.mjs` 22개도 모두 통과한다. 0.13.0 빌드(2026-12-24)는 fixture 194개 × 5회 × 두 시계 1,940 run에서 검사 388개가
모두 일치했고 실시간 56 s, 가상 시계 16 s가 걸렸다(load average 약 15–28). 0.12.0 빌드(2026-12-22)는 fixture 193개 × 5회 × 두 시계 1,930 run에서 검사 386개가
모두 일치했고 실시간 60 s, 가상 시계 22 s가 걸렸다(load average 약 15–30). 0.11.1 빌드(2026-12-19)는 fixture 192개 × 5회 × 두
시계 1,920 run에서 검사 384개가 모두 일치했고 45 s가 걸렸다. 0.11.0 빌드(2026-12-18)는 같은 1,920 run에서
검사 384개가 모두 일치했고 46 s가 걸렸다. 0.10.1 빌드(2026-12-18)는 같은 1,920 run에서
검사 384개가 모두 일치했고 46 s가 걸렸다(smoke 82개, `playground-page.mjs` 26개). 0.10.0 빌드(2026-12-18)는 같은 1,920 run에서
검사 384개가 모두 일치했고 45 s가 걸렸다. 0.9.0 빌드(2026-12-18)는 fixture 191개 × 5회 × 두
시계 1,910 run에서 검사 382개가 모두 일치했고 44 s가 걸렸다. 0.8.0 빌드(2026-12-17)는 같은 1,910 run에서
검사 382개가 모두 일치했고 47 s가 걸렸다(`build-scripts.mjs` 21개). 0.7.0 빌드(2026-12-17)는 fixture 190개 × 5회 × 두
시계 1,900 run에서 검사 380개가 모두 일치했고 51 s가 걸렸다(smoke 81개, `playground-page.mjs` 25개). 0.6.1 빌드(2026-12-12)는 fixture 189개 × 5회 × 두
시계 1,890 run에서 검사 378개가 모두 일치했고 43 s가 걸렸다. 0.6.0 빌드(2026-12-05)는 같은 1,890 run에서
검사 378개가 모두 일치했고 44 s가 걸렸다. 0.5.1 빌드(2026-12-01)는 fixture 185개 × 5회 × 두 시계 1,850 run에서
검사 370개가 모두 일치했고 43 s가 걸렸다. 0.5.0 빌드(2026-12-01)는 fixture 184개 × 5회 × 두 시계 1,840 run에서
검사 368개가 모두 일치했고 43 s가 걸렸다. 0.4.0 빌드(2026-11-30)는 fixture 183개 × 5회 × 두 시계 1,830 run에서
검사 366개가 모두 일치했고 41 s가 걸렸다. 0.3.0 빌드(2026-11-29)는 fixture 175개 ×
5회 × 두 시계 1,750 run에서 검사 350개가 모두 일치했고 21 s가 걸렸다. 샘플 25개가 두 시계에서 일치한다. smoke는 81개(글루 검사 27개, 페이지 검사 25개, 엔진
검사 18개, 그 밖 11개)가 약 6 s에 통과하고, 따로 돌린 `glue-run.mjs` 27개, `playground-page.mjs` 25개,
`engine-checks.mjs` 18개, `abi-fuzz.mjs --seeds 20`의 시드 20개, `build-scripts.mjs` 21개도 모두 통과한다. 0.2.0
빌드(2026-11-18, c5940a3, load average 약 6–16)는 fixture 172개 × 5회 × 두 시계 1,720 run에서 검사 344개가 모두
일치(24 s)했고 smoke 80개가 약 7 s에 통과했다. 0.1.0 빌드(2026-10-20)는 fixture 136개 × 5회 × 두
시계 1,360 run이 모두 일치(19 s)했고, smoke 68개(글루 검사 25개, 페이지 검사 18개, 엔진 검사 14개, ABI 퍼저 시드
4개 포함)가 약 4 s에 통과했다. ABI 퍼저는 시드마다 같은 무작위 호출 순서를 라운드(기본 3)만큼 한
인스턴스에서 되풀이하고 누수를 본다. 비교가 뜻을 가지려면 라운드가 정말 같아야 하므로, 라운드마다 같은
시드·시계·모델 상태에서 시작하고(`random` import는 따로 둔 생성기를 라운드마다 다시 seed, 앞 라운드에서
해제된 핸들은 무작위 선택에 넣지 않고 라운드 시작에서 정해진 순서로 `-4`인지 검사), 각 라운드의 trace(export
호출과 반환 코드, import와 퍼저의 응답; 핸들은 라운드 안의 순번, 주소는 뺌)가 라운드 0과 사건 단위로 같아야
한다 — 처음 다른 사건에서 그 시드가 실패한다. 메모리는 두 가지로 본다. 정확: wasm 전역 할당자의 살아 있는
바이트(진단 export `pt_heap_live`, ABI.md)가 라운드 2부터 각 라운드 끝에서 라운드 1 끝과 같아야 한다 —
크기와 상관없이 누수는 라운드 2에서 걸린다(`--leak 70000`: 시드 300개 중 300개). 기준이 라운드 0이 아니라
라운드 1인 것은 캐시나 풀이 첫 라운드에 채워지는 것을 견디려는 것이다(성능 작업의 deep-copy 풀을 합친 이
빌드에서도 시드 200개 × 8 round 모두 라운드 0 끝이 이미 라운드 1 끝과 같았다 — 풀은 라운드 0 안에서 고정점에
이른다). 페이지: 살아 있는 바이트가 정확해도 선형 메모리는 라운드 1 뒤에 한 번 자랄 수 있다 — 깊은 JSON
입력을 파싱하는 448 KiB의 일시 요청이 앞 라운드들이 남긴 빈 블록 배치에서 들어갈 자리를 찾지 못하는 할당기
단편화이고, 메모리는 줄지 않으므로 그 뒤로는 평평하다(시드 약 2,100개에 1개). 그래서 라운드 1 뒤에 메모리가
자란 시드는 8 round로 다시 돌려 라운드 1 뒤의 둘 이상의 라운드에서 자랄 때만 실패하고, 다시 돌린 것을 그
시드의 줄에 보인다. `pt_heap_live`가 없는 이전 빌드는 그렇다고 알리고 페이지 검사만, 그 export 전의 엄격한
꼴로 한다: 살아 있는 바이트 없이는 단편화와 누수를 가릴 수 없으므로 라운드 1 뒤에 한 번이라도 자라면
실패하고, 다시 돌려 봐주지 않는다(라운드마다 컨테이너 풀이 차던 성능 작업의 이전 변형은 시드 300개 중
266개가 실패하고, 이 빌드에서 export 이름만 바꾼 사본은 `--leak 70000`에서 시드 100개(400000–400099) 중
13개가 잡힌다(성능 라운드를 합치기 전 빌드에서는 17개) — 페이지만 보는 검사의 감도는 힙의 여유분에 묶인다).
`--rounds`가 3보다 작으면 비교할 라운드가 없어 메모리를 보지 않으며, 퍼저가 그렇다고 알린다. 0.2.0 빌드
(2026-11-17): `--seeds 50` 50/50, 새 시드 777000–777299(3,000 step × 3 round) 300/300, 782000–782999(1,500 step ×
3 round) 1,000/1,000, 그 직전 빌드의 779000–779999 1,000/1,000, `--leak 70000`은 10개 모두 잡았다. 퍼저는 이제 1부터
세는 열과 `handler`도 보고, 다른 run의 poll 안에서 poll된 run의 깊이 에러는 바깥 poll의 예산에도 묶이므로(ABI.md)
깊이를 비교하지 않는다(시드 777289: 41 대신 40에서 멈췄다). 0.1.0 빌드:
`abi-fuzz-long`(시드 300개, 3,000 step × 3 round) 300/300(시드 44436–44735, 49 s), 새 시드
3,000개(160000–162999) 3,000/3,000, `--leak 70000`은 시드 300개(163000–163299) 중 300개 — 다시 돌린
시드(44670, 160229)는 라운드 2에서 8 page 한 번 자라고 8 round까지 평평해(살아 있는 바이트 일정) 통과했다.
성능 라운드를 합치기 전 빌드에서는 시드 3,300개(6325–6624, 10000–12699, 78265–78564)가
3,300/3,300이었다(12106·78432를 다시 돌림). 2026-10-20 전에는 앞 라운드에서 해제된 run이 무작위 선택에
들어가 모든 시드에서 라운드가 처음 열몇 동작 안에 갈라졌으므로, 메모리 검사는 서로 다른 작업을 비교했고 가끔
거짓으로 실패했다(시드 6379·6609·57560). 그보다 이전 빌드의 시드 900개(3,000 step × 2 round; 그중 600개는
실시간 시계와 작은 poll 예산도 섞어서, 시드 300개에 약 87 s)와 시드 50개(1,500 step × 2 round, V8 세 tier,
예산이 멈추는 재귀를 더한 말뭉치)는 2 round라서 메모리 검사가 돌지 않은 실행이다(m9-decisions (e)11). 스택
예산 가드의 비용은 측정 오차 안이다(0.1.0 때 잰 값, 0.2.0에서는 다시 재지 않았다: `cpu.tee`, 21회 교차 실행의
최솟값/중앙값, 가드 전 → 가드 후): 네이티브
release fib(24) 71/78 → 71/76 ms, 30만 회 루프 185/191 → 186/196 ms; wasm(Node 25) fib(24) 117/130 →
120/129 ms, 루프 311/340 → 316/337 ms. `propertee.wasm`은 5,475 B(gzip 485 B) 늘었다.

### 플레이그라운드 (`web/playground/index.html`)

빌드 단계 없음. 정적 HTTP 서버로 연다(`fetch`는 `file://`를 읽지 못한다). 글루와 엔진은 두 배치 중
하나에 있다:

- 저장소 배치: 저장소 루트를 서빙하고 `/web/playground/`를 연다 — 글루 `../propertee.js`(=`web/`),
  엔진 `../../dist/wasm/propertee.wasm`.
  ```sh
  sh build-wasm.sh && python3 -m http.server 8000   # → http://localhost:8000/web/playground/
  ```
- 배포 배치: `index.html` 옆에 `dist/wasm/propertee.js`와 `propertee.wasm`을 둔다(라이선스 고지
  `dist/wasm/THIRD-PARTY-NOTICES`도 함께 올린다).

페이지는 주소의 디렉터리가 `/web/playground/`이면 저장소 배치를, 아니면 배포 배치를 먼저 보고, 거기에 엔진이
없을 때만 다른 배치를 본다. 브라우저는 404를 포함해 실패한 요청을 모두 콘솔에 에러로 찍는데, 이렇게 고르므로 위의
두 배치에서는 실패하는 요청이 생기지 않는다. 배포 배치를 `web/playground/`라는 디렉터리에 두면 저장소 배치를 먼저
찾느라 404가 하나 찍히지만 페이지는 그대로 동작한다.

온라인 플레이그라운드(GitHub Pages, https://flatide.github.io/propertee2-rust/)는 배포 배치다.
`.github/workflows/pages.yml`이 `main`에서 페이지(`web/playground/`)나 `dist/wasm/`이나 워크플로 자신이 바뀔
때(또는 Actions 탭에서 직접 실행하면) `dist/wasm`의 `.sha256`을 검사하고 `index.html`, `propertee.js`,
`propertee.wasm`, `THIRD-PARTY-NOTICES`를 사이트 루트에 올린다. 여기서는 빌드하지 않으므로 엔진을 바꾸려면
`sh build-wasm.sh`로 만든 `dist/wasm/`을 커밋한다.

출력 창은 엔진의 열을 지킨다: 출력 글꼴은 한글·CJK 같은 넓은 문자를 두 칸과 다른 너비로 그리므로(SF Mono
13 px에서 한글·CJK는 약 1.44칸), 엔진의 폭 규칙(`width.rs`: 폭 0 구간 먼저, 그다음 넓은 구간)으로 두 칸인 문자가
이어진 구간을 그 뒤의 폭 0 문자와 함께 문자당 정확히 2ch 너비의 inline-block 상자(`span.wide`)에 넣는다 — 그래서
`ALIGN_*`·`FORMAT`으로 채운 표가 jar의 출력처럼 맞는다. 상자 하나에는 넓은 문자가 많아야 8개라 긴 CJK 줄도
줄바꿈되고, ASCII만인 텍스트는 그대로 붙이며, 텍스트 자체(복사한 출력)는 바뀌지 않는다. 페이지의 폭 표
`WIDTH_TABLE`은 `node web/test/width-table.mjs --write`가 `width.rs`에서 만든다.

## 다른 워크스페이스에 임베드할 때 (floe 등)

`propertee-core`를 path dependency로 넣는 워크스페이스가 크레이트를 vendor한다면(`floe/rust`는 crates.io를 자기
`vendor/`로 대체한다) regex 계열 5개가 그 `vendor/`에 있어야 한다. 이 저장소는 0.3.0부터 크레이트를 동봉하지
않으므로, 이 저장소에서 `cargo vendor`로 임시 디렉터리에 5개를 받아(cargo의 캐시나 crates.io에서) 복사한다.
floe의 `vendor/`에 직접 `cargo vendor`를 돌리면 안 된다: 그 디렉터리를 그 워크스페이스 하나 기준으로 다시 쓰므로,
같은 디렉터리를 쓰는 rust-floe 스냅샷(`../floe/rust/vendor`)의 `--locked` 빌드가 깨진다. 복사한 뒤 `--offline`으로
한 번 빌드해 `Cargo.lock`에 기록하고, 그다음부터 `--locked`로 빌드한다:

```sh
cd propertee-rust
cargo vendor --locked /tmp/pt-vendor   # 이 저장소 Cargo.lock의 크레이트 5개
cd ../floe/rust
for c in aho-corasick memchr regex regex-automata regex-syntax; do
    cp -R /tmp/pt-vendor/$c vendor/
done
cargo build --offline            # vendor/로 해석해 새 패키지를 Cargo.lock에 추가한다
cargo build --offline --locked   # 이후로는 Cargo.lock이 완전하다
```

버전은 이 저장소의 `Cargo.lock`과 같다(regex 1.12.3 / regex-automata 0.4.14 / regex-syntax 0.8.10 /
aho-corasick 1.1.4 / memchr 2.8.3). 이렇게 받은 5개 디렉터리는 0.3.0 전까지 이 저장소의 `vendor/`에 있던 것과
바이트 단위로 같다(숨은 `.cargo-checksum.json`까지, 2026-11-29 확인). 툴체인·edition은 2021 / 1.97로 같다.
2026-10-20에 `floe/rust` 사본과 이 트리로 빈 `CARGO_HOME`에서 확인했다(그때는 이 저장소의 `vendor/`에서
복사했다): 의존성을 넣은 멤버의 빌드가 ``no matching package named `regex` found``로 실패하고, 위 복사 뒤
`cargo build --offline`이 `Cargo.lock`에 패키지 6개(regex 계열 5개와 `propertee-core`)만 더하고, `--locked`
빌드와 `MATCHES`를 부르는 예제가 돈다. 의존성을 넣는 방법, 체크섬 표, 검증 내역, 버전을 올리는 절차는
[docs/embedding.md](docs/embedding.md)("A workspace that vendors its crates")에 있다.
