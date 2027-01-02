Tout part d'une forme simple, et d'une pastille posée dessus là où il se passe quelque chose.

[La pastille](#la-pastille) · [Logo](#nom-et-logo) · [Principes](#principes) · [Couleurs](#couleurs) · [Typographie](#typographie) · [Espace](#espace-et-toucher) · [Icônes](#icônes) · [Composants](#composants) · [Dessin](#dessiner-sur-le-wiko) · [Ton](#le-ton) · [Règles pour une appli](#règles-pour-une-appli)

## La pastille

- Une pastille orange marque ce qui est actif : appli ouverte, interrupteur activé, curseur.
- Elle est cernée de la couleur du fond quand elle mord une autre forme, comme dans le logo.
- Une pastille qui ne signale rien s'enlève.

## Nom et logo

<img src="images/composant-logo.png" width="640" alt="Le symbole sur sa grille, et le logo sur fond sombre et sur fond clair">

Un téléphone dont un coin est réparé par une rustine. On y lit aussi un r. Sur le téléphone, on utilise le symbole seul.

| Forme, sur une grille de 64 | Position | Taille | Couleur |
| --- | --- | --- | --- |
| Rectangle arrondi | x 12, y 6 | 26 par 52, rayon 6 | `texte` |
| Disque | centre 39, 19 | rayon 17 | `fond` |
| Disque | centre 39, 19 | rayon 13 | `rustine` |

Laisser autour un vide de 13. Ne pas descendre sous 16 pixels de haut, ne pas incliner ni recolorer.

## Principes

Ils s'appuient sur les [Human Interface Guidelines](https://developer.apple.com/design/human-interface-guidelines/) d'Apple, redites avec nos mots et réduites à ce que le Wiko sait faire. Rustine n'emploie aucune icône, police ou image d'Apple.

| Principe | Ce que ça donne | À lire |
| --- | --- | --- |
| **L'orange ne coupe jamais** | Éteindre, Redémarrer et Fermer ne sont jamais le bouton orange. Le rouge ne sert que si un travail est perdu. | [Boutons](https://developer.apple.com/design/human-interface-guidelines/buttons), [Alertes](https://developer.apple.com/design/human-interface-guidelines/alerts) |
| **Rien d'important ne disparaît tout seul** | Un bandeau reste jusqu'à ce qu'on le ferme. Ensuite, une pastille près de l'heure dit qu'une alerte attend. | [Notifications](https://developer.apple.com/design/human-interface-guidelines/managing-notifications) |
| **Chacun lit à sa taille** | Trois tailles de texte, et Nuit, Jour ou Automatique pour tout le système. | [Accessibilité](https://developer.apple.com/design/human-interface-guidelines/accessibility), [Mode sombre](https://developer.apple.com/design/human-interface-guidelines/dark-mode) |
| **On voit ce qui s'ouvre** | Un chevron sur les lignes qui ouvrent un écran, un interrupteur sur celles qui agissent sur place. | [Listes](https://developer.apple.com/design/human-interface-guidelines/lists-and-tables) |
| **Ce qui a l'air de se toucher répond** | La pastille du minuteur se fait glisser. Une jauge qui se lit n'a pas de pastille. | [Curseurs](https://developer.apple.com/design/human-interface-guidelines/sliders) |
| **L'attente dit où elle en est** | La connexion Wi-Fi montre ses trois étapes. | [Progression](https://developer.apple.com/design/human-interface-guidelines/progress-indicators) |
| **On peut revenir en arrière** | Traits annulables, « Effacer » réversible, saisie gardée après un refus. | [Annuler et rétablir](https://developer.apple.com/design/human-interface-guidelines/undo-and-redo) |
| **On retrouve son travail** | Après un arrêt ou un plantage, une appli rouvre là où on l'avait laissée. | [Lancement](https://developer.apple.com/design/human-interface-guidelines/launching) |
| **Les gestes s'apprennent en les faisant** | Un conseil, une seule fois. Chaque geste garde un bouton équivalent. | [Gestes](https://developer.apple.com/design/human-interface-guidelines/gestures) |
| **Ce qui est privé le reste** | Une autorisation dit pourquoi, sans pousser vers « Autoriser ». | [Vie privée](https://developer.apple.com/design/human-interface-guidelines/privacy) |
| **La vibration a un sens, et se coupe** | Courte, liée au même événement, avec un interrupteur dans les Réglages. | [Vibrations](https://developer.apple.com/design/human-interface-guidelines/playing-haptics) |

## Couleurs

<img src="images/couleurs.png" width="720" alt="Les douze couleurs, en Nuit et en Jour">

- `fond` d'abord, puis `surface` pour les groupes. Pas plus de deux niveaux.
- `rustine` : une seule action principale par écran, et les pastilles.
- `colle` prévient, `valve` rassure, `danger` efface. Toujours avec un mot ou une icône, jamais la couleur seule.
- Les affiches de la météo et du magasin gardent leurs couleurs, de jour comme de nuit.

## Typographie

<img src="images/typographie.png" width="640" alt="Les sept styles de texte">

[Bricolage Grotesque](https://fonts.google.com/specimen/Bricolage+Grotesque) pour l'interface, Atkinson Hyperlegible Mono pour le terminal. Les deux sont libres, sous licence OFL. Les tailles sont en unités, et rien ne descend sous 14.

## Espace et toucher

| Nom | Unités | Usage |
| --- | --- | --- |
| `pas-1` | 4 | Entre deux touches du clavier |
| `pas-2` | 8 | Entre une icône et son texte |
| `pas-3` | 12 | Entre deux tuiles |
| `pas-4` | 16 | Marge des écrans, intérieur des tuiles |
| `pas-6` | 24 | Entre deux groupes |
| `pas-12` | 48 | Hauteur minimale de toute zone à toucher |
| `rayon-s` | 6 | Touches du clavier |
| `rayon-m` | 14 | Boutons, tuiles |

Les actions sont en bas, sous le pouce. Le haut de l'écran sert à lire.

## Icônes

<img src="images/icones.png" width="760" alt="Toutes les icônes, avec leur nom">

Une grille de 24, des traits de 2 à bouts ronds. Une icône d'appli ou d'état porte une seule pastille pleine, les signes de navigation n'en ont pas.

## Composants

### Bouton

<img src="images/composant-bouton.png" width="560" alt="Principal, secondaire, danger, pressé, indisponible">

Un verbe, 48 de haut. Un seul bouton orange par écran. L'état pressé inverse les couleurs, sans animation.

### Interrupteur et ligne

<img src="images/composant-interrupteur.png" width="240" alt="Activé et désactivé"> <img src="images/composant-ligne.png" width="380" alt="Trois lignes de liste">

Toute la ligne réagit au doigt. La position, le plein et le mot disent la même chose que la couleur.

### Tuile

<img src="images/composant-tuile.png" width="560" alt="Six applis de l'accueil, dont une ouverte">

Une appli sur l'accueil : 60 unités de côté, son nom dessous. La couleur est celle de sa famille : jaune pour le quotidien, bleu pour écouter et lire, rose pour jouer et créer, blanc pour le téléphone. Ouverte, sa pastille mord le coin : c'est le dessin du logo.

Le même carré de couleur, plus petit, sert dans la liste complète, la recherche et les Réglages.

### Barre d'état et en-tête

<img src="images/composant-barreetat.png" width="640" alt="Au repos, branché, batterie faible">

<img src="images/composant-entete.png" width="640" alt="Un en-tête simple, et un avec une action">

Le système dessine les deux. Si une appli se bloque, on peut toujours sortir. Le bloc gris est la place de l'encoche.

### Onglets

<img src="images/composant-onglets.png" width="420" alt="Heure, Minuteur, Chrono">

Deux ou trois noms courts. La pastille marque celui qui est choisi.

### Cadran

<img src="images/composant-cadran.png" width="320" alt="Soixante points en cercle">

Soixante points, et que des disques. D'une position à l'autre, seuls deux points et le texte changent : c'est léger à dessiner.

### Clavier

<img src="images/composant-clavier.png" width="720" alt="Le clavier du terminal et celui du texte">

AZERTY, dix touches sur la largeur de l'écran.

### Dialogue

<img src="images/fermer.png" width="220" alt="Fermer Horloge ? Le minuteur sera arrêté.">

Une question, une conséquence, deux boutons. Réservé à ce qui interrompt ou efface.

## Dessiner sur le Wiko

- 1 unité vaut 2 pixels. L'écran fait 360 par 780 unités, soit 720 par 1560 pixels.
- Cinq formes seulement : aplat, rectangle arrondi, disque, ligne à bouts ronds, texte.
- Ni ombre, ni dégradé, ni flou, ni transparence : le processeur dessine tout seul.
- Pas d'animation décorative. L'écran ne bouge que pour suivre le doigt.
- Rien d'utile sous l'encoche : 96 par 32 unités, en haut au centre.

## Le ton

- Tutoyer, en phrases courtes.
- Nommer les boutons par leur verbe : « Éteindre », pas « OK ».
- Dire ce qui s'est passé, puis quoi faire.
- Pas d'emoji, pas de point d'exclamation, pas d'excuses.

## Règles pour une appli

- Dessiner dans ses 360 par 692 unités. Le système s'occupe de l'en-tête, des alertes et de l'accueil.
- S'afficher en moins d'une seconde, même vide, puis compléter.
- Enregistrer sans demander, et dès que le système la cache.
- Suivre les couleurs et la taille de texte du système. En très grand, rien ne se coupe.
- Ne rien redessiner quand elle est cachée ou que l'écran dort.
- Se passer du réseau tant qu'il n'est pas autorisé, et dire ce qui manque.

Pour le code, voir « [Écrire une appli](https://github.com/Mister6mik/rustine#écrire-une-appli) » dans le README.
