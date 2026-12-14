#!/usr/bin/env python3
"""Write THIRD-PARTY-NOTICES, the license notices that build-linux.sh and build-wasm.sh copy next
to their outputs (dist/ and dist/wasm/).

    python3 tools/third-party-notices.py [--sysroot DIR] [--musl-copyright FILE] [--check]

Everything comes from local files (no network):

- LICENSE: propertee-rust itself;
- the crates Cargo.lock pins (the regex family), where cargo keeps them (`cargo metadata
  --offline`; fetch them first with `cargo fetch` or any build): every license file (COPYING*,
  LICENSE*, UNLICENSE*, NOTICE*, COPYRIGHT*, nested ones included), verbatim, named by its path in
  the crate and the crate (`COPYING of aho-corasick 1.1.4`);
- the Rust toolchain (`rustc --print sysroot`, or --sysroot), share/doc/rust/:
  - COPYRIGHT-library.html, the standard library's notice, and the license texts it names
    (licenses/<SPDX id>.txt);
  - the notices of the third-party crates whose rlibs the toolchain's standard library has for the
    outputs' targets (lib/rustlib/<target>/lib/), from COPYRIGHT-library.html or, for the crates
    that file leaves out, from COPYRIGHT.html;
  - libm's notice (COPYRIGHT.html's newest libm entry) when compiler_builtins, an in-tree crate,
    has libm's math routines in it;
  - for the static musl binaries, COPYRIGHT.html's src/llvm-project entry (the self-contained
    libunwind.a they link);
- musl libc's COPYRIGHT (the static binaries link the toolchain's self-contained libc.a): the Rust
  toolchain does not ship it. Pass the file of the musl release libc.a reports (its
  __libc_version) with --musl-copyright; without it, that section says the file is missing.

--check writes nothing and exits 1 when THIRD-PARTY-NOTICES differs from what would be written.
Run the tool again when Cargo.lock, the version or the toolchain changes.
"""

import argparse
import html
import json
import os
import re
import subprocess
import sys
import textwrap

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'THIRD-PARTY-NOTICES')
WIDTH = 80
# The targets of the outputs: build-linux.sh's host binary (macOS or Linux), its static musl
# binaries, and build-wasm.sh's engine. The standard library of every one installed is read.
HOSTS = ['aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu']
MUSL = ['x86_64-unknown-linux-musl', 'aarch64-unknown-linux-musl']
# build-linux.sh's name of each static binary: propertee2-linux-<arch>
STATIC = [f'propertee2-linux-{t.split("-")[0]}' for t in MUSL]
STATIC_ONLY = ' and '.join(STATIC) + ' only'
WASM = 'wasm32-unknown-unknown'
LICENSE_FILE = re.compile(r'^(COPYING|COPYRIGHT|LICEN[CS]E|NOTICE|UNLICENSE)', re.I)


def fail(msg):
    sys.exit(f'third-party-notices: {msg}')


def text_of(path):
    with open(path, encoding='utf-8') as f:
        return f.read().rstrip() + '\n'


def wrap(text, indent='', first=None):
    return textwrap.fill(' '.join(text.split()), WIDTH, initial_indent=indent if first is None else first,
                         subsequent_indent=indent, break_on_hyphens=False, break_long_words=False)


def heading(title, char):
    return f'{title}\n{char * len(title)}\n'


def toml_field(text, section, key):
    """The string value of `key` in `[section]` of a Cargo.toml."""
    m = re.search(r'^\[' + re.escape(section) + r'\]\n(.*?)(?=^\[|\Z)', text, re.M | re.S)
    v = m and re.search(r'^' + key + r'\s*=\s*"([^"]*)"', m.group(1), re.M)
    if not v:
        fail(f'no {section}.{key}')
    return v.group(1)


def inline(fragment):
    """Text of an HTML fragment: links as `text (url)`, tags dropped, whitespace collapsed."""
    def link(m):
        url, label = m.group(1), m.group(2)
        return label if label.strip() == url else f'{label} ({url})'
    fragment = re.sub(r'<a href="([^"]*)">(.*?)</a>', link, fragment, flags=re.S)
    return ' '.join(html.unescape(re.sub(r'<[^>]+>', ' ', fragment)).split())


