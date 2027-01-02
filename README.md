# Rustine

Rustine est un mini-OS pour un Wiko Y62 : noyau Linux + userspace dont le premier programme (`/init`, PID 1) est écrit en Rust.

**État : démarre sur un vrai Wiko Y62, avec son noyau d'origine (4.19), un shell par USB, du stockage et une interface tactile. Les tests automatiques tournent dans QEMU (ARM 32 bits).**

![Le logo de Rustine et cinq de ses écrans](docs/wiki/images/rustine.png)

Plus d'images : [les écrans](docs/wiki/Ecrans.md), [le design system](docs/wiki/Design-system.md) et [les maquettes de la suite](docs/wiki/Maquettes.md). Ces pages sont aussi dans le [wiki](https://github.com/Mister6mik/rustine/wiki), recopiées depuis `docs/wiki`.

## Compiler

Sous Ubuntu ou WSL, avec [rustup](https://rustup.rs) installé. Les binaires ne sont pas dans le dépôt : il faut les compiler une première fois.

```sh
sudo apt install e2fsprogs qemu-system-arm cpio gcc-arm-linux-gnueabihf linux-source bc bison flex libssl-dev make bzip2 dpkg-dev fdisk
qemu/build-kernel.sh          # environ 2 min sur 4 cœurs
qemu/build-busybox.sh         # demande les sources apt (deb-src)
qemu/build-hostapd.sh         # borne Wi-Fi des tests
sudo -E qemu/build-initramfs.sh  # root à cause de mknod ; compile aussi l'init, l'interface et les applis
```

Le résultat va dans `qemu/out/`.

## Essayer

```sh
qemu/run.sh          # démarre l'OS, shell dans le terminal ; "poweroff" ou Ctrl+A puis X pour quitter
python3 qemu/test.py # vérifie automatiquement le comportement
```

Les scénarios `devtmpfs`, `nodevtmpfs`, `stockage`, `applis`, `magasin`, `rapiece`, `radio`, `depot`, `musique`, `listes`, `rythme`, `demineur`, `lecture`, `dictaphone`, `versions` et `mise-a-jour` peuvent tourner en même temps : `qemu/test.py applis`, par exemple.

## Fabriquer l'image pour le téléphone

```sh
python3 telephone/fabriquer_recovery.py recovery.bin qemu/out/initramfs.gz recovery-rustine.bin
```

Il faut Python 3.9 ou plus. La même commande marche avec la partition `boot`, pour que Rustine démarre sans passer par le menu Recovery. `recovery.bin` est la partition `recovery` lue sur **ton** téléphone. Le script garde son noyau, ses device trees et sa signature, et ne remplace que le ramdisk par Rustine. Il ne communique pas avec le téléphone. L'image produite ne démarre que si le bootloader est déverrouillé. Ne publie ni tes sauvegardes, ni l'image produite, qui contient le noyau du fabricant.

`telephone/fabriquer_data.sh rustine-data.img` fabrique le système de fichiers de `/data`, vide, à écrire dans une partition dont tu n'as pas besoin. Cela efface tout ce qu'elle contient. Sur le Wiko, `vendor_boot` est vide d'origine et fait la bonne taille. Dans une partition plus grande, Rustine agrandit le système de fichiers au premier démarrage. Si plusieurs partitions portent le nom `RUSTINE`, la plus grande est utilisée.

La première version s'écrit ainsi, par câble. Les suivantes arrivent par le Wi-Fi, voir « Les versions ». Pour en écrire une autre par câble, ouvre Réglages, « Rustine », « Installer par câble », ou tape `fastboot` dans un shell de Rustine. Le téléphone redémarre dans son chargeur, prêt pour la commande `fastboot flash` de l'ordinateur.

## Ce que fait l'init

| Fichier | Rôle |
|---|---|
| `main.rs` | boucle de PID 1 : signaux, orphelins, relance du shell |
| `alive.rs` | signe de vie au démarrage : vibration et clignotement de l'écran |
| `programs.rs` | lance l'interface et le service Wi-Fi, et les relance s'ils plantent |
| `mounts.rs` | `/proc`, `/sys`, `/dev`, `/dev/pts`, `/run`, `/tmp` |
| `devices.rs` | remplit `/dev` depuis `/sys` si le noyau n'a pas `devtmpfs` (c'est le cas de celui du Wiko) |
| `shell.rs` | un shell sur la console et un par USB, avec Ctrl+C fonctionnel |
| `usb.rs` | fait du téléphone un port série USB (ACM), vu comme un port COM sous Windows |
| `battery.rs` | suit la batterie, et arrête le téléphone quand elle est vide |
| `services.rs` | lance les programmes de `/data/services` et les relance |
| `storage.rs` | monte `/data` et y tient le journal |
| `version.rs`, `archive.rs` | choisissent la version à démarrer, la déballent en mémoire et lui passent la main |
| `power.rs` | `poweroff` et `reboot` propres |

