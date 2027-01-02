#!/bin/sh
# Fabrique le paquet .rustine d'une appli : applis/fabriquer.sh <dossier> [sortie.rustine]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
id=$(basename "${1:?usage : applis/fabriquer.sh <dossier> [sortie.rustine]}")
target=armv7-unknown-linux-musleabihf
out=${2:-$here/../qemu/out/applis/$id.rustine}
(cd "$here/.." && cargo build --quiet --release --target "$target" -p "$id" ${RUSTINE_FONCTIONS:+--features "$RUSTINE_FONCTIONS"})
box=$(mktemp -d)
trap 'rm -rf "$box"' EXIT
install -m 644 "$here/$id/appli.toml" "$here/$id/icone.svg" "$box"
install -m 755 "$here/../target/$target/release/$id" "$box/appli"
mkdir -p "$(dirname "$out")"
tar --format=ustar --owner=0 --group=0 --mtime=@0 -C "$box" -cf "$out" appli.toml icone.svg appli
ls -l "$out"
