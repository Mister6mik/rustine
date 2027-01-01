#!/bin/sh
# Compile BusyBox en ARM 32 bits statique (shell et commandes de base).
# Demande gcc-arm-linux-gnueabihf et les sources apt (deb-src) activées.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=$here/out
mkdir -p "$out"
cd "$out"
[ -d "$(ls -d busybox-*/ 2>/dev/null | head -1)" ] || apt-get source busybox
cd "$(ls -d busybox-*/ | head -1)"
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
make defconfig >/dev/null
# "tc" ne compile plus avec les en-têtes récents du noyau.
sed -i 's/.*CONFIG_STATIC[ =].*/CONFIG_STATIC=y/; s/^CONFIG_TC=y/# CONFIG_TC is not set/' .config
yes '' 2>/dev/null | make oldconfig >/dev/null
make -j"$(nproc)" busybox
cp busybox "$out/busybox"