def pre(fragment):
    """The verbatim text of a <pre> element (the newline right after the tag is not content)."""
    text = html.unescape(fragment)
    return (text[1:] if text.startswith('\n') else text).rstrip() + '\n'


def section_of(page, start_id, end_id=None):
    s = page.find(f'<h2 id="{start_id}">')
    e = page.find(f'<h2 id="{end_id}">') if end_id else len(page)
    if s < 0 or e < 0:
        fail(f'no "{start_id}" section in a COPYRIGHT file of the toolchain')
    return page[s:e]


def crate_entries(page):
    """{(normalized name, version): entry} of a COPYRIGHT file's out-of-tree section."""
    entries = {}
    for part in section_of(page, 'out-of-tree-dependencies').split('<h3>📦 ')[1:]:
        title = html.unescape(part[:part.index('</h3>')]).strip()
        m = re.match(r'([A-Za-z0-9_-]+?)-(\d+\.\d+\.\d+\S*)$', title)
        if not m:
            fail(f'cannot read the crate entry "{title}"')

        def field(name):
            f = re.search(r'<b>' + name + r':</b>(.*?)</p>', part, re.S)
            return inline(f.group(1)) if f else ''
        url = re.search(r'<b>URL:</b>\s*<a href="([^"]*)"', part)
        entries[(m.group(1).replace('-', '_'), m.group(2))] = {
            'name': m.group(1), 'version': m.group(2), 'url': url.group(1) if url else '',
            'authors': field('Authors'), 'license': field('License'),
            'notices': [(html.unescape(f), pre(t)) for f, t in
                        re.findall(r'<summary><code>(.*?)</code></summary>\s*<pre>(.*?)</pre>', part, re.S)],
        }
    return entries


def file_entries(fragment):
    """The File/Directory statements of an in-tree section, nested as in the page."""
    lines, depth = [], 0
    pattern = (r'<div\b|</div>|<b>File/Directory:</b>\s*<code>(.*?)</code>|<b>License:</b>(.*?)</p>'
               r'|<b>Copyright:</b>(.*?)</p>|<b>Exceptions:</b>')
    for m in re.finditer(pattern, fragment, re.S):
        pad = '    ' * max(depth - 1, 0)
        if m.group(0).startswith('<div'):
            depth += 1
        elif m.group(0) == '</div>':
            depth -= 1
        elif m.group(1) is not None:
            lines += ['', f'{pad}File/Directory: {inline(m.group(1))}']
        elif m.group(2) is not None:
            lines.append(f'{pad}License: {inline(m.group(2))}')
        elif m.group(3) is not None:
            lines.append(wrap(inline(m.group(3)), pad + '    ', f'{pad}Copyright: '))
        else:
            lines.append(f'{pad}Exceptions:')
    return lines


def spdx_ids(expressions):
    ids = set()
    for e in expressions:
        ids |= set(re.findall(r'[A-Za-z0-9.+-]+', e)) - {'OR', 'AND', 'WITH'}
    return sorted(ids)


