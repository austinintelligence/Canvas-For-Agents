#!/usr/bin/env python3
"""String-aware Rust minifier: drops comments and collapses whitespace outside literals.
Usage: scripts/minify.py FILE... (rewrites in place). Keeps `#!`/`#[` attributes and line breaks
before `#` so attributes stay valid; the compiler and tests verify the result."""
import re, sys

def tokens(s):
    i, n = 0, len(s)
    while i < n:
        c = s[i]
        if s.startswith('//', i):
            j = s.find('\n', i); j = n if j < 0 else j
            yield ('c', s[i:j]); i = j; continue
        if s.startswith('/*', i):
            j = s.find('*/', i) + 2; yield ('c', s[i:j]); i = j; continue
        m = re.match(r'b?r(#*)"', s[i:])
        if m:
            end = '"' + m.group(1); j = s.find(end, i + len(m.group(0))) + len(end)
            yield ('l', s[i:j]); i = j; continue
        if c == '"' or s.startswith('b"', i):
            j = i + (2 if c == 'b' else 1)
            while s[j] != '"':
                j += 2 if s[j] == '\\' else 1
            yield ('l', s[i:j + 1]); i = j + 1; continue
        if c == "'":
            m = re.match(r"'(\\(x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'])'", s[i:])
            if m: yield ('l', m.group(0)); i += len(m.group(0)); continue
            m = re.match(r"'[A-Za-z_]\w*", s[i:]); yield ('t', m.group(0)); i += len(m.group(0)); continue
        if c.isspace():
            j = i
            while j < n and s[j].isspace(): j += 1
            yield ('w', s[i:j]); i = j; continue
        m = re.match(r'[A-Za-z0-9_]+', s[i:])
        if m: yield ('t', m.group(0)); i += len(m.group(0)); continue
        yield ('t', c); i += 1

def minify(s):
    out = []; pending = False
    for kind, text in tokens(s):
        if kind == 'c': pending = pending or '\n' in text; continue
        if kind == 'w': pending = True; continue
        if pending and out:
            prev = out[-1][-1]; nxt = text[0]
            if (prev.isalnum() or prev in '_"\'') and (nxt.isalnum() or nxt == '_'): out.append(' ')
            elif nxt == '#' or prev == '\'': out.append('\n' if nxt == '#' else ' ')
            elif prev in '!=' and nxt == '=': out.append(' ')
        pending = False; out.append(text)
    return ''.join(out).strip() + '\n'

for path in sys.argv[1:]:
    src = open(path).read(); open(path, 'w').write(minify(src))
