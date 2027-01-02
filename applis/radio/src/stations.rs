//! Les postes gardés, et leur fichier.

use std::{fs, io, path::PathBuf};

use appli::file;
use serde::{Deserialize, Serialize};

/// Postes gardés au plus : au-delà, la réglette serait trop serrée pour le doigt.
pub const MOST: usize = 12;

/// Un poste de radio.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Station {
    pub name: String,
    pub address: String,
    /// Son genre, et son pays s'il est loin.
    pub about: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
struct Kept {
    chosen: usize,
    stations: Vec<Station>,
}

#[derive(Debug)]
pub struct Stations {
    path: PathBuf,
    kept: Kept,
}

impl Stations {
    pub fn open(path: PathBuf) -> Self {
        // Un fichier absent ou abîmé : on repart sans poste.
        let text = fs::read(&path).unwrap_or_default();
        let kept = serde_json::from_slice(&text).unwrap_or_default();
        Self { path, kept }
    }

    fn save(&self) {
        let text = serde_json::to_vec(&self.kept).map_err(io::Error::from);
        if let Err(e) = text.and_then(|text| file::replace(&self.path, &text)) {
            eprintln!("postes : {e}");
        }
    }

    pub fn all(&self) -> &[Station] {
        &self.kept.stations
    }

    pub fn is_full(&self) -> bool {
        self.all().len() >= MOST
    }

    pub fn index(&self) -> usize {
        self.kept.chosen
    }

    pub fn chosen(&self) -> Option<&Station> {
        self.all().get(self.kept.chosen)
    }

    pub fn choose(&mut self, index: usize) {
        self.kept.chosen = index.min(self.all().len().saturating_sub(1));
        self.save();
    }

    /// Le voisin de droite ou de gauche. Après le dernier vient le premier.
    pub fn step(&mut self, forward: bool) {
        let count = self.all().len().max(1);
        let by = if forward { 1 } else { count - 1 };
        self.choose((self.kept.chosen + by) % count);
    }

    /// Garde un poste et le choisit. Un poste déjà là est seulement choisi.
    pub fn add(&mut self, station: Station) {
        let same = |kept: &Station| kept.address == station.address;
        let index = self.all().iter().position(same).unwrap_or_else(|| {
            self.kept.stations.truncate(MOST - 1);
            self.kept.stations.push(station);
            self.all().len() - 1
        });
        self.choose(index);
    }

    /// Retire un poste. Renvoie vrai si c'était celui qu'on écoute.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.all().len() {
            return false;
        }
        self.kept.stations.remove(index);
        let chosen = self.kept.chosen;
        self.choose(if index < chosen { chosen - 1 } else { chosen });
        index == chosen
    }
}
