#!/usr/bin/env python3
"""Builds the desktop's code fonts from the released font files (README.md in this folder names and pins them).

  python3 -m venv /tmp/fonts && /tmp/fonts/bin/pip install fonttools==4.69.1
  /tmp/fonts/bin/python build.py --jetbrains <JetBrainsMono fonts/ttf> --sarasa <SarasaMonoK-TTF-Unhinted-1.0.44>

`CoyMono-*.ttf`: JetBrains Mono with the Korean (and the other wide characters it lacks) of Sarasa Mono K, each on two of
JetBrains Mono's cells. One family holds both, because GPUI on Windows looks for a fallback family among the installed
fonts alone, and because a fallback cannot be fitted to the cells of the font it stands in for.
`SarasaMonoK-*.ttf`: Sarasa Mono K without Chinese characters, which are three quarters of the file.
"""

import argparse
import hashlib
from pathlib import Path

from fontTools import subset
from fontTools.misc.transform import Transform
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

HERE = Path(__file__).parent
STYLES = ("Regular", "Bold")
SOURCES = {
    "JetBrainsMono-Regular.ttf": "a0bf60ef0f83c5ed4d7a75d45838548b1f6873372dfac88f71804491898d138f",
    "JetBrainsMono-Bold.ttf": "5590990c82e097397517f275f430af4546e1c45cff408bde4255dad142479dcb",
    "SarasaMonoK-Regular.ttf": "e6249d3febb36f926f0f8113a60fc51870d934cad4aed8333967d605e4b61eba",
    "SarasaMonoK-Bold.ttf": "420f7fda0c0cf5f32c1f3bdb72725f488ba941283a0aa6188e70143450e7e5fc",
}
# Korean is drawn this much larger than in Sarasa Mono K: its cell grows from 1000 to 1200 units, and JetBrains Mono's
# letters are taller than Iosevka's.
SCALE = 1.1
CHINESE = ((0x2E80, 0x2FDF), (0x3400, 0x4DBF), (0x4E00, 0x9FFF), (0xF900, 0xFAFF), (0x20000, 0x3FFFF))


def chinese(code):
    return any(low <= code <= high for low, high in CHINESE)


def opened(folder, name):
    path = Path(folder) / name
    found = hashlib.sha256(path.read_bytes()).hexdigest()
    if found != SOURCES[name]:
        raise SystemExit(f"{path}: sha256 {found}, expected {SOURCES[name]}")
    return TTFont(path)


def rename(font, family, style, copyright_line):
    """The names of a font of our own. The style-linked pair Regular and Bold needs no typographic names."""
    name = font["name"]
    postscript = f"{family.replace(' ', '')}-{style}"
    values = {0: copyright_line, 1: family, 2: style, 3: f"Coy;{postscript}", 4: f"{family} {style}", 6: postscript}
    name.names = [record for record in name.names if record.nameID in (5, 13, 14)]
    for number, value in values.items():
        name.setName(value, number, 3, 1, 0x409)


def coy_mono(jetbrains, sarasa, style):
    font, korean = opened(jetbrains, f"JetBrainsMono-{style}.ttf"), opened(sarasa, f"SarasaMonoK-{style}.ttf")
    cell, wide = font["hmtx"]["a"][0], korean["hmtx"][korean.getBestCmap()[ord("가")]][0]
    ours, theirs, glyphs = font.getBestCmap(), korean.getBestCmap(), korean.getGlyphSet()
    taken = {code: glyph for code, glyph in theirs.items() if code not in ours and not chinese(code) and korean["hmtx"][glyph][0] == wide}
    shift = (2 * cell - wide * SCALE) / 2
    order, named = list(font.getGlyphOrder()), {}
    for glyph in dict.fromkeys(taken.values()):
        drawing, pen = DecomposingRecordingPen(glyphs), TTGlyphPen(None)
        glyphs[glyph].draw(drawing)
        drawing.replay(TransformPen(pen, Transform(SCALE, 0, 0, SCALE, shift, 0)))
        name = f"sarasa.{glyph}"
        outline = pen.glyph()
        named[glyph] = name
        order.append(name)
        font["glyf"].glyphs[name] = outline
        outline.recalcBounds(font["glyf"])
        font["hmtx"][name] = (2 * cell, getattr(outline, "xMin", 0) if outline.numberOfContours else 0)
    font.setGlyphOrder(order)
    font["glyf"].glyphOrder = order
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap.update({code: named[glyph] for code, glyph in taken.items() if table.format == 12 or code <= 0xFFFF})
    font["OS/2"].recalcUnicodeRanges(font)
    font["OS/2"].ulCodePageRange1 |= 1 << 19  # Korean Wansung
    rename(font, "Coy Mono", style, f"{font['name'].getDebugName(0)}; {korean['name'].getDebugName(0)}")
    return font, len(taken)


def sarasa_mono(folder, style):
    font = opened(folder, f"SarasaMonoK-{style}.ttf")
    options = subset.Options()
    options.layout_features = ["ccmp", "calt", "kern", "mark", "mkmk", "locl", "vert"]
    options.name_IDs, options.notdef_outline, options.glyph_names = ["*"], True, False
    options.drop_tables += ["DSIG", "vhea", "vmtx"]
    subsetter = subset.Subsetter(options)
    kept = [code for code in font.getBestCmap() if not chinese(code)]
    subsetter.populate(unicodes=kept)
    subsetter.subset(font)
    return font, len(kept)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--jetbrains", required=True)
    parser.add_argument("--sarasa", required=True)
    parser.add_argument("--out", default=HERE)
    folders = parser.parse_args()
    for style in STYLES:
        for file, (font, count) in (
            (f"CoyMono-{style}.ttf", coy_mono(folders.jetbrains, folders.sarasa, style)),
            (f"SarasaMonoK-{style}.ttf", sarasa_mono(folders.sarasa, style)),
        ):
            # Korean stands on two cells, so not every character has one width, which is what this flag promises. DirectWrite
            # takes it at its word.
            font["post"].isFixedPitch = 0
            # The same sources give the same bytes.
            font["head"].modified = font["head"].created
            font.recalcTimestamp = False
            path = Path(folders.out) / file
            font.save(path)
            print(f"{path.name}: {count} characters taken, {path.stat().st_size:,} bytes, sha256 {hashlib.sha256(path.read_bytes()).hexdigest()}")


if __name__ == "__main__":
    main()
