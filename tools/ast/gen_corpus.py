#!/usr/bin/env python3
"""Generate the parser-diff corpus (tools/ast/README.md) as bundles: many inputs per file.

Bundle format (read by AstDump.java --bundle and the Rust parser_dump_tool):
    @@ <name> <byte length>\\n<raw UTF-8 bytes>\\n   (repeated)

Usage: gen_corpus.py OUT_DIR FIXTURE_DIR [--extended | --stored | --adversarial-sample]
Writes OUT_DIR/{tricky,truncate,delete,insert,replace,crlf,fuzz,charfuzz}.bundle; with --extended
also {soup,multiedit,presoup,unicode,exh3,exh4,deep}.bundle (about 1.5 million inputs); with
--stored only the four bundles kept under crates/propertee-core/tests/parser_reference (tricky,
a tenth of charfuzz, adversarial, programs); with --adversarial-sample only adversarial.bundle.
Deterministic (fixed seeds), so both sides always see the same inputs.
"""
import itertools
import os
import random
import re
import sys

# --- a token splitter close enough to the ProperTee lexer for generating mutations -------------
TOKEN_RE = re.compile(r'''
    (?P<ws>[ \t\r\n;]+)
  | (?P<lc>//[^\r\n]*)
  | (?P<bc>/\*.*?\*/)
  | (?P<str>"(?:\\.|[^"\\])*")
  | (?P<id>[A-Za-z_][A-Za-z0-9_]*)
  | (?P<int>[0-9]+)
  | (?P<op>\.\.|::|==|>=|<=|!=|[.=(),:\-*/%+${}\[\]><])
  | (?P<other>.)
''', re.S | re.X)


def tokens(src):
    """(start, end) of each significant token."""
    out = []
    for m in TOKEN_RE.finditer(src):
        if m.lastgroup in ('ws', 'lc', 'bc'):
            continue
        out.append((m.start(), m.end()))
    return out


def write_bundle(path, items):
    with open(path, 'wb') as f:
        for name, src in items:
            data = src.encode('utf-8')
            f.write(b'@@ %s %d\n' % (name.encode('utf-8'), len(data)))
            f.write(data)
            f.write(b'\n')


# `on` and `otherwise` (spec v0.37.0) come last, as in the grammar: the inputs generated per keyword
# keep their names and the new ones follow.
KEYWORDS = ('if then elseif else end loop in do break continue function thread return not and or true '
            'false null infinite limit multi monitor debug import as onerror onstop otherwise').split()

# Hand-written tricky and broken inputs.
TRICKY = [
    # precedence / associativity
    'x = 1 + 2 * 3', 'x = (1 + 2) * 3', 'x = 1 - 2 - 3', 'x = 8 / 4 / 2', 'x = 2 * 3 % 4', 'x = 1 + 2 - 3 + 4',
    'x = a and b or c', 'x = a or b and c', 'x = a or b or c', 'x = a and b and c',
    'x = not a == b', 'x = not a and b', 'x = not not a', 'x = not -a', 'x = -not a', 'x = - - a', 'x = -a.b',
    'x = -a * b', 'x = -a + b', 'x = a * -b', 'x = a - -b', 'x = a--b', 'x = a.b.c', 'x = a.1.2', 'x = 1.2.3',
    'x = 1.2.a', 'x = a.$b', 'x = a.$::b', 'x = a.$(b + 1)', 'x = a."k"', 'x = a."k".b', 'x = 1 < 2 == true',
    'x = 1 < 2 < 3', 'x = a == b == c', 'x = a != b >= c <= d > e < f', 'x = 1 + 2 > 3 and 4 * 5 < 6 or not 7',
    'x = (a)', 'x = ((a))', 'x = (a).b', 'x = f().b', 'x = f()(1)', 'x = f(1)(2)', 'x = a.b(1)', 'x = m::f(1).x',
    'x = [1, 2][0]', 'x = [1..3]', 'x = [1..3, 1]', 'x = [a..b, c]', 'x = [1 .. 3]', 'x = [1..2..3]', 'x = [..3]',
    'x = [1,2..3]', 'x = [1..]', 'x = [(1..2)]', 'x = {}', 'x = {"a": 1}', 'x = {1: 2, "b": {3: 4}}', 'x = {"a": 1,}',
    'x = 1.5', 'x = 007', 'x = 1 . 5', 'x = 1/*c*/./**/5', 'x = 1.', 'x = .5', 'x = 1..2', 'x = 99999999999999999999',
    'x = 0.1e5', 'x = "a" + "b"', 'x = ::y', 'x = :: y', '::x = 1', '::x.y = 1', 'x.y = 1', 'x.1 = 2', 'x."a" = 1',
    'x.$y = 1', 'x.$::y = 1', 'x.$(1) = 2', 'x.y.z.w = 1', 'x.$(a.b) = c.d',
    # return / greedy decisions
    'return', 'return\n', 'return 1', 'return\nx = 1', 'return x = 1', 'return x\ny = 2', 'return -1', 'return\n-1',
    'return\n(1)', 'return f\n(1)', 'function f() do return end', 'function f() do return 1 end', 'return return',
    'return if', 'return end', 'return x y', 'return x.y = 1', 'return ::x = 1', 'return a b = c', 'return not x',
    'return [1]', 'return {}', 'return x\n.y', 'return x\n.y = 2', 'if x then return else return end',
    'loop x do return end', 'return\nreturn\nreturn', 'return 1 2', 'return -', 'return (', 'return x =',
    # adjacent statements, newlines
    'PRINT(a) PRINT(b)', 'x = 1 y = 2', 'x = 1;y = 2', 'a b c', '1 2 3', 'x = 1\n-2', 'x = f\n(1)', 'x = a\n.b',
    'x\n=\n1', 'x = 1\n(2)', 'f\n(1)', 'a\n::b(1)', 'a ::b', 'a::b', 'a :: b ( )', 'a::b::c(1)', 'x = a ::b(1)',
    'x = 1 - 2\n- 3', 'x = a\nb = 2', 'x = a\n.b = 2', 'PRINT(1);;PRINT(2);', '"a" "b"', 'x.y z.w = 1',
    # comments / strings / whitespace
    'x = "a\nb"', '/* multi\nline */ x = 1', 'x = 1 // c', 'x = "a\\\nb"', 'x = "\\\\"', 'x = "\\""', 'x = "abc',
    'x = "abc\\', 'x = /* abc', '/*/ x = 1', '/**/x = 1', 'x = 1 //', '//', '/*', '/', 'x = 1 /* a */ /* b */ + 2',
    'x = "tab\there"', 'x\t=\t1', '\tx = 1', 'x = "\\t\\n\\r\\q"', 'x = "é😀"', 'x = 1 /* * / */ + 1', '/* /* */ */',
    'x = 1 */', 'x = "a" "b"', 'x = "\r\n"', 'x = 1\r\ny = 2\r\n', 'x = 1\ry = 2', 'if x then\r\n  y = 1\r\nend\r\n',
    # keywords in odd places
    'if = 1', 'x = if', 'end', 'then', 'else', 'elseif', 'do', 'in', 'as', 'infinite', 'limit', 'monitor', 'and',
    'or', 'x.if = 1', 'x = a.end', 'x = a.true', 'loop', 'loop x', 'loop x in', 'loop x in y', 'loop x in y do',
    'loop x, y in z do end', 'loop x, in y do end', 'loop , y in z do end', 'loop x y in z do end', 'loop do end',
    'loop x infinite do end', 'loop x in y infinite do end', 'loop true infinite infinite do end', 'loop 1 do end',
    'loop x.y in z do end', 'loop (x) in y do end', 'loop x in y z do end', 'loop i < 10 do i = i + 1 end',
    'multi', 'multi r', 'multi r do', 'multi r do end', 'multi limit 2 do end', 'multi r limit 2 do end',
    'multi limit do end', 'multi r r do end', 'multi do monitor 10 end', 'multi do monitor end', 'multi do monitor x end',
    'multi do thread: f() monitor 10 PRINT(1) end', 'multi 1 do end', 'thread', 'thread : f()', 'thread k: f()',
    'thread k f()', 'thread k: 1', 'thread "k": f()', 'thread 1: f()', 'thread $k: f()', 'thread $::k: f()',
    'thread $(k): f()', 'thread k: m::f()', 'thread k: f', 'thread k:', 'thread :', 'debug', 'debug debug', 'debug 1',
    'break 1', 'continue x', 'import', 'import a', 'import a as', 'import a as b', 'import a.b as c', 'import a.1 as c',
    'import a.b.1 as c', 'import a. as c', 'import a.', 'import a.b.', 'import a as b x = 1', 'x = 1 import a as b',
    'import a as b import c as d', 'import a.b.c.2 as z', 'import 1 as a', 'import a as 1', 'import a.b.c as',
    'x = true.x', 'null = 1', 'x = null', 'true = 1', 'function', 'function f', 'function f(', 'function f()',
    'function f() do', 'function f() do end', 'function f(a,) do end', 'function f(a, b) do end', 'function f(,) do end',
    'function f(a b) do end', 'function (a) do end', 'function f() end', 'function f() do return a end end',
    'function if() do end', 'function f(if) do end', 'not', 'not not', 'x = not', 'x = -', 'x = - -', 'x = a and',
    'x = a or', 'x = a ==', 'x = a.', 'x = a.$', 'x = a.$(', 'x = a.$(1', 'x = a.$::', 'x = f(', 'x = f(1', 'x = f(1,',
    'x = [', 'x = [1', 'x = [1,', 'x = [1..', 'x = [1..2', 'x = [1..2,', 'x = {', 'x = {"a"', 'x = {"a":',
    'x = {"a":1', 'x = {"a":1,', 'x = (', 'x = (1', 'x = (1 +', 'if', 'if x', 'if x then', 'if x then\n',
    'if x then y = 1', 'if x then else', 'if x then elseif', 'if x then elseif y', 'if x then elseif y then',
    'if x then else y = 1', 'if x then end else', 'if x then end end', 'if x then else else end', 'if then end',
    'if x y then end', 'if x then elseif then end', 'if x then else elseif y then end',
    # assignments to non-lvalues
    'f() = 1', '(x) = 1', 'x + 1 = 2', '-x = 1', '1 = 2', '"a" = 1', '[1] = 2', '{} = 1', 'x.y() = 1', 'm::f() = 1',
    'x == 1', 'x = = 1', 'x == = 1', 'x = 1 = 2', 'x.y = 1 = 2', 'x =', 'x', '= 1', '= ', '.', '..', ':',
    # stray / unknown characters
    '@', '#', 'x = 1 @', 'x = !', 'x = !a', 'x = a ! b', 'x = a != b', 'x = 1 & 2', 'x = 1 | 2', '~', '?', "'a'",
    '`', '\\', 'é', 'x = café', 'x = 😀', 'x = 1 ^ 2', 'x = 1 2 @', 'x = (1 @', 'x = ) @', 'f(@)', 'x = "a" @ "b"',
    '﻿x = 1', 'x = 1 + 2', 'x = 1\f+ 2', 'x = 1\x00', '\x00', 'x = 1\x0b', '@@@', 'x = !=',
    'x = 1 /* @ */ + 2', 'x = 1 // @', 'x = "@"', '!x', 'x!', 'x = a\n@\n', 'if x then @ end', 'x = ) "abc',
    'x = ) "abc\n', 'x = ) !', 'f(1,,2)', 'f(,)', 'f(1 2)', '[1 2]', '[,]', '{"a" 1}', '{a: 1}', '{1}', '{"a": 1 "b": 2}',
    # empty-ish files
    '', '\n', '   ', ';;;', '// only comment', '/* */', '\n\n\n', ' \t\r\n', '/* a */ /* b */',
    # deep-ish nesting (well within limits)
    'x = ' + '(' * 50 + '1' + ')' * 50, 'x = ' + '- ' * 60 + '1', 'x = ' + 'not ' * 60 + 'a',
    'if a then\n' * 20 + 'x = 1\n' + 'end\n' * 20, 'x = ' + 'f(' * 30 + '1' + ')' * 30,
    'x = ' + '[' * 30 + ']' * 30, 'x = a' + '.b' * 80, 'x' + '.y' * 80 + ' = 1', 'x = ' + ' + '.join(['a'] * 200),
    'x = ' + '(' * 50 + '1', 'x = ' + '[' * 40, 'if a then\n' * 15,
]


