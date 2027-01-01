#!/bin/sh
# Fabrique un système de fichiers ext4 vide de 64 Mio, nommé RUSTINE, pour /data.
# C'est la taille de la partition vendor_boot du Wiko. Dans une partition plus grande, jusqu'à
# 32 Gio, Rustine l'agrandit au premier démarrage : d'où les blocs de 4 Kio et la place réservée. Ne communique pas avec le téléphone.
set -eu
[ $# -eq 1 ] || { echo "Usage : $0 rustine-data.img" >&2; exit 1; }
rm -f "$1"
# Options retirées : le noyau 4.19 du téléphone est plus ancien qu'elles.
mke2fs -q -t ext4 -L RUSTINE -m 0 -b 4096 -i 16384 -E resize=8388608 -O ^orphan_file,^metadata_csum_seed "$1" 64M
