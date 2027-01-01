# Rustine

Rustine est un mini-OS pour un Wiko Y62 : noyau Linux + userspace dont le premier programme (`/init`, PID 1) est écrit en Rust.

**État : démarre sur un vrai Wiko Y62, avec son noyau d'origine (4.19), un shell par USB, du stockage et une interface tactile. Les tests automatiques tournent dans QEMU (ARM 32 bits).**

## Compiler

Sous Ubuntu ou WSL, avec [rustup](https://rustup.rs) installé. Les binaires ne sont pas dans le dépôt : il faut les compiler une première fois.

```sh
sudo apt install e2fsprogs qemu-system-arm cpio gcc-arm-linux-gnueabihf linux-source bc bison flex libssl-dev make bzip2 dpkg-dev
qemu/build-kernel.sh          # environ 2 min sur 4 cœurs
qemu/build-busybox.sh         # demande les sources apt (deb-src)
sudo -E qemu/build-initramfs.sh  # root à cause de mknod ; compile aussi l'init et l'interface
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

Il faut Python 3.9 ou plus. La même commande marche avec la partition `boot`, pour que Rustine démarre sans passer par le menu Recovery. `recovery.bin` est la partition `recovery` lue sur **ton** téléphone. Le script garde son noyau, ses device trees et sa signature, et ne remplace que le ramdisk par Rustine. Il ne communique pas avec le téléphone. L'image produite ne démarre que si le bootloader est déverrouillé. Ne publie ni tes sauvegardes, ni l'image produite, qui contient le noyau du fabricant.

`telephone/fabriquer_data.sh rustine-data.img` fabrique le système de fichiers de `/data`, vide, à écrire dans une partition dont tu n'as pas besoin. Cela efface tout ce qu'elle contient. Sur le Wiko, `vendor_boot` est vide d'origine et fait la bonne taille. Dans une partition plus grande, Rustine agrandit le système de fichiers au premier démarrage. Si plusieurs partitions portent le nom `RUSTINE`, la plus grande est utilisée.

Pour installer la version suivante, ouvre Réglages puis « Installer une version », ou tape `fastboot` dans un shell de Rustine. Le téléphone redémarre dans son chargeur, prêt pour la commande `fastboot flash` de l'ordinateur.

## Ce que fait l'init

| Fichier | Rôle |
|---|---|
| `main.rs` | boucle de PID 1 : signaux, orphelins, relance du shell |
| `alive.rs` | signe de vie au démarrage : vibration et clignotement de l'écran |
| `interface.rs` | lance l'interface et la relance si elle plante |
| `mounts.rs` | `/proc`, `/sys`, `/dev`, `/dev/pts`, `/run`, `/tmp` |
| `devices.rs` | remplit `/dev` depuis `/sys` si le noyau n'a pas `devtmpfs` (c'est le cas de celui du Wiko) |
| `shell.rs` | un shell sur la console et un par USB, avec Ctrl+C fonctionnel |
| `usb.rs` | fait du téléphone un port série USB (ACM), vu comme un port COM sous Windows |
| `battery.rs` | suit la batterie, et arrête le téléphone quand elle est vide |
| `services.rs` | lance les programmes de `/data/services` et les relance |
| `storage.rs` | monte `/data` et y tient le journal |
| `power.rs` | `poweroff` et `reboot` propres |

## L'interface

Un second programme, `/sbin/interface`, dessine l'écran d'accueil et les applis. Il est séparé de l'init : s'il plante, l'init le relance et le téléphone continue.

- **Dessin** : chaque doigt laisse un trait de sa couleur.
- **Terminal** : un shell, avec un clavier AZERTY. Il continue de tourner quand on revient à l'accueil. Fais glisser le texte pour remonter dans l'historique.
- **Journal** : le journal de l'init, en direct.
- **Réglages** : batterie, place occupée, luminosité, et redémarrage vers fastboot pour installer une version.

Les boutons de volume règlent la luminosité. Power éteint et rallume l'écran. Un appui de 1,5 seconde propose d'éteindre le téléphone, et un appui de 4 secondes l'éteint sans rien demander.

| Fichier de `interface/src` | Rôle |
|---|---|
| `main.rs` | boucle principale et liste des applis |
| `ui.rs` | passe d'un écran à l'autre, dessine la barre d'état et l'en-tête |
| `app.rs` | ce qu'une appli doit fournir |
| `home.rs`, `dialog.rs`, `settings.rs`, `drawing.rs`, `terminal.rs` | les écrans |
| `grid.rs`, `keyboard.rs`, `process.rs` | émulateur de terminal, clavier, programme dans un pseudo-terminal |
| `canvas.rs`, `text.rs`, `icons.rs`, `theme.rs`, `widgets.rs` | dessin des formes, du texte et des icônes |
| `display.rs`, `input.rs` | `/dev/fb0`, tactile et boutons |
| `phone.rs`, `clock.rs` | batterie, USB, luminosité, heure de Paris |

Pour voir les écrans sur un ordinateur : `RUSTINE_CAPTURES=/tmp cargo test -p interface` y enregistre des images PPM.

## Fichiers et services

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

Le code de ce dépôt est sous licence [MIT](LICENSE). Les polices de `interface/polices`, Bricolage Grotesque et Atkinson Hyperlegible Mono, sont sous licence [OFL](interface/polices). Le noyau Linux et BusyBox, compilés séparément, restent sous leur propre licence (GPL v2).
