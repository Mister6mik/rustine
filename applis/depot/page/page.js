"use strict";

const $ = (id) => document.getElementById(id);
const attente = [];
let total = 0, rang = 0, occupe = false, place = Infinity;

const taille = (octets) => {
  const [valeur, unite] = octets < 1e6 ? [Math.ceil(octets / 1e3), "Ko"] : octets < 1e9 ? [octets / 1e6, "Mo"] : [octets / 1e9, "Go"];
  return `${valeur.toLocaleString("fr", { maximumFractionDigits: valeur < 10 ? 1 : 0 })} ${unite}`;
};

const ferme = () => {
  $("dedans").hidden = true;
  $("entree").hidden = false;
  $("code").value = "";
  $("code").focus();
};

// La porte du téléphone ne répond plus : il faut un nouveau code.
const perdu = (mots) => {
  attente.length = 0;
  ferme();
  $("refus").textContent = mots;
};

async function etat() {
  let reponse;
  try {
    reponse = await fetch("/etat");
  } catch {
    perdu("Le téléphone ne répond plus. Rouvre Dépôt, et recharge cette page.");
    return false;
  }
  if (!reponse.ok) return false;
  const { fichiers, place: reste } = await reponse.json();
  place = reste;
  $("liste").replaceChildren(...fichiers.map(({ nom, taille: octets }) => {
    const ligne = document.createElement("li"), lien = document.createElement("a");
    const titre = document.createElement("b"), poids = document.createElement("span");
    lien.href = `/fichier?nom=${encodeURIComponent(nom)}`;
    lien.download = nom;
    titre.textContent = nom;
    poids.textContent = taille(octets);
    lien.append(titre, poids);
    ligne.append(lien);
    return ligne;
  }));
  $("vide").hidden = fichiers.length > 0;
  $("place").textContent = `Encore ${taille(reste)} de libre.`;
  $("entree").hidden = true;
  $("dedans").hidden = false;
  return true;
}

$("entree").addEventListener("submit", (e) => e.preventDefault());
$("code").addEventListener("input", async () => {
  const code = $("code").value.replace(/\D/g, "");
  if (code.length !== 4) return;
  $("refus").textContent = "";
  let reponse;
  try {
    reponse = await fetch("/code", { method: "POST", body: code });
  } catch {
    return perdu("Le téléphone ne répond plus. Rouvre Dépôt, et recharge cette page.");
  }
  if (reponse.ok) {
    await etat();
    return;
  }
  const { essais = 0 } = await reponse.json().catch(() => ({}));
  perdu(essais > 0
    ? `Ce n'est pas le bon code. Encore ${essais} ${essais > 1 ? "essais" : "essai"}.`
    : "La porte s'est fermée. Rouvre-la sur le téléphone, avec un nouveau code.");
});

// `fetch` ne dit pas où en est un envoi : l'ancienne façon, si.
const envoyer = (fichier) => new Promise((fini) => {
  const demande = new XMLHttpRequest();
  const nom = encodeURIComponent(fichier.name);
  demande.open("PUT", `/recu?nom=${nom}&rang=${rang}&total=${total}`);
  demande.upload.onprogress = (e) => { $("barre").value = e.loaded / (e.total || 1); };
  demande.onload = () => fini(demande.status === 201 ? "" : demande.responseText || "Le téléphone a refusé ce fichier.");
  demande.onerror = () => fini("L'envoi a été coupé.");
  demande.send(fichier);
});

async function vider() {
  if (occupe) return;
  occupe = true;
  $("envoi").hidden = false;
  const ratés = [];
  while (attente.length > 0) {
    const fichier = attente.shift();
    rang += 1;
    $("ou").textContent = `${rang} sur ${total}`;
    $("quoi").textContent = fichier.name;
    $("barre").value = 0;
    const souci = fichier.size > place ? "Il n'y a plus assez de place." : await envoyer(fichier);
    if (souci) ratés.push(`${fichier.name} : ${souci}`);
    else place -= fichier.size;
  }
  occupe = false;
  total = rang = 0;
  $("envoi").hidden = true;
  $("souci").textContent = ratés.join(" ");
  if (!(await etat())) perdu("La porte s'est fermée. Rouvre-la sur le téléphone, avec un nouveau code.");
}

const ajouter = (fichiers) => {
  $("souci").textContent = "";
  attente.push(...fichiers);
  total += fichiers.length;
  if (attente.length > 0) vider();
};

$("choix").addEventListener("change", () => {
  ajouter([...$("choix").files]);
  $("choix").value = "";
});
for (const nom of ["dragover", "drop", "dragleave"]) {
  addEventListener(nom, (e) => {
    e.preventDefault();
    $("zone").classList.toggle("dessus", nom === "dragover");
  });
}
addEventListener("drop", (e) => {
  if ($("dedans").hidden) return;
  // Un dossier se dépose comme un fichier, mais ne peut pas être lu ainsi.
  const entrées = [...e.dataTransfer.items].filter((i) => i.kind === "file");
  const dossiers = entrées.some((i) => i.webkitGetAsEntry?.()?.isDirectory);
  ajouter(entrées.filter((i) => !i.webkitGetAsEntry?.()?.isDirectory).map((i) => i.getAsFile()));
  if (dossiers) $("souci").textContent = "Les dossiers ne passent pas : dépose les fichiers qu'ils contiennent.";
});

etat();
