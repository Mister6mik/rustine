//! Alertes : ce que le système a à dire, et ce qui attend encore d'être lu.

use std::time::{Duration, Instant};

use appli::icons::Icon;

/// Alertes gardées. Au-delà, les plus anciennes partent.
const MOST: usize = 8;
/// Un bandeau ignore les touchers pendant ce temps, pour ne pas voler un appui.
const GRACE: Duration = Duration::from_millis(500);

/// Ce qu'un bandeau propose de faire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    /// Baisser la luminosité.
    Dim,
    /// Voir la nouvelle version de Rustine.
    See,
    /// Lire les messages.
    Read,
    /// Taper le code de la carte SIM.
    Code,
}

/// Une alerte.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    /// Sujet : une nouvelle alerte sur le même sujet remplace l'ancienne.
    pub key: String,
    pub icon: Icon,
    pub title: String,
    /// Précision, par exemple « 14 % ». Peut être vide.
    pub detail: String,
    /// Heure, par exemple « 16:10 ».
    pub time: String,
}

impl Alert {
    /// Seconde ligne, dans le volet.
    pub fn words(&self) -> String {
        if self.detail.is_empty() {
            format!("À {}", self.time)
        } else {
            format!("{}, à {}", self.detail, self.time)
        }
    }
}

/// Une alerte qui se montre tout de suite, sous l'en-tête.
#[derive(Clone, Debug, PartialEq)]
pub struct Urgent {
    pub alert: Alert,
    /// Ce qu'il y a à faire, en quelques mots.
    pub advice: String,
    pub remedy: Option<Remedy>,
    /// Première apparition à l'écran.
    shown_at: Option<Instant>,
}

/// Toutes les alertes.
#[derive(Debug, Default)]
pub struct Alerts {
    /// Dans le volet, de la plus récente à la plus ancienne, et vrai si elle est lue.
    list: Vec<(Alert, bool)>,
    banner: Option<Urgent>,
}

impl Alerts {
    /// Ajoute une alerte au volet, ou met à jour celle du même sujet.
    pub fn add(&mut self, alert: Alert) {
        self.put(alert, false);
    }

    fn put(&mut self, alert: Alert, seen: bool) {
        self.list.retain(|(old, _)| old.key != alert.key);
        self.list.insert(0, (alert, seen));
        self.list.truncate(MOST);
    }

    /// Montre une alerte en bandeau. Celui qui y était va dans le volet.
    pub fn announce(&mut self, alert: Alert, advice: &str, remedy: Option<Remedy>) {
        self.clear(&alert.key);
        self.dismiss(false);
        self.banner = Some(Urgent {
            alert,
            advice: advice.to_owned(),
            remedy,
            shown_at: None,
        });
    }

    /// Met à jour une alerte, si elle est encore là.
    pub fn update(&mut self, alert: Alert) {
        let banner = self.banner.iter_mut().map(|urgent| &mut urgent.alert);
        let list = self.list.iter_mut().map(|(old, _)| old);
        if let Some(known) = banner.chain(list).find(|old| old.key == alert.key) {
            *known = alert;
        }
    }

    /// Ferme le bandeau : son alerte va dans le volet.
    pub fn dismiss(&mut self, seen: bool) {
        if let Some(urgent) = self.banner.take() {
            self.put(urgent.alert, seen);
        }
    }

    /// La cause a disparu.
    pub fn clear(&mut self, key: &str) -> bool {
        let count = self.list.len();
        self.list.retain(|(alert, _)| alert.key != key);
        let banner = self.banner.take_if(|urgent| urgent.alert.key == key);
        banner.is_some() || count != self.list.len()
    }

    pub fn clear_all(&mut self) {
        self.list.clear();
    }

    /// Le volet s'ouvre : tout y est, et tout est lu.
    pub fn read_all(&mut self) {
        self.dismiss(true);
        for (_, seen) in &mut self.list {
            *seen = true;
        }
    }

    pub fn list(&self) -> impl Iterator<Item = &Alert> {
        self.list.iter().map(|(alert, _)| alert)
    }

    /// Nombre d'alertes pas encore lues.
    pub fn unread(&self) -> usize {
        let waiting = self.list.iter().filter(|(_, seen)| !seen).count();
        waiting + usize::from(self.banner.is_some())
    }

    pub fn banner(&self) -> Option<&Urgent> {
        self.banner.as_ref()
    }

    /// Le bandeau vient d'être dessiné.
    pub fn mark_shown(&mut self) {
        if let Some(urgent) = &mut self.banner {
            urgent.shown_at.get_or_insert_with(Instant::now);
        }
    }

    /// Vrai si le bandeau est à l'écran depuis assez longtemps pour répondre.
    pub fn is_listening(&self) -> bool {
        let shown = self.banner.as_ref().and_then(|urgent| urgent.shown_at);
        shown.is_some_and(|when| when.elapsed() >= GRACE)
    }

    /// Fait comme si le bandeau était là depuis longtemps.
    #[cfg(test)]
    pub fn settle(&mut self) {
        if let Some(urgent) = &mut self.banner {
            urgent.shown_at = Instant::now().checked_sub(GRACE);
        }
    }
}

#[cfg(test)]
mod tests {
    use appli::icons;

    use super::*;

    fn alert(key: &str, detail: &str) -> Alert {
        Alert {
            key: key.to_owned(),
            icon: icons::ALERT,
            title: key.to_owned(),
            detail: detail.to_owned(),
            time: "16:10".to_owned(),
        }
    }

    #[test]
    fn an_alert_is_never_repeated_nor_lost() {
        let mut alerts = Alerts::default();
        alerts.announce(alert("batterie", "15 %"), "", None);
        alerts.update(alert("batterie", "14 %"));
        assert_eq!(alerts.unread(), 1);
        alerts.dismiss(false);
        assert_eq!((alerts.unread(), alerts.banner()), (1, None));
        alerts.update(alert("batterie", "13 %"));
        let words: Vec<_> = alerts.list().map(Alert::words).collect();
        assert_eq!(words, ["13 %, à 16:10"]);
        alerts.read_all();
        assert_eq!(alerts.unread(), 0);
        alerts.add(alert("snake", ""));
        assert_eq!(alerts.unread(), 1);
        assert!(alerts.clear("batterie") && !alerts.clear("batterie"));
        for index in 0..20 {
            alerts.add(alert(&index.to_string(), ""));
        }
        assert_eq!(alerts.list().count(), MOST);
    }
}
