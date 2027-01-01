#!/usr/bin/env python3
"""Fabrique une image `recovery` ou `boot` contenant Rustine à partir de celle du téléphone.

    python fabriquer_recovery.py recovery.bin initramfs.gz recovery-rustine.bin

Le noyau, les device trees et la ligne de commande d'origine sont conservés : seul le ramdisk
change. Ce script ne touche pas au téléphone et ne modifie pas l'image d'origine.

La fin de la partition contient la signature Android Verified Boot (AVB). Elle est gardée, et
déplacée seulement si la nouvelle image a besoin de sa place : une fois le bootloader déverrouillé, AVB tolère une signature qui ne correspond plus,
mais pas une signature absente.
"""
import gzip
import hashlib
import struct
import sys
import zlib
from pathlib import Path

# En-tête « boot image » version 2, petit-boutiste. Voir
# https://source.android.com/docs/core/architecture/bootloader/boot-image-header
HEADER = struct.Struct("<8s10I16s512s32s1024sIQIIQ")
FIELDS = ("magic kernel_size kernel_addr ramdisk_size ramdisk_addr second_size second_addr tags_addr "
          "page_size header_version os_version name cmdline id extra_cmdline "
          "recovery_dtbo_size recovery_dtbo_offset header_size dtb_size dtb_addr").split()
# Ordre des sections dans l'image, chacune complétée jusqu'à la page suivante.
SECTIONS = ("kernel", "ramdisk", "second", "recovery_dtbo", "dtb")
# Pied de page AVB, gros-boutiste : magie, version, taille d'origine, position et taille du bloc signé.
FOOTER = struct.Struct(">4sIIQQQ28x")
# Alignement du bloc signé dans la partition.
AVB_BLOCK = 4096
# Enveloppe que les anciens chargeurs MediaTek attendent autour du noyau et du ramdisk.
MTK_MAGIC = b"\x88\x16\x88\x58"


class ImageError(Exception):
    """L'image n'a pas la forme attendue : mieux vaut ne rien produire."""


def padding(size, page):
    """Octets nuls nécessaires pour atteindre la page suivante."""
    return b"\0" * (-size % page)


def parse(image):
    """Découpe une image v2. Renvoie (champs de l'en-tête, {section: contenu})."""
    if len(image) < HEADER.size or image[:8] != b"ANDROID!":
        raise ImageError("ce n'est pas une image de démarrage Android")
    head = dict(zip(FIELDS, HEADER.unpack_from(image)))
    page = head["page_size"]
    if head["header_version"] != 2 or head["header_size"] != HEADER.size:
        raise ImageError(f"en-tête version {head['header_version']}, seule la version 2 est gérée")
    if page not in (2048, 4096, 8192, 16384):
        raise ImageError(f"taille de page incohérente : {page}")
    parts, offset = {}, page
    for name in SECTIONS:
        size = head[name + "_size"]
        if offset + size > len(image):
            raise ImageError(f"la section {name} dépasse la fin de l'image")
        if name == "recovery_dtbo" and size and head["recovery_dtbo_offset"] != offset:
            raise ImageError("recovery_dtbo n'est pas à la position annoncée")
        parts[name] = image[offset:offset + size]
        offset += size + len(padding(size, page))
    return head, parts


def build(head, parts):
    """Assemble une image v2 à partir de l'en-tête et des sections."""
    head, page = dict(head), head["page_size"]
    body, digest = b"", hashlib.sha1()
    for name in SECTIONS:
        data = parts[name]
        if name == "recovery_dtbo":
            head["recovery_dtbo_offset"] = page + len(body) if data else 0
        head[name + "_size"] = len(data)
        digest.update(data + struct.pack("<I", len(data)))
        body += data + padding(len(data), page)
    head["id"] = digest.digest().ljust(32, b"\0")
    header = HEADER.pack(*(head[name] for name in FIELDS))
    return header + padding(len(header), page) + body


