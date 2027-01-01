#!/usr/bin/env python3
"""Cherche le Wi-Fi du téléphone dans une sauvegarde de sa partition `super`.

Usage : python lire_vendor.py super.bin wifi.zip

Ne fait que lire la sauvegarde. Affiche ce qui concerne le Wi-Fi dans la partition logique
`vendor`, et en copie les fichiers utiles dans une archive. Ils appartiennent au fabricant :
ne publie pas cette archive.
"""
import re
import struct
import sys
import zipfile

SECTOR = 512
NAMES = re.compile(r"wlan|wifi|wmt|conninfra|connfem|connsys|consys|cfg80211|mac80211|soc\d_\d|rom.?v\d"
                   r"|modules\.(dep|load|softdep|alias)", re.I)
WORDS = re.compile(rb"wlan|wifi|wmt|insmod|modprobe", re.I)
LIMIT = 20 << 20


class Problem(Exception):
    pass


def logical_partitions(image):
    """Lit la table de `super` : {nom: [(octet de départ, longueur) ou (None, longueur)]}."""
    for place in (4096, 8192):
        image.seek(place)
        magic, _, _, maximum, slots, _ = struct.unpack("<II32sIII", image.read(52))
        if magic == 0x616C4467:
            break
    else:
        raise Problem("ce fichier n'est pas une partition super")
    for slot in range(slots * 2):
        image.seek(4096 * 3 + slot * maximum)
        head = image.read(128)
        magic, _, _, size = struct.unpack_from("<IHHI", head)
        if magic == 0x414C5030:
            break
    else:
        raise Problem("table des partitions illisible")
    (parts_at, parts, parts_size, extents_at, extents, extents_size) = struct.unpack_from("<6I", head, 80)
    image.seek(4096 * 3 + slot * maximum + size)
    tables = image.read(maximum - size)
    spans = []
    for i in range(extents):
        sectors, kind, start, _ = struct.unpack_from("<QIQI", tables, extents_at + i * extents_size)
        spans.append((start * SECTOR if kind == 0 else None, sectors * SECTOR))
    found = {}
    for i in range(parts):
        name, _, first, count, _ = struct.unpack_from("<36s4I", tables, parts_at + i * parts_size)
        found[name.rstrip(b"\0").decode()] = spans[first:first + count]
    return found


class Volume:
    """Une partition logique, en un ou plusieurs morceaux."""

    def __init__(self, image, spans):
        self.image, self.spans = image, spans

    def read(self, at, length):
        out = bytearray()
        for start, size in self.spans:
            if at < size and length:
                part = min(length, size - at)
                if start is None:
                    out += bytes(part)
                else:
                    self.image.seek(start + at)
                    data = self.image.read(part)
                    if len(data) != part:
                        raise Problem("la sauvegarde est incomplète")
                    out += data
                length -= part
                at = 0
            else:
                at -= size
        if length:
            raise Problem("lecture au-delà de la partition")
        return bytes(out)


