#!/usr/bin/env python3
"""Extract the answer keys. Usage: extract_ref.py <dalmoori-font dir> <hurss-fonts dir> <out dir>"""
import os, sys

SET = "ㄱㄴㄷㄹㅁㅂㅋㅌ"
VERTICAL = "ㅏㅐㅑㅒㅓㅔㅕㅖㅣ"


def shape(path):
    body = open(path, encoding="utf-8").read().split("---", 2)[2]
    cells = [c for c in body if c in "#.xm"]
    pts = [(i % 8, i // 8) for i, c in enumerate(cells) if c == "#"]
    x0, x1 = min(x for x, _ in pts), max(x for x, _ in pts)
    y0, y1 = min(y for _, y in pts), max(y for _, y in pts)
    return tuple("".join("#" if (x, y) in pts else "." for x in range(x0, x1 + 1))
                 for y in range(y0, y1 + 1))


def context(stem):
    """Where dalmoori uses a piece: coda, onset beside a vertical vowel, or onset above a horizontal one."""
    part = stem.split("-")
    if part[0] == "coda":
        return "coda"
    if part[1] == "8":
        return "below"
    suffix = part[3] if len(part) > 3 else ""
    if suffix and all(v not in VERTICAL and v not in "ㅘㅙㅚㅝㅞㅟㅢ" for v in suffix):
        return "below"
    return "side"


def pieces(base, consonants):
    out = {}
    for c in consonants:
        for f in sorted(os.listdir(os.path.join(base, c))):
            stem = f[:-4]
            key = (c, shape(os.path.join(base, c, f)))
            out.setdefault(key, []).append((context(stem), stem))
    return out


def write(path, items):
    with open(path, "w", encoding="utf-8") as o:
        o.write("# consonant width height rows contexts files\n")
        for (c, rows), uses in sorted(items.items(), key=lambda kv: (kv[0][0], len(kv[0][1]), kv[0][1])):
            ctx = ",".join(sorted({u[0] for u in uses}))
            files = ",".join(u[1].replace(" ", "_") for u in uses)
            o.write(f"{c} {len(rows[0])} {len(rows)} {'/'.join(rows)} {ctx} {files}\n")


def main():
    dalmoori, hurss, out = sys.argv[1:]
    base = os.path.join(dalmoori, "generator/glyph/hangul-phoneme/consonant")
    every = pieces(base, sorted(os.listdir(base)))
    graded = {k: v for k, v in every.items() if k[0] in SET and len(k[1][0]) == 5}
    write(os.path.join(out, "dalmoori-graded.txt"), graded)
    write(os.path.join(out, "dalmoori-other.txt"), {k: v for k, v in every.items() if k not in graded})

    rows, code = [], None
    bitmap = None
    for line in open(os.path.join(hurss, "bdf/DOSIyagiBoldface-16.bdf"), encoding="latin-1"):
        line = line.strip()
        if line.startswith("ENCODING "):
            code = int(line.split()[1])
        elif line.startswith("STARTCHAR U+"):
            name = int(line.split("+")[1], 16)
        elif line.startswith("BBX "):
            bbx = line
        elif line == "BITMAP":
            bitmap = []
        elif line == "ENDCHAR":
            if 0xAC00 <= name <= 0xD7A3:
                assert bbx == "BBX 16 16 0 -2" and len(bitmap) == 16, (hex(name), bbx)
                rows.append(f"{name:04X} {''.join(bitmap)}")
            bitmap = None
        elif bitmap is not None:
            bitmap.append(line)
    assert len(rows) == 11172, len(rows)
    with open(os.path.join(out, "iyagi-bold-16.txt"), "w") as o:
        o.write("\n".join(sorted(rows)) + "\n")
    print(len(graded), "graded shapes,", len({k[1] for k in graded}), "distinct bitmaps")


main()