def std_crates(sysroot, targets, library, full):
    """The third-party crates of the toolchain's standard library for `targets`: [(entry, versions
    named, targets)], an entry per distinct notice."""
    found = {}
    for t in targets:
        libdir = os.path.join(sysroot, 'lib', 'rustlib', t, 'lib')
        for f in sorted(os.listdir(libdir)):
            m = re.match(r'lib(.+)-[0-9a-f]+\.rlib$', f)
            if not m:
                continue
            crate = m.group(1)
            with open(os.path.join(libdir, f), 'rb') as fh:
                data = fh.read()
            # in-tree crates carry their library/ path, third-party ones /rust/deps/<name>-<version>/
            dirs = {crate, crate.replace('_', '-')}
            if any(f'/library/{d}/'.encode() in data for d in dirs):
                continue
            versions = {v.decode() for n, v in re.findall(rb'/rust/deps/([A-Za-z0-9_-]+?)-(\d+\.\d+\.\d+[A-Za-z0-9.+-]*)/', data)
                        if n.decode().replace('-', '_') == crate}
            item = found.setdefault(crate, {'versions': set(), 'targets': set()})
            item['versions'] |= versions
            item['targets'].add(t)
    result = []
    for crate in sorted(found):
        item = found[crate]
        if item['versions']:
            keys = [(crate, v) for v in sorted(item['versions'])]
        else:
            # no version in the rlib (no panic location): every version a COPYRIGHT file lists
            keys = sorted(k for k in library if k[0] == crate) or sorted(k for k in full if k[0] == crate)
            if not keys:
                continue  # neither in-tree nor listed: a std-internal crate (sysroot, ...)
        entries = []
        for k in keys:
            e = library.get(k) or full.get(k)
            if not e:
                fail(f'no notice for {crate} {k[1]} in the toolchain\'s COPYRIGHT files')
            entries.append(dict(e, listed=k in library))
        groups = []
        for e in entries:
            same = next((g for g in groups if (g['license'], g['authors'], g['notices']) ==
                         (e['license'], e['authors'], e['notices'])), None)
            if same:
                same['versions'].append(e['version'])
            else:
                groups.append(dict(e, versions=[e['version']], known=bool(item['versions'])))
        for g in groups:
            result.append((g, sorted(item['targets'])))
    return result


def version_key(version):
    return tuple(int(x) for x in re.findall(r'\d+', version.split('+')[0].split('-')[0]))


def rlib_contains(sysroot, target, crate, needle):
    libdir = os.path.join(sysroot, 'lib', 'rustlib', target, 'lib')
    for f in os.listdir(libdir):
        if re.match(r'lib' + re.escape(crate) + r'-[0-9a-f]+\.rlib$', f):
            with open(os.path.join(libdir, f), 'rb') as fh:
                return needle in fh.read()
    return False


def ar_member(path, name):
    """A member of a System V / GNU ar archive."""
    with open(path, 'rb') as f:
        data = f.read()
    if not data.startswith(b'!<arch>\n'):
        return None
    p = 8
    while p + 60 <= len(data):
        header = data[p:p + 60]
        size = int(header[48:58].decode().strip())
        if header[:16].decode('latin-1').strip().rstrip('/') == name:
            return data[p + 60:p + 60 + size]
        p += 60 + size + (size & 1)
    return None


