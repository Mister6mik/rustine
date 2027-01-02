**Les SMS sont écrits, mais pas encore essayés avec une vraie carte SIM.** La puce du Wiko se réveille du premier coup et répond. Depuis la version 28, Rustine tape le code de la carte, cherche le réseau, envoie et reçoit des SMS, et l'appli Messages les montre. Tout cela marche dans un simulateur, avec une fausse puce. Ni appels ni internet mobile pour l'instant, et rien ne dit encore que les appels marcheront. Les noms sont inventés et les numéros sont réservés à la fiction.

Les dessins ci-dessous ont guidé le code. Les [vrais écrans](Ecrans.md) en diffèrent un peu : pas encore de copie des contacts de la carte SIM, de nom donné à chaque numéro, ni de photos reçues par MMS, qu'un message signale sans les ouvrir.

## Messages

Des SMS, sans RCS. Une pastille orange marque ce qui n'est pas lu.

<img src="images/messages.png" width="900" alt="L'appli Messages : la liste, avec ses onglets Messages et Contacts, puis les conversations">

## Contacts

Il y a un seul carnet, tenu par le système. Il s'ouvre par l'onglet « Contacts » de Messages et de Téléphone, et ce qu'on change dans l'une se voit dans l'autre. Chaque personne a son affiche : une couleur et une grande lettre.

<img src="images/contacts.png" width="900" alt="Le carnet dans Messages et dans Téléphone, une personne, puis ajouter, modifier, effacer et le carnet vide">

## Téléphone

La pastille est vide quand ça sonne, et se remplit quand la ligne est prise. À la première ouverture, l'appli prévient qu'il ne faut pas compter sur elle pour les urgences.

<img src="images/telephone.png" width="900" alt="L'appli Téléphone : l'avertissement, les derniers appels, le clavier, un contact et un appel en cours">

### Un appel arrive

<img src="images/appel-entrant.png" width="900" alt="Les écrans d'un appel entrant">

## La carte SIM

<img src="images/carte-sim.png" width="900" alt="Le code PIN, le code PUK, l'absence de carte SIM et les réglages du réseau mobile">

## Dans quel ordre

1. Réveiller la puce mobile et reconnaître la carte SIM. Fait, et essayé sur le Wiko sans carte.
2. Envoyer et recevoir des SMS. Le code est écrit, l'essai avec une vraie carte reste à faire.
3. Aller sur internet par le réseau mobile.
4. Passer des appels, l'étape la plus incertaine.
