//! Une prévision, et ce qu'on en tire : le moment présent, les heures, les jours, le soleil.

use appli::icons::Icon;
use serde::{Deserialize, Serialize};

use crate::sky::Sky;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Heures montrées.
const SHOWN: usize = 24;
/// Jours montrés.
const WEEK: usize = 7;
/// En dessous, la pluie ne mouille pas, en millimètres par heure.
const WET: f32 = 0.1;

/// La réponse d'Open-Meteo, telle quelle. Une valeur peut manquer, et les dates sont en
/// secondes depuis 1970.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Forecast {
    utc_offset_seconds: i64,
    current: Current,
    hourly: Hourly,
    daily: Daily,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Current {
    time: i64,
    temperature_2m: f32,
    apparent_temperature: f32,
    weather_code: u8,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Hourly {
    time: Vec<i64>,
    temperature_2m: Vec<Option<f32>>,
    apparent_temperature: Vec<Option<f32>>,
    /// Ce qui est tombé pendant l'heure d'avant.
    precipitation: Vec<Option<f32>>,
    weather_code: Vec<Option<u8>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Daily {
    time: Vec<i64>,
    weather_code: Vec<Option<u8>>,
    temperature_2m_max: Vec<Option<f32>>,
    temperature_2m_min: Vec<Option<f32>>,
    sunrise: Vec<Option<i64>>,
    sunset: Vec<Option<i64>>,
}

/// Le temps qu'il fait.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub temperature: f32,
    pub feels: f32,
    pub sky: Sky,
}

/// Une heure à venir.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hour {
    /// De 0 à 23, à l'heure de la ville.
    pub clock: i64,
    pub temperature: f32,
    /// Ce qui tombe pendant cette heure, en millimètres, et son code.
    pub rain: f32,
    code: u8,
    /// Elle commence après minuit.
    tomorrow: bool,
}

/// Un jour à venir.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    pub name: &'static str,
    pub sky: Sky,
    pub low: f32,
    pub high: f32,
}

/// Le soleil, ou la nuit : d'une heure à l'autre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sun {
    pub night: bool,
    pub start: i64,
    pub end: i64,
}

impl Forecast {
    /// Heure de la ville, par exemple « 08:24 ».
    pub fn clock(&self, time: i64) -> String {
        let local = self.local(time);
        let minutes = local.rem_euclid(HOUR) / 60;
        format!("{:02}:{minutes:02}", local.rem_euclid(DAY) / HOUR)
    }

    fn local(&self, time: i64) -> i64 {
        time.saturating_add(self.utc_offset_seconds)
    }

    /// Rang de l'heure en cours. `None` si la prévision est finie.
    fn index(&self, now: i64) -> Option<usize> {
        let after = self.hourly.time.iter().position(|time| *time > now)?;
        after.checked_sub(1)
    }

    pub fn sun(&self, now: i64) -> Option<Sun> {
        let known = |times: &[Option<i64>]| -> Vec<i64> {
            // Là où le soleil ne se couche pas, la valeur manque, ou vaut 0.
            times.iter().flatten().copied().filter(|t| *t > 0).collect()
        };
        let (rises, sets) = (known(&self.daily.sunrise), known(&self.daily.sunset));
        let last = |times: &[i64]| times.iter().copied().filter(|t| *t <= now).max();
        let next = |times: &[i64]| times.iter().copied().filter(|t| *t > now).min();
        let day = Sun {
            night: false,
            start: last(&rises).unwrap_or(0),
            end: next(&sets)?,
        };
        let night = Sun {
            night: true,
            start: last(&sets).unwrap_or(0),
            end: next(&rises)?,
        };
        let sun = if day.end < night.end { day } else { night };
        (sun.start > 0 && sun.end - sun.start < DAY).then_some(sun)
    }

    fn is_night(&self, now: i64) -> bool {
        self.sun(now).is_some_and(|sun| sun.night)
    }