class Notices:
    def __init__(self):
        self.parts = []
        self.seen = {}

    def add(self, text=''):
        self.parts.append(text)

    def license_text(self, label, text):
        """A license file under its label; a text already given is referred to."""
        if text in self.seen:
            same = '' if self.seen[text] == label else f'the same text as {self.seen[text]}, '
            self.add(wrap(f'{label}: {same}given above.') + '\n')
        else:
            self.seen[text] = label
            self.add(f'{label}:\n')
            self.add(text)

    def text(self):
        return '\n'.join(self.parts).rstrip() + '\n'


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--sysroot', help='the Rust toolchain (default: rustc --print sysroot)')
    ap.add_argument('--musl-copyright', help="the COPYRIGHT file of the musl release libc.a reports")
    ap.add_argument('--check', action='store_true', help='compare with THIRD-PARTY-NOTICES instead of writing it')
    args = ap.parse_args()

    rustc = 'rustc'
    if args.sysroot:
        sysroot = os.path.abspath(args.sysroot)
        if os.path.exists(os.path.join(sysroot, 'bin', 'rustc')):
            rustc = os.path.join(sysroot, 'bin', 'rustc')
    else:
        sysroot = subprocess.run([rustc, '--print', 'sysroot'], capture_output=True, text=True, check=True).stdout.strip()
    vv = subprocess.run([rustc, '-vV'], capture_output=True, text=True, check=True).stdout
    rust_version = re.search(r'^release: (.+)$', vv, re.M).group(1)
    doc = os.path.join(sysroot, 'share', 'doc', 'rust')
    with open(os.path.join(doc, 'COPYRIGHT-library.html'), encoding='utf-8') as f:
        library_page = f.read()
    with open(os.path.join(doc, 'COPYRIGHT.html'), encoding='utf-8') as f:
        full_page = f.read()
    library, full = crate_entries(library_page), crate_entries(full_page)

    installed = [t for t in HOSTS + MUSL + [WASM] if os.path.isdir(os.path.join(sysroot, 'lib', 'rustlib', t, 'lib'))]
    for t in MUSL + [WASM]:
        if t not in installed:
            fail(f'the toolchain has no standard library for {t} (rustup target add {t})')
    if not any(t in installed for t in HOSTS):
        fail(f'the toolchain has no standard library for any of {", ".join(HOSTS)}')
    std = std_crates(sysroot, installed, library, full)
    # compiler_builtins (in-tree) compiles rust-lang/libm's math routines
    libm_targets = [t for t in installed if rlib_contains(sysroot, t, 'compiler_builtins', b'/libm/')]
    libm_keys = sorted((k for k in full if k[0] == 'libm'), key=lambda k: version_key(k[1]))
    if libm_targets and not libm_keys:
        fail('no libm entry in COPYRIGHT.html')

    with open(os.path.join(ROOT, 'Cargo.toml'), encoding='utf-8') as f:
        version = toml_field(f.read(), 'workspace.package', 'version')
    # the crates of Cargo.lock, where cargo keeps them: (name, version, license, crate dir, files)
    try:
        meta = json.loads(subprocess.run(['cargo', 'metadata', '--format-version', '1', '--locked', '--offline'],
                                         cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    except (OSError, subprocess.CalledProcessError) as e:
        fail(f'cargo metadata --offline failed (fetch the crates first: cargo fetch): {getattr(e, "stderr", e)}')
    deps = []
    for p in sorted(meta['packages'], key=lambda p: (p['name'], version_key(p['version']))):
        if not (p.get('source') or '').startswith('registry+'):
            continue
        d = os.path.dirname(p['manifest_path'])
        files = []
        for dirpath, dirnames, filenames in os.walk(d):
            dirnames.sort()
            files += [os.path.join(dirpath, n) for n in sorted(filenames) if LICENSE_FILE.match(n)]
        if not files:
            fail(f'{p["name"]} {p["version"]} has no license file')
        deps.append((p['name'], p['version'], p['license'], d, files))

    def self_contained(target, name):
        return os.path.join(sysroot, 'lib', 'rustlib', target, 'lib', 'self-contained', name)

    def musl_version_of(target):
        libc = self_contained(target, 'libc.a')
        member = os.path.exists(libc) and (ar_member(libc, 'version.lo') or ar_member(libc, 'version.o'))
        m = member and re.search(rb'(\d+\.\d+\.\d+)\x00', member)
        return m.group(1).decode() if m else 'of an unknown version'

    musl_versions = {musl_version_of(t) for t in MUSL}
    if len(musl_versions) > 1:
        fail(f'the self-contained libc.a of {" and ".join(MUSL)} are different musl releases: {", ".join(sorted(musl_versions))}')
    musl_version = musl_versions.pop()
    libunwind = all(os.path.exists(self_contained(t, 'libunwind.a')) for t in MUSL)
    llvm = None
    if libunwind:
        i = full_page.find('<code>src/llvm-project</code>')
        if i < 0:
            fail('no src/llvm-project entry in COPYRIGHT.html')
        llvm = file_entries('<div>' + full_page[full_page.rfind('<b>File/Directory:</b>', 0, i):full_page.find('</div>', i) + 6])

    n = Notices()
    title = f'Third-party notices for propertee-rust {version}'
    n.add(heading(title, '='))
    n.add(wrap('These are the license notices of the code in the build outputs of propertee-rust: '
               'the propertee2 binaries that build-linux.sh writes to dist/ (propertee2-linux-gnu, '
               f'{", ".join(STATIC)}, propertee2-macos-<arch>) and the wasm engine that build-wasm.sh '
               'writes to dist/wasm/ (propertee.wasm; the glue propertee.js is propertee-rust\'s own '
               'code). Both scripts copy this file next to their outputs. The license files of each '
               'component follow verbatim; a text that appears more than once is given once and referred to.') + '\n')
    contents = [f'  1. propertee-rust {version} (BSD-3-Clause), every output', '  2. The crates from crates.io, every output:']
    contents += [f'       {name} {ver} ({lic})' for name, ver, lic, _, _ in deps]
    contents.append(f'  3. The Rust standard library {rust_version} and its crates, every output')
    if libunwind:
        contents.append(f'  4. LLVM libunwind, {STATIC_ONLY}')
    musl_section = 5 if libunwind else 4
    contents.append(f'  {musl_section}. musl libc {musl_version}, {STATIC_ONLY}')
    n.add('\n'.join(contents) + '\n')
    n.add(wrap(f'Generated by tools/third-party-notices.py from LICENSE, the license files of the crates '
               f'Cargo.lock pins and the share/doc/rust/ directory of the Rust {rust_version} toolchain '
               f'(standard library for {", ".join(installed)}); run it again when Cargo.lock, the version '
               f'or the toolchain changes.') + '\n')

    n.add(heading('1. propertee-rust', '='))
    n.license_text('LICENSE', text_of(os.path.join(ROOT, 'LICENSE')))

    n.add(heading('2. The crates from crates.io', '='))
    for name, ver, lic, d, files in deps:
        n.add(heading(f'{name} {ver} ({lic})', '-'))
        for path in files:
            n.license_text(f'{os.path.relpath(path, d)} of {name} {ver}', text_of(path))

    n.add(heading(f'3. The Rust standard library (Rust {rust_version})', '='))
    n.add(wrap('From the toolchain\'s share/doc/rust/COPYRIGHT-library.html (Copyright notices for The '
               'Rust Standard Library):') + '\n')
    longer = section_of(library_page, 'short-version', 'in-tree-files')
    for para in re.split(r'<h2[^>]*>.*?</h2>|<p>|</p>', longer, flags=re.S):
        if inline(para):
            n.add(wrap(inline(para), '    ') + '\n')
    in_tree = section_of(library_page, 'in-tree-files', 'out-of-tree-dependencies')
    intro = re.search(r'<p>(.*?)</p>', in_tree, re.S)
    n.add(wrap(inline(intro.group(1)), '    '))
    statements = file_entries(in_tree)
    n.add('\n'.join('    ' + line if line else '' for line in statements) + '\n')
    ids = spdx_ids([line.split('License: ', 1)[1] for line in statements if 'License: ' in line])
    n.add(wrap('The license texts named there, from share/doc/rust/licenses/:') + '\n')
    for spdx in ids:
        path = os.path.join(doc, 'licenses', f'{spdx}.txt')
        if not os.path.exists(path):
            fail(f'no license text {path}')
        n.license_text(f'licenses/{spdx}.txt', text_of(path))
    present = {e['name'].replace('-', '_') for e, _ in std}
    roles = [f'{name} {role}' for key, name, role in (
        ('getopts', 'getopts', 'belongs to the test library'),
        ('rustc_literal_escaper', 'rustc-literal-escaper', 'to proc_macro'),
        ('dlmalloc', 'dlmalloc', 'is the wasm32 allocator')) if key in present]
    n.add(wrap('The third-party crates of the toolchain\'s standard library for these targets (the rlibs in '
               'lib/rustlib/<target>/lib/; versions from the source paths in them). '
               + (f'Not every output contains every crate: {", ".join(roles)}. ' if roles else '')
               + 'The notices are those of COPYRIGHT-library.html; for the crates it does not list, those of '
               'share/doc/rust/COPYRIGHT.html, the notice of the whole toolchain.') + '\n')
    for e, targets in std:
        versions = ' / '.join(e['versions'])
        n.add(heading(f'{e["name"]} {versions} ({e["license"]})', '-'))
        lines = [f'URL: {e["url"]}'] if e['url'] else []
        if e['authors']:
            lines.append(wrap(e['authors'], '    ', 'Authors: '))
        lines.append(wrap(', '.join(targets), '    ', 'Targets: '))
        lines.append('Notice from: ' + ('COPYRIGHT-library.html' if e['listed'] else 'COPYRIGHT.html'))
        n.add('\n'.join(lines) + '\n')
        if not e['known']:
            n.add(wrap('The rlib does not name its version; ' + (
                'these versions are listed, with the same notices.' if len(e['versions']) > 1 else
                'this is the version listed.')) + '\n')
        if not e['notices']:
            n.add('(no license file in the entry)\n')
        for fname, text in e['notices']:
            n.license_text(f'{fname} of {e["name"]} {versions}', text)

    if libm_targets:
        e = full[libm_keys[-1]]
        n.add(heading(f'libm {e["version"]} ({e["license"]}): the math routines of compiler_builtins', '-'))
        n.add(wrap('compiler_builtins, an in-tree crate of the standard library, compiles the math routines of '
                   'rust-lang/libm (the wasm engine gets its math functions from them, fmod among them). '
                   'COPYRIGHT-library.html counts them under its in-tree statement above; libm\'s own license '
                   'file names the sources of the code, so it is given too, from COPYRIGHT.html\'s entry for the '
                   'libm crate (the newest version it lists).') + '\n')
        lines = [f'URL: {e["url"]}'] if e['url'] else []
        if e['authors']:
            lines.append(wrap(e['authors'], '    ', 'Authors: '))
        lines.append(wrap(', '.join(libm_targets), '    ', 'Targets: '))
        n.add('\n'.join(lines) + '\n')
        for fname, text in e['notices']:
            n.license_text(f'{fname} of libm {e["version"]}', text)

    if libunwind:
        n.add(heading(f'4. LLVM libunwind (Rust {rust_version})', '='))
        n.add(wrap(f'{" and ".join(STATIC)} link the libunwind.a of the toolchain\'s self-contained objects for '
                   f'{" and ".join(MUSL)} (LLVM\'s libunwind). The toolchain\'s share/doc/rust/COPYRIGHT.html '
                   f'states for its source, src/llvm-project:') + '\n')
        n.add('\n'.join('    ' + line if line else '' for line in llvm) + '\n')
        for spdx in spdx_ids([line.split('License: ', 1)[1] for line in llvm if 'License: ' in line]):
            path = os.path.join(doc, 'licenses', f'{spdx}.txt')
            if not os.path.exists(path):
                fail(f'no license text {path}')
            n.license_text(f'licenses/{spdx}.txt', text_of(path))

    n.add(heading(f'{musl_section}. musl libc {musl_version}', '='))
    n.add(wrap(f'{" and ".join(STATIC)} link musl libc {musl_version} statically: the libc.a and crt '
               f'objects of the toolchain\'s self-contained objects for {" and ".join(MUSL)} (the version is '
               f'libc.a\'s __libc_version).') + '\n')
    if args.musl_copyright:
        n.license_text('COPYRIGHT of musl', text_of(args.musl_copyright))
    else:
        n.add(wrap('musl is licensed under the MIT license; its COPYRIGHT file names the copyright '
                   'holders. The Rust toolchain does not ship that file, so it is missing here: '
                   'tools/third-party-notices.py --musl-copyright <the COPYRIGHT file of musl '
                   f'{musl_version}> adds it.') + '\n')

    text = n.text()
    if args.check:
        try:
            current = text_of(OUT)
        except OSError:
            current = None
        if current != text:
            sys.exit('third-party-notices: THIRD-PARTY-NOTICES is not up to date (run tools/third-party-notices.py)')
        return
    with open(OUT, 'w', encoding='utf-8') as f:
        f.write(text)
    print(f'{os.path.relpath(OUT)}: {len(text.encode())} bytes')


if __name__ == '__main__':
    main()
