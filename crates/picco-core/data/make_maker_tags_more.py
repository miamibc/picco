#!/usr/bin/env python3
"""Writes crates/picco-core/src/maker_tags_more.rs, the names and value
meanings of the makers' notes ExifRead's tables lack, from
metadata-extractor's `*MakernoteDirectory` and `*MakernoteDescriptor`.

    python3 -I make_maker_tags_more.py METADATA-EXTRACTOR-SOURCE OUT.rs

METADATA-EXTRACTOR-SOURCE is an unpacked source tree (`make maker-tags`
fetches it). The Java is read with regular expressions, never run: tag
numbers, their names, and the values a description method lists in
`getIndexedDescription(…)` or a `switch`. Anything worked out in code is left
to maker_notes.rs. metadata-extractor is Apache-2.0, (c) Drew Noakes and
contributors.
"""

import re
import sys
from pathlib import Path

# The class, the maker's name as Picco writes it, the constant's name.
TABLES = [
    ("SonyType1", "SONY", "SONY"),
    ("Panasonic", "PANASONIC", "PANASONIC"),
    ("Pentax", "PENTAX OPTIO", "PENTAX_OPTIO"),
    ("Leica", "LEICA", "LEICA"),
    ("LeicaType5", "LEICA 5", "LEICA_5"),
    ("SamsungType2", "SAMSUNG", "SAMSUNG"),
]

# Meanings that disagree with what cameras write (checked against ExifTool).
FIXES = {
    ("Panasonic", 0x001A): [(2, "On, Optical"), (3, "Off"), (4, "On, Mode 2"), (5, "On, Optical Panning"),
                            (6, "On, Body-only"), (7, "On, Body-only Panning"), (9, "Dual IS"), (10, "Dual IS Panning"),
                            (11, "Dual2 IS"), (12, "Dual2 IS Panning")],
    ("Panasonic", 0x001C): [(1, "On"), (2, "Off"), (257, "Tele-Macro"), (513, "Macro Zoom")],
    ("Panasonic", 0x0020): [(1, "Yes"), (2, "No"), (3, "Stereo")],
    ("Panasonic", 0x0007): [(1, "Auto"), (2, "Manual"), (4, "Auto, Focus Button"), (5, "Auto, Continuous"),
                            (6, "AF-S"), (7, "AF-C"), (8, "AF-F")],
    ("Panasonic", 0x0070): [(0, "Off"), (1, "Low"), (2, "Standard"), (3, "High"), (4, "Extended")],
    # Differs by model.
    ("Panasonic", 0x002C): [],
}

STRING = r'"((?:[^"\\]|\\.)*)"'


def number(text):
    return int(text.replace("_", ""), 0)


def without_comments(java):
    """The source without comments; strings, which may hold `//`, stay."""
    pattern = re.compile(r'"(?:[^"\\]|\\.)*"|//[^\n]*|/\*.*?\*/', re.S)
    return pattern.sub(lambda m: m[0] if m[0].startswith('"') else " ", java)


def rust(text):
    return '"' + text.replace("\\'", "'") + '"'


def methods(java):
    """Bodies of the description methods, by name."""
    parts = re.split(r"(?:public|private|protected)\s+(?:static\s+)?String\s+(\w+)\s*\(([^)]*)\)", java)
    return {parts[i]: parts[i + 2] for i in range(1, len(parts) - 2, 3) if not parts[i + 1].strip()}


def meanings(body, tags, lists):
    """The values a method spells out, as [(value, text)]."""
    indexed = re.search(r"getIndexedDescription\(\s*(\w+)\s*,(.*?)\)\s*;", body, re.S)
    if indexed:
        # A list of its own, named, stands for its items.
        spelt = re.sub(r"\b_\w+\b", lambda m: lists.get(m[0], m[0]), indexed[2])
        items = re.findall(rf"{STRING}|\b(null)\b|(-?\b\d+\b)", re.sub(r"\s+", " ", spelt))
        base, out = 0, []
        if items and items[0][2]:
            base, items = int(items[0][2]), items[1:]
        for i, (text, _, _) in enumerate(items):
            if text:
                out.append((base + i, text))
        return out
    # Only a plain switch over the entry's one number: no arithmetic.
    head = re.match(r".*?switch\s*\((\w+)\)", body, re.S)
    if not head or not re.search(rf"\b{head[1]}\s*=\s*_directory\.getInteger(?:Object)?\(\w+\)", body[: head.end()]):
        return []
    out, waiting = [], []
    for case, text in re.findall(rf"case\s+(-?\w+)\s*:|return\s+{STRING}\s*;", body[head.end() :]):
        if case:
            waiting.append(tags[case] if case in tags else number(case))
        else:
            out += [(value, text) for value in waiting]
            waiting = []
    return out


def table(source, cls):
    directory = without_comments((source / f"{cls}MakernoteDirectory.java").read_text())
    descriptor = without_comments((source / f"{cls}MakernoteDescriptor.java").read_text())
    tags = {
        name: number(value)
        for name, value in re.findall(r"int\s+(\w+)\s*=\s*(0[xX][0-9a-fA-F]+|\d+)\s*;", directory)
    }
    names = {tags[t]: n for t, n in re.findall(rf"_tagNameMap\.put\(\s*(\w+)\s*,\s*{STRING}\s*\)", directory)}
    lists = dict(re.findall(r"String\[\]\s+(\w+)\s*=\s*new String\[\]\s*\{(.*?)\}\s*;", descriptor, re.S))
    found, bodies = {}, methods(descriptor)
    for tag, method in re.findall(r"case\s+(\w+)\s*:\s*return\s+(\w+)\(\)\s*;", descriptor):
        if tag in tags and method in bodies:
            found[tags[tag]] = meanings(bodies[method], tags, lists)
    found |= {tag: values for (of, tag), values in FIXES.items() if of == cls}
    return [(tag, names[tag], sorted(dict(found.get(tag, [])).items())) for tag in sorted(names) if tag <= 0xFFFF]


def main():
    source, out = Path(sys.argv[1]), Path(sys.argv[2])
    source = next(source.rglob("exif/makernotes"))
    lines = [
        "//! The camera makers' notes ExifRead does not cover: names and value",
        "//! meanings, from metadata-extractor's tables (Apache-2.0, (c) Drew Noakes",
        "//! and contributors; the license is in",
        "//! `crates/picco-core/data/LICENSE-metadata-extractor`).",
        "//! Made by `crates/picco-core/data/make_maker_tags_more.py`",
        "//! (`make maker-tags`); do not edit.",
        "",
        "use crate::maker_tags::Tag;",
        "",
    ]
    total = 0
    for cls, _, const in TABLES:
        entries = table(source, cls)
        total += len(entries)
        lines.append(f"const {const}: &[Tag] = &[")
        for tag, title, values in entries:
            pairs = ", ".join(f"({v}, {rust(t)})" for v, t in values)
            lines.append(f"    Tag {{ tag: 0x{tag:04x}, name: {rust(title.strip())}, values: &[{pairs}] }},")
        lines += ["];", ""]
    lines += [
        "/// The table of `kind`'s main directory: a maker, or one of its layouts.",
        "pub(crate) fn table(kind: &str) -> Option<&'static [Tag]> {",
        "    Some(match kind {",
    ]
    lines += [f'        "{kind}" => {const},' for _, kind, const in TABLES]
    lines += ["        _ => return None,", "    })", "}"]
    out.write_text("\n".join(lines) + "\n")
    print(f"{out}: {len(TABLES)} tables, {total} entries")


if __name__ == "__main__":
    main()