    /// Le temps maintenant, mesuré à l'instant ou prévu plus tôt.
    pub fn moment(&self, now: i64) -> Option<Moment> {
        let night = self.is_night(now);
        if (now - self.current.time).abs() < HOUR {
            return Some(Moment {
                temperature: self.current.temperature_2m,
                feels: self.current.apparent_temperature,
                sky: Sky::new(self.current.weather_code, night),
            });
        }
        let index = self.index(now)?;
        let code = value(&self.hourly.weather_code, index)?;
        Some(Moment {
            temperature: value(&self.hourly.temperature_2m, index)?,
            feels: value(&self.hourly.apparent_temperature, index)?,
            sky: Sky::new(code, night),
        })
    }

    /// Les 24 heures à venir, à partir de celle en cours. Moins si la prévision s'arrête.
    pub fn hours(&self, now: i64) -> Vec<Hour> {
        let Some(first) = self.index(now) else {
            return Vec::new();
        };
        let today = self.local(now).div_euclid(DAY);
        let hours = (first..first + SHOWN).map_while(|index| {
            let local = self.local(*self.hourly.time.get(index)?);
            Some(Hour {
                clock: local.rem_euclid(DAY) / HOUR,
                temperature: value(&self.hourly.temperature_2m, index)?,
                // Le total de cette heure est écrit à l'heure suivante.
                rain: value(&self.hourly.precipitation, index + 1).unwrap_or(0.0),
                code: value(&self.hourly.weather_code, index + 1).unwrap_or(0),
                tomorrow: local.div_euclid(DAY) > today,
            })
        });
        hours.collect()
    }

    /// Les 7 jours à venir, à partir d'aujourd'hui.
    pub fn days(&self, now: i64) -> Vec<Day> {
        const NAMES: [&str; 7] = ["Lun.", "Mar.", "Mer.", "Jeu.", "Ven.", "Sam.", "Dim."];
        let today = self.local(now).div_euclid(DAY);
        let days = self.daily.time.iter().enumerate().filter_map(|(i, time)| {
            // Midi : que minuit soit compté ici ou à Greenwich, c'est le même jour.
            let date = self.local(*time + DAY / 2).div_euclid(DAY);
            // Le 1er janvier 1970 était un jeudi.
            let weekday = usize::try_from((date + 3).rem_euclid(7)).ok()?;
            Some(Day {
                name: if date == today {
                    "Auj."
                } else {
                    NAMES.get(weekday).filter(|_| date > today)?
                },
                sky: Sky::new(value(&self.daily.weather_code, i)?, false),
                low: value(&self.daily.temperature_2m_min, i)?,
                high: value(&self.daily.temperature_2m_max, i)?,
            })
        });
        days.take(WEEK).collect()
    }

    /// Le prochain changement, en une phrase, et son icône.
    pub fn news(&self, now: i64) -> Option<(Icon, String)> {
        let hours = self.hours(now);
        let first = hours.first()?;
        let wet = |hour: &Hour| hour.rain >= WET;
        let at = |hour: &Hour| format!("{} h", hour.clock);
        if let Some(start) = hours.iter().position(wet) {
            let rainy = hours.get(start)?;
            let end = hours.iter().skip(start).find(|hour| !wet(hour));
            let sky = Sky::new(rainy.code, false);
            let name = match sky {
                Sky::Snow | Sky::Storm => sky.name(),
                _ => Sky::Rain.name(),
            };
            let sentence = match (start, end) {
                (0, Some(end)) => format!("Accalmie vers {}", at(end)),
                (0, None) => format!("{name} pendant 24 heures"),
                (_, end) => {
                    let day = if rainy.tomorrow { "demain " } else { "" };
                    let start = at(rainy);
                    end.map_or_else(
                        || format!("{name} {day}à partir de {start}"),
                        |end| format!("{name} {day}de {start} à {}", at(end)),
                    )
                }
            };
            let icon = match sky {
                Sky::Snow | Sky::Storm => sky.icon(),
                _ => Sky::Rain.icon(),
            };
            return Some((icon, sentence));
        }
        let freezes = |hour: &&Hour| hour.temperature <= 0.0;
        if freezes(&first) {
            let sentence = hours.iter().find(|hour| !freezes(hour)).map_or_else(
                || "Il gèle toute la journée".to_owned(),
                |end| format!("Il gèle jusqu'à {}", at(end)),
            );
            return Some((Sky::Snow.icon(), sentence));
        }
        if let Some(cold) = hours.iter().take(12).find(freezes) {
            let sentence = format!("Il gèle à partir de {}", at(cold));
            return Some((Sky::Snow.icon(), sentence));
        }
        let sentence = if first.clock < 18 {
            "Pas de pluie aujourd'hui"
        } else {
            "Pas de pluie cette nuit"
        };
        let sky = self.moment(now)?.sky;
        Some((sky.icon(), sentence.to_owned()))
    }
}

