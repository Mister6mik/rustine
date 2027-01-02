#!/usr/bin/env python3
"""Fabrique les applis du magasin et leur liste : applis/publier.py [appli]...

Une appli est dans le magasin si elle a un fichier magasin.toml. Le téléphone lit la liste sur
la branche main : une version n'est en ligne qu'une fois fusionnée. Changer `version` dans
appli.toml à chaque publication, sinon les téléphones ne verront pas la mise à jour.

Avec des noms d'applis, seules celles-là sont refabriquées : les autres restent en ligne telles
qu'elles sont.
"""

import hashlib
import json
import pathlib
import subprocess
import sys
import tempfile
import tomllib

HERE = pathlib.Path(__file__).resolve().parent
SHOP = HERE.parent / "magasin"


def publish(folder, workshop):
    about = tomllib.loads((folder / "appli.toml").read_text())
    shown = tomllib.loads((folder / "magasin.toml").read_text())
    package = workshop / f"{about['id']}-{about['version']}.rustine"
    subprocess.run([HERE / "fabriquer.sh", folder.name, package], check=True)
    data = package.read_bytes()
    return {
        "id": about["id"],
        "nom": about["nom"],
        "version": about["version"],
        "internet": about.get("internet") == "oui",
        **shown,
        "taille": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "icone": (folder / "icone.svg").read_text(),
    }


SHOP.mkdir(exist_ok=True)
wanted = sys.argv[1:]
folders = [path.parent for path in sorted(HERE.glob("*/magasin.toml"))]
if unknown := set(wanted) - {folder.name for folder in folders}:
    sys.exit(f"pas dans le magasin : {', '.join(sorted(unknown))}")
online = {}
if wanted:
    online = {app["id"]: app for app in json.loads((SHOP / "liste.json").read_text())["applis"]}
# Rien ne change dans le magasin tant que tout n'est pas fabriqué.
with tempfile.TemporaryDirectory(dir=SHOP) as workshop:
    workshop = pathlib.Path(workshop)
    built = {folder.name: publish(folder, workshop) for folder in folders if not wanted or folder.name in wanted}
    for app in built.values():
        for old in SHOP.glob(f"{app['id']}-[0-9]*.rustine"):
            old.unlink()
    for package in workshop.iterdir():
        package.rename(SHOP / package.name)
# Une appli ni demandée ni encore en ligne attend son tour.
apps = [app for folder in folders if (app := built.get(folder.name) or online.get(folder.name))]
listing = json.dumps({"format": 1, "applis": apps}, ensure_ascii=False, indent=2)
(SHOP / "liste.json").write_text(listing + "\n")