# Spec v0.37.0: `otherwise` in every position, chained, nested and with blocks; `on error`; `on`
# and `otherwise` where they used to be names; and what the load-time checks look at (`break` and
# `continue` in and out of loops, the line a `return` value starts on, the handler's place).
TRICKY_V37 = [
    # a value, chained values, values that are larger expressions
    'x = a otherwise 5', 'x = a otherwise b otherwise c', 'x = a otherwise b otherwise c otherwise d',
    'x = f() otherwise g() otherwise []', 'x = a otherwise not b', 'x = a otherwise -b',
    'x = a otherwise - b otherwise - c', 'x = a otherwise b + c * d', 'x = a + b otherwise c and d',
    'x = a otherwise (b)', 'x = a otherwise [1..3]', 'x = a otherwise {"k": 1}', 'x = a otherwise m::f(1).x',
    'x = a.b otherwise c.d', 'x = a otherwise ::g', 'x = a otherwise "s"', 'x = a otherwise 1.5',
    'x = a otherwise null', 'x = a otherwise true',
    # every statement that takes a clause, every target
    'f() otherwise 1', 'a otherwise b', 'a.b otherwise c', 'x.y = a otherwise b', 'x.1 = a otherwise b',
    'x.$k = a otherwise b', 'x.$(k) = a otherwise b', '::g = a otherwise b', 'return a otherwise b',
    'return a otherwise b otherwise c', 'return f() otherwise return', 'return f() otherwise return 1',
    'function f(r) do return r otherwise "none" end', 'function f(r) do v = r otherwise return "none" return v end',
    # continue, break, return as fallbacks
    'x = a otherwise continue', 'x = a otherwise break', 'x = a otherwise return', 'x = a otherwise return 1',
    'x = a otherwise return b otherwise c', 'x = a otherwise return b otherwise return c otherwise return',
    'loop i in l do x = i otherwise continue end', 'loop i in l do x = i otherwise break end',
    'x = a otherwise continue y = 1', 'x = a otherwise break y = 1', 'x = a otherwise return y = 1',
    'x = a otherwise return y.z = 1', 'x = a otherwise return\ny = 1', 'x = a otherwise return\ny',
    'x = a otherwise return\n-1', 'x = a otherwise return\n(1)', 'x = a otherwise return f\n(1)',
    'x = a otherwise return -', 'x = a otherwise return (', 'x = a otherwise return return',
    'x = a otherwise continue continue', 'x = a otherwise break break', 'x = a otherwise break 1',
    'x = a otherwise continue x', 'x = a otherwise return if', 'x = a otherwise return end',
    # blocks, named and not, nested, and what may follow them
    'x = a otherwise do end', 'x = a otherwise err do end', 'x = a otherwise do x = 1 end',
    'x = a otherwise err do PRINT(err.message) continue end', 'f() otherwise do end', 'f() otherwise e do end',
    'return a otherwise do return 1 end', 'return a otherwise e do return e.message end',
    'x = a otherwise do y = b otherwise do z = c otherwise do end end end',
    'x = a otherwise e do y = b otherwise e do z = c otherwise e do end end end', 'x = a otherwise do end y = 1',
    'x = a otherwise do end otherwise 2', 'x = a otherwise do end do end', 'x = a otherwise e do end e do end',
    'x = a otherwise b do end', 'x = a otherwise 1 do end', 'x = a otherwise "s" do end',
    'x = a otherwise b.c do end', 'x = a otherwise b c do end', 'x = a otherwise ::g do end',
    'x = a otherwise f() do end', 'x = a otherwise y\n do end', 'x = a otherwise\ny\ndo\nend', 'x = a otherwise do\n',
    'x = a otherwise do', 'x = a otherwise e do', 'x = a otherwise e', 'x = a otherwise e e do end',
    'x = a otherwise do ) end', 'x = a otherwise do end end', 'x = a otherwise if do end',
    'x = a otherwise do do end end', 'x = a otherwise loop do end',
    'if c then x = a otherwise do end else y = b otherwise e do end end',
    'loop i in l do v = i otherwise e do continue end if v == 5 then w = r otherwise break end end',
    'multi r do thread k: f() x = a otherwise do end monitor 10 y = b otherwise continue end',
    # where a clause may not stand
    'otherwise', 'otherwise 1', 'x = otherwise', 'x = a otherwise', 'x = a otherwise otherwise',
    'x = a otherwise otherwise b', 'x = a otherwise b otherwise', 'PRINT(f() otherwise 0)', 'x = (a otherwise b)',
    'x = [a otherwise b]', 'x = {"k": a otherwise b}', 'x = a.$(b otherwise c)', 'loop a otherwise b do end',
    'loop v in a otherwise b do end', 'if a otherwise b then end', 'multi r limit a otherwise b do end',
    'thread k: f() otherwise 1', 'thread : f() otherwise do end', 'break otherwise 1', 'continue otherwise 1',
    'debug otherwise 1', 'return otherwise 1', 'import a as b otherwise c', 'function f() do end otherwise 1',
    'if a then end otherwise 1', 'loop a do end otherwise 1', 'multi do end otherwise 1', 'x = a otherwise b = c',
    'x = a otherwise b.c = d', 'x = a otherwise b\n.c = d', 'x = a otherwise f\n(1)', 'x = a otherwise 1 2',
    'x = a otherwise )', 'x = a otherwise return )', 'x = a otherwise debug', 'x = a otherwise thread',
    'x = a otherwise function f() do end', 'x = a otherwise if b then end', 'x = a otherwise multi do end',
    'x = a otherwise import', 'x = a otherwise on error do end', 'x = a otherwise =', 'x = a otherwise .',
    'x = a otherwise ,', 'x = a otherwise\n\n b', 'x = a\notherwise b', 'x = a // c\notherwise b',
    'x = a /* c */ otherwise /* d */ b',
    # on error: its shape, its place, its name
    'on error do end', 'on error do\nend', 'on error do PRINT(_ERROR.message) return {"failed": true} end',
    'on error do end x = 1', 'x = 1 on error do end', 'import a as b on error do end',
    'import a as b x = 1 on error do end', 'on error do end on error do end', 'on error do on error do end end',
    'on foo do end', 'on Error do end', 'on ERROR do end', 'on foo do end on bar do end',
    'function f() do on error do end end', 'if a then on error do end end', 'loop a do on error do end end',
    'multi do on error do end end', 'multi do monitor 1 on error do end end', 'on', 'on error', 'on error do',
    'on error do x = 1', 'on do end', 'on error end', 'on error error do end', 'on 1 do end', 'on "error" do end',
    'on error do end end', 'on error.x do end', 'on ::error do end', 'on error() do end', 'on error = 1', 'on on',
    'on error do break end', 'on error do continue end', 'on error do loop a do break end end',
    'on error do x = a otherwise e do PRINT(e.message) end end', 'on error do return\n1 end', 'on\nerror\ndo\nend',
    'on error do end\nimport a as b', 'error = 1', 'x = error', 'error()', 'error.message = on',
    # `on` and `otherwise` are no names any more
    'on = 1', 'otherwise = 1', 'x = on', 'x = on + 1', 'x = 1 + otherwise', 'x = a.on', 'x = a.otherwise', 'x.on = 1',
    'x.otherwise = 1', 'on()', 'otherwise()', 'on(1)', 'm::on()', 'on::f()', 'x = ::on', 'x = ::otherwise',
    '::on = 1', 'function on() do end', 'function otherwise() do end', 'function f(on) do end',
    'function f(a, otherwise) do end', 'loop on in x do end', 'loop k, otherwise in x do end', 'multi on do end',
    'thread on: f()', 'thread otherwise: f()', 'thread k: on()', 'import on as a', 'import a as on',
    'import a.on as b', 'import a.otherwise.1 as b', 'x = a.$on', 'x = a.$::otherwise', 'x = {on: 1}',
    'x = {"on": 1, "otherwise": 2}', 'x = a."on"', 'x = onerror', 'x = otherwise_', 'once = 1', 'x = a otherwisee',
    'x = On', 'x = OTHERWISE', 'x = a Otherwise b', 'on_error = on',
    # break and continue: loops, function and monitor bodies, setups, handlers, fallback blocks
    'break', 'continue', 'loop a do break end', 'loop a do continue end',
    'loop a do if b then break else continue end end', 'loop a do function f() do break end end',
    'loop a do function f() do loop b do continue end end end', 'function f() do continue end',
    'function f() do loop a do end break end', 'loop a do multi do break end end',
    'loop a do multi do monitor 5 continue end end', 'multi do monitor 5 loop a do continue end end',
    'multi do break end', 'if a then break end', 'loop a do loop b do break end break end break',
    'loop a do end continue', 'x = a otherwise do break end', 'loop a do x = b otherwise do break end end',
    'loop a do x = b otherwise e do continue end end', 'x = a otherwise e do loop b do continue end end',
    'loop a do function f() do x = b otherwise continue end end', 'loop a do x = b otherwise c otherwise break end',
    'x = b otherwise c otherwise continue', 'loop a do on error do break end end',
    'on error do end loop a do x = b otherwise break end',
    'loop a do multi do monitor 1 x = b otherwise break end end',
    # the line a return value starts on
    'return\n1', 'return\n\n  f()', 'return // c\n1', 'return /* c\n*/ 1', 'return "a\nb"', 'return (\n1)',
    'return [\n1]', 'return\n(1)', 'return\n-1', 'return\nnot a', 'return\n[1]', 'return\n{}', 'return\n"s"',
    'return\nx', 'return\nx.y', 'return\nx = 1', 'return\nx.y = 1', 'return\n::x = 1', 'return\nf()',
    'return\nreturn\n1', 'return\nreturn', 'function f() do\n    return\nend',
    'function f() do\n    return\n    5\nend', 'function f() do return\n5 end',
    'function f(r) do\n    v = r otherwise return {}\n    PRINT(v)\nend',
    'function f(r) do\n    v = r otherwise return\n    PRINT(v)\nend',
    'function f(r) do\n    v = r otherwise return\n    v = 1\nend', 'x = a otherwise return\n1',
    'return a otherwise return\nb', 'return a\notherwise return\nb otherwise return\nc',
    'x = a otherwise e do return\n1 end', 'if a then return\nb end', 'loop a do return\nb end', 'return\r\n1',
    'return\r1', 'return \\\n1',
    # every `return` here is ambiguous to the end of the chain (full-context prediction)
    'return a' + ' otherwise return a' * 12, 'x = a' + ' otherwise return a' * 12 + ' )',
    'return a otherwise e do\n' * 6 + 'return\n' + 'end\n' * 6,
]