## Les versions

Le numéro d'une version est dans `VERSION`, et ce qu'elle apporte dans `NOUVEAUTES`. Réglages, « Ce téléphone », montre celle qui tourne. Rustine regarde une fois par jour s'il y en a une autre, et le dit une seule fois. Rien ne se télécharge ni ne s'installe sans un appui.

La version écrite par câble, la base, n'est jamais modifiée par le téléphone. Les suivantes sont des fichiers, rangés dans `/data/rustine`. À chaque démarrage, l'init de la base :

1. lit dans `/data/rustine/etat` quelle version démarrer, et note ce démarrage ;
2. vérifie l'empreinte SHA-256 de son image, la déballe en mémoire et essaie de lancer son init ;
3. lui passe la main. À la moindre erreur, il prend la version d'avant, et pour finir la base.

Une nouvelle version fait ses preuves quand son interface tient 20 secondes avec un écran. Sinon, le téléphone redémarre après deux minutes sur la version d'avant, et le dit. Une version qui marchait et ne démarre plus trois fois de suite laisse la place à la base. L'écran « Rustine » permet aussi de revenir soi-même à la version d'avant.

Le noyau ne change pas ainsi : il reste celui de la partition de démarrage. Une base plus récente, écrite par câble, l'emporte sur les versions rangées.

Télécharger est le travail d'un programme à part, `mise-a-jour`, sans aucun droit. L'interface, qui est root, ne va pas sur internet : elle vérifie ce qu'il donne. Une coupure garde ce qui est reçu. Les images ne sont pas signées : Rustine fait confiance à `https` et à la branche `main` de ce dépôt.

Pour publier une version : changer `VERSION` et `NOUVEAUTES` (une à cinq phrases courtes), puis

```sh
sudo -E qemu/build-initramfs.sh
systeme/publier.py
```

et fusionner le contenu de `systeme/` dans `main`.

## L'interface

Un second programme, `/sbin/interface`, dessine l'accueil, la liste des applis et quatre écrans intégrés. Il est séparé de l'init : s'il plante, l'init le relance et le téléphone continue.

- **Dessin** : un ou deux doigts, cinq couleurs. « Effacer » peut s'annuler, et le dessin est gardé.
- **Terminal** : un shell, avec un clavier AZERTY. Il continue de tourner quand on revient à l'accueil. Fais glisser le texte pour remonter dans l'historique.
- **Journal** : le journal de l'init, en direct. Il s'ouvre depuis Réglages, « Rustine », ou par la recherche.
- **Réglages**, en quatre groupes : Wi-Fi, couleurs de jour ou de nuit, taille du texte, luminosité, volume, vibration, mise en veille, code de verrouillage, accès des applis au micro, à internet et aux fichiers, version de Rustine, batterie et place libre. Les choix sont gardés dans `/data/reglages`.

