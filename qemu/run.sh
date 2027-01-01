#!/bin/sh
# Démarre le mini-OS dans QEMU avec 1 Go de RAM, comme le Wiko. Ctrl+A puis X pour quitter.
# Les arguments sont ajoutés à la ligne de commande du noyau.
here=$(cd "$(dirname "$0")" && pwd)
exec qemu-system-arm -M virt -cpu cortex-a7 -smp 4 -m 1024 -nographic -no-reboot \
    -kernel "$here/out/zImage" -initrd "$here/out/initramfs.gz" \
    -append "console=ttyAMA0 panic=-1 $*"