# What the load-time checks (Java LoadChecks) and the restriction scan (Java Validator) decide on,
# with diff.sh's restrictions in mind: `loop`, `multi`, `debug` hidden; `g`, `h`, `LEN`, `SHELL` ignored.
CHECKS = [
    # break / continue against loops, function and monitor bodies, setups, fallbacks
    'break', 'continue', 'loop x do break end', 'loop x do continue end', 'loop x do if a then break end end',
    'loop x do function f() do break end end', 'loop x do multi do break end end',
    'loop x do multi do monitor 5 break end end', 'function f() do loop a do continue end continue end',
    'if a then continue end', 'multi do continue end', 'multi do monitor 10 continue end',
    'multi do monitor 10 loop a do continue end end', 'loop a do loop b do break end break end break',
    'function f() do break end',
    'loop i in x do function f() do loop j in y do function g() do continue end end end end',
    'x = ERR(1) otherwise break', 'x = ERR(1) otherwise continue', 'loop a do x = r otherwise break end',
    'loop a do x = r otherwise continue end', 'loop a do function f() do x = r otherwise continue end end',
    'x = r otherwise do break end', 'loop a do x = r otherwise do break end end',
    'loop a do x = r otherwise e do continue end end', 'x = r otherwise e do loop b do continue end end',
    'x = r otherwise e do loop b do x = q otherwise break end break end', 'x = r otherwise y otherwise break',
    'loop a do x = r otherwise y otherwise break end', 'return r otherwise break', 'f() otherwise continue',
    'x = r otherwise return q otherwise continue', 'loop a do multi do monitor 1 x = r otherwise break end end',
    'multi r do\n    thread a: SLEEP(1)\nmonitor 10\n    PRINT("tick")\n    continue\nend\n',
    'multi r do\n    thread a: SLEEP(1)\nmonitor 10\n    loop i in [1] do\n        continue\n    end\nend\n',
    'loop i in [1, 2] do\n    multi do\n        break\n    end\nend\n',
    'loop i in [1, 2] do\n    function f() do\n        break\n    end\nend\n',
    # the line a return value starts on
    'return', 'return 1', 'return\n1', 'return\n\n  f()', 'function f() do\n return\n 5\nend',
    'function f() do\n    return\nend', 'function f() do\n    return\n        5\nend\n',
    'function f(r) do\n    v = r otherwise return {}\n    PRINT(v)\nend',
    'function f(r) do\n    v = r otherwise return\n    PRINT(v)\nend',
    'function f(r) do\n    v = r otherwise return\n    {}\nend', 'x = r otherwise return\n1',
    'x = r otherwise return 1\n', 'return r otherwise return\nq', 'return /* c\n */ 1', 'return // c\n 1',
    'return "a\nb"', 'return (\n1)', 'return\n(1)', 'return\n-1', 'return\nx = 1', 'return\nx', 'return\nx.y = 1',
    'x = r otherwise return\ny = 1', 'x = r otherwise return\ny', 'x = r otherwise e do return\n1 end',
    'function f() do return\nend', 'return\nreturn\n1', 'return a\n otherwise return\n b otherwise return\n c',
    # the handler: its place, at most one, its name
    'on error do end', 'on error do end\nx = 1', 'x = 1\non error do end', 'import a as b\non error do end',
    'import a as b\non error do\n    PRINT(1)\nend\nPRINT(2)\n', 'import a as b\nx = 1\non error do end',
    'on error do end\non error do end', 'on foo do end', 'on foo do end\non bar do end', 'x = 1\non foo do end',
    'function f() do on error do end end', 'function f() do\n    PRINT(1)\n    on error do\n    end\nend\n',
    'on error do on error do end end', 'on error do break end', 'on error do continue end',
    'on error do return\n1 end', 'on error do loop a do break end end', 'loop a do on error do break end end',
    'on error do end\nloop a do on error do continue end end', 'if a then on error do end end',
    'on error do function f() do on x do end end end', 'on Error do end', 'on error do x = r otherwise break end',
    'on ERROR do end\nbreak', 'multi do on error do end end', 'multi do monitor 1 on error do end end',
    'x = r otherwise do on error do end end', 'on error do end\nx = r otherwise do on error do end end',
    'on\nerror do end', 'x = 1 on error do end', '\n\n  on error do end', '// c\non error do end',
    'on error do end on e do end on error do end',
    # the restrictions, alone and against the checks: the first in document order wins
    'g()', 'x = g()', 'x = m::g()', 'x = r otherwise g()', 'x = r otherwise e do g() end',
    'x = r otherwise return g()', 'x = r otherwise g() otherwise h()', 'on error do g() end', 'on error do debug end',
    'on error do loop a do end end', 'on error do multi do end end', 'x = r otherwise do debug end',
    'x = r otherwise e do loop a do h() end end', 'return g() otherwise h()', 'g() otherwise h()', 'break\ng()',
    'g()\nbreak', 'loop a do end\nbreak', 'break loop a do end', 'if a then debug end\ncontinue', 'continue\ndebug',
    'x = LEN(g()) otherwise SHELL(h())', 'on foo do g() end', 'x = 1\non error do debug end', 'return\ng()',
    'loop a do break end', 'multi do break end', 'debug break', 'break debug', 'x = r otherwise break g()',
    'g() x = r otherwise break', 'thread k: g()', 'multi do thread : h() monitor 5 g() end', 'function g() do end',
    'function f() do g() end', 'x = a.$(g())', 'a.$(h()).b = 1 otherwise g()', 'x = [g()..h(), LEN(1)]',
    'x = {"k": g()} otherwise {"k": h()}', 'x = not g() or -h() and (g()).x otherwise g()',
    'if true then\n    PRINT(1)\nend\ncontinue\n', 'break\nSHELL("x")\n', 'loop a do\n  debug\nend\nbreak',
    'break\nloop a do\n  debug\nend',
]


