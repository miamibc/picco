"""Makes the fonts built into Picco: Inter for text.

Usage (from the repository root, after `make fonts` downloaded the sources):
    python3 -I crates/picco/assets/fonts/make_fonts.py <download dir> <out dir>

The download dir holds Inter's release unpacked into inter/. The font is cut
down to what Picco uses: the Latin, Cyrillic and Greek letters and common
signs. Needs fontTools (pip install fonttools).
"""

import os
import shutil
import sys

from fontTools import subset

INTER_WEIGHTS = ["Regular", "Medium", "SemiBold"]
# Latin with its extensions, Greek, Cyrillic, punctuation, currency, letter-like
# signs, arrows, maths and the shapes Inter has.
TEXT_RANGES = "U+0000-024F,U+02B0-02FF,U+0300-036F,U+0370-03FF,U+0400-052F,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2150-218F,U+2190-21FF,U+2200-22FF,U+2300-23FF,U+25A0-25FF,U+2600-26FF,U+2700-27BF"


def cut(source, out, unicodes):
    options = subset.Options()
    options.hinting = False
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


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
