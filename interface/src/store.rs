//! Ce que le magasin demande : installer ou retirer une appli.
//!
//! Le magasin télécharge, mais ne décide de rien. L'interface pose les questions avec ses propres
//! mots, relit le paquet, puis fait le travail.

use std::{io, path::Path};

use appli::{
    dialog::{Answer, Dialog},
    icons,
    protocol::{LONGEST_ORIGIN, STORE, Wanted},
    widgets::Kind,
};
use paquet::{Package as Archive, host};

use crate::packages::{self, Package};

const CANCEL: Answer = Answer::new("Annuler");

/// Un changement prêt à être fait.
pub enum Change {
    Install {
        package: Box<Archive>,
        origin: String,
    },
    /// Retirer une appli, et garder ou non ses fichiers.
    Remove { package: Package, keep: bool },
}

impl Change {
    /// Identifiant et nom de l'appli qui change.
    pub fn target(&self) -> (&str, &str) {
        match self {
            Self::Install { package, .. } => (&package.manifest.id, &package.manifest.name),
            Self::Remove { package, .. } => (&package.id, &package.name),
        }
    }

    /// Fait le changement dans ces dossiers : celui des applis, et celui de leurs fichiers.
    /// Renvoie vrai si l'appli doit redemander internet.
    pub fn apply(&self, folder: &Path, data: &Path) -> io::Result<bool> {
        match self {
            Self::Install { package, origin } => {
                let id = &package.manifest.id;
                let new = !folder.join(id).exists();
                if new {
                    packages::claim_data(id, origin, data)?;
                }
                packages::write_in(package, origin, folder)?;
                Ok(new && origin != STORE)
            }
            Self::Remove { package, keep } => {
                packages::remove(package, *keep, folder, data)?;
                Ok(true)
            }
        }
    }
}

/// L'appli que ce nouveau venu remplacerait, ou pourquoi il est refusé : ni l'identifiant ni le
/// nom d'une autre appli ne se prennent.
fn replaced<'a>(
    (id, name): (&str, &str),
    origin: &str,
    mut known: impl Iterator<Item = &'a Package>,
) -> Result<Option<&'a Package>, &'static str> {
    let old = known.find(|old| old.id == id || old.name == name);
    let Some(old) = old else {
        return Ok(None);
    };
    if old.id != id || old.is_system() || old.origin != origin {
        return Err("une autre appli utilise deja ce nom");
    }
    Ok(Some(old))
}

/// La question à poser avant de télécharger une appli de la liste. Aucune pour une mise à jour,
/// sauf si elle se met à demander internet.
pub fn ask<'a>(
    wanted: &Wanted,
    known: impl Iterator<Item = &'a Package>,
) -> Result<Option<Dialog>, &'static str> {
    let name = &wanted.name;
    let long = !(1..=20).contains(&name.chars().count());
    if !paquet::is_valid_id(&wanted.id) || long || name.contains(char::is_control) {
        return Err("appli mal decrite");
    }
    let (question, detail, verb) = match replaced((&wanted.id, name), STORE, known)? {
        Some(old) if old.internet || !wanted.internet => return Ok(None),
        Some(_) => (
            format!("Mettre à jour {name} ?"),
            "La nouvelle version pourra te demander internet.".to_owned(),
            "Mettre à jour",
        ),
        None => (
            format!("Installer {name} ?"),
            format!(
                "Elle vient de la liste de Rustine et prend {}.",
                appli::units::size(wanted.size)
            ),
            "Installer",
        ),
    };
    let answers = [CANCEL, Answer::new(verb).kind(Kind::Main)];
    Ok(Some(Dialog::new(&question, &detail, answers)))
}

