"""Makes the fonts built into Picco: Inter for text and the Lucide icons.

Usage (from the repository root, after `make fonts` downloaded the sources):
    python3 -I crates/picco/assets/fonts/make_fonts.py <download dir> <out dir>

The download dir holds Inter's release unpacked into inter/ and the
lucide-static package unpacked into lucide/. Both fonts are cut down to what
Picco uses: Inter to the Latin, Cyrillic and Greek letters and common signs,
Lucide to the icons named in crates/picco/src/icons.rs, whose code points are
put right from Lucide's own list. Needs fontTools (pip install fonttools).
"""

import json
import os
import re
import shutil
import sys

from fontTools import subset

ICONS_RS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "src", "icons.rs")
INTER_WEIGHTS = ["Regular", "Medium", "SemiBold"]
# Latin with its extensions, Greek, Cyrillic, punctuation, currency, letter-like
# signs, arrows, maths and the shapes Inter has.
TEXT_RANGES = "U+0000-024F,U+02B0-02FF,U+0300-036F,U+0370-03FF,U+0400-052F,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2150-218F,U+2190-21FF,U+2200-22FF,U+2300-23FF,U+25A0-25FF,U+2600-26FF,U+2700-27BF"
ICON_LINE = re.compile(r"^(pub const \w+: char = '\\u\{)([0-9A-Fa-f]+)(\}'; // )([a-z0-9-]+)\s*$")


def cut(source, out, unicodes, layout=True):
    options = subset.Options()
    options.hinting = False
    if not layout:
        # Lucide's ligatures (icon names typed as text) are not needed, and
        # its table of them trips fontTools up.
        options.drop_tables += ["GSUB", "GPOS"]
    options.desubroutinize = True
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    font = subset.load_font(source, options)
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=unicodes)
    subsetter.subset(font)
    subset.save_font(font, out, options)
    print(f"{out}: {os.path.getsize(out) // 1024} KB")


def main(download, out):
    os.makedirs(out, exist_ok=True)
    text = subset.parse_unicodes(TEXT_RANGES)
    for weight in INTER_WEIGHTS:
        cut(os.path.join(download, "inter", "extras", "ttf", f"Inter-{weight}.ttf"), os.path.join(out, f"Inter-{weight}.ttf"), text)
    shutil.copy(os.path.join(download, "inter", "LICENSE.txt"), os.path.join(out, "Inter-LICENSE.txt"))

    with open(os.path.join(download, "lucide", "package", "font", "codepoints.json"), encoding="utf-8") as f:
        codepoints = json.load(f)
    with open(ICONS_RS, encoding="utf-8") as f:
        lines = f.read().split("\n")
    used = []
    for i, line in enumerate(lines):
        m = ICON_LINE.match(line)
        if not m:
            continue
        name = m.group(4)
        if name not in codepoints:
            sys.exit(f"icons.rs: Lucide has no icon {name!r}")
        code = codepoints[name]
        used.append(code)
        lines[i] = f"{m.group(1)}{code:X}{m.group(3)}{name}"
    with open(ICONS_RS, "w", encoding="utf-8") as f:
        f.write("\n".join(lines))
    cut(os.path.join(download, "lucide", "package", "font", "lucide.ttf"), os.path.join(out, "lucide.ttf"), used, layout=False)
    shutil.copy(os.path.join(download, "lucide", "package", "LICENSE"), os.path.join(out, "Lucide-LICENSE.txt"))
    print(f"{len(used)} icons")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