fn value<T: Copy>(values: &[Option<T>], index: usize) -> Option<T> {
    values.get(index).copied().flatten()
}

/// Une température à lire : « −2° ».
pub fn degrees(temperature: f32) -> String {
    let rounded = temperature.round();
    let sign = if rounded < 0.0 { "−" } else { "" };
    format!("{sign}{:.0}°", rounded.abs())
}

#[cfg(test)]
pub mod tests {
    use std::f32::consts::TAU;

    use super::*;

    /// 1er janvier 2027, 16:10 à Paris.
    pub const NOW: i64 = 1_798_816_200;
    const MIDNIGHT: i64 = 1_798_758_000;

    /// Une ville inventée : `rain` dit ce qui tombe à chaque heure du jour de l'essai.
    pub fn invented(code: u8, warmth: f32, rain: fn(i64) -> f32) -> Forecast {
        #[allow(clippy::cast_precision_loss)]
        let wave = |hour: i64| (TAU * (hour - 15) as f32 / 24.0).cos();
        let hours = || (-24..8 * 24).map(|hour| (hour, MIDNIGHT + hour * HOUR));
        let days = || -1..8;
        let warm = |hour: i64| warmth + 3.5 * wave(hour);
        Forecast {
            utc_offset_seconds: HOUR,
            current: Current {
                time: NOW - 600,
                temperature_2m: warm(16),
                apparent_temperature: warm(16) - 3.0,
                weather_code: code,
            },
            hourly: Hourly {
                time: hours().map(|(_, time)| time).collect(),
                temperature_2m: hours().map(|(hour, _)| Some(warm(hour))).collect(),
                apparent_temperature: hours().map(|(hour, _)| Some(warm(hour) - 3.0)).collect(),
                precipitation: hours().map(|(hour, _)| Some(rain(hour - 1))).collect(),
                weather_code: hours().map(|_| Some(code)).collect(),
            },
            daily: Daily {
                time: days().map(|day| MIDNIGHT + day * DAY).collect(),
                weather_code: [3, code, 61, 3, 0, 73, 45, 2, 95].map(Some).into(),
                temperature_2m_max: [6.0, 8.0, 7.0, 6.0, 5.0, 1.0, 4.0, 9.0, 9.0]
                    .map(Some)
                    .into(),
                temperature_2m_min: [1.0, 1.0, 3.0, 2.0, -2.0, -3.0, -1.0, 2.0, 2.0]
                    .map(Some)
                    .into(),
                sunrise: days()
                    .map(|day| Some(MIDNIGHT + day * DAY + 8 * HOUR + 1440))
                    .collect(),
                sunset: days()
                    .map(|day| Some(MIDNIGHT + day * DAY + 17 * HOUR + 420))
                    .collect(),
            },
        }
    }

    pub fn evening(hour: i64) -> f32 {
        match hour {
            19 => 1.0,
            20 => 3.0,
            21 => 1.5,
            _ => 0.0,
        }
    }

    fn sentence(forecast: &Forecast, now: i64) -> String {
        forecast.news(now).map_or(String::new(), |news| news.1)
    }