/// Prépare une installation, et la question à poser s'il en faut une. Une appli de la liste doit
/// être celle que l'utilisateur a acceptée : `agreed`.
pub fn install<'a>(
    package: Archive,
    origin: String,
    agreed: Option<&Wanted>,
    known: impl Iterator<Item = &'a Package>,
) -> Result<(Change, Option<Dialog>), &'static str> {
    let manifest = &package.manifest;
    let (name, version) = (&manifest.name, &manifest.version);
    let old = replaced((&manifest.id, name), &origin, known)?;
    let dialog = if origin == STORE {
        let agreed = agreed.ok_or("installation sans accord")?;
        let same = agreed.id == manifest.id && agreed.name == *name;
        if !same || (manifest.internet && !agreed.internet) {
            return Err("ce n'est pas l'appli acceptee");
        }
        None
    } else {
        let host = host(&origin).filter(|_| origin.len() <= LONGEST_ORIGIN);
        let host = host.ok_or("origine incorrecte")?;
        let unknown = format!("Elle vient de {host}. Personne ne l'a vérifiée.");
        // Aucune réponse n'est mise en avant.
        Some(match old {
            None => Dialog::new(
                &format!("Installer {name} ?"),
                &unknown,
                [CANCEL, Answer::new("Installer")],
            ),
            Some(old) => Dialog::new(
                &format!("Mettre à jour {name} ?"),
                &format!("Version {}, puis {version}. {unknown}", old.version),
                [CANCEL, Answer::new("Mettre à jour")],
            ),
        })
    };
    let package = Box::new(package);
    Ok((Change::Install { package, origin }, dialog))
}

/// Prépare un retrait : la question, et le changement que fait chaque réponse. `files` est la
/// place prise par les fichiers de l'appli.
pub fn remove<'a>(
    id: &str,
    files: u64,
    mut known: impl Iterator<Item = &'a Package>,
) -> Result<(Dialog, Vec<Option<Change>>), &'static str> {
    let package = known.find(|package| package.id == id);
    let package = package.ok_or("appli inconnue")?;
    if package.is_system() {
        return Err("appli livree avec Rustine");
    }
    let change = |keep| {
        Some(Change::Remove {
            package: package.clone(),
            keep,
        })
    };
    let question = format!("Retirer {} ?", package.name);
    Ok(if files == 0 {
        let answers = [CANCEL, Answer::new("Retirer")];
        let detail = "Elle n'a rien enregistré.";
        (
            Dialog::new(&question, detail, answers),
            vec![None, change(false)],
        )
    } else {
        let answers = [
            Answer::new("Retirer, garder ses fichiers"),
            Answer::new("Retirer et tout effacer")
                .kind(Kind::Danger)
                .icon(icons::ALERT),
            CANCEL,
        ];
        let detail = "Tu peux garder ses fichiers pour une prochaine fois.";
        (
            Dialog::new(&question, detail, answers),
            vec![change(true), change(false), None],
        )
    })
}

#[cfg(test)]
pub mod tests {
    use std::{env, fs, process};

    use paquet::samples::{self, SVG, TOML, tar};

    use super::*;

    const WEB: &str = "https://example.org/essai.rustine";

    pub fn archive(version: &str, more: &str) -> io::Result<Archive> {
        let toml = TOML.replace("\"1\"", &format!("\"{version}\"")) + more;
        let files = [
            (paquet::MANIFEST, toml.as_bytes()),
            (paquet::ICON, SVG.as_bytes()),
            (paquet::PROGRAM, &samples::program()),
        ];
        Archive::read(tar(&files).as_slice())
    }

    pub fn wanted(internet: bool) -> Wanted {
        Wanted {
            id: "essai".to_owned(),
            name: "Essai d'appli".to_owned(),
            size: 1_234_567,
            internet,
        }
    }

