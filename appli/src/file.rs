//! Fichiers remplacés d'un coup.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

/// Remplace le contenu d'un fichier. Une coupure laisse l'ancien ou le nouveau, entier.
///
/// # Errors
///
/// Si l'écriture échoue : l'ancien contenu est alors gardé.
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("nouveau");
    let mut file = File::create(&temporary)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(temporary, path)
}
