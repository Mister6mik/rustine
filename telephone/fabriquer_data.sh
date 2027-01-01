#!/bin/sh
# Fabrique un système de fichiers ext4 vide de 64 Mio, nommé RUSTINE, pour /data.
# C'est la taille de la partition vendor_boot du Wiko. Ne communique pas avec le téléphone.
set -eu
[ $# -eq 1 ] || { echo "Usage : $0 rustine-data.img" >&2; exit 1; }
rm -f "$1"
# Options retirées : le noyau 4.19 du téléphone est plus ancien qu'elles.
mke2fs -q -t ext4 -L RUSTINE -m 0 -O ^orphan_file,^metadata_csum_seed "$1" 64M
