#!/bin/sh
# Compile le noyau de test ARMv7 pour QEMU. Ne convient pas au téléphone.
# Paquets Ubuntu/WSL : gcc-arm-linux-gnueabihf linux-source bc bison flex libssl-dev make bzip2
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=$here/out
mkdir -p "$out"
src=$(ls -d "$out"/linux-source-*/ 2>/dev/null | head -1)
if [ -z "$src" ]; then
    tar xf "$(ls /usr/src/linux-source-*.tar.bz2 | tail -1)" -C "$out"
    src=$(ls -d "$out"/linux-source-*/ | head -1)
fi
cd "$src"
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
make -s KCONFIG_ALLCONFIG="$here/kernel.config" allnoconfig
make -j"$(nproc)" zImage
cp arch/arm/boot/zImage "$out/zImage"
