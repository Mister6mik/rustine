#!/usr/bin/env python3
"""Fabrique emojis.gz, les petits dessins de Rustine, à partir de Noto Color Emoji.

Il faut la police (paquet Ubuntu fonts-noto-color-emoji), et `pip install pillow emoji`.

Le fichier décompressé commence par le nombre de dessins sur quatre octets. Suivent leurs
noms, triés : 32 octets chacun, le texte UTF-8 complété par des zéros, sans les teintes de peau ni les
sélecteurs de variante. Puis, pour chaque nom, 32 couleurs RVBA et 48 lignes de 48 numéros de
couleur. Les nombres sont petit-boutistes.
"""
import gzip
import pathlib

import emoji
from PIL import Image, ImageDraw, ImageFont

SIDE, COLORS, NAME = 48, 32, 32
FONT = "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"
HIDDEN = {0xFE0E, 0xFE0F, *range(0x1F3FB, 0x1F400)}


def drawing(font, text):
    """Un dessin de la police, ou rien si elle ne le connaît pas d'un seul tenant."""
    width = font.getlength(text)
    if not 100 < width < 160:
        return None
    image = Image.new("RGBA", (136, 128))
    ImageDraw.Draw(image).text((0, 0), text, font=font, embedded_color=True)
    box = image.getbbox()
    if not box:
        return None
    image = image.crop(box)
    # Chaque dessin garde ses proportions, au milieu d'un carré.
    side = max(128, *image.size)
    square = Image.new("RGBA", (side, side))
    square.paste(image, ((side - image.width) // 2, (side - image.height) // 2))
    return square.resize((SIDE, SIDE), Image.Resampling.LANCZOS)


def main():
    font = ImageFont.truetype(FONT, 109, layout_engine=ImageFont.Layout.RAQM)
    found = {}
    for text, about in emoji.EMOJI_DATA.items():
        if about["status"] != emoji.STATUS["fully_qualified"] or any(0x1F3FB <= ord(c) < 0x1F400 for c in text):
            continue
        name = "".join(c for c in text if ord(c) not in HIDDEN).encode()
        image = drawing(font, text)
        if image and len(name) <= NAME:
            found[name.ljust(NAME, b"\0")] = image
    names = sorted(found)
    data = bytearray(len(names).to_bytes(4, "little") + b"".join(names))
    for name in names:
        small = found[name].quantize(COLORS, Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE)
        data += bytes(small.getpalette("RGBA")).ljust(4 * COLORS, b"\0")[:4 * COLORS] + small.tobytes()
    path = pathlib.Path(__file__).with_name("emojis.gz")
    path.write_bytes(gzip.compress(bytes(data), 9, mtime=0))
    print(len(names), "dessins,", len(data), "octets,", path.stat().st_size, "une fois compressés")


main()
