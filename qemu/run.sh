#!/bin/sh
# Démarre le mini-OS dans QEMU avec 1 Go de RAM, comme le Wiko. Ctrl+A puis X pour quitter.
# Les arguments sont ajoutés à la ligne de commande du noyau.
# RUSTINE_QMP=chemin ouvre une prise de contrôle QEMU, utilisée par les tests pour capturer l'écran.
here=$(cd "$(dirname "$0")" && pwd)
# RUSTINE_DISQUE=image ajoute un disque.
qmp=${RUSTINE_QMP:+-qmp unix:$RUSTINE_QMP,server=on,wait=off}
disk=${RUSTINE_DISQUE:+-drive if=none,id=data,format=raw,file=$RUSTINE_DISQUE -device virtio-blk-device,drive=data}
# RUSTINE_PORT=8000 relie ce port de l'ordinateur au port 80 du téléphone, qui a alors une carte réseau.
net=${RUSTINE_PORT:+-netdev user,id=net,hostfwd=tcp:127.0.0.1:$RUSTINE_PORT-10.0.2.15:80 -device virtio-net-device,netdev=net}
# RUSTINE_PUCE=chemin branche une fausse puce mobile (voir puce.py).
chip=${RUSTINE_PUCE:+-device virtio-serial-device -chardev socket,id=puce,path=$RUSTINE_PUCE,server=on,wait=off -device virtserialport,chardev=puce,name=rustine.puce}
# $qmp, $disk, $net et $chip sans guillemets : vides, ils ne doivent donner aucun argument.
# shellcheck disable=SC2086
# Les essais fixent l'heure, dont dépendent les couleurs.
exec qemu-system-arm -M virt -cpu cortex-a7 -smp 4 -m 1024 -nographic -no-reboot -rtc "base=${RUSTINE_HEURE:-utc}" \
    -global virtio-mmio.force-legacy=false -device virtio-gpu-device,xres=720,yres=1560 \
    -device virtio-multitouch-device -device virtio-keyboard-device $qmp $disk $net $chip \
    -kernel "$here/out/zImage" -initrd "$here/out/initramfs.gz" \
    -append "console=ttyAMA0 panic=-1 $*"
