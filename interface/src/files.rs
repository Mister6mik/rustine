//! Le dossier des fichiers reçus, partagé entre les applis que l'utilisateur choisit.
//!
//! Le premier dossier sert de porte : seul le groupe des lecteurs la passe. Le second laisse lire
//! tous ceux qui l'ont passée, et seul le groupe de Dépôt y écrit.

use std::{
    fs::{self, Permissions},
    io,
    os::unix::fs::{PermissionsExt, chown},
    path::Path,
};

use commun::contacts;

/// Groupe de ceux qui lisent, et de ceux qui écrivent. Les applis commencent à 10000.
pub const READERS: u32 = 9001;
pub const WRITERS: u32 = 9002;

/// Prépare le dossier du carnet de contacts, que ses applis lisent et écrivent.
pub fn prepare_book(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    chown(folder, Some(0), Some(contacts::GROUP))?;
    fs::set_permissions(folder, Permissions::from_mode(0o2770))
}

/// Prépare le dossier, sans toucher à ce qu'il contient.
pub fn prepare(received: &Path) -> io::Result<()> {
    let gate = received.parent().unwrap_or(received);
    fs::create_dir_all(received)?;
    // Le groupe d'abord : en changer effacerait le bit qui le transmet aux fichiers.
    chown(gate, Some(0), Some(READERS))?;
    fs::set_permissions(gate, Permissions::from_mode(0o750))?;
    chown(received, Some(0), Some(WRITERS))?;
    fs::set_permissions(received, Permissions::from_mode(0o2775))
}
