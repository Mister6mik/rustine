#!/bin/sh
# Assemble l'initramfs : init, interface et applis Rust + BusyBox. À lancer en root (ou via fakeroot) à cause de mknod.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=$here/out
(cd "$here/.." && cargo build --release --target armv7-unknown-linux-musleabihf)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"
mkdir -p "$root"/bin "$root"/sbin "$root"/usr/bin "$root"/usr/sbin "$root"/dev "$root"/root "$root"/etc
bin=$here/../target/armv7-unknown-linux-musleabihf/release
install -m 755 "$bin/init" "$root/init"
install -m 755 "$bin/interface" "$root/sbin/interface"
install -m 755 "$bin/mise-a-jour" "$root/sbin/mise-a-jour"
install -m 755 "$bin/wifi" "$root/bin/wifi"
install -m 755 "$bin/modem" "$root/bin/modem"
install -m 755 "$bin/son" "$root/bin/son"
install -m 644 "$here/../VERSION" "$root/etc/version"
install -m 644 "$here/../NOUVEAUTES" "$root/etc/nouveautes"
gunzip -c "$here/../appli/emojis/emojis.gz" > "$root/etc/emojis"
chmod 644 "$root/etc/emojis"
install -m 755 "$here/adresse.sh" "$root/etc/adresse.sh"
for manifest in "$here"/../applis/*/appli.toml; do
    folder=$(dirname "$manifest")
    id=$(basename "$folder")
    # Celles-là se téléchargent.
    [ ! -e "$folder/magasin.toml" ] || continue
    mkdir -p "$root/applis/$id"
    install -m 644 "$manifest" "$folder/icone.svg" "$root/applis/$id"
    install -m 755 "$bin/$id" "$root/applis/$id/appli"
done
install -m 755 "$out/busybox" "$root/bin/busybox"
# Liens relatifs : ils restent valables une fois dans l'initramfs.
for cmd in $(cat "$here/commands.txt"); do ln -s busybox "$root/bin/$cmd"; done
# SIGQUIT à PID 1 : redémarrage vers fastboot.
printf '#!/bin/sh\nkill -QUIT 1\n' > "$root/bin/fastboot"
chmod 755 "$root/bin/fastboot"
# Nécessaires avant que l'init ne monte /dev : le noyau y ouvre la console, et la
# bibliothèque standard de Rust s'arrête si stdin est fermé et /dev/null absent.
mknod -m 600 "$root/dev/console" c 5 1
mknod -m 666 "$root/dev/null" c 1 3
(cd "$root" && find . | cpio -o -H newc --quiet | gzip -9) > "$out/initramfs.gz"
ls -l "$out/initramfs.gz"
