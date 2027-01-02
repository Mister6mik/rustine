//! D'où viennent les prévisions et les villes : Open-Meteo, sans compte ni clé.
//!
//! Seuls partent le nom tapé dans la recherche, puis les coordonnées de la ville choisie.

use std::{
    sync::mpsc::{self, Receiver},
    thread,
};

use reseau::{Trouble, encoded, get};
use serde::Deserialize;

use crate::forecast::Forecast;

/// Une réponse plus longue n'en est pas une.
const LIMIT: u64 = 500_000;

/// Une ville trouvée.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub admin1: String,
    #[serde(default)]
    pub country: String,
}

impl Place {
    /// De quoi distinguer deux villes du même nom : sa région et son pays.
    pub fn region(&self) -> String {
        let parts = [self.admin1.as_str(), self.country.as_str()];
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        parts.join(", ")
    }
}

/// Les deux questions posées à Open-Meteo. Les essais y répondent eux-mêmes.
#[derive(Clone, Copy)]
pub struct Source {
    pub forecast: fn(f64, f64) -> Result<Forecast, Trouble>,
    pub places: fn(&str) -> Result<Vec<Place>, Trouble>,
}

pub const OPEN_METEO: Source = Source {
    forecast: |latitude, longitude| {
        read(&format!(
            "https://api.open-meteo.com/v1/forecast?latitude={latitude}&longitude={longitude}\
             &current=temperature_2m,apparent_temperature,weather_code\
             &hourly=temperature_2m,apparent_temperature,precipitation,weather_code\
             &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset\
             &timeformat=unixtime&timezone=auto&past_days=1&forecast_days=8"
        ))
    },
    places: |name| {
        #[derive(Deserialize)]
        struct Found {
            // Absent quand rien n'est trouvé.
            #[serde(default)]
            results: Vec<Place>,
        }
        let name = encoded(name);
        read::<Found>(&format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={name}&count=10&language=fr"
        ))
        .map(|found| found.results)
    },
};

fn read<T: for<'a> Deserialize<'a>>(address: &str) -> Result<T, Trouble> {
    let body = get(address, LIMIT)?;
    serde_json::from_slice(&body).map_err(|e| Trouble::Unreachable(format!("réponse : {e}")))
}

/// Travaille dans un autre fil : l'écran ne doit pas attendre le réseau.
pub fn ask<T: Send + 'static>(
    question: impl FnOnce() -> Result<T, Trouble> + Send + 'static,
) -> Receiver<Result<T, Trouble>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        // Personne n'attend plus la réponse si l'écran a changé.
        let _ = sender.send(question());
    });
    receiver
}