    #[test]
    fn kept_files_only_go_back_to_their_owner() -> io::Result<()> {
        let root = env::temp_dir().join(format!("rustine-magasin-{}", process::id()));
        let (folder, data) = (root.join("applis"), root.join("donnees"));
        fs::create_dir_all(&folder)?;
        let secret = data.join("essai/secret");
        let keep = || {
            fs::create_dir_all(data.join("essai"))?;
            fs::write(&secret, "à moi")
        };
        let put = |version, origin: &str| {
            let known = packages::list(&folder);
            let agreed = wanted(false);
            let found = install(
                archive(version, "")?,
                origin.to_owned(),
                Some(&agreed),
                known.iter(),
            );
            found.map_err(io::Error::other)?.0.apply(&folder, &data)
        };
        let take = |answer: usize| {
            let known = packages::list(&folder);
            let (_, changes) = remove("essai", 1, known.iter()).map_err(io::Error::other)?;
            let change = changes.into_iter().nth(answer).flatten();
            let change = change.ok_or_else(|| io::Error::other("rien à faire"))?;
            change.apply(&folder, &data)
        };
        // La calculatrice et la météo étaient livrées avec Rustine : leurs fichiers reviennent à
        // celles du magasin, pas à une inconnue.
        keep()?;
        assert!(!put("1", STORE)?);
        assert!(secret.exists());
        // D'ailleurs, le même identifiant est refusé.
        assert!(put("2", WEB).is_err());
        take(0)?;
        assert!(secret.exists() && packages::list(&folder).is_empty());
        assert!(!put("1", STORE)?);
        assert!(secret.exists());
        take(0)?;
        assert!(put("1", WEB)?);
        assert!(!secret.exists());

        // Une mise à jour garde tout, et un retrait complet ne laisse rien.
        keep()?;
        assert!(!put("2", WEB)?);
        assert!(secret.exists());
        let found = packages::list(&folder);
        let found: Vec<_> = found.iter().map(|p| (&*p.version, &*p.origin)).collect();
        assert_eq!(found, [("2", WEB)]);
        take(1)?;
        assert_eq!(fs::read_dir(&data)?.count(), 0);
        fs::remove_dir_all(root)
    }

    #[test]
    fn impostors_and_strange_origins_are_refused() -> io::Result<()> {
        let refused = |origin: &str, known: &[Package]| {
            archive("1", "").map(|found| {
                let agreed = wanted(false);
                install(found, origin.to_owned(), Some(&agreed), known.iter()).is_err()
            })
        };
        assert!(!refused(WEB, &[])? && !refused(STORE, &[])?);
        let long = format!("https://example.org/{}", "a".repeat(LONGEST_ORIGIN));
        for origin in [
            "",
            "http://example.org/a",
            "magasin ",
            "https://a\nb",
            &long,
        ] {
            assert!(refused(origin, &[])?, "{origin:?}");
        }
        // Ni l'identifiant ni le nom d'une appli de Rustine.
        for (id, name) in [("essai", "Autre"), ("autre", "Essai d'appli")] {
            let known = [Package::invented(id, name)];
            assert!(refused(WEB, &known)? && refused(STORE, &known)?);
            assert!(ask(&wanted(false), known.iter()).is_err());
        }
        let system = [Package::invented("autre", "Autre")];
        assert!(remove("autre", 0, system.iter()).is_err());
        assert!(remove("../etc", 0, [].iter()).is_err());
        Ok(())
    }

    #[test]
    fn a_listed_app_must_be_the_one_agreed() -> io::Result<()> {
        let fine = |agreed: Option<&Wanted>, more: &str| {
            archive("1", more)
                .map(|found| install(found, STORE.to_owned(), agreed, [].iter()).is_ok())
        };
        assert!(fine(Some(&wanted(false)), "")?);
        assert!(!fine(None, "")?);
        let other = Wanted {
            id: "autre".to_owned(),
            ..wanted(false)
        };
        assert!(!fine(Some(&other), "")?);
        // Elle demande internet, et la question ne le disait pas.
        let online = "internet = \"oui\"";
        assert!(!fine(Some(&wanted(false)), online)?);
        assert!(fine(Some(&wanted(true)), online)?);

        // Une mise à jour ne pose pas de question, sauf si elle se met à demander internet.
        let mut old = Package::installed("essai", "Essai d'appli", STORE);
        old.internet = false;
        let old = [old];
        assert!(matches!(ask(&wanted(false), old.iter()), Ok(None)));
        assert!(matches!(ask(&wanted(true), old.iter()), Ok(Some(_))));
        assert!(matches!(ask(&wanted(false), [].iter()), Ok(Some(_))));
        Ok(())
    }
}