class Ext4:
    """Le strict nécessaire pour parcourir un système ext4."""

    def __init__(self, volume):
        self.volume = volume
        sb = volume.read(1024, 1024)
        if sb[0x38:0x3A] != b"\x53\xef":
            kind = "erofs" if sb[:4] == b"\xe2\xe1\xf5\xe0" else "inconnu"
            raise Problem(f"système de fichiers {kind}, pas ext4")
        self.block = 1024 << struct.unpack_from("<I", sb, 0x18)[0]
        self.per_group = struct.unpack_from("<I", sb, 0x28)[0]
        self.inode_size = struct.unpack_from("<H", sb, 0x58)[0]
        wide = struct.unpack_from("<I", sb, 0x60)[0] & 0x80
        self.desc = struct.unpack_from("<H", sb, 0xFE)[0] if wide else 32
        self.groups = (1024 // self.block + 1) * self.block

    def inode(self, number):
        group, index = divmod(number - 1, self.per_group)
        desc = self.volume.read(self.groups + group * self.desc, self.desc)
        table = struct.unpack_from("<I", desc, 8)[0]
        if self.desc >= 64:
            table |= struct.unpack_from("<I", desc, 0x28)[0] << 32
        return self.volume.read(table * self.block + index * self.inode_size, self.inode_size)

    @staticmethod
    def size(inode):
        return struct.unpack_from("<I", inode, 4)[0] | struct.unpack_from("<I", inode, 0x6C)[0] << 32

    def extents(self, node):
        magic, entries, _, depth, _ = struct.unpack_from("<HHHHI", node)
        if magic != 0xF30A:
            raise Problem("fichier ext4 d'un format inattendu")
        for i in range(entries):
            at = 12 + i * 12
            if depth:
                low, high = struct.unpack_from("<IH", node, at + 4)
                yield from self.extents(self.volume.read((high << 32 | low) * self.block, self.block))
            else:
                first, count, high, low = struct.unpack_from("<IHHI", node, at)
                # Au-delà de 32768 : blocs réservés, lus comme des zéros.
                start = high << 32 | low if count <= 32768 else None
                yield first, count if count <= 32768 else count - 32768, start

    def content(self, inode):
        size, flags = self.size(inode), struct.unpack_from("<I", inode, 0x20)[0]
        mode = struct.unpack_from("<H", inode)[0] & 0xF000
        if mode == 0xA000 and size < 60 or flags & 0x10000000 and size <= 60:
            return inode[0x28:0x28 + size]
        if not flags & 0x80000:
            raise Problem("fichier ext4 d'un format inattendu")
        out = bytearray(size)
        for first, count, start in self.extents(inode[0x28:0x64]):
            at = first * self.block
            length = min(count * self.block, size - at)
            if start is not None and length > 0:
                out[at:at + length] = self.volume.read(start * self.block, length)
        return bytes(out)

    def walk(self, number=2, path=""):
        """Donne (chemin, inode) pour chaque fichier et chaque lien."""
        data, at = self.content(self.inode(number)), 0
        while at + 8 <= len(data):
            child, step, length, _ = struct.unpack_from("<IHBB", data, at)
            name = data[at + 8:at + 8 + length].decode(errors="replace")
            at += max(step, 8)
            if not child or name in ("", ".", ".."):
                continue
            inode = self.inode(child)
            if struct.unpack_from("<H", inode)[0] & 0xF000 == 0x4000:
                yield from self.walk(child, f"{path}/{name}")
            else:
                yield f"{path}/{name}", inode


def main(source, target):
    with open(source, "rb") as image:
        partitions = logical_partitions(image)
        print("Partitions logiques :")
        for name, spans in partitions.items():
            size = sum(length for _, length in spans)
            print(f"  {name:12} {size >> 20:5} Mio en {len(spans)} morceau(x), départ {spans[0][0] if spans else '-'}")
        # Un téléphone à deux systèmes ajoute _a ou _b aux noms.
        names = [name for name in partitions if re.fullmatch(r"vendor(_[ab])?", name) and partitions[name]]
        if not names:
            raise Problem("pas de partition vendor")
        files = Ext4(Volume(image, partitions[names[0]]))
        print(f"\nFichiers du Wi-Fi dans {names[0]} :")
        with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as archive:
            modules = 0
            for path, inode in files.walk():
                size, mode = files.size(inode), struct.unpack_from("<H", inode)[0] & 0xF000
                modules += path.endswith(".ko")
                named = NAMES.search(path)
                if mode not in (0x8000, 0xA000) or not (named or path.endswith((".rc", "/build.prop"))):
                    continue
                data = files.content(inode) if size <= LIMIT else b""
                if mode == 0xA000:
                    print(f"  {path} -> {data.decode(errors='replace')}")
                    continue
                if not named and not WORDS.search(data):
                    continue
                # Les bibliothèques d'Android ne servent pas à Rustine.
                keep = size <= LIMIT and not path.endswith((".so", ".apk", ".jar"))
                print(f"  {size:9} {path}{'' if keep else '   (pas copié)'}")
                if keep:
                    archive.writestr(path.lstrip("/"), data)
            print(f"\n{modules} modules du noyau en tout.")
    print(f"Archive créée : {target}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    try:
        main(*sys.argv[1:])
    except (Problem, OSError, struct.error) as error:
        sys.exit(f"ÉCHEC : {error}")
