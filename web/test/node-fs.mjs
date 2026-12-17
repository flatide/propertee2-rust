// The file platform over Node's fs that the wasm harnesses give a run (`host.fs`): the default
// platform's semantics (Java NIO), each failure reported as ABI.md §Calls asks — the io error kind
// and the path that failed, from which the engine words the error as Java does (spec v0.27.0:
// `No such file or directory: <path>`, `Is a directory` for reading a directory, …).
//
//   import { nodeFs } from './node-fs.mjs';   // createRun(source, cfg, { fs: nodeFs(), … })

import { hostError } from '../propertee.js';
import fs from 'node:fs';
import path from 'node:path';

// Node fs codes → io error kinds; EPERM is no AccessDeniedException in Java but a
// FileSystemException with the C library's text, which the reply gives as its reason
const KINDS = { ENOENT: 'NotFound', ENOTDIR: 'NotADirectory', EACCES: 'PermissionDenied', EEXIST: 'AlreadyExists', EISDIR: 'IsADirectory', ENOTEMPTY: 'DirectoryNotEmpty' };

/** The host error of Node fs error `e` on path `p`; a code with no kind keeps Node's text. */
function nioError(e, p) {
    if (e.code === 'EPERM') return hostError('Other', p, 'Operation not permitted');
    return KINDS[e.code] ? hostError(KINDS[e.code], p) : hostError('Other', `${p}: ${e.message}`);
}

/** `p` as Java's `toAbsolutePath()` gives it: against the working directory, `.` and `..` kept
 *  (only repeated and trailing slashes dropped, as `Path.of` does). */
function javaAbsolute(p) {
    const abs = (p.startsWith('/') ? p : `${process.cwd()}/${p}`).replace(/\/+/g, '/');
    return abs.length > 1 ? abs.replace(/\/$/, '') : abs;
}

/** The first directory `Files.createDirectories(abs)` would create: the child, on the way to
 *  `abs`, of its nearest existing ancestor. */
function firstMissing(abs) {
    let child = abs;
    for (let parent = path.dirname(abs); parent !== child; child = parent, parent = path.dirname(parent)) {
        try {
            fs.statSync(parent);
            return child;
        } catch {
            // missing, or a file in the way: look further up
        }
    }
    return child;
}

/** The file platform over Node's fs (DefaultPlatform's semantics). */
export function nodeFs() {
    const io = (p, fn) => {
        try {
            return fn();
        } catch (e) {
            throw nioError(e, p);
        }
    };
    const isDir = p => {
        try {
            return fs.statSync(p).isDirectory();
        } catch {
            return false;
        }
    };
    return {
        exists: p => fs.existsSync(p),
        // Files.createDirectories: a file at the path is FileAlreadyExistsException(path); else it
        // makes the missing directories one by one from the nearest existing ancestor, and the
        // first that fails names the error by its absolute path
        mkdir: p => {
            if (fs.existsSync(p) && !isDir(p)) throw hostError('AlreadyExists', p);
            try {
                fs.mkdirSync(p, { recursive: true });
            } catch {
                const abs = javaAbsolute(p);
                for (let dir = firstMissing(abs); ; ) {
                    io(dir, () => fs.mkdirSync(dir));
                    if (dir === abs) return;
                    const next = abs.indexOf('/', dir.length + 1);
                    dir = next < 0 ? abs : abs.slice(0, next);
                }
            }
        },
        writeFile: (p, c) => io(p, () => fs.writeFileSync(p, c)),
        appendFile: (p, c) => io(p, () => fs.appendFileSync(p, c)),
        writeBytes: (p, bytes, append) => io(p, () => (append ? fs.appendFileSync : fs.writeFileSync)(p, bytes)),
        readFile: p => io(p, () => new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(fs.readFileSync(p))), // a BOM stays (Java's Files.readString)
        readAt: (p, offset, length) => io(p, () => {
            const fd = fs.openSync(p, 'r');
            try {
                const buf = Buffer.alloc(length);
                let pos = 0;
                while (pos < length) {
                    const n = fs.readSync(fd, buf, pos, length - pos, offset + pos);
                    if (n === 0) break;
                    pos += n;
                }
                return buf.subarray(0, pos);
            } finally {
                fs.closeSync(fd);
            }
        }),
        // fileInfo: NoSuchFileException(path) whenever Files.exists is false
        info: p => {
            let st;
            try {
                st = fs.statSync(p);
            } catch {
                throw hostError('NotFound', p);
            }
            return { type: st.isDirectory() ? 'dir' : 'file', size: st.isDirectory() ? 0 : st.size, modified: Math.floor(st.mtimeMs) };
        },
        list: p => io(p, () => fs.readdirSync(p).map(name => {
            const st = fs.statSync(path.join(p, name));
            return { name, type: st.isDirectory() ? 'dir' : 'file', size: st.isDirectory() ? 0 : st.size };
        })),
        // deleteFile: a directory (links followed) is refused before Files.delete
        delete: p => {
            if (isDir(p)) throw hostError('IsADirectory', p);
            io(p, () => fs.unlinkSync(p));
        },
    };
}
