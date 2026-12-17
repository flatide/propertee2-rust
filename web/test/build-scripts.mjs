#!/usr/bin/env node
// build-wasm.sh and build-linux.sh copy what cargo built into dist/, wherever cargo's target
// directory is set — target/ by default, CARGO_TARGET_DIR (relative or absolute),
// CARGO_BUILD_TARGET_DIR, build.target-dir in a cargo config next to the checkout or in
// CARGO_HOME — and also with a build.target set, never a stale file left in target/. A target
// directory from cargo metadata that JSON has to escape stops the build instead. Each build also
// gets the path remaps (the checkout and CARGO_HOME, whose registry cache holds the dependencies),
// THIRD-PARTY-NOTICES next to its outputs, and .sha256 files that
// `sha256sum -c` verifies inside the output directory (BUILD.md 확인). Also checked: RUSTFLAGS or
// CARGO_ENCODED_RUSTFLAGS in the environment (even empty) stops both scripts before they build,
// `build-linux.sh --musl-only` builds the static binaries alone, `build-wasm.sh --probe` the depth
// probe as well, any other argument is a usage error, the cargo first on PATH builds
// (~/.cargo/bin is only the fallback), and a wasm-opt on PATH gets the module's features and
// changes dist/wasm only when it succeeds.
// The scripts run in a temporary copy of the checkout with the real `cargo metadata` and
// `rustc -vV` and a stub `cargo build`, which writes a marker naming the package, target, profile
// and directory where cargo would put the artifact (and, next to it, the target's RUSTFLAGS
// variable), so nothing is compiled (a few seconds). wasm-opt is a stub too.
//
//   node web/test/build-scripts.mjs

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

/** The executable `name` on PATH, else in ~/.cargo/bin (rustup's proxies). */
function tool(name) {
    const dirs = [...(process.env.PATH || '').split(path.delimiter).filter(Boolean), path.join(os.homedir(), '.cargo', 'bin')];
    for (const dir of dirs) {
        const file = path.join(dir, name);
        try {
            fs.accessSync(file, fs.constants.X_OK);
            if (fs.statSync(file).isFile()) return file;
        } catch {
            // not here
        }
    }
    throw new Error(`${name} not found on PATH or in ~/.cargo/bin`);
}

// build-linux.sh's static binaries: dist/propertee2-linux-<arch> from each musl target
const MUSL = ['x86_64-unknown-linux-musl', 'aarch64-unknown-linux-musl'];
const staticDist = t => `dist/propertee2-linux-${t.split('-')[0]}`;

const STUB_CARGO = `#!/bin/sh
# cargo metadata: the real one; cargo build: a marker where cargo would put the artifact
case "$1" in
    metadata) exec "$PT_REAL_CARGO" "$@" ;;
    build) shift ;;
    *) echo "stub cargo: unexpected command $1" >&2; exit 2 ;;
esac
target= profile=debug package= example=
while [ $# -gt 0 ]; do
    case "$1" in
        --target) target=$2; shift ;;
        --release) profile=release ;;
        --profile) profile=$2; shift ;;
        -p) package=$2; shift ;;
        --example) example=$2; shift ;;
    esac
    shift
done
# without --target cargo builds for build.target, into <target dir>/<triple>
[ -n "$target" ] || target=\${CARGO_BUILD_TARGET:-}
case "$package" in
    propertee-cli) file=propertee2 ;;
    propertee-wasm) file=propertee_wasm.wasm ;;
    *) echo "stub cargo: unexpected package $package" >&2; exit 2 ;;
esac
dir="$PT_TARGET_DIR\${target:+/$target}/$profile"
# an example (build-wasm.sh --probe's depth_probe) goes to examples/
[ -z "$example" ] || { file=examples/$example.wasm; package="$package example $example"; }
mkdir -p "$(dirname "$dir/$file")"
printf '%s for %s (%s) in %s\\n' "$package" "\${target:-the host}" "$profile" "$PT_TARGET_DIR" > "$dir/$file"
# the flags the scripts give this target (the path remap)
printenv "CARGO_TARGET_$(printf '%s' "$target" | tr 'a-z-' 'A-Z_')_RUSTFLAGS" > "$dir/$file.flags"
`;

