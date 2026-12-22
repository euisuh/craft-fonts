#!/usr/bin/env python3
"""Create a WOFF2 subset covering a UTF-8 corpus within a byte budget."""

import argparse
from io import BytesIO
from pathlib import Path
from tempfile import NamedTemporaryFile

from fontTools import subset
from fontTools.ttLib import TTFont, TTLibError


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("font", type=Path, help="source OpenType font")
    parser.add_argument("corpus", type=Path, help="UTF-8 text")
    parser.add_argument("output", type=Path, help="new .woff2 file")
    parser.add_argument("--max-bytes", required=True, type=int)
    args = parser.parse_args()

    if args.max_bytes <= 0 or args.output.suffix != ".woff2":
        parser.error("provide a positive byte budget and a .woff2 output path")

    try:
        codepoints = set()
        with args.corpus.open(encoding="utf-8") as corpus:
            while chunk := corpus.read(64 * 1024):
                codepoints.update(map(ord, chunk))
        codepoints.difference_update(map(ord, "\r\n\t"))
        if not codepoints:
            parser.error("corpus contains no characters to subset")
        # HarfBuzz shapes Thai SARA AM as NIKHAHIT followed by SARA AA.
        if 0x0E33 in codepoints:
            codepoints.update((0x0E4D, 0x0E32))
        output = BytesIO()

        with TTFont(args.font, recalcTimestamp=False) as font:
            missing = codepoints - (font.getBestCmap() or {}).keys()
            if missing:
                sample = ", ".join(f"U+{code:04X}" for code in sorted(missing)[:12])
                parser.error(f"font lacks {len(missing)} required codepoints ({sample})")
            options = subset.Options(layout_features=["*"], name_IDs=["*"])
            subsetter = subset.Subsetter(options)
            subsetter.populate(unicodes=codepoints)
            subsetter.subset(font)
            if codepoints - (font.getBestCmap() or {}).keys():
                parser.error("subset lost required codepoint coverage")
            font.flavor = "woff2"
            font.save(output)

        size = output.tell()
        if size > args.max_bytes:
            parser.error(f"subset is {size} bytes, exceeding the {args.max_bytes}-byte budget")
        with NamedTemporaryFile(dir=args.output.parent, delete_on_close=False) as file:
            file.write(output.getbuffer())
            file.close()
            args.output.hardlink_to(file.name)
    except (OSError, ValueError, ImportError, TTLibError) as error:
        parser.error(str(error))
    print(f"{args.output}: {len(codepoints)} codepoints, {size}/{args.max_bytes} bytes")


if __name__ == "__main__":
    main()
