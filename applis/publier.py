#!/usr/bin/env python3
"""Fabrique les applis du magasin et leur liste : applis/publier.py

Une appli est dans le magasin si elle a un fichier magasin.toml. Le téléphone lit la liste sur
la branche main : une version n'est en ligne qu'une fois fusionnée. Changer `version` dans
appli.toml à chaque publication, sinon les téléphones ne verront pas la mise à jour.
"""

import hashlib
import json
import pathlib
import subprocess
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
# Rien ne change dans le magasin tant que tout n'est pas fabriqué.
with tempfile.TemporaryDirectory(dir=SHOP) as workshop:
    workshop = pathlib.Path(workshop)
    apps = [publish(path.parent, workshop) for path in sorted(HERE.glob("*/magasin.toml"))]
    for app in apps:
        for old in SHOP.glob(f"{app['id']}-[0-9]*.rustine"):
            old.unlink()
    for package in workshop.iterdir():
        package.rename(SHOP / package.name)
listing = json.dumps({"format": 1, "applis": apps}, ensure_ascii=False, indent=2)
(SHOP / "liste.json").write_text(listing + "\n")