// wasm-opt: records its arguments; with PT_WASM_OPT_FAIL it fails after writing part of its output
const STUB_WASM_OPT = `#!/bin/sh
printf '%s\\n' "$@" > "$PT_WASM_OPT_ARGS"
out= in=
while [ $# -gt 0 ]; do
    case "$1" in
        -o) out=$2; shift ;;
        -*) ;;
        *) in=$1 ;;
    esac
    shift
done
if [ -n "\${PT_WASM_OPT_FAIL:-}" ]; then
    echo partial > "$out"
    echo "wasm-opt: [parse exception: unknown feature]" >&2
    exit 1
fi
{ cat "$in"; echo "optimized by the wasm-opt stub"; } > "$out"
`;

function main() {
    const realCargo = tool('cargo'), realRustc = tool('rustc');
    const host = spawnSync(realRustc, ['-vV'], { encoding: 'utf8' }).stdout.match(/^host: (.+)$/m)?.[1];
    if (!host) throw new Error('rustc -vV: no host');
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'pt-build-scripts-'));
    try {
        return cases(tmp, realCargo, realRustc, host);
    } finally {
        fs.rmSync(tmp, { recursive: true, force: true });
    }
}

function cases(tmp, realCargo, realRustc, host) {
    // the checkout: the scripts, the manifests and cargo config, the glue; crates/ linked
    const work = path.join(tmp, 'work');
    const checkout = path.join(work, 'checkout');
    fs.mkdirSync(path.join(checkout, '.cargo'), { recursive: true });
    fs.mkdirSync(path.join(checkout, 'web'));
    for (const f of ['build-wasm.sh', 'build-linux.sh', 'Cargo.toml', 'Cargo.lock', '.cargo/config.toml', 'web/propertee.js', 'THIRD-PARTY-NOTICES']) {
        fs.copyFileSync(path.join(ROOT, f), path.join(checkout, f));
    }
    fs.symlinkSync(path.join(ROOT, 'crates'), path.join(checkout, 'crates'));
    // the stubs, first on PATH (HOME has no .cargo/bin); no wasm-opt on PATH but in the wasm-opt checks
    const bin = path.join(tmp, 'bin');
    fs.mkdirSync(bin);
    const stub = (name, text) => fs.writeFileSync(path.join(bin, name), text, { mode: 0o755 });
    stub('cargo', STUB_CARGO);
    stub('rustc', '#!/bin/sh\nexec "$PT_REAL_RUSTC" "$@"\n');
    stub('rustup', '#!/bin/sh\nexit 0\n');
    const home = path.join(tmp, 'home');
    const emptyCargoHome = path.join(tmp, 'cargo-home');
    const cfgCargoHome = path.join(tmp, 'cargo-home-cfg');
    for (const d of [home, emptyCargoHome, cfgCargoHome]) fs.mkdirSync(d);
    const elsewhere = path.join(tmp, 'elsewhere');
    fs.writeFileSync(path.join(cfgCargoHome, 'config.toml'), `[build]\ntarget-dir = ${JSON.stringify(path.join(tmp, 'from-cargo-home'))}\n`);

    const env = extra => ({
        PATH: [bin, '/usr/bin', '/bin', '/usr/sbin', '/sbin'].join(':'),
        HOME: home,
        CARGO_HOME: emptyCargoHome,
        RUSTUP_HOME: process.env.RUSTUP_HOME || path.join(os.homedir(), '.rustup'),
        ...(process.env.RUSTUP_TOOLCHAIN ? { RUSTUP_TOOLCHAIN: process.env.RUSTUP_TOOLCHAIN } : {}),
        PT_REAL_CARGO: realCargo,
        PT_REAL_RUSTC: realRustc,
        ...extra,
    });
    const STALE = 'STALE\n';
    const plantStale = () => {
        for (const d of ['release', `${host}/release`, ...MUSL.map(t => `${t}/release`), 'wasm32-unknown-unknown/wasm']) {
            fs.mkdirSync(path.join(checkout, 'target', d), { recursive: true });
            fs.writeFileSync(path.join(checkout, 'target', d, d.startsWith('wasm32') ? 'propertee_wasm.wasm' : 'propertee2'), STALE);
        }
    };
    const reset = () => {
        for (const d of [path.join(checkout, 'dist'), path.join(checkout, 'target'), path.join(checkout, 'out-rel'), elsewhere,
            path.join(work, '.cargo'), path.join(work, 'from-parent'), path.join(tmp, 'from-cargo-home'), path.join(tmp, 'q"uote\\back')]) {
            fs.rmSync(d, { recursive: true, force: true });
        }
        plantStale();
    };
    const sh = (script, extra, args = []) => spawnSync('sh', [script, ...args], { cwd: checkout, env: env(extra), encoding: 'utf8' });
    const read = f => {
        try {
            return fs.readFileSync(path.join(checkout, f), 'utf8');
        } catch {
            return null;
        }
    };
    const darwin = os.platform() === 'darwin';
    const hostDist = darwin ? `dist/propertee2-macos-${spawnSync('uname', ['-m'], { encoding: 'utf8' }).stdout.trim()}` : 'dist/propertee2-linux-gnu';
    const remap = `--remap-path-prefix=${fs.realpathSync(checkout)}=propertee-rust`;
    // CARGO_HOME as cargo is given it (the dependencies compile from its registry cache) and resolved
    const homeRemaps = cargoHome => [...new Set([cargoHome, fs.realpathSync(cargoHome)])].map(d => `--remap-path-prefix=${d}=cargo-home`);
    const lacks = (t, flags, wanted) => {
        for (const w of wanted) if (!flags.split(/\s+/).includes(w)) throw new Error(`${t} flags ${JSON.stringify(flags)} lack ${w}`);
    };
    const NOTICES = read('THIRD-PARTY-NOTICES');

    const CASES = [
        ['the default target/', {}, path.join(checkout, 'target')],
        ['a relative CARGO_TARGET_DIR', { CARGO_TARGET_DIR: 'out-rel' }, path.join(checkout, 'out-rel')],
        ['a CARGO_TARGET_DIR with a quote and a backslash', { CARGO_TARGET_DIR: path.join(tmp, 'q"uote\\back') }, path.join(tmp, 'q"uote\\back')],
        ['CARGO_BUILD_TARGET_DIR', { CARGO_BUILD_TARGET_DIR: elsewhere }, elsewhere],
        ['CARGO_TARGET_DIR over CARGO_BUILD_TARGET_DIR', { CARGO_TARGET_DIR: 'out-rel', CARGO_BUILD_TARGET_DIR: elsewhere }, path.join(checkout, 'out-rel')],
        ['build.target-dir in a cargo config above the checkout', {}, path.join(work, 'from-parent'), () => {
            fs.mkdirSync(path.join(work, '.cargo'));
            fs.writeFileSync(path.join(work, '.cargo', 'config.toml'), '[build]\ntarget-dir = "from-parent"\n');
        }],
        ['build.target-dir in CARGO_HOME/config.toml', { CARGO_HOME: cfgCargoHome }, path.join(tmp, 'from-cargo-home')],
        ['build.target (CARGO_BUILD_TARGET)', { CARGO_BUILD_TARGET: 'x86_64-unknown-linux-musl' }, path.join(checkout, 'target')],
    ];
    let failed = 0;
    const check = (name, fn) => {
        try {
            fn();
            console.log(`ok    build: ${name}`);
        } catch (e) {
            failed++;
            console.log(`FAIL  build: ${name}\n      ${e.message.replaceAll('\n', '\n      ')}`);
        }
    };
    const expect = (what, actual, expected) => {
        if (actual !== expected) throw new Error(`${what}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
    };
    // every .sha256 of dir verifies there, as BUILD.md 확인 runs it (`cd dist && sha256sum -c …`)
    const verifySums = dir => {
        const sums = fs.readdirSync(path.join(checkout, dir)).filter(f => f.endsWith('.sha256'));
        if (!sums.length) throw new Error(`no .sha256 in ${dir}`);
        for (const f of sums) {
            const r = spawnSync('sh', ['-c', 'sha256sum -c "$1" 2>/dev/null || shasum -a 256 -c "$1"', 'sh', f],
                { cwd: path.join(checkout, dir), encoding: 'utf8' });
            expect(`(cd ${dir} && sha256sum -c ${f}) exit (${(r.stdout + r.stderr).trim()})`, r.status, 0);
        }
    };
    const notices = dir => expect(`${dir}/THIRD-PARTY-NOTICES`, read(`${dir}/THIRD-PARTY-NOTICES`), NOTICES);
    for (const [name, extra, dir, setup] of CASES) {
        check(`dist/ gets what cargo built, with ${name}`, () => {
            reset();
            setup?.();
            for (const script of ['build-linux.sh', 'build-wasm.sh']) {
                const r = sh(script, { ...extra, PT_TARGET_DIR: dir });
                expect(`${script} exit (stderr: ${r.stderr.trim()})`, r.status, 0);
            }
            // the host binary: for the host target, whether named (--target) or not
            const hostBuilt = read(hostDist);
            expect(hostDist, hostBuilt === `propertee-cli for the host (release) in ${dir}\n` ? `propertee-cli for ${host} (release) in ${dir}\n` : hostBuilt,
                `propertee-cli for ${host} (release) in ${dir}\n`);
            for (const t of MUSL) expect(staticDist(t), read(staticDist(t)), `propertee-cli for ${t} (release) in ${dir}\n`);
            expect('dist/wasm/propertee.wasm', read('dist/wasm/propertee.wasm'), `propertee-wasm for wasm32-unknown-unknown (wasm) in ${dir}\n`);
            expect('dist/wasm/propertee.js', read('dist/wasm/propertee.js'), read('web/propertee.js'));
            // the path remaps reached each build, with the configured flags kept by cargo
            for (const t of [host, ...MUSL, 'wasm32-unknown-unknown']) {
                const flags = fs.readFileSync(path.join(dir, t, t.startsWith('wasm32') ? 'wasm/propertee_wasm.wasm.flags' : 'release/propertee2.flags'), 'utf8');
                lacks(t, flags, [remap, ...homeRemaps(extra.CARGO_HOME || emptyCargoHome)]);
            }
            notices('dist');
            notices('dist/wasm');
            verifySums('dist');
            verifySums('dist/wasm');
        });
    }
    // a target directory from cargo metadata whose JSON form has an escape: the scripts stop
    // before building
    for (const name of ['q"uote', 'back\\slash']) {
        const dir = path.join(tmp, name);
        check(`CARGO_BUILD_TARGET_DIR ${name} stops the build`, () => {
            reset();
            for (const script of ['build-linux.sh', 'build-wasm.sh']) {
                const r = sh(script, { CARGO_BUILD_TARGET_DIR: dir, PT_TARGET_DIR: dir });
                if (r.status === 0 || !r.stderr.includes("cannot read cargo's target directory")) {
                    throw new Error(`${script}: exit ${r.status}, stderr ${JSON.stringify(r.stderr)}`);
                }
            }
            expect('dist/ made', fs.existsSync(path.join(checkout, 'dist')), false);
            expect('something built', fs.existsSync(dir), false);
        });
    }
    // THIRD-PARTY-NOTICES (tools/third-party-notices.py) is not older than Cargo.lock and the version
    check('THIRD-PARTY-NOTICES names this version and every crate Cargo.lock pins', () => {
        const version = fs.readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8').match(/^version = "([^"]*)"/m)?.[1];
        expect('the first line of THIRD-PARTY-NOTICES (run tools/third-party-notices.py)', NOTICES.split('\n')[0], `Third-party notices for propertee-rust ${version}`);
        const lock = fs.readFileSync(path.join(ROOT, 'Cargo.lock'), 'utf8');
        const pinned = [...lock.matchAll(/\[\[package\]\]\nname = "([^"]*)"\nversion = "([^"]*)"\nsource = "registry\+/g)].map(m => `${m[1]} ${m[2]} (`);
        if (pinned.length === 0) throw new Error('no crates.io package in Cargo.lock');
        for (const heading of pinned) {
            if (!NOTICES.split('\n').some(l => l.startsWith(heading))) throw new Error(`no "${heading}…" in THIRD-PARTY-NOTICES (run tools/third-party-notices.py)`);
        }
    });
    // RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS, set even to nothing, replaces every target's rustflags
    // in cargo (the config's and the remap): both scripts stop before they build
    for (const [name, value] of [['RUSTFLAGS', '-D warnings'], ['RUSTFLAGS', ''], ['CARGO_ENCODED_RUSTFLAGS', ''], ['CARGO_ENCODED_RUSTFLAGS', '-Dwarnings']]) {
        check(`${name}=${JSON.stringify(value)} stops the build`, () => {
            reset();
            const dir = path.join(tmp, 'from-rustflags');
            for (const script of ['build-linux.sh', 'build-wasm.sh']) {
                const r = sh(script, { [name]: value, CARGO_TARGET_DIR: dir, PT_TARGET_DIR: dir });
                if (r.status === 0 || !r.stderr.includes(`${name} is set`)) {
                    throw new Error(`${script}: exit ${r.status}, stderr ${JSON.stringify(r.stderr)}`);
                }
            }
            expect('dist/ made', fs.existsSync(path.join(checkout, 'dist')), false);
            expect('something built', fs.existsSync(dir), false);
        });
    }
    check('build-linux.sh --musl-only builds the static binaries alone', () => {
        reset();
        const dir = path.join(checkout, 'target');
        const r = sh('build-linux.sh', { PT_TARGET_DIR: dir }, ['--musl-only']);
        expect(`exit (stderr: ${r.stderr.trim()})`, r.status, 0);
        for (const t of MUSL) expect(staticDist(t), read(staticDist(t)), `propertee-cli for ${t} (release) in ${dir}\n`);
        expect(`${hostDist} made`, fs.existsSync(path.join(checkout, hostDist)), false);
        expect(`target/${host}/release/propertee2 (no host build)`, read(`target/${host}/release/propertee2`), STALE);
        for (const t of MUSL) {
            const flags = fs.readFileSync(path.join(dir, `${t}/release/propertee2.flags`), 'utf8');
            lacks(t, flags, [remap, ...homeRemaps(emptyCargoHome)]);
        }
        notices('dist');
        verifySums('dist');
        const bad = sh('build-linux.sh', { PT_TARGET_DIR: dir }, ['--musl']);
        if (bad.status === 0 || !bad.stderr.includes('usage: sh build-linux.sh [--musl-only]')) {
            throw new Error(`build-linux.sh --musl: exit ${bad.status}, stderr ${JSON.stringify(bad.stderr)}`);
        }
    });
    // a binary already in dist/ is replaced by a new file, not written over: macOS kills a process
    // started from a signed binary whose bytes changed in place (SIGKILL, exit 137). A hard link to
    // the old file keeps the old bytes only when the script made a new one.
    check('build-linux.sh puts each binary in a new file, not over the old one', () => {
        reset();
        const dir = path.join(checkout, 'target');
        const binaries = [hostDist, ...MUSL.map(staticDist)];
        fs.mkdirSync(path.join(checkout, 'dist'));
        const kept = path.join(tmp, 'kept');
        fs.rmSync(kept, { recursive: true, force: true });
        fs.mkdirSync(kept);
        binaries.forEach((b, i) => {
            fs.writeFileSync(path.join(checkout, b), 'OLD\n', { mode: 0o755 });
            fs.linkSync(path.join(checkout, b), path.join(kept, String(i)));
        });
        const r = sh('build-linux.sh', { PT_TARGET_DIR: dir });
        expect(`exit (stderr: ${r.stderr.trim()})`, r.status, 0);
        binaries.forEach((b, i) => {
            expect(`${b}'s old file`, fs.readFileSync(path.join(kept, String(i)), 'utf8'), 'OLD\n');
            if (read(b) === 'OLD\n') throw new Error(`${b} was not rebuilt`);
        });
        fs.rmSync(kept, { recursive: true, force: true });
    });
    check('build-wasm.sh --probe also builds the depth probe, and any other argument stops it', () => {
        reset();
        const dir = path.join(checkout, 'target');
        const probe = 'target/wasm32-unknown-unknown/wasm/examples/depth_probe.wasm';
        const plain = sh('build-wasm.sh', { PT_TARGET_DIR: dir });
        expect(`exit (stderr: ${plain.stderr.trim()})`, plain.status, 0);
        expect(`${probe} without --probe`, read(probe), null);
        const r = sh('build-wasm.sh', { PT_TARGET_DIR: dir }, ['--probe']);
        expect(`--probe exit (stderr: ${r.stderr.trim()})`, r.status, 0);
        expect('dist/wasm/propertee.wasm', read('dist/wasm/propertee.wasm'), `propertee-wasm for wasm32-unknown-unknown (wasm) in ${dir}\n`);
        expect(probe, read(probe), `propertee-wasm example depth_probe for wasm32-unknown-unknown (wasm) in ${dir}\n`);
        // a typo, the other script's option, a repeat, an extra or an empty argument: the usage, before
        // anything is built
        for (const args of [['--prob'], ['--musl-only'], ['--probe', '--probe'], ['--probe', 'x'], ['']]) {
            reset();
            const bad = sh('build-wasm.sh', { PT_TARGET_DIR: dir }, args);
            if (bad.status !== 1 || !bad.stderr.includes('build-wasm.sh: usage: sh build-wasm.sh [--probe]')) {
                throw new Error(`build-wasm.sh ${args.join(' ')}: exit ${bad.status}, stderr ${JSON.stringify(bad.stderr)}`);
            }
            expect(`dist/ made by build-wasm.sh ${args.join(' ')}`, fs.existsSync(path.join(checkout, 'dist')), false);
            expect(`target/wasm32-unknown-unknown/wasm/propertee_wasm.wasm (nothing built by build-wasm.sh ${args.join(' ')})`,
                read('target/wasm32-unknown-unknown/wasm/propertee_wasm.wasm'), STALE);
        }
    });
    // a cargo in ~/.cargo/bin (an older rustup install, say) must not win over the one on PATH
    const wrongHome = path.join(tmp, 'home-wrong');
    fs.mkdirSync(path.join(wrongHome, '.cargo', 'bin'), { recursive: true });
    for (const t of ['cargo', 'rustc', 'rustup']) {
        fs.writeFileSync(path.join(wrongHome, '.cargo', 'bin', t), `#!/bin/sh\necho "~/.cargo/bin/${t} was used" >&2\nexit 101\n`, { mode: 0o755 });
    }
    check('the cargo first on PATH builds, not ~/.cargo/bin\'s', () => {
        reset();
        const dir = path.join(checkout, 'target');
        for (const script of ['build-linux.sh', 'build-wasm.sh']) {
            const r = sh(script, { HOME: wrongHome, PT_TARGET_DIR: dir });
            expect(`${script} exit (stderr: ${r.stderr.trim()})`, r.status, 0);
        }
        for (const t of MUSL) expect(staticDist(t), read(staticDist(t)), `propertee-cli for ${t} (release) in ${dir}\n`);
        expect('dist/wasm/propertee.wasm', read('dist/wasm/propertee.wasm'), `propertee-wasm for wasm32-unknown-unknown (wasm) in ${dir}\n`);
    });
    // without a cargo on PATH, ~/.cargo/bin is the fallback
    const systemPath = ['/usr/bin', '/bin', '/usr/sbin', '/sbin'];
    const stubHome = path.join(tmp, 'home-stubs');
    fs.mkdirSync(path.join(stubHome, '.cargo'), { recursive: true });
    fs.symlinkSync(bin, path.join(stubHome, '.cargo', 'bin'));
    check('~/.cargo/bin is the fallback without a cargo on PATH', () => {
        if (systemPath.some(d => fs.existsSync(path.join(d, 'cargo')))) {
            console.log('      (skipped: a cargo in the system directories of PATH)');
            return;
        }
        reset();
        const dir = path.join(checkout, 'target');
        for (const script of ['build-linux.sh', 'build-wasm.sh']) {
            const r = sh(script, { HOME: stubHome, PATH: systemPath.join(':'), PT_TARGET_DIR: dir });
            expect(`${script} exit (stderr: ${r.stderr.trim()})`, r.status, 0);
        }
        expect('dist/wasm/propertee.wasm', read('dist/wasm/propertee.wasm'), `propertee-wasm for wasm32-unknown-unknown (wasm) in ${dir}\n`);
    });
    // wasm-opt on PATH: told the module's features; dist/wasm changes only when it succeeds
    const optBin = path.join(tmp, 'bin-wasm-opt');
    fs.mkdirSync(optBin);
    fs.writeFileSync(path.join(optBin, 'wasm-opt'), STUB_WASM_OPT, { mode: 0o755 });
    const optArgs = path.join(tmp, 'wasm-opt.args');
    const FEATURES = ['--enable-bulk-memory', '--enable-bulk-memory-opt', '--enable-call-indirect-overlong', '--enable-multivalue',
        '--enable-mutable-globals', '--enable-nontrapping-float-to-int', '--enable-reference-types', '--enable-sign-ext'];
    const optEnv = (dir, extra) => ({ PATH: [optBin, bin, ...systemPath].join(':'), PT_TARGET_DIR: dir, PT_WASM_OPT_ARGS: optArgs, ...extra });
    check('wasm-opt gets the module\'s features, and its output goes to dist/wasm', () => {
        reset();
        const dir = path.join(checkout, 'target');
        const r = sh('build-wasm.sh', optEnv(dir));
        expect(`exit (stderr: ${r.stderr.trim()})`, r.status, 0);
        const args = fs.readFileSync(optArgs, 'utf8').trim().split('\n');
        for (const a of ['-Os', '--strip-debug', ...FEATURES]) {
            if (!args.includes(a)) throw new Error(`wasm-opt arguments ${JSON.stringify(args)} lack ${a}`);
        }
        expect('dist/wasm/propertee.wasm', read('dist/wasm/propertee.wasm'),
            `propertee-wasm for wasm32-unknown-unknown (wasm) in ${dir}\noptimized by the wasm-opt stub\n`);
        notices('dist/wasm');
        verifySums('dist/wasm');
    });
    check('a failing wasm-opt stops the build and leaves dist/wasm as it was', () => {
        reset();
        const dir = path.join(checkout, 'target');
        fs.mkdirSync(path.join(checkout, 'dist', 'wasm'), { recursive: true });
        const before = {};
        for (const f of ['propertee.wasm', 'propertee.wasm.sha256', 'propertee.js', 'propertee.js.sha256']) {
            before[f] = `old ${f}\n`;
            fs.writeFileSync(path.join(checkout, 'dist', 'wasm', f), before[f]);
        }
        const r = sh('build-wasm.sh', optEnv(dir, { PT_WASM_OPT_FAIL: '1' }));
        if (r.status === 0 || !r.stderr.includes('wasm-opt failed, dist/wasm is unchanged')) {
            throw new Error(`exit ${r.status}, stderr ${JSON.stringify(r.stderr)}`);
        }
        const files = dir => Object.entries(dir).sort(([a], [b]) => (a < b ? -1 : 1));
        const after = Object.fromEntries(fs.readdirSync(path.join(checkout, 'dist', 'wasm')).map(f => [f, read(`dist/wasm/${f}`)]));
        expect('dist/wasm', JSON.stringify(files(after)), JSON.stringify(files(before)));
    });
    return failed;
}

process.exitCode = main() ? 1 : 0;
