# Rustine

Rustine est un mini-OS pour un Wiko Y62 : noyau Linux + userspace dont le premier programme (`/init`, PID 1) est écrit en Rust.

**État : démarre sur un vrai Wiko Y62, avec son noyau d'origine (4.19), et donne un shell par USB. Le reste est testé dans QEMU (ARM 32 bits).**

## Compiler

Sous Ubuntu ou WSL, avec [rustup](https://rustup.rs) installé. Les binaires ne sont pas dans le dépôt : il faut les compiler une première fois.

```sh
sudo apt install e2fsprogs qemu-system-arm cpio gcc-arm-linux-gnueabihf linux-source bc bison flex libssl-dev make bzip2 dpkg-dev
qemu/build-kernel.sh          # environ 2 min sur 4 cœurs
qemu/build-busybox.sh         # demande les sources apt (deb-src)
sudo -E qemu/build-initramfs.sh  # root à cause de mknod ; compile aussi l'init
```

Le résultat va dans `qemu/out/`.

## Essayer

```sh
qemu/run.sh          # démarre l'OS, shell dans le terminal ; "poweroff" ou Ctrl+A puis X pour quitter
python3 qemu/test.py # vérifie automatiquement le comportement
```

`qemu/test.py devtmpfs` et `qemu/test.py nodevtmpfs` lancent chacun une moitié des vérifications, et peuvent tourner en même temps.

## Fabriquer l'image pour le téléphone

```sh
python3 telephone/fabriquer_recovery.py recovery.bin qemu/out/initramfs.gz recovery-rustine.bin
```

Il faut Python 3.9 ou plus. `recovery.bin` est la partition `recovery` lue sur **ton** téléphone. Le script garde son noyau, ses device trees et sa signature, et ne remplace que le ramdisk par Rustine. Il ne communique pas avec le téléphone. L'image produite ne démarre que si le bootloader est déverrouillé. Ne publie ni tes sauvegardes, ni l'image produite, qui contient le noyau du fabricant.

`telephone/fabriquer_data.sh rustine-data.img` fabrique le système de fichiers de `/data`, vide, à écrire dans une partition dont tu n'as pas besoin. Cela efface tout ce qu'elle contient. Sur le Wiko, `vendor_boot` est vide d'origine et fait la bonne taille.

## Ce que fait l'init

| Fichier | Rôle |
|---|---|
| `main.rs` | boucle de PID 1 : signaux, orphelins, relance du shell |
| `alive.rs` | signe de vie au démarrage : vibration et clignotement de l'écran |
| `screen.rs` | dessine sur `/dev/fb0` : le logo et des disques de couleur |
| `input.rs` | lit le tactile et les boutons dans `/dev/input` |
| `ui.rs` | première interface : dessin au doigt, luminosité, bouton Power |
| `mounts.rs` | `/proc`, `/sys`, `/dev`, `/dev/pts`, `/run`, `/tmp` |
| `devices.rs` | remplit `/dev` depuis `/sys` si le noyau n'a pas `devtmpfs` (c'est le cas de celui du Wiko) |
| `shell.rs` | un shell sur la console et un par USB, avec Ctrl+C fonctionnel |
| `usb.rs` | fait du téléphone un port série USB (ACM), vu comme un port COM sous Windows |
| `battery.rs` | suit la batterie, et arrête le téléphone quand elle est vide |
| `services.rs` | lance les programmes de `/data/services` et les relance |
| `storage.rs` | monte `/data` et y tient le journal |
| `power.rs` | `poweroff` et `reboot` propres |

Sur le téléphone, chaque doigt dessine un trait. Les boutons de volume règlent la luminosité. Power éteint l'écran puis le rallume sur le logo, et un appui de 1,5 seconde arrête le téléphone.

Rustine garde ses fichiers dans `/data` si une partition ext4 nommée `RUSTINE` existe. Aucune autre partition n'est montée. Le journal de l'init est dans `/data/journal.txt`.

Pour ajouter un service, mets un programme ou un script dans `/data/services` et rends-le exécutable :

```sh
mkdir -p /data/services
echo 'while true; do uptime; sleep 60; done' > /data/services/releve
chmod +x /data/services/releve
```

Il démarre aussitôt, puis à chaque démarrage. Sa sortie va dans `/data/services-sortie/releve.txt`, sans limite de taille. Supprime le fichier pour l'arrêter.

Option de la ligne de commande du noyau : `rustine.nodevtmpfs` force le remplissage manuel de `/dev`.

## Limites

- Le noyau de test (6.8) n'est **pas** celui du téléphone (4.19) et ne démarrera pas dessus.
- Les tests automatiques simulent le port USB (`dummy_hcd`), l'écran (`virtio-gpu`), le tactile et les boutons (`virtio-input`), la batterie (`test_power`) et le disque (`virtio-blk`) : ils ne remplacent pas un essai sur le Wiko.
- L'affichage demande un écran `fbdev` en 32 bits par pixel.
- Ce shell est root et sans mot de passe : quiconque branche le téléphone y a accès.

## Licence

Le code de ce dépôt est sous licence [MIT](LICENSE). Le noyau Linux et BusyBox, compilés séparément, restent sous leur propre licence (GPL v2).