# Spec v0.39.0: `on stop` at the end of a function body, misplaced, twice, inside other blocks;
# `on` followed by a word other than `error` or `stop`; `stop` still a name anywhere else.
TRICKY_V39 = [
    'on error do end',
    '\n\n  on error do end',
    'import a as b\non error do end\nx = 1',
    'x = 1\non error do end',
    'function f() do on error do end end',
    'loop a do on error do break end end',
    'on error do end\non error do end',
    'on error do on error do end end',
    'on error do end\nfunction f() do on error do end end',
    'on error do end\nx = r otherwise do on error do end end',
    'on error do end on e do end on error do end',
    'on foo do end',
    'on Error do end',
    'on foo do end\non bar do end',
    'on foo do break end',
    'x = 1\non foo do end',
    'x = 1\n  on foo do end',
    'function f() do on stop do end end',
    'function f() do x = 1 on stop do end end',
    'on stop do end',
    'function f() do on stop do end x = 1 end',
    'function f() do on stop do end on stop do end end',
    'function f() do on stop do end on stop do end on stop do end end',
    'function f() do if a then on stop do end end end',
    'function f() do loop a do on stop do end end end',
    'function f() do multi do on stop do end end end',
    'multi r do monitor 5 on stop do end end',
    'on error do on stop do end end',
    'function f() do on stop do on stop do end end end',
    'function f() do on stop do break end end',
    'function f() do on stop do loop a do break end end end',
    'function f() do on stop do return\n1 end end',
    'function f() do PRINT(1) on finish do end end',
    'x = r otherwise do on stop do end end',
    'function f() do x = r otherwise do on stop do end end end',
    'function f() do on stop do end end\nfunction g() do on stop do end end',
    'function f() do function g() do on stop do end end on stop do end end',
    'function f() do on stop do end function g() do end end',
    'on stop do end\non error do end',
    'on error do end\non stop do end',
    'import a as b\non stop do end',
    'function f() do on Stop do end end',
    'function f() do on stop do continue end end',
    'loop a do function f() do on stop do break end end end',
    'function f() do on stop do end\nend\non stop do end',
    'multi r do\n    thread a: f()\nmonitor 10\n    on stop do end\nend',
    'function f() do\n    multi r do\n    monitor 10\n        on stop do\n        end\n    end\nend',
    'function f() do\n    if true then\n        on stop do\n        end\n    end\nend',
    'on stop do\nend\nPRINT(1)\n',
    'function f() do\n    PRINT(1)\n    on finish do\n    end\nend\n',
    'function f() do\n    on error do\n    end\nend\n',
    'on error do\n    PRINT("handler")\nend\nfunction f() do\n    PRINT("ran")\n    on stop do\n    end\nend\nf()\n',
    'on stop do end on stop do end',
    'function f() do on stop do end on error do end end',
    'function f() do on error do end on stop do end end',
    'STOP_THREAD("a")',
    'x = KILL_THREAD(1, "b")',
    'STOP_THREAD()',
    'stop = 1',
    'x = stop',
    'x = a.stop',
    'stop()',
    'function stop() do end',
    'function f(stop) do end',
    'loop stop in x do end',
    'thread stop: f()',
    'multi stop do end',
    'x = {stop: 1}',
    'on stop',
    'on stop do',
    'on stop end',
    'on\nstop do end',
    'function f() do on stop end',
    'function f() do on stop do end',
    'on stop do end end',
    'function f() do\n    x = 1\n    on stop do\n        return x\n    end\nend',
    'function f() do on stop do x = r otherwise return 1 end end',
    'function f() do on stop do multi r do thread a: g() end end end',
]


