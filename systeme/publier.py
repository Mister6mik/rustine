#!/usr/bin/env python3
"""Publie la version de Rustine qui vient d'être fabriquée : systeme/publier.py [IMAGE [DOSSIER]]

Avant : changer VERSION et NOUVEAUTES, puis lancer qemu/build-initramfs.sh. Les téléphones
lisent ce dossier sur la branche main : une version n'est en ligne qu'une fois fusionnée.
"""

import gzip
import hashlib
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
IMAGE = HERE.parent / "qemu" / "out" / "initramfs.gz"


def inside(archive, name):
    """Un petit fichier de l'archive cpio, en texte."""
    found = re.search(rb"070701([0-9A-Fa-f]{104})(\./)?" + name.encode() + rb"\0", archive)
    size = int(found[1][48:56], 16)
    # Le contenu commence à un multiple de quatre octets.
    start = found.start() + (found.end() - found.start() + 3) // 4 * 4
    return archive[start:start + size].decode()


def announce(image):
    """L'annonce d'une image, avec le numéro et les nouveautés qu'elle contient."""
    archive = gzip.decompress(image)
    number = int(inside(archive, "etc/version"))
    news = [line.strip() for line in inside(archive, "etc/nouveautes").splitlines() if line.strip()]
    if not 1 <= len(news) <= 5 or any(len(line) > 90 for line in news):
        sys.exit("NOUVEAUTES : une à cinq lignes, de 90 lettres au plus")
    lines = [f"version {number}", f"taille {len(image)}", f"sha256 {hashlib.sha256(image).hexdigest()}"]
    return number, "\n".join(lines + [f"nouveau {line}" for line in news]) + "\n"


def publish(image, folder):
    number, text = announce(image)
    for old in folder.glob("rustine-[0-9]*.gz"):
        old.unlink()
    (folder / f"rustine-{number}.gz").write_bytes(image)
    (folder / "derniere.txt").write_text(text)
    return text


if __name__ == "__main__":
    image = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else IMAGE
    folder = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE
    print(publish(image.read_bytes(), folder), end="")