    #[test]
    fn says_what_changes_next() {
        let rain = invented(2, 4.5, evening);
        assert_eq!(sentence(&rain, NOW), "Pluie de 19 h à 22 h");
        assert_eq!(sentence(&rain, NOW + 4 * HOUR), "Accalmie vers 22 h");
        let dry = invented(2, 4.5, |_| 0.0);
        assert_eq!(sentence(&dry, NOW), "Pas de pluie aujourd'hui");
        assert_eq!(sentence(&dry, NOW + 3 * HOUR), "Pas de pluie cette nuit");
        let snow = invented(73, 0.0, |hour| if hour == 34 { 1.0 } else { 0.0 });
        assert_eq!(sentence(&snow, NOW), "Neige demain de 10 h à 11 h");
        let wet = invented(61, 9.0, |_| 1.0);
        assert_eq!(sentence(&wet, NOW), "Pluie pendant 24 heures");
        let later = invented(61, 9.0, |hour| if hour > 30 { 1.0 } else { 0.0 });
        assert_eq!(sentence(&later, NOW), "Pluie demain à partir de 7 h");
        let cold = invented(0, -1.0, |_| 0.0);
        assert_eq!(sentence(&cold, NOW), "Il gèle à partir de 20 h");
        assert_eq!(sentence(&cold, NOW + 6 * HOUR), "Il gèle jusqu'à 11 h");
        let frozen = invented(0, -9.0, |_| 0.0);
        assert_eq!(sentence(&frozen, NOW), "Il gèle toute la journée");
    }

    #[test]
    fn follows_the_sun_and_the_calendar() {
        let forecast = invented(0, 4.5, |_| 0.0);
        let sun = forecast.sun(NOW);
        let sun = sun.map(|sun| {
            (
                sun.night,
                forecast.clock(sun.start),
                forecast.clock(sun.end),
            )
        });
        assert_eq!(sun, Some((false, "08:24".to_owned(), "17:07".to_owned())));
        // Après minuit, la nuit a commencé la veille.
        for hours in [4, 12] {
            let sun = forecast.sun(NOW + hours * HOUR);
            let sun = sun.map(|sun| (sun.night, sun.end - sun.start));
            assert_eq!(sun, Some((true, 15 * HOUR + 1020)));
        }
        let names = |now| -> Vec<_> { forecast.days(now).iter().map(|day| day.name).collect() };
        let week = ["Auj.", "Sam.", "Dim.", "Lun.", "Mar.", "Mer.", "Jeu."];
        assert_eq!(names(NOW), week);
        assert_eq!(names(NOW + DAY).first_chunk(), Some(&["Auj.", "Dim."]));
        assert_eq!(forecast.hours(NOW).len(), 24);
        assert!(forecast.moment(NOW + 30 * DAY).is_none());
    }

    #[test]
    fn reads_the_documented_answer() -> serde_json::Result<()> {
        // Une valeur absente, et des champs en plus.
        let forecast: Forecast = serde_json::from_str(
            r#"{"latitude":1.5,"utc_offset_seconds":3600,"timezone":"Europe/Paris",
            "current_units":{"time":"unixtime"},
            "current":{"time":1798815600,"interval":900,"temperature_2m":6.2,
                "apparent_temperature":3.0,"weather_code":2},
            "hourly":{"time":[1798812000,1798815600,1798819200],"temperature_2m":[7.0,6.2,null],
                "apparent_temperature":[4.0,3.0,null],"precipitation":[0.0,0.0,0.4],
                "weather_code":[2,2,61]},
            "daily":{"time":[1798758000],"weather_code":[61],"temperature_2m_max":[8.1],
                "temperature_2m_min":[1.2],"sunrise":[1798788240],"sunset":[1798819620]}}"#,
        )?;
        assert_eq!(forecast.hours(NOW).len(), 1);
        assert_eq!(forecast.days(NOW).len(), 1);
        let again: Forecast = serde_json::from_str(&serde_json::to_string(&forecast)?)?;
        assert_eq!(again, forecast);
        Ok(())
    }

    #[test]
    fn temperatures_read_well() {
        let found = [-0.4, -1.6, 24.5].map(degrees);
        assert_eq!(found, ["0°", "−2°", "25°"]);
    }
}
