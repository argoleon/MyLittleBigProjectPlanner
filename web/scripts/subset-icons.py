"""The self-hosted icon font, cut down to the icons the code uses (#474).

Material Symbols Outlined (the `material-symbols` package, Apache-2.0)
holds every icon, about 3,800, with four variation axes: 4 MB, most of the
first load of the applications (specification §19: under 2 s). This keeps:

- the icons named on standard input, one a line (`scripts/icons.mjs
  --list`), and the letters, digits and underscore their names are typed
  with: an icon is a ligature of its name;
- one variation axis, FILL (active navigation entries fill their icon);
  weight 400, grade 0 and optical size 24 are fixed, the defaults the
  applications draw with.

The ligatures of the other icons go: their names would show as text. It
writes projects/ui/styles/icons/material-symbols-outlined.woff2 and its
record, subset.json (the names and the font's SHA-256), which `just
icons-check` compares with the code.

Usage (from web/, through `just icons`): node scripts/icons.mjs --list |
python3 scripts/subset-icons.py
"""

import hashlib
import io
import json
import string
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

SOURCE = Path("node_modules/material-symbols/material-symbols-outlined.woff2")
OUT_DIR = Path("projects/ui/styles/icons")
FONT = OUT_DIR / "material-symbols-outlined.woff2"
RECORD = OUT_DIR / "subset.json"
TYPED = string.ascii_lowercase + string.digits + "_"
PINNED = {"wght": 400, "GRAD": 0, "opsz": 24}


def ligatures(font: TTFont) -> dict[str, str]:
    """Each icon name of the font, typed as a ligature, and its glyph."""
    cmap = font.getBestCmap()
    letter = {glyph: chr(code) for code, glyph in cmap.items() if chr(code) in TYPED}
    found: dict[str, str] = {}
    for lookup in font["GSUB"].table.LookupList.Lookup:
        for table in lookup.SubTable:
            if table.LookupType == 7:  # Extension
                table = table.ExtSubTable
            if table.LookupType != 4:  # Ligature substitution
                continue
            for first, ligs in table.ligatures.items():
                for lig in ligs:
                    parts = [first, *lig.Component]
                    if all(part in letter for part in parts):
                        found["".join(letter[part] for part in parts)] = lig.LigGlyph
    return found


def main() -> int:
    names = sorted({line.strip() for line in sys.stdin if line.strip()})
    font = TTFont(SOURCE)
    glyphs = ligatures(font)
    missing = [name for name in names if name not in glyphs]
    if missing:
        print(f"not in Material Symbols: {', '.join(missing)}", file=sys.stderr)
        return 1
    font = instancer.instantiateVariableFont(font, PINNED)
    # Saved and read again: the subsetter trips over the instancer's lazily
    # loaded glyph variations.
    buffer = io.BytesIO()
    font.save(buffer)
    buffer.seek(0)
    font = TTFont(buffer, lazy=False)
    options = subset.Options()
    options.flavor = "woff2"
    options.layout_features = ["liga", "rlig", "calt", "ccmp"]
    # Keep only the ligatures of the icons asked for, not every icon whose
    # letters are kept.
    options.layout_closure = False
    options.name_IDs = ["*"]
    options.notdef_outline = True
    subsetter = subset.Subsetter(options)
    subsetter.populate(glyphs=[glyphs[name] for name in names], text=TYPED + " ")
    subsetter.subset(font)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    font.flavor = "woff2"
    font.save(FONT)
    digest = hashlib.sha256(FONT.read_bytes()).hexdigest()
    RECORD.write_text(json.dumps({"names": names, "sha256": digest}, indent=2) + "\n")
    print(f"{FONT}: {len(names)} icons, {FONT.stat().st_size // 1024} KiB (was {SOURCE.stat().st_size // 1024} KiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
