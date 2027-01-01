#!/usr/bin/env python3
"""Tests de fabriquer_recovery.py. Lancer : python3 telephone/test_fabriquer_recovery.py"""
import gzip
import random
import unittest

import fabriquer_recovery as f

PAGE = 2048
PARTITION = 1 << 20
CPIO = gzip.compress(b"070701" + b"0" * 200 + b"0TRAILER!!!\0" + b"\0" * 50)
BIG_CPIO = gzip.compress(b"070701" + random.Random(1).randbytes(9000) + b"0TRAILER!!!\0")


def partition(**changes):
    """Partition recovery factice, signée, comme celle du téléphone."""
    head = dict.fromkeys(f.FIELDS, 0)
    head.update(magic=b"ANDROID!", page_size=PAGE, header_version=2, header_size=f.HEADER.size,
                name=b"", cmdline=b"bootopt=64S3,32S1,32S1", id=b"", extra_cmdline=b"", dtb_addr=0x54000000)
    parts = {"kernel": b"K" * 5000, "ramdisk": gzip.compress(bytes(range(256)) * 40), "second": b"",
             "recovery_dtbo": b"O" * 3000, "dtb": b"D" * 2048} | changes
    image = f.build(head, parts)
    signed = image + b"AVB0" + b"S" * 500
    footer = f.FOOTER.pack(b"AVBf", 1, 0, len(image), len(image), 504)
    return signed.ljust(PARTITION - f.FOOTER.size, b"\0") + footer


class ReplaceRamdisk(unittest.TestCase):
    def test_only_the_ramdisk_changes(self):
        original = partition()
        result = f.replace_ramdisk(original, CPIO)
        before, after = f.parse(original), f.parse(result)
        self.assertEqual(len(result), len(original))
        self.assertEqual(after[1], before[1] | {"ramdisk": CPIO})
        for field in set(f.FIELDS) - {"ramdisk_size", "recovery_dtbo_offset", "id"}:
            self.assertEqual(after[0][field], before[0][field], field)

    def test_signature_stays_in_place(self):
        original = partition()
        start, _ = f.signature(original)
        self.assertEqual(f.replace_ramdisk(original, CPIO)[start:], original[start:])

    def test_signature_moves_after_a_larger_image(self):
        original = partition(ramdisk=b"\x1f\x8b")
        result = f.replace_ramdisk(original, BIG_CPIO)
        old, size = f.signature(original)
        new, _ = f.signature(result)
        self.assertEqual(len(result), PARTITION)
        self.assertGreater(new, old)
        self.assertEqual(new % 4096, 0)
        self.assertEqual(result[new:new + size], original[old:old + size])
        self.assertEqual(f.parse(result)[1]["ramdisk"], BIG_CPIO)
        # Réécrire un petit ramdisk par-dessus reste possible.
        self.assertEqual(f.parse(f.replace_ramdisk(result, CPIO))[1]["ramdisk"], CPIO)

    def test_refuses_what_could_not_boot(self):
        good = partition()
        stray = bytearray(partition(ramdisk=b"\x1f\x8b"))
        stray[PARTITION // 2] = 1
        cases = {
            "pas une image": (b"\0" * PARTITION, CPIO),
            "version 3": (good[:40] + b"\3" + good[41:], CPIO),
            "signature absente": (good[:-64] + b"\0" * 64, CPIO),
            "partition tronquée": (good[:6000], CPIO),
            "ramdisk d'origine lz4": (partition(ramdisk=b"\x02\x21\x4c\x18" + b"x" * 9000), CPIO),
            "noyau sous enveloppe MediaTek": (partition(kernel=f.MTK_MAGIC + b"K" * 99), CPIO),
            "ramdisk tronqué": (good, CPIO[:-9]),
            "pas un cpio": (good, gzip.compress(b"bonjour")),
            "trop grand": (good, gzip.compress(b"070701" + random.Random(1).randbytes(PARTITION) + b"0TRAILER!!!\0")),
            "données après la signature": (stray, BIG_CPIO),
        }
        for name, (image, ramdisk) in cases.items():
            with self.subTest(name), self.assertRaises(f.ImageError):
                f.replace_ramdisk(image, ramdisk)


if __name__ == "__main__":
    unittest.main()
