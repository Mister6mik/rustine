//! Ce qui mérite une alerte : batterie presque vide, Wi-Fi perdu.

use std::time::{Duration, Instant};

use appli::{
    clock::Clock,
    icons::{self, Icon},
};
use commun::wifi;

use crate::{
    alerts::{Alert, Alerts, Remedy},
    phone::Phone,
    version_page::now,
};

/// Charge qui déclenche l'alerte, et charge qui la fait oublier.
const LOW: u32 = 15;
const ENOUGH: u32 = 20;
/// Un Wi-Fi absent moins longtemps que cela ne dérange personne.
const LOST: Duration = Duration::from_secs(30);
/// Luminosité proposée pour économiser la batterie.
pub const THRIFTY: u8 = 64;

const BATTERY: &str = "batterie";
const WIFI: &str = "wifi";
const ALARM: &str = "charge";
/// Un réveil dans moins de temps que cela a besoin d'une batterie qui tienne jusque-là.
const NIGHT: i64 = 10;
/// Charge prudente pour tenir jusqu'au réveil : une marge, et tant par heure. À ajuster quand
/// une vraie nuit aura été mesurée.
const SPARE: i64 = 10;
const HOURLY: i64 = 4;

/// Mémoire de ce qui est déjà dit.
#[derive(Debug, Default)]
pub struct Watch {
    /// Charge de la dernière alerte, tant que le téléphone n'est pas rechargé.
    low: Option<u32>,
    /// Le Wi-Fi était connecté.
    connected: bool,
    lost: Option<Instant>,
    /// La perte du Wi-Fi est dite.
    told: bool,
    /// Réveil dont on a déjà dit que la batterie ne l'atteindrait peut-être pas.
    doubtful: Option<i64>,
}

impl Watch {
    /// À appeler après chaque relevé. Renvoie vrai si un bandeau apparaît.
    pub fn look(&mut self, phone: &Phone, alerts: &mut Alerts) -> bool {
        self.wifi(phone, alerts);
        // Les deux ne font qu'un bandeau : le second remplace le premier.
        self.alarm(phone, alerts, now()) | self.battery(phone, alerts)
    }

    /// Prévient le soir, écran allumé, que la batterie ne tiendra peut-être pas la nuit.
    fn alarm(&mut self, phone: &Phone, alerts: &mut Alerts, now: i64) -> bool {
        let Some(battery) = &phone.status.battery else {
            return false;
        };
        if battery.charging {
            alerts.clear(ALARM);
            self.doubtful = None;
            return false;
        }
        let Some(ring) = phone.alarms.next() else {
            alerts.clear(ALARM);
            return false;
        };
        let hours = (ring.at - now + 3599) / 3600;
        let enough = i64::from(battery.percent) >= SPARE + HOURLY * hours;
        if enough || hours > NIGHT || self.doubtful == Some(ring.at) || phone.is_asleep() {
            return false;
        }
        self.doubtful = Some(ring.at);
        let detail = format!("{}\u{a0}%", battery.percent);
        let alert = alert(phone, ALARM, icons::BATTERY, "Batterie", detail);
        let hour = Clock::at(ring.at).time();
        alerts.announce(alert, &format!("À brancher, pour sonner à {hour}"), None);
        true
    }

    fn battery(&mut self, phone: &Phone, alerts: &mut Alerts) -> bool {
        let Some(battery) = &phone.status.battery else {
            return false;
        };
        if battery.charging || battery.percent > ENOUGH {
            self.low = None;
            alerts.clear(BATTERY);
            return false;
        }
        let percent = battery.percent;
        if (percent > LOW && self.low.is_none()) || self.low == Some(percent) {
            return false;
        }
        let detail = format!("{percent}\u{a0}%");
        let alert = alert(phone, BATTERY, icons::BATTERY, "Batterie faible", detail);
        if self.low.replace(percent).is_some() {
            alerts.update(alert);
            return false;
        }
        let remedy = (phone.brightness() > THRIFTY).then_some(Remedy::Dim);
        alerts.announce(alert, "À brancher bientôt", remedy);
        true
    }