# Spec v0.40.0: `onerror` and `onstop` are one word each and reserved, with an optional name that
# receives what happened; `on`, `error` and `stop` are names again, so `on error do` and `on stop do`
# are syntax errors now (the inputs above keep them). The inputs above that have a handler come
# again with the new words, without a name and with one, followed by inputs of their own.
def v40_variants(inputs):
    out, seen = [], set(inputs)
    for src in inputs:
        if not re.search(r'\bon\s+(error|stop)\b', src):
            continue
        for named in (False, True):
            def word(m, named=named):
                name = {'error': 'failure', 'stop': 'how'}[m.group(2)]
                return 'on' + m.group(2) + (m.group(1) + name if named else '')
            v = re.sub(r'\bon(\s+)(error|stop)\b', word, src)
            if v not in seen:
                seen.add(v)
                out.append(v)
    return out


TRICKY_V40_OWN = [
    'onerror do end', 'onerror e do end', 'onerror failure do PRINT(failure.message) end',
    'onerror e do return {"failed": true, "reason": e.message} end',
    'onerror', 'onerror e', 'onerror e do', 'onerror do', 'onerror e f do end', 'onerror 1 do end',
    'onerror "e" do end', 'onerror e.x do end', 'onerror ::e do end', 'onerror e() do end', 'onerror (e) do end',
    'onerror do e end', 'onerror e = 1', 'onerror e do end end', 'onerror e\ndo\nend', 'onerror\ne\ndo\nend',
    'onerror onerror do end', 'onerror onstop do end', 'onerror otherwise do end', 'onerror do do end',
    'onerror e do end onerror f do end', 'x = 1\nonerror e do end', 'import a as b\nonerror e do end\nx = 1',
    'function f() do onerror e do end end', 'if a then onerror do end end',
    'onstop do end', 'onstop s do end', 'onstop', 'onstop s', 'onstop s do', 'onstop s t do end', 'onstop 1 do end',
    'onstop s.x do end', 'onstop s() do end', 'onstop onstop do end',
    'function f() do onstop s do PRINT(s.message) return 1 end end', 'function f() do onstop do end end',
    'function f() do x = 1 onstop s do return x end end', 'function f() do onstop s do end x = 1 end',
    'function f() do onstop s do end onstop t do end end', 'function f() do onstop do end onerror do end end',
    'onstop s do end\nonerror e do end', 'onerror e do end\nonstop s do end',
    'function f() do\n    onstop how do\n        PRINT(how.message)\n    end\nend',
    # the words are reserved: no names, no keys, no members
    'onerror = 1', 'x = onerror', 'x = a.onerror', 'x.onstop = 1', 'onstop()', 'x = {onerror: 1}',
    'x = {"onerror": 1}', 'function onerror() do end', 'function f(onstop) do end', 'loop onerror in x do end',
    'thread onstop: f()', 'multi onerror do end', 'import onstop as a', 'import a as onerror', 'x = a.$onstop',
    'x = onerrors', 'x = onstop_', 'x = onError', 'x = ONSTOP', 'x = on_error',
    # `on`, `error` and `stop` are names again
    'on = 1', 'x = on', 'x.on = 1', 'x = config.on', 'on()', 'function on() do end', 'function f(on) do end',
    'loop on in x do end', 'thread on: f()', 'multi on do end', 'import on as a', 'import a as on',
    'x = {on: 1}', 'on error', 'on stop', 'x = on error', 'on.error = 1', '_ERROR = 1', 'x = _ERROR.message',
    # STOP_THREAD and KILL_THREAD with an array of keys and a reason: calls as any other
    'STOP_THREAD(["a", "b"])', 'STOP_THREAD(["a", "b"], "disk full")', 'KILL_THREAD("k", 404)',
    'STOP_THREAD([], "x")', 'x = STOP_THREAD(["a"]) otherwise 1',
]


def tricky_items():
    items = []
    for i, src in enumerate(TRICKY):
        items.append(('tricky%04d' % i, src))
        items.append(('tricky%04d_nl' % i, src + '\n'))
    # every keyword at statement start, after '=', after '.', as a call name, as a parameter
    for k in KEYWORDS:
        for tmpl in ('%s', '%s = 1', 'x = %s', 'x = a.%s', '%s(1)', 'f(%s)', 'function %s() do end',
                     'function f(%s) do end', 'x.%s = 1', 'thread %s: f()', 'loop %s in y do end', 'multi %s do end',
                     'import %s as b', 'import a as %s', 'x = %s + 1', 'x = 1 + %s', '%s %s', 'x = {%s: 1}'):
            items.append(('kw_%s_%d' % (k, len(items)), tmpl.replace('%s', k)))
    # every keyword as a fallback, after a fallback, as a block's name and after `on`
    for k in KEYWORDS:
        for tmpl in ('x = a otherwise %s', 'x = a otherwise b %s', 'x = a otherwise %s do end', 'on %s do end',
                     'f() otherwise %s 1', 'return a otherwise %s'):
            items.append(('kw37_%s_%d' % (k, len(items)), tmpl.replace('%s', k)))
    for i, src in enumerate(TRICKY_V37):
        items.append(('v37_%04d' % i, src))
        items.append(('v37_%04d_nl' % i, src + '\n'))
    items.extend(('check%04d' % i, src) for i, src in enumerate(CHECKS))
    for i, src in enumerate(TRICKY_V39):
        items.append(('v39_%04d' % i, src))
        items.append(('v39_%04d_nl' % i, src + '\n'))
    # spec v0.40.0: every keyword as a handler's name, then the inputs of the new words
    for k in KEYWORDS:
        for tmpl in ('onerror %s do end', 'onstop %s do end'):
            items.append(('kw40_%s_%d' % (k, len(items)), tmpl.replace('%s', k)))
    for i, src in enumerate(v40_variants(TRICKY_V37 + CHECKS + TRICKY_V39) + TRICKY_V40_OWN):
        items.append(('v40_%04d' % i, src))
        items.append(('v40_%04d_nl' % i, src + '\n'))
    return items


def fixture_sources(fixture_dir):
    out = []
    for root, _, files in os.walk(fixture_dir):
        for f in sorted(files):
            if f.endswith('.tee'):
                p = os.path.join(root, f)
                with open(p, encoding='utf-8') as fh:
                    out.append((os.path.relpath(p, fixture_dir), fh.read()))
    out.sort()
    return out


