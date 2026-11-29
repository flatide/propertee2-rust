// The display-width table of the playground's output pane (`WIDTH_TABLE` in
// web/playground/index.html), made from the engine's own rule, crates/propertee-core/src/value/
// width.rs (Java DisplayWidth, Unicode 16.0): a code point in a ZERO range takes no column, else
// one in a WIDE range takes two, else one. The page keeps the result as text so that it boxes
// exactly the characters the engine counts as two columns; playground-page.mjs checks that the
// page's table is this one.
//
//   node web/test/width-table.mjs            # print the table
//   node web/test/width-table.mjs --write    # put it into web/playground/index.html

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const WIDTH_RS = path.join(ROOT, 'crates/propertee-core/src/value/width.rs');
const PAGE = path.join(ROOT, 'web/playground/index.html');

/** width.rs's `name` table as [[first, last], …], checked against the length it declares. */
function rustRanges(source, name) {
    const table = source.match(new RegExp(`const ${name}: \\[\\(u32, u32\\); (\\d+)\\] = \\[([\\s\\S]*?)\\];`));
    if (!table) throw new Error(`width.rs: no ${name} table`);
    const ranges = [...table[2].matchAll(/\(0x([0-9A-Fa-f]+), 0x([0-9A-Fa-f]+)\)/g)].map(r => [parseInt(r[1], 16), parseInt(r[2], 16)]);
    if (ranges.length !== Number(table[1])) throw new Error(`width.rs: ${name} holds ${ranges.length} ranges, declares ${table[1]}`);
    return ranges;
}

/** The engine's columns as segments [[first code point, width], …]: the first starts at 0, each
 *  runs to the next one's first code point (the last to U+10FFFF), and neighbours differ. */
export function widthSegments(source = fs.readFileSync(WIDTH_RS, 'utf8')) {
    const zero = rustRanges(source, 'ZERO'), wide = rustRanges(source, 'WIDE');
    const within = (ranges, cp) => ranges.some(([first, last]) => first <= cp && cp <= last);
    const columns = cp => within(zero, cp) ? 0 : within(wide, cp) ? 2 : 1; // width.rs `columns`
    // the width is the same from one range edge to the next
    const edges = new Set([0]);
    for (const [first, last] of [...zero, ...wide]) {
        edges.add(first);
        if (last < 0x10ffff) edges.add(last + 1);
    }
    const segments = [];
    for (const cp of [...edges].sort((a, b) => a - b)) {
        const width = columns(cp);
        if (segments.at(-1)?.[1] !== width) segments.push([cp, width]);
    }
    return segments;
}

/** The segments as the page writes them: tokens `<delta><width>`, delta (base 36) the distance
 *  from the previous token's first code point, in lines of whole tokens. */
export function widthTableLines(segments, width = 96) {
    const lines = [''];
    let at = 0;
    for (const [first, columns] of segments) {
        const token = (first - at).toString(36) + columns;
        at = first;
        if (lines.at(-1).length + token.length + 1 > width) lines.push('');
        lines[lines.length - 1] += (lines.at(-1) ? ',' : '') + token;
    }
    return lines;
}

const TABLE = /( *)const WIDTH_TABLE = \[\n([\s\S]*?)\n *\]\.join\(','\);/;

/** The tokens of the page's WIDTH_TABLE joined by commas, or null without one. */
export function pageWidthTable(html = fs.readFileSync(PAGE, 'utf8')) {
    const table = html.match(TABLE);
    return table ? [...table[2].matchAll(/'([0-9a-z,]*)'/g)].map(m => m[1]).join(',') : null;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
    const lines = widthTableLines(widthSegments());
    if (process.argv.includes('--write')) {
        const html = fs.readFileSync(PAGE, 'utf8');
        const indent = html.match(TABLE)?.[1];
        if (indent === undefined) throw new Error('web/playground/index.html: no WIDTH_TABLE');
        const table = `${indent}const WIDTH_TABLE = [\n${lines.map(l => `${indent}    '${l}',`).join('\n')}\n${indent}].join(',');`;
        fs.writeFileSync(PAGE, html.replace(TABLE, () => table));
        console.log(`web/playground/index.html: WIDTH_TABLE written (${lines.length} lines)`);
    } else {
        console.log(lines.join(',\n'));
    }
}