    fn wifi(&mut self, phone: &Phone, alerts: &mut Alerts) {
        match phone.wifi.as_ref().map(|state| state.phase) {
            Some(wifi::Phase::Connected) => {
                *self = Self {
                    connected: true,
                    low: self.low,
                    doubtful: self.doubtful,
                    ..Self::default()
                };
                alerts.clear(WIFI);
            }
            // Éteint exprès, ou service absent.
            None | Some(wifi::Phase::Off) => {
                self.connected = false;
                self.lost = None;
                alerts.clear(WIFI);
            }
            Some(_) if self.connected && !self.told => {
                let since = *self.lost.get_or_insert_with(Instant::now);
                if since.elapsed() >= LOST {
                    self.told = true;
                    let detail = "Le réseau ne répond plus".to_owned();
                    alerts.add(alert(phone, WIFI, icons::WIFI, "Wi-Fi perdu", detail));
                }
            }
            Some(_) => {}
        }
    }
}

/// Une alerte à l'heure qu'il est.
pub fn alert(phone: &Phone, key: &str, icon: Icon, title: &str, detail: String) -> Alert {
    Alert {
        key: key.to_owned(),
        icon,
        title: title.to_owned(),
        detail,
        time: phone.status.clock.time(),
    }
}

#[cfg(test)]
mod tests {
    use commun::Reading;

    use super::*;

    #[test]
    fn a_low_battery_is_told_once_until_it_is_charged() {
        let (mut watch, mut alerts) = (Watch::default(), Alerts::default());
        let mut phone = Phone::default();
        let mut tell = |alerts: &mut Alerts, percent, charging| {
            phone.status.battery = Some(Reading {
                percent,
                estimated: false,
                charging,
                microvolts: None,
            });
            watch.look(&phone, alerts)
        };
        assert!(!tell(&mut alerts, 16, false));
        assert!(tell(&mut alerts, 15, false));
        assert!(!tell(&mut alerts, 14, false));
        let detail = alerts.banner().map(|urgent| urgent.alert.detail.clone());
        assert_eq!(detail.as_deref(), Some("14\u{a0}%"));
        alerts.dismiss(false);
        alerts.clear_all();
        assert!(!tell(&mut alerts, 13, false), "déjà dit");
        assert_eq!(alerts.unread(), 0);
        assert!(!tell(&mut alerts, 13, true));
        assert!(tell(&mut alerts, 13, false));
        assert!(!tell(&mut alerts, 13, true));
        assert!(alerts.banner().is_none(), "la cause a disparu");
    }

    #[test]
    fn a_night_too_long_for_the_battery_is_told_once() {
        use appli::alarm::Alarm;
        const MORNING: i64 = 1_798_870_500; // samedi 2 janvier 2027, 07:15
        let (mut watch, mut alerts) = (Watch::default(), Alerts::default());
        let mut phone = Phone::default();
        let alarm = Alarm {
            once: MORNING,
            ..Alarm::default()
        };
        phone.alarms.set(vec![alarm], 0);
        let mut tell = |hours: i64, percent, charging| {
            phone.status.battery = Some(Reading {
                percent,
                estimated: false,
                charging,
                microvolts: None,
            });
            watch.alarm(&phone, &mut alerts, MORNING - hours * 3600)
        };
        assert!(!tell(12, 20, false), "trop tôt");
        assert!(!tell(8, 42, false), "elle tiendra");
        assert!(!tell(8, 30, true));
        assert!(tell(8, 41, false));
        assert!(!tell(7, 30, false), "déjà dit");
    }

    #[test]
    fn a_lost_network_is_told_after_a_while() {
        let (mut watch, mut alerts) = (Watch::default(), Alerts::default());
        let mut phone = Phone::default();
        let state = |phase| {
            Some(wifi::State {
                phase,
                ..wifi::State::default()
            })
        };
        phone.wifi = state(wifi::Phase::Connected);
        watch.look(&phone, &mut alerts);
        phone.wifi = state(wifi::Phase::On);
        watch.look(&phone, &mut alerts);
        assert_eq!(alerts.unread(), 0);
        watch.lost = Instant::now().checked_sub(LOST);
        watch.look(&phone, &mut alerts);
        watch.look(&phone, &mut alerts);
        assert_eq!(alerts.unread(), 1);
        phone.wifi = state(wifi::Phase::Connected);
        watch.look(&phone, &mut alerts);
        assert_eq!(alerts.unread(), 0);
    }
}