def signature(image):
    """Position et taille du bloc signé AVB, annoncées par le pied de page en fin de partition."""
    magic, _, _, _, offset, size = FOOTER.unpack_from(image, len(image) - FOOTER.size)
    if magic != b"AVBf":
        raise ImageError("pas de pied de page AVB : ce fichier n'est pas la partition complète")
    if offset + size > len(image) - FOOTER.size or image[offset:offset + 4] != b"AVB0":
        raise ImageError("la signature AVB est abîmée")
    return offset, size


def fit_signature(image, original):
    """Complète `image` jusqu'à la taille de la partition, signature comprise."""
    offset, size = signature(original)
    if len(image) <= offset:
        return image.ljust(offset, b"\0") + original[offset:]
    # Trop grande : le bloc signé passe après l'image, et le pied de page suit.
    if any(original[offset + size:-FOOTER.size]):
        raise ImageError("des données inconnues suivent la signature AVB")
    moved = len(image) + len(padding(len(image), AVB_BLOCK))
    # Le dernier bloc est réservé au pied de page, comme le fait avbtool.
    if moved + size > len(original) - AVB_BLOCK:
        raise ImageError(f"image trop grande : {len(image)} octets pour une partition de {len(original)}")
    magic, major, minor, *_ = FOOTER.unpack_from(original, len(original) - FOOTER.size)
    footer = FOOTER.pack(magic, major, minor, len(image), moved, size)
    signed = image.ljust(moved, b"\0") + original[offset:offset + size]
    return signed.ljust(len(original) - FOOTER.size, b"\0") + footer


def check_ramdisk(ramdisk):
    """Refuse un ramdisk qui ne démarrerait pas à coup sûr."""
    try:
        content = gzip.decompress(ramdisk)
    except (OSError, EOFError, zlib.error) as error:
        raise ImageError("le nouveau ramdisk n'est pas un fichier gzip valide") from error
    if content[:6] != b"070701" or b"TRAILER!!!\0" not in content[-1024:]:
        raise ImageError("le nouveau ramdisk n'est pas une archive cpio complète")


def replace_ramdisk(original, ramdisk):
    """Renvoie une partition de même taille que `original`, avec le nouveau ramdisk."""
    check_ramdisk(ramdisk)
    head, parts = parse(original)
    if not parts["ramdisk"].startswith(b"\x1f\x8b"):
        raise ImageError(f"ramdisk d'origine non gzip (début : {parts['ramdisk'][:4].hex()})")
    if parts["kernel"].startswith(MTK_MAGIC):
        raise ImageError("le noyau a une enveloppe MediaTek, ce format n'est pas géré")
    result = fit_signature(build(head, {**parts, "ramdisk": ramdisk}), original)

    # Relecture : tout doit être identique à l'original, sauf le ramdisk.
    _, again = parse(result)
    if len(result) != len(original) or again != {**parts, "ramdisk": ramdisk}:
        raise ImageError("la relecture de l'image ne correspond pas")
    (old, size), (new, new_size) = signature(original), signature(result)
    if original[old:old + size] != result[new:new + new_size]:
        raise ImageError("la signature AVB a été modifiée")
    return result


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    source, ramdisk, target = map(Path, sys.argv[1:])
    if target.exists():
        sys.exit(f"{target} existe déjà, choisis un autre nom.")
    original = source.read_bytes()
    try:
        result = replace_ramdisk(original, ramdisk.read_bytes())
    except ImageError as error:
        sys.exit(f"ÉCHEC : {error}. Aucune image créée.")
    target.write_bytes(result)
    head, parts = parse(result)
    for name in SECTIONS:
        print(f"{name:14} {len(parts[name]):>9} octets")
    print("cmdline       ", head["cmdline"].rstrip(b"\0").decode("ascii", "replace"))
    print("SHA-256       ", hashlib.sha256(result).hexdigest())
    print(f"Image créée : {target} ({len(result)} octets, comme l'original)")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