L'accueil a douze places. Neuf sont remplies au premier démarrage, et une appli installée prend la première place libre. L'ordre choisi est gardé dans `/data/accueil`, et survit aux mises à jour. La barre « Chercher une appli », ou un doigt qui glisse vers le haut, montre toutes les applis par famille. Toucher la barre une seconde fois ouvre le clavier : la recherche trouve les applis et les réglages.

Pour passer d'un écran à l'autre :

- glisser depuis le bord gauche revient en arrière, comme la flèche, et glisser depuis le bas ramène à l'accueil ;
- glisser depuis le bas et s'arrêter un instant montre les applis ouvertes, avec une image de chacune. Depuis l'accueil, glisser suffit ;
- tirer la barre d'état, ou la toucher, ouvre le volet : Wi-Fi, luminosité, volume et alertes. Une pastille près de l'heure signale une alerte pas encore lue ;
- garder le doigt sur une appli permet de la fermer si elle est ouverte, de ranger l'accueil, ou de l'en retirer. Une question est posée si du travail serait perdu.

L'écran suit le doigt pendant ces gestes, pendant le déverrouillage, et de l'accueil à la liste des applis. Revenir en arrière avant de lever le doigt annule.

L'écran s'éteint tout seul après une minute, réglable, et se rallume sur un écran verrouillé qui évite les appuis dans une poche. Les Réglages permettent d'y ajouter un code de 4 à 8 chiffres. Après cinq erreurs, il faut attendre, de plus en plus longtemps. Ce code n'arrête pas quelqu'un qui branche un ordinateur : le shell par USB reste ouvert, et c'est aussi le moyen de s'en sortir si on l'oublie, avec `rm /data/code` puis un redémarrage. Un jeu en cours et un minuteur qui sonne retiennent la veille, dix minutes au plus.

Les boutons de volume règlent celui de la musique, de la sonnerie et des alertes. À zéro, seul un réveil s'entend. Power éteint et rallume l'écran. Un appui de 1,5 seconde propose d'éteindre ou de redémarrer le téléphone, et un appui de 4 secondes l'éteint sans rien demander.

| Fichier de `interface/src` | Rôle |
|---|---|
| `main.rs` | boucle principale et liste des applis intégrées |
| `ui.rs` | passe d'un écran à l'autre, décide à qui va chaque doigt |
| `bars.rs`, `gesture.rs`, `motion.rs` | barre d'état et en-tête, gestes depuis les bords, écrans qui suivent le doigt |
| `shade.rs`, `lock.rs`, `welcome.rs` | volet, écran verrouillé, premier démarrage |
| `alerts.rs`, `watch.rs`, `banner.rs` | alertes : la liste, ce qui les déclenche, leur bandeau |
| `alarms.rs`, `ringing.rs` | les réveils gardés par le système, et l'écran qui sonne |
| `switcher.rs` | les applis ouvertes |
| `mail.rs`, `sim_panel.rs` | l'annonce d'un SMS, et le code de la carte SIM |
| `code.rs`, `keypad.rs`, `code_panel.rs` | code de verrouillage : vérification, clavier, réglage |
| `access.rs` | accès à internet de chaque appli : réponses gardées, et filtre qui coupe le réseau |
| `app.rs` | ce qu'une appli doit fournir à l'interface |
| `packages.rs`, `external.rs` | installe les paquets `.rustine`, lance leurs programmes et affiche leur image |
| `store.rs` | les questions du magasin, et ce qu'il a le droit de faire |
| `home.rs`, `launcher.rs`, `arrange.rs` | l'accueil, toutes les applis, et l'écran pour ranger |
| `desk.rs`, `family.rs`, `search.rs` | les places de l'accueil, les familles et leurs couleurs, la recherche |
| `settings.rs`, `wifi.rs`, `mobile.rs`, `drawing.rs`, `terminal.rs` | les autres écrans |
| `page.rs`, `preferences.rs` | page de réglages qui défile, choix gardés (couleurs, texte, vibration) |
| `updates.rs`, `version_page.rs`, `poster.rs` | versions de Rustine : recherche et téléchargement, leur écran, leur affiche |
| `grid.rs`, `process.rs` | émulateur de terminal, lancement d'un programme sans droits ou dans un pseudo-terminal |
| `display.rs`, `input.rs`, `phone.rs` | `/dev/fb0`, tactile et boutons, batterie et luminosité |

