//! Prévient qu'un SMS est arrivé, et que la carte SIM attend son code.

use std::{path::Path, time::SystemTime};

use appli::icons;
use commun::{
    contacts,
    messages::{self, Message, Status, readable},
};

use crate::{
    alerts::{Alerts, Remedy},
    phone::Phone,
    sim_panel,
    watch::alert,
};

const MAIL: &str = "messages";
const CARD: &str = "sim";
/// Lettres d'un message montrées dans un bandeau.
const GLIMPSE: usize = 60;

/// Ce qui est déjà dit.
#[derive(Debug, Default)]
pub struct Mail {
    stamp: Option<SystemTime>,
    /// Le plus grand numéro déjà vu. `None` avant la première lecture.
    last: Option<u32>,
    /// Le code de la carte est déjà demandé.
    asked: bool,
}

impl Mail {
    /// À appeler après chaque relevé. `reading` : l'appli Messages est affichée. Renvoie vrai s'il
    /// y a du nouveau.
    pub fn look(&mut self, phone: &Phone, alerts: &mut Alerts, reading: bool) -> bool {
        let card = self.card(phone, alerts);
        let path = messages::path();
        let stamp = path.metadata().and_then(|info| info.modified()).ok();
        // Le tout premier message n'est pas un ancien.
        if stamp.is_none() && Path::new(messages::FOLDER).is_dir() {
            self.last.get_or_insert(0);
        }
        if !phone.is_open() || stamp == self.stamp {
            return card;
        }
        self.stamp = stamp;
        let Ok(all) = messages::read(&path) else {
            return card;
        };
        self.sort(&all, phone, alerts, reading, &contacts::path()) || card
    }

    fn sort(
        &mut self,
        all: &[Message],
        phone: &Phone,
        alerts: &mut Alerts,
        reading: bool,
        book: &Path,
    ) -> bool {
        let unread: Vec<_> = all.iter().filter(|m| m.status == Status::New).collect();
        let newest = all.iter().map(|message| message.id).max().unwrap_or(0);
        let last = self.last.replace(newest);
        let Some(message) = unread.iter().max_by_key(|message| message.id) else {
            alerts.clear(MAIL);
            return false;
        };
        let fresh = last.is_some_and(|last| message.id > last);
        if reading {
            alerts.clear(MAIL);
            return fresh;
        }
        // Au démarrage, ils attendent seulement dans le volet.
        if last.is_some() && !fresh {
            return false;
        }
        let book = contacts::read(book).unwrap_or_default();
        let name = contacts::of(&book, &message.number)
            .map_or_else(|| readable(&message.number), |c| c.name.clone());
        let detail = match unread.len() {
            1 => "Nouveau message".to_owned(),
            2 => "et un autre non lu".to_owned(),
            count => format!("et {} autres non lus", count - 1),
        };
        let alert = alert(phone, MAIL, icons::MESSAGE, &name, detail);
        if fresh {
            let text = messages::plain(&message.text);
            let cut = text.chars().count() > GLIMPSE;
            let text: String = text.chars().take(GLIMPSE).collect();
            let advice = text.replace('\n', " ") + if cut { "…" } else { "" };
            alerts.announce(alert, &advice, Some(Remedy::Read));
        } else {
            alerts.add(alert);
        }
        fresh
    }

    fn card(&mut self, phone: &Phone, alerts: &mut Alerts) -> bool {
        if !sim_panel::is_wanted(phone.modem.as_ref()) {
            self.asked = false;
            alerts.clear(CARD);
            return false;
        }
        if std::mem::replace(&mut self.asked, true) {
            return false;
        }
        let alert = alert(phone, CARD, icons::SIM, "Carte SIM", String::new());
        alerts.announce(alert, "Elle attend son code", Some(Remedy::Code));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_announced_once() {
        let phone = Phone::default();
        let (mut mail, mut alerts) = (Mail::default(), Alerts::default());
        let message = |id, status| Message {
            id,
            status,
            at: 0,
            number: "+33639984127".to_owned(),
            text: "Tu passes ?".to_owned(),
        };
        let mut look = |all: &[Message], alerts: &mut Alerts, reading| {
            mail.sort(all, &phone, alerts, reading, Path::new("/absent"))
        };
        let old = message(1, Status::New);
        assert!(!look(std::slice::from_ref(&old), &mut alerts, false));
        assert!(alerts.banner().is_none());
        assert_eq!(alerts.unread(), 1);
        let both = [old, message(2, Status::New)];
        assert!(look(&both, &mut alerts, false));
        let title = alerts.banner().map(|urgent| urgent.alert.title.as_str());
        assert_eq!(title, Some("06 39 98 41 27"));
        assert!(!look(&both, &mut alerts, false));
        let read = both.map(|message| Message {
            status: Status::Read,
            ..message
        });
        assert!(!look(&read, &mut alerts, false));
        assert_eq!(alerts.unread(), 0);
    }
}