INSERTS = [')', '(', 'end', '=', ',', '.', 'x', '1', 'then', 'do', '@', '"s"', 'if', ']', '}', '::', 'return', '-',
           'not', '..', ':', '$', 'else', '+', 'otherwise', 'on', 'break', 'continue', 'error']


def mutations(fixtures):
    trunc, delete, insert, replace = [], [], [], []
    rnd = random.Random(20261019)
    for name, src in fixtures:
        toks = tokens(src)
        for k, (s, e) in enumerate(toks):
            trunc.append(('%s#t%d' % (name, k), src[:e]))
            delete.append(('%s#d%d' % (name, k), src[:s] + src[e:]))
            for ins in rnd.sample(INSERTS, 3):
                insert.append(('%s#i%d_%s' % (name, k, ins), src[:s] + ins + ' ' + src[s:]))
            rep = rnd.choice(INSERTS)
            replace.append(('%s#r%d_%s' % (name, k, rep), src[:s] + rep + src[e:]))
    return trunc, delete, insert, replace


def crlf(fixtures):
    items = []
    for name, src in fixtures:
        c = src.replace('\r\n', '\n').replace('\n', '\r\n')
        items.append((name + '#crlf', c))
        toks = tokens(c)
        for k in range(0, len(toks), 7):
            items.append(('%s#crlf_t%d' % (name, k), c[:toks[k][1]]))
    return items


# A small random program generator for fuzzing (valid-ish programs, then token-level noise).
def gen_expr(rnd, depth):
    if depth > 3 or rnd.random() < 0.3:
        return rnd.choice(['a', 'b', '1', '2.5', '"s"', 'true', 'null', '::g', 'f()', 'm::h(1)', '[1, 2]', '{"k": 1}',
                           '[1..3]'])
    r = rnd.random()
    if r < 0.4:
        op = rnd.choice(['+', '-', '*', '/', '%', '==', '!=', '<', '>', '<=', '>=', 'and', 'or'])
        return '%s %s %s' % (gen_expr(rnd, depth + 1), op, gen_expr(rnd, depth + 1))
    if r < 0.5:
        return rnd.choice(['-', 'not ']) + gen_expr(rnd, depth + 1)
    if r < 0.65:
        return '%s.%s' % (gen_expr(rnd, depth + 1), rnd.choice(['x', '1', '"k"', '$v', '$::v', '$(1)']))
    if r < 0.8:
        return '(%s)' % gen_expr(rnd, depth + 1)
    return 'f(%s)' % ', '.join(gen_expr(rnd, depth + 1) for _ in range(rnd.randint(0, 3)))


def gen_fallback(rnd, depth):
    """What follows `otherwise`: continue, break, return, a block (named or not), a value; chained."""
    r = rnd.random()
    if r < 0.12:
        return 'continue'
    if r < 0.24:
        return 'break'
    if r < 0.42:
        return rnd.choice(['return', 'return ' + gen_expr(rnd, 2), 'return\n' + gen_expr(rnd, 2),
                           'return ' + gen_expr(rnd, 2) + gen_otherwise(rnd, depth + 1)])
    if r < 0.67:
        return rnd.choice(['', 'err ', 'e ']) + 'do\n%s\nend' % gen_block(rnd, depth)
    return gen_expr(rnd, 1) + (gen_otherwise(rnd, depth + 1) if rnd.random() < 0.3 else '')


def gen_otherwise(rnd, depth):
    return rnd.choice([' otherwise ', ' otherwise ', '\notherwise ']) + gen_fallback(rnd, depth)


def maybe_otherwise(rnd, depth):
    return gen_otherwise(rnd, depth) if rnd.random() < 0.25 else ''


def gen_stmt(rnd, depth):
    r = rnd.random()
    if depth > 2 or r < 0.35:
        return rnd.choice(['x', 'y.z', '::g', 'a.$k']) + ' = ' + gen_expr(rnd, 0) + maybe_otherwise(rnd, depth)
    if r < 0.45:
        return gen_expr(rnd, 0) + maybe_otherwise(rnd, depth)
    if r < 0.48:
        return 'on %s do\n%s\nend' % (rnd.choice(['error', 'error', 'error', 'e', 'Error']), gen_block(rnd, depth))
    if r < 0.55:
        return 'if %s then\n%s\nelseif %s then\n%s\nelse\n%s\nend' % (
            gen_expr(rnd, 1), gen_block(rnd, depth), gen_expr(rnd, 1), gen_block(rnd, depth), gen_block(rnd, depth))
    if r < 0.65:
        return rnd.choice(['loop %s do\n%s\nend', 'loop v in %s do\n%s\nend', 'loop k, v in %s infinite do\n%s\nend']) % (
            gen_expr(rnd, 1), gen_block(rnd, depth))
    if r < 0.72:
        return 'function fn(p, q) do\n%s\nreturn %s\nend' % (gen_block(rnd, depth), gen_expr(rnd, 1))
    if r < 0.8:
        return 'multi r limit 2 do\nthread k: f(1)\nthread : g()\nmonitor 10\n%s\nend' % gen_block(rnd, depth)
    return rnd.choice(['return', 'return ' + gen_expr(rnd, 1),
                       'return ' + gen_expr(rnd, 1) + maybe_otherwise(rnd, depth), 'break', 'continue', 'debug'])


def gen_block(rnd, depth):
    return '\n'.join(gen_stmt(rnd, depth + 1) for _ in range(rnd.randint(0, 3)))


def gen_program(rnd):
    """A random program; some start as a script does: imports, then the `onerror` handler (spec
    v0.40.0), with or without a name — the draw above decides, so the programs stay the same."""
    r = rnd.random()
    head = ''
    if r < 0.15:
        head += 'import lib.util as m\n'
    if r < 0.3:
        head += '%s do\n%s\nend\n' % ('onerror' if r < 0.1 else 'onerror failure', gen_block(rnd, 1))
    return head + gen_block(rnd, 0)


def gen_on_stop_program(rnd):
    """Spec v0.39.0: functions with `onstop` blocks (spec v0.40.0: with or without a name) — in
    their place, misplaced, twice, inside an `if` — a stray one at the top level, and
    STOP_THREAD/KILL_THREAD calls."""
    parts = []
    for _ in range(rnd.randint(1, 3)):
        body = [gen_stmt(rnd, 1) for _ in range(rnd.randint(0, 3))]
        handler_body = gen_block(rnd, 1)
        where = rnd.random()
        handler = '%s do\n%s\nend' % ('onstop how' if where < 0.3 else 'onstop', handler_body)
        if where < 0.6:
            body.append(handler)
        elif where < 0.75:
            body.insert(rnd.randint(0, len(body)), handler)
        elif where < 0.85:
            body += [handler, handler]
        else:
            body.append('if a then\n%s\nend' % handler)
        parts.append('function fn%d(p) do\n%s\nend' % (len(parts), '\n'.join(body)))
    if rnd.random() < 0.3:
        parts.insert(rnd.randrange(len(parts) + 1), 'onstop do\nend')
    parts.append(rnd.choice(['STOP_THREAD(["a", "b"], "r")', 'KILL_THREAD(1, "b")', 'x = STOP_THREAD()',
                             'multi r do\nthread a: fn0(1)\nend']))
    return '\n'.join(parts)


def mutate(rnd, src, mode):
    """Mode 0 keeps the program; 1 deletes a token, 2 inserts one, 3 cuts the program after one."""
    toks = tokens(src)
    if toks and mode == 1:
        s, e = toks[rnd.randrange(len(toks))]
        src = src[:s] + src[e:]
    elif toks and mode == 2:
        s, e = toks[rnd.randrange(len(toks))]
        src = src[:s] + rnd.choice(INSERTS) + ' ' + src[s:]
    elif toks and mode == 3:
        src = src[:toks[rnd.randrange(len(toks))][1]]
    return src