Pour voir les écrans sur un ordinateur : `RUSTINE_CAPTURES=/tmp cargo test` y enregistre des images PPM.

## Les applis

Ces applis sont dans le dossier `applis` du dépôt :

- **Horloge** : l'heure, un minuteur et un chronomètre avec des tours. Le minuteur continue en arrière-plan, et revient à l'écran quand il sonne.
- **Réveil** : le temps qu'il reste à dormir, et jusqu'à vingt réveils. C'est le système qui sonne, voir plus bas.
- **Bloc-notes** : des notes enregistrées toutes seules.
- **Magasin** : voir plus bas.
- **Calculatrice** (dans le magasin) : le résultat s'affiche pendant qu'on tape, et un ruban garde les 50 derniers calculs. Elle compte en décimal : 0,1 + 0,2 fait bien 0,3.
- **Météo** (dans le magasin) : le temps des villes qu'on ajoute, cinq au plus, avec les données d'[Open-Meteo.com](https://open-meteo.com/). Elle ne localise pas le téléphone. Seuls partent le nom cherché et les coordonnées de la ville affichée.
- **Rapièce** (dans le magasin) : des pièces de tissu tombent, et un rang plein est recousu. Poser une pièce dont la pastille touche la même couleur les coud ensemble, et compte double.
- **Radio** (dans le magasin, à partir de Rustine 23) : douze postes au plus sur une vieille réglette. Ils viennent de l'annuaire libre [radio-browser.info](https://www.radio-browser.info/), qui ne reçoit que le nom cherché. Elle joue le MP3, en `https` seulement. Si le signal se coupe, elle le cherche et reprend toute seule.
- **Musique** (dans le magasin, à partir de Rustine 24) : les fichiers reçus par Dépôt, rangés en disques. Elle lit le MP3, le FLAC, l'AAC, l'Ogg Vorbis et le WAV avec [Symphonia](https://github.com/pdeljanov/Symphonia), qui est sous licence MPL 2.0. Elle reprend là où elle s'était arrêtée.
- **Listes** (dans le magasin) : les courses, la valise, les livres à lire. Un appui coche la ligne, qui descend sous les autres, et toute suppression s'annule. Les listes sont gardées dans un fichier texte, `listes.txt`.
- **Rythme** (dans le magasin, à partir de Rustine 23) : une boîte à rythme de huit cases et quatre sons, calculés par l'appli. On pose les sons sur la grille, ou on joue par-dessus à deux doigts. Entre le doigt et le son, il y a un peu plus d'un dixième de seconde.
- **Démineur** (dans le magasin) : deux tailles de terrain, et un record pour chacune. Le premier coup ne tombe jamais sur une mine, et un appui long fait l'autre geste.
- **Lecture** (dans le magasin) : les livres reçus par Dépôt, en EPUB sans verrou ou en texte. Elle retient la page de chacun, et apprend à quelle vitesse on lit.
- **Dictaphone** (dans le magasin) : un appui, et ça enregistre, même écran éteint. Les enregistrements sont des fichiers WAV dans ses données.
- **Dépôt** : les fichiers d'un ordinateur arrivent par le Wi-Fi, sans rien y installer. Voir plus bas.
- **Messages** : les SMS et le carnet de contacts. Le système les envoie et les reçoit, l'appli les montre. Voir « Le réseau mobile ».
- **Snake** : glisse le doigt pour tourner. Le record est gardé.

Chaque appli est un programme à part. Elle a son propre utilisateur, jamais root, et un dossier `/data/donnees/<id>` que les autres applis ne peuvent pas lire. Si elle plante ou ne répond plus, l'interface l'arrête, le dit et propose de la relancer. Un minuteur qui plante en arrière-plan est relancé, et reprend où il en était. Ce n'est pas un bac à sable complet : elle peut encore lire les fichiers ouverts à tous.

### Les réveils

L'appli Réveil ne sonne pas : elle confie ses heures à l'interface, qui les garde dans `/data/reveils`. Un réveil sonne donc écran éteint, appli fermée ou plantée, et après un redémarrage. Il passe devant l'écran verrouillé, sans rien montrer d'autre.

Le son monte pendant 30 secondes, avec la vibration. Il s'entend même si les sons sont coupés. « Encore 10 minutes », Power et les boutons de volume le repoussent. Sans réponse pendant cinq minutes, il se repousse tout seul, puis abandonne à la troisième fois et le dit dans le volet.

Un téléphone éteint ne sonne pas. Rallumé moins d'une demi-heure trop tard, il sonne aussitôt ; plus tard, il dit que le réveil est manqué. Éteindre le téléphone prévient qu'un réveil est prévu. Le soir, un bandeau prévient si la batterie risque de ne pas tenir : Rustine compte 4 % par heure, une estimation à revoir après une vraie nuit de mesure.

### La musique

Une appli peut jouer un son continu, même cachée et écran éteint. Elle l'envoie à l'interface par un tuyau, et c'est l'interface qui tient la carte son : elle règle le volume, et baisse la musique pendant une sonnerie ou une alerte. Une seule appli joue à la fois, la dernière qui a commencé. L'écran verrouillé dit ce qui joue, avec un bouton pause.

### Les fichiers reçus

Dépôt ouvre une porte : il affiche une adresse, à taper dans le navigateur de l'ordinateur, puis un code de quatre chiffres. La page reçoit les fichiers qu'on y dépose, et rend ceux du téléphone. La porte n'est ouverte que pendant que l'écran la montre. Le code change à chaque fois, et cinq erreurs la ferment. Un envoi commencé va jusqu'au bout, même écran éteint.

Seul un appareil du même réseau peut entrer, et un autre site ouvert dans le navigateur ne peut pas se servir de la page. Mais **rien n'est chiffré** : quelqu'un qui écoute le réseau peut lire les fichiers et le code. À réserver au Wi-Fi de la maison.

Les fichiers vont dans `/data/fichiers/recus`. Dépôt est seul à pouvoir y écrire. Une autre appli ne peut les lire qu'avec un accord, demandé une fois comme pour internet, et qui se change dans Réglages, « Accès ». Dépôt garde toujours 200 Mo de libre pour le reste du téléphone.

### Accès à internet

Une appli n'a pas internet tant qu'on ne le lui a pas permis. Elle le demande quand elle en a besoin, avec sa raison, et la question n'est posée qu'une fois. La réponse se change dans Réglages, « Accès », et reste dans `/data/autorisations`.

Sans accord, c'est le noyau qui refuse : un filtre `seccomp`, posé avant le lancement de l'appli et impossible à retirer, interdit d'ouvrir une prise réseau. Si le noyau ne connaît pas ces filtres, les Réglages le disent.

Une appli qui n'a pas `internet = "oui"` dans son `appli.toml` ne peut pas le demander.

### Accès au micro

Une appli n'entend rien sans accord, demandé une fois comme pour internet, et qui se change dans Réglages, « Accès ». La carte son reste à l'interface : elle écoute, et envoie le son à l'appli par un tuyau que seule une appli autorisée reçoit. Une seule écoute à la fois. Tant que ça dure, un micro orange reste en haut de l'écran, et l'écran verrouillé nomme l'appli.

### Le magasin

Le magasin lit `magasin/liste.json` sur la branche `main` de ce dépôt, et télécharge les paquets rangés à côté. Il vérifie la taille et l'empreinte SHA-256 de chacun. « Ajouter par adresse » accepte aussi un paquet venu d'ailleurs, en `https` seulement : Rustine prévient alors que personne ne l'a vérifié.

Le magasin est une appli comme les autres, sans droits particuliers. Il télécharge, mais c'est l'interface qui pose la question, relit le paquet et l'installe. Elle refuse une appli de la liste qui n'est pas celle que l'utilisateur a acceptée, et une appli d'ailleurs qui prend l'identifiant ou le nom d'une autre.

Retirer une appli laisse le choix de garder ses fichiers. Ils ne sont rendus qu'à une appli de la même origine.

Une appli est dans le magasin, et non dans l'image, si son dossier contient `magasin.toml` : `phrase` (pour l'affiche), `description`, `couleur` (`jaune`, `bleu`, `rose`, ou rien) et `nouveau` (ce que la version apporte). Pour publier, changer `version` dans `appli.toml`, lancer `applis/publier.py <appli>`, puis fusionner le contenu de `magasin/` dans `main`.

### Écrire une appli

Une appli utilise la bibliothèque `appli` : dessin, texte, boutons, clavier, et les échanges avec l'interface. Il y a un exemple minimal en tête de `appli/src/lib.rs`, et Snake est un bon modèle complet. Crée un dossier `applis/<id>` avec :

- `Cargo.toml`, dont le paquet porte le même nom que le dossier, et `src/main.rs` ;
- `appli.toml` : trois lignes `id = "snake"`, `nom = "Snake"` et `version = "1"` ;
- `icone.svg` : 24 unités de côté, un seul `<path>` en traits et au plus un `<circle>`, la pastille.

La ligne `famille` de `appli.toml` dit où la ranger : `quotidien`, `ecouter`, `jouer` ou `telephone`. Sans elle, l'appli va dans « Autres ».

Une appli peut aussi dire ce qu'elle fait quand elle est cachée (`Program::activity`), demander à garder l'écran allumé ou tout entier (`Program::needs`), et annoncer ce qu'elle a enregistré (`System::kept`), ce qui rassure si elle plante. Elle peut être arrêtée à tout moment : elle enregistre son travail dès que l'événement « caché » arrive.

Pour aller sur internet, elle appelle `System::ask_network` avec une raison courte, et regarde `System::access`. Un accord la relance, un refus lui envoie l'événement `Refused`. La bibliothèque `reseau` télécharge une adresse `https`.

Pour lire les fichiers reçus, elle écrit `fichiers = "lire"` dans son `appli.toml`, appelle `System::ask_files` et regarde `System::files`. `System::open_depot` ouvre Dépôt, pour en recevoir.

Pour écouter le micro, elle écrit `micro = "oui"`, appelle `System::ask_microphone`, puis `System::listen`. Le son arrive dans `audio::Input`.

Pour jouer un son continu, elle prend `audio::Output`, y écrit 48 000 trames par seconde depuis un autre fil que celui de l'écran, et le dit avec `System::set_media`. L'événement `Play` lui demande de s'arrêter ou de reprendre.

`sudo -E qemu/build-initramfs.sh` la livre alors avec Rustine. Pour l'ajouter à un téléphone sans changer d'image, fabrique son paquet :

```sh
applis/fabriquer.sh <id>     # donne qemu/out/applis/<id>.rustine
```

Un paquet `.rustine` est une archive `tar` de trois fichiers : `appli.toml`, `icone.svg` et `appli`, un programme ARM 32 bits statique. Posé dans `/data/applis`, il est installé dès que l'accueil est affiché. Un paquet refusé est renommé en `.refuse`, et le journal dit pourquoi. Le magasin sait la retirer.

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

## Le Wi-Fi

Dans les réglages, « Wi-Fi » allume la radio, montre les réseaux et demande le mot de passe. Rustine se reconnecte ensuite toute seule, aussi après un redémarrage. Elle gère les réseaux WPA2 à mot de passe et les réseaux ouverts, pas encore WPA3.

Dans un shell, `wifi` montre les réseaux, `wifi NOM` se connecte, `wifi --oublier NOM` oublie un réseau et `wifi --non` éteint la radio.

Le pilote et le firmware appartiennent au fabricant. Ils ne sont ni dans ce dépôt ni dans l'image : Rustine les lit dans la partition `vendor` du téléphone, en lecture seule. Il faut donc garder la partition `super` d'origine.

Un service, `wifi --service`, fait tout le travail. L'init le lance et le relance. Si le téléphone redémarre moins d'une minute après l'allumage de la radio, le Wi-Fi reste éteint au démarrage suivant : un pilote qui plante ne peut pas bloquer le téléphone.

| Fichier de `wifi/src` | Rôle |
|---|---|
| `service.rs` | le service : allume, se connecte, se reconnecte |
| `chip.rs` | charge le pilote, allume la puce et lui donne son firmware |
| `netlink.rs`, `radio.rs` | commandent la radio par `nl80211` |
| `scan.rs` | lit ce qu'annoncent les bornes |
| `packets.rs`, `wpa.rs` | prouvent qu'on a le mot de passe et reçoivent les clés (WPA2) |
| `known.rs` | garde les réseaux connus dans `/data/wifi`, lisible par root seulement |
| `report.rs` | écrit le déroulement dans `/data/wifi.txt` et le journal, sans mot de passe ni nom de réseau |

La bibliothèque `puces`, commune au Wi-Fi et au réseau mobile, trouve `vendor` dans `super`, la monte, et cache ce qui identifie le téléphone dans les comptes rendus.

L'adresse IP vient de `udhcpc`, de BusyBox, avec le script `qemu/adresse.sh`. Le mot de passe n'est pas gardé, mais la clé qui en est tirée suffit pour entrer sur ce réseau.

Sur l'ordinateur, `telephone/lire_vendor.py` montre les fichiers Wi-Fi contenus dans une sauvegarde de `super`.

## Le réseau mobile

Rustine réveille la puce mobile, tape le code de la carte SIM, cherche le réseau, et envoie et reçoit des SMS. Ni appels, ni internet mobile. Le réveil marche sur le Wiko ; la suite n'est essayée qu'avec une fausse puce, faute de carte SIM. Dans les Réglages, « Réseau mobile » commande la puce. Allumé, il se rallume avec le téléphone, sauf si le réveil d'avant a fait redémarrer l'appareil. Dans un shell, `modem` la réveille et `modem --non` l'endort. **Ne comptez pas dessus pour les urgences.**

L'antenne ne s'allume qu'avec une carte SIM prête. Un code n'est donné qu'une fois à la carte, qui se bloque après trois erreurs. Il n'est jamais gardé.

Le service garde les SMS dans `/data/messages/messages.txt`. Il n'efface un message de la puce qu'une fois écrit. L'appli Messages lit ce fichier sans pouvoir le changer, et envoie ses demandes par une prise que les autres applis ne peuvent pas ouvrir. Le carnet est à part, dans `/data/carnet/contacts.txt`. Un message qui attend depuis plus d'un jour ne part plus tout seul. À la demande de l'appli, le service lit les contacts de la carte SIM sans la changer, et l'appli ajoute au carnet ceux qui n'y sont pas. Ni code, ni numéro, ni texte, ni nom ne vont dans les journaux.

Sous Android, trois programmes du fabricant servent la puce : elle n'a pas de mémoire à elle, et leur demande ses fichiers un par un. Ici, un seul les remplace. La puce lit et écrit dans une **copie** de ses réglages d'usine, dans `/data/modem`, lisible par root seulement. Les partitions d'usine sont montées en lecture seule.

| Fichier de `modem/src` | Rôle |
|---|---|
| `service.rs` | le service : reçoit les ordres, lance un réveil et l'arrête s'il se bloque |
| `session.rs` | un réveil, du début à la fin, dans un programme à part |
| `monitor.rs` | démarre et surveille la puce par `/dev/ccci_monitor` |
| `wire.rs`, `files.rs`, `drives.rs`, `failure.rs` | servent ses fichiers par `/dev/ccci_fs` |
| `properties.rs` | répond à ses questions sur le téléphone par `/dev/ccci_rpc` |
| `at.rs`, `talk.rs` | lui parlent par `/dev/ttyC0` : code, réseau, SMS |
| `pdu.rs` | écrit et lit les SMS tels qu'ils voyagent, en morceaux s'ils sont longs |
| `operators.rs` | le point d'accès de chaque opérateur, qu'un réseau 4G veut connaître |
| `store.rs`, `link.rs` | gardent les messages, et relient le service au programme qui parle à la puce |
| `report.rs` | écrit le déroulement dans `/data/modem.txt`, en cachant les longs nombres |

Le code est propre à Rustine. Le protocole n'est pas documenté par MediaTek : il a été compris grâce au noyau publié et à des projets libres, surtout [cheip-os](https://github.com/cheipstudio-cmyk/cheip-os), [bf7-linux](https://github.com/annel0/bf7-linux) et [mtk-oss](https://github.com/nomorecoolnicknames/mtk-oss).

## Le son

Le minuteur sonne, et les alertes s'entendent. Les sons sont quelques notes calculées par la bibliothèque `son`, qui parle directement à la carte ALSA du noyau. Une appli demande la sonnerie avec `System::ring`.

La puce du Wiko a trois sorties, et un amplificateur à part pour le haut-parleur. Rustine emploie la sortie ligne, le montage le plus courant. Si rien ne s'entend :

- `son essai` joue la sonnerie par chaque chemin connu, en disant son numéro ;
- `son choisir 2` retient le chemin numéro 2, dans `/data/haut-parleur` ;
- `son` relève les réglages de la carte et les chemins décrits par le fabricant, sans rien changer. Le relevé reste dans `/data/son.txt`.

Le micro suit le chemin décrit par le fabricant, lu dans `/vendor` quand il est ouvert, ou un chemin écrit dans `son/src/microphone.rs`. Le Dictaphone propose d'en essayer un autre s'il n'entend rien, et le choix reste dans `/data/micro`. `son micro` les essaie tous, et dit ce que chacun entend.

## Limites

- Le noyau de test (6.8) n'est **pas** celui du téléphone (4.19) et ne démarrera pas dessus.
- Les tests automatiques simulent le port USB (`dummy_hcd`), l'écran (`virtio-gpu`), le tactile et les boutons (`virtio-input`), la batterie (`test_power`) et le disque (`virtio-blk`) : ils ne remplacent pas un essai sur le Wiko.
- L'affichage demande un écran `fbdev` en 32 bits par pixel.
- Ce shell est root et sans mot de passe : quiconque branche le téléphone y a accès, même avec un code de verrouillage.
- Le magasin est essayé dans QEMU avec la vraie liste, lue sur le disque : le téléchargement depuis GitHub ne se vérifie que sur un téléphone.
- La mise à jour est essayée de bout en bout dans QEMU, avec ses pannes, mais ses fichiers sont lus sur le disque au lieu de GitHub.
- Le noyau de test n'a pas de puce mobile. `qemu/puce.py` joue la sienne, avec sa carte SIM et son réseau : elle dit ce qu'on attend d'elle, pas ce qu'un vrai opérateur répondrait.
- La météo n'a pas d'essai automatique avec le vrai serveur : ses essais utilisent des réponses inventées, au format de la documentation.

## Licence

Le code de ce dépôt est sous licence [MIT](LICENSE). Les polices de `appli/polices`, Bricolage Grotesque et Atkinson Hyperlegible Mono, sont sous licence [OFL](appli/polices). Les émojis de `appli/emojis` viennent de [Noto Color Emoji](https://github.com/googlefonts/noto-emoji), réduits à 48 pixels, sous licence [OFL](appli/emojis/OFL-Noto-Emoji.txt) ; `appli/emojis/fabriquer.py` les refait. Le noyau Linux et BusyBox, compilés séparément, restent sous leur propre licence (GPL v2). Les images publiées dans `systeme/` contiennent BusyBox, dont les sources sont dans `systeme/sources`.
