#!/bin/sh
# Prépare `hostapd` pour ARM, avec ses bibliothèques, depuis Ubuntu : la borne Wi-Fi des tests.
# Il ne sert qu'à qemu/test.py et n'entre jamais dans l'image du téléphone.
set -eu
site=http://ports.ubuntu.com/ubuntu-ports
out=$(cd "$(dirname "$0")" && pwd)/out/hostapd
rm -rf "$out"
mkdir -p "$out"
index=$(mktemp)
trap 'rm -f "$index" "$index.deb"' EXIT
for part in main universe; do
    curl -fsS "$site/dists/noble/$part/binary-armhf/Packages.gz" | gunzip >> "$index"
done
for package in hostapd libc6 libnl-3-200 libnl-genl-3-200 libnl-route-3-200 libssl3t64; do
    # Nom du fichier, puis son empreinte.
    found=$(awk -v name="$package" '/^Package: /{p=$2} p==name && /^Filename: /{f=$2} p==name && /^SHA256: /{print f, $2; exit}' "$index")
    curl -fsS "$site/${found% *}" -o "$index.deb"
    echo "${found#* }  $index.deb" | sha256sum -c --quiet
    dpkg-deb -x "$index.deb" "$out"
done
rm -rf "$out/usr/share" "$out/etc"
du -sh "$out"