def fuzz():
    rnd = random.Random(42)
    items = []
    for i in range(12000):
        items.append(('fuzz%04d' % i, mutate(rnd, gen_program(rnd), i % 4)))
    # spec v0.39.0, from a generator of its own: the inputs above stay the same
    rnd = random.Random(39)
    for i in range(2000):
        items.append(('fuzz39_%04d' % i, mutate(rnd, gen_on_stop_program(rnd), i % 4)))
    return items


def charfuzz():
    """Random short strings over a lexer-hostile alphabet (comments, quotes, escapes, '!', ...)."""
    rnd = random.Random(7)
    alphabet = list('ab_1 ()[]{}.,:;=<>!+-*/%$"\\\n\t\r@#') + ['if', 'end', 'then', 'do', '::', '..', '/*', '*/', '//',
                                                               '\u00e9', '\U0001F600', '\u3000', '\u00a0', '"x"',
                                                               'otherwise', 'on', 'return']
    items = []
    for i in range(6000):
        n = rnd.randint(1, 24)
        items.append(('char%04d' % i, ''.join(rnd.choice(alphabet) for _ in range(n))))
    return items


def unicode_cases():
    """Positions after multi-byte / astral characters, errors on them, CR-only line ends."""
    e, smile, ls, nul = chr(0xE9), chr(0x1F600), chr(0x2028), chr(0)
    base = ['x = "%s%s" y = )' % (e, e), '"%s" x = )' % smile, '/* %s */ x = )' % smile, '// %s\n x = )' % e,
            'x = "%s%s"\ny = (' % (smile, smile), 'x%s = 1' % e, 'x = 1 + %s' % e, 'x = "a%sb" )' % ls,
            'x = "%s" )' % nul, '%s%s%s x' % (e, e, e), 'f("%s", @)' % smile, 'x = 1\ry = )', 'x = 1\r\r\ny = )',
            'if a then\r  x = "%s"\rend\r )' % e, 'x = "\\%s"' % smile, 'x = "\\%s" )' % e, 'x = %s' % smile,
            'x = "%s" + %s' % (smile, smile), '%s' % smile, 'x = 1 %s 2' % chr(0x3000)]
    return [('uni%03d' % i, src) for i, src in enumerate(base)]


# --- extended corpus (EXTENDED=1 in diff.sh): token soup, multi-edit mutations, valid prefixes
#     followed by soup, Unicode/control characters, exhaustive short token sequences and every
#     nesting construct at the depth limit. ---------------------------------------------------

VOCAB = (['.', '=', '(', ')', ',', ':', '-', '*', '/', '%', '+', '$', '{', '}', '[', '..', ']', '>', '<', '==',
          '>=', '<=', '!=', '::'] + KEYWORDS + ['a', 'b', 'f', 'm', 'x', 'PRINT', '1', '2', '007', '0', '"s"', '"k"',
                                                '\n'])
HEAVY = ['a', 'b', 'f', 'x', '1', '2', '(', ')', '.', '=', '-', '+', ',', '::', '"s"', '[', ']', '{', '}', ':', '..',
         '$', 'not', 'and', 'or', 'if', 'then', 'end', 'do', 'loop', 'in', 'return', '\n', 'function', 'thread',
         'multi', 'monitor', 'limit', 'infinite', 'else', 'elseif', '==', '<', '*', 'otherwise', 'otherwise', 'on',
         'error', 'break', 'continue']


def soup(rnd, n):
    """n random tokens (expression-ish ones more often), space- or newline-separated."""
    toks = [rnd.choice(HEAVY) if rnd.random() < 0.7 else rnd.choice(VOCAB) for _ in range(n)]
    return rnd.choice([' ', ' ', '\n']).join(toks)


def edits(rnd, src, k):
    """k random token deletions / insertions / replacements / swaps."""
    for _ in range(k):
        toks = tokens(src)
        if not toks:
            break
        i = rnd.randrange(len(toks))
        s, e = toks[i]
        r = rnd.random()
        if r < 0.3:
            src = src[:s] + src[e:]
        elif r < 0.6:
            src = src[:s] + rnd.choice(VOCAB) + ' ' + src[s:]
        elif r < 0.85:
            src = src[:s] + rnd.choice(VOCAB) + src[e:]
        elif i + 1 < len(toks):
            s2, e2 = toks[i + 1]
            src = src[:s] + src[s2:e2] + src[e:s2] + src[s:e] + src[e2:]
    return src


def soup_items(rnd, n, lo, hi):
    return [('soup%05d' % i, soup(rnd, rnd.randint(lo, hi))) for i in range(n)]


def multiedit_items(rnd, n, lo, hi):
    return [('medit%05d' % i, edits(rnd, gen_program(rnd), rnd.randint(lo, hi))) for i in range(n)]


def presoup_items(rnd, fixtures, n):
    """A fixture prefix (cut after a token) or a random program, then token soup."""
    items = []
    for i in range(n):
        if rnd.random() < 0.5:
            _, src = rnd.choice(fixtures)
            toks = tokens(src)
            pre = src[:toks[rnd.randrange(len(toks))][1]] if toks else ''
        else:
            pre = gen_program(rnd)
        items.append(('presoup%05d' % i, pre + rnd.choice([' ', '\n']) + soup(rnd, rnd.randint(1, 20))))
    return items


def unicode_items(rnd, n):
    """Character soup over control characters, BOM, line/paragraph separators, astral and
    combining characters, plus each of them inside strings/comments before an error."""
    alpha = list('ab_1 ()[]{}.,:;=<>!+-*/%$"\\\n\t\r@#') + [
        'if', 'end', '::', '..', '/*', '*/', '//', '"x"', '\x00', '\x0b', '\x0c', '\x1c', '\x7f', '\x85', '\u2028',
        '\u2029', '\ufeff', '\u200d', '\u0301', '\u4e2d', '\u05d0', '\U0001F600', '\U0010FFFF', '\uffff', '\ufffe',
        '\u00a0', '\u3000', '\u00e9', 'x = ', '\r\n', 'f(', ')', '"\\', '\\"', ' otherwise ', 'onerror do', 'return']
    items = [('ufuzz%05d' % i, ''.join(rnd.choice(alpha) for _ in range(rnd.randint(1, 30)))) for i in range(n)]
    for c in ['\x00', '\x85', '\u2028', '\ufeff', '\U0001F600', '\U0010FFFF', '\uffff', '\r', '\t', '\u0301']:
        for tmpl in ['x = "%s" )', '/* %s */ )', '// %s\n)', 'x = "%s%s"\n\ty = )', '"%s" @', 'f("%s", 1 2)',
                     'x = "\\%s" + )']:
            items.append(('uchar%05d' % len(items), tmpl.replace('%s', c)))
    return items


EXH3 = (['.', '=', '(', ')', ',', ':', '-', '*', '/', '%', '+', '$', '{', '}', '[', '..', ']', '>', '<', '==', '>=',
         '<=', '!=', '::'] + KEYWORDS + ['a', '1', '"s"'])
EXH4 = ['.', '=', '(', ')', ',', ':', '-', '+', '$', '{', '}', '[', '..', ']', '==', '::', 'if', 'then', 'end', 'not',
        'and', 'return', 'loop', 'in', 'do', 'a', '1', '"s"', 'thread', 'import', 'as', 'on', 'otherwise']


def exhaustive_items(vocab, lengths, prefix):
    items = []
    for n in lengths:
        for seq in itertools.product(vocab, repeat=n):
            items.append(('%s%07d' % (prefix, len(items)), ' '.join(seq)))
    return items


def deep_items():
    """Every nesting construct just within parser::MAX_RULE_DEPTH (400 rule levels), parsing or
    failing at the deepest point (error recovery then looks through the whole context)."""
    obj = ''.join('{"a": ' for _ in range(98))
    cases = [
        ('calls', 'x = ' + 'f(' * 132 + '1' + ')' * 132), ('calls_err', 'x = ' + 'f(' * 132 + '1 2'),
        ('arrays', 'x = ' + '[' * 132 + '1' + ']' * 132), ('arrays_err', 'x = ' + '[' * 132 + '1 2'),
        ('objs', 'x = ' + obj + '1' + '}' * 98), ('objs_err', 'x = ' + obj + '1 2'),
        ('ifs', 'if a then\n' * 132 + 'x = 1\n' + 'end\n' * 132), ('ifs_err', 'if a then\n' * 132 + 'x = 1 2 )'),
        ('evals', 'x = ' + 'a.$(' * 198 + '1' + ')' * 198), ('evals_err', 'x = ' + 'a.$(' * 198 + '1 2'),
        ('parens_err', 'x = ' + '(' * 195 + '1 2'), ('parens_dot', 'x = ' + '(' * 198 + 'a.'),
        ('negs_call', 'x = ' + '- ' * 390 + 'f(1 2'), ('negs_call_eof', 'x = ' + '- ' * 390 + 'f(1'),
        ('nots_call', 'x = ' + 'not ' * 390 + 'f(1 2'), ('negs_eval', 'x = ' + '- ' * 390 + 'a.$(1 2'),
        ('negs_list', 'x = ' + '- ' * 390 + '[1 2'), ('negs_obj', 'x = ' + '- ' * 390 + '{"a" 2'),
        ('ifs_call', 'if a then\n' * 130 + 'x = f(1 2'),
        ('loops', 'loop a do\n' * 132 + 'x = 1\n' + 'end\n' * 132),
        ('funcs', 'function g() do\n' * 132 + 'x = 1\n' + 'end\n' * 132),
        ('multis', 'multi do\n' * 132 + 'x = 1\n' + 'end\n' * 132),
        ('monitors', 'multi do\nmonitor 1\n' * 99 + 'x = 1\n' + 'end\n' * 99),
        # spec v0.37.0: a chained `otherwise` is two rule levels, a fallback block four, a handler three
        ('otherwise', 'x = a' + ' otherwise a' * 198), ('otherwise_err', 'x = a' + ' otherwise a' * 198 + ' 2 )'),
        ('otherwise_eof', 'x = a' + ' otherwise a' * 198 + ' otherwise'),
        ('otherwise_calls', 'x = a' + ' otherwise a' * 190 + ' otherwise f(1 2'),
        ('blocks', 'x = a otherwise do\n' * 99 + 'x = 1\n' + 'end\n' * 99),
        ('blocks_err', 'x = a otherwise do\n' * 99 + 'x = 1 2 )'), ('blocks_eof', 'x = a otherwise e do\n' * 99),
        ('handlers', 'onerror do\n' * 132 + 'x = 1\n' + 'end\n' * 132),
        ('handlers_err', 'onerror do\n' * 132 + 'x = 1 2 )'),
        ('loops_break', 'loop a do\n' * 132 + 'break\n' + 'end\n' * 132),
        ('return_values', 'return a' + ' otherwise a' * 198),
    ]
    return [('deep_' + name, src) for name, src in cases]


def deep_slow_items():
    """Nesting at the depth limit that takes seconds to predict, on both sides: in a chain of
    `otherwise return x` every `return` is ambiguous to the end of the chain (`return x otherwise …`,
    or a bare `return` and the statement `x otherwise …`), so each one runs full-context prediction
    over the rest (tools/ast/README.md). Not part of the stored sample."""
    cases = [
        ('returns', 'return a' + ' otherwise return a' * 198),
        ('returns_err', 'return a' + ' otherwise return a' * 198 + ' )'),
        ('returns_assign', 'x = a' + ' otherwise return a' * 198),
        ('blocks_return', 'return a otherwise e do\n' * 79 + 'return\n' + 'end\n' * 79),
    ]
    return [('deep_' + name, src) for name, src in cases]


def extended(out_dir, fixtures):
    rnd = random.Random(20261019)
    write_bundle(os.path.join(out_dir, 'soup.bundle'), soup_items(rnd, 40000, 1, 14) + soup_items(rnd, 20000, 10, 40))
    write_bundle(os.path.join(out_dir, 'multiedit.bundle'),
                 multiedit_items(rnd, 20000, 1, 3) + multiedit_items(rnd, 20000, 2, 6))
    write_bundle(os.path.join(out_dir, 'presoup.bundle'), presoup_items(rnd, fixtures, 40000))
    write_bundle(os.path.join(out_dir, 'unicode.bundle'), unicode_items(rnd, 30000))
    write_bundle(os.path.join(out_dir, 'exh3.bundle'), exhaustive_items(EXH3, (1, 2, 3), 'e3_'))
    write_bundle(os.path.join(out_dir, 'exh4.bundle'), exhaustive_items(EXH4, (4,), 'e4_'))
    write_bundle(os.path.join(out_dir, 'deep.bundle'), deep_items() + deep_slow_items())


def adversarial_sample(path, fixtures):
    """The stored `tests/parser_reference/adversarial.bundle`: a fixed sample of the extended
    corpus plus every deep case."""
    rnd = random.Random(20261019)
    parts = [soup_items(rnd, 600, 1, 40), multiedit_items(rnd, 450, 1, 6), presoup_items(rnd, fixtures, 350),
             unicode_items(rnd, 250)]
    items = [it for part in parts for it in part]
    items += random.Random(7).sample(exhaustive_items(EXH3, (1, 2, 3), 'e3_'), 250)
    write_bundle(path, items + deep_items())


def stored(out_dir, fixtures):
    """The bundles kept under `crates/propertee-core/tests/parser_reference` with the jar's results,
    so that the tests there run without Java: every tricky input, every tenth character-soup input
    with every Unicode case, the adversarial sample, and a fixed sample of random programs that
    parse (trees, and what the load-time checks make of their `break`, `continue`, `return` and
    `onerror`)."""
    write_bundle(os.path.join(out_dir, 'tricky.bundle'), tricky_items())
    write_bundle(os.path.join(out_dir, 'charfuzz.bundle'), charfuzz()[::10] + unicode_cases())
    adversarial_sample(os.path.join(out_dir, 'adversarial.bundle'), fixtures)
    rnd = random.Random(37)
    write_bundle(os.path.join(out_dir, 'programs.bundle'), [('prog%04d' % i, gen_program(rnd)) for i in range(300)])


def main():
    out_dir, fixture_dir = sys.argv[1], sys.argv[2]
    os.makedirs(out_dir, exist_ok=True)
    fixtures = fixture_sources(fixture_dir)
    if '--stored' in sys.argv[3:]:
        stored(out_dir, fixtures)
        return
    if '--adversarial-sample' in sys.argv[3:]:
        adversarial_sample(os.path.join(out_dir, 'adversarial.bundle'), fixtures)
        return
    trunc, delete, insert, replace = mutations(fixtures)
    write_bundle(os.path.join(out_dir, 'tricky.bundle'), tricky_items())
    write_bundle(os.path.join(out_dir, 'truncate.bundle'), trunc)
    write_bundle(os.path.join(out_dir, 'delete.bundle'), delete)
    write_bundle(os.path.join(out_dir, 'insert.bundle'), insert)
    write_bundle(os.path.join(out_dir, 'replace.bundle'), replace)
    write_bundle(os.path.join(out_dir, 'crlf.bundle'), crlf(fixtures))
    write_bundle(os.path.join(out_dir, 'fuzz.bundle'), fuzz())
    write_bundle(os.path.join(out_dir, 'charfuzz.bundle'), charfuzz() + unicode_cases())
    if '--extended' in sys.argv[3:]:
        extended(out_dir, fixtures)


if __name__ == '__main__':
    main()
