//! Les messages gardés par le service.

use std::{
    fs::{self, Permissions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt, chown},
    path::{Path, PathBuf},
};

use commun::messages::{self, GROUP, MOST, Message, Order, Status, national};

/// Passé ce délai, un message qui attend ne part plus tout seul : il surprendrait.
const STALE: i64 = 24 * 3600;

/// Les messages, et le fichier où ils sont gardés.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    messages: Vec<Message>,
}

/// Prépare un dossier que seul le groupe de l'appli Messages peut lire.
pub fn shared_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    chown(path, Some(0), Some(GROUP))?;
    // Le 2 donne ce groupe aux fichiers du dossier.
    fs::set_permissions(path, Permissions::from_mode(0o2750))
}

/// Remplace un fichier d'un coup, lisible par le groupe de son dossier.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let temporary = path.with_extension("nouveau");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o640)
        .open(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

impl Store {
    /// Relit les messages gardés. Un envoi coupé par un arrêt est dit raté.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let messages = messages::read(&path)?;
        let mut store = Self { path, messages };
        store.give_up()?;
        Ok(store)
    }

    fn save(&self) -> io::Result<()> {
        replace(&self.path, &messages::to_text(&self.messages))
    }

    fn add(&mut self, status: Status, at: i64, number: String, text: String) -> io::Result<()> {
        let last = self.messages.iter().map(|message| message.id).max();
        self.messages.push(Message {
            id: last.unwrap_or(0).wrapping_add(1),
            status,
            at,
            number,
            text,
        });
        let extra = self.messages.len().saturating_sub(MOST);
        self.messages.drain(..extra);
        self.save()
    }

    /// Garde un message reçu. La puce peut le redonner si elle n'a pas pu l'oublier.
    pub fn receive(&mut self, at: i64, number: String, text: String) -> io::Result<()> {
        let known = self.messages.iter().any(|message| {
            message.is_received()
                && message.at == at
                && message.number == number
                && message.text == text
        });
        if known {
            return Ok(());
        }
        self.add(Status::New, at, number, text)
    }

    fn change(&mut self, id: u32, from: &[Status], to: Status) -> io::Result<()> {
        let found = self.messages.iter_mut().find(|message| message.id == id);
        match found {
            Some(message) if from.contains(&message.status) => {
                message.status = to;
                self.save()
            }
            _ => Ok(()),
        }
    }

    /// Le message est parti, ou non.
    pub fn sent(&mut self, id: u32, done: bool) -> io::Result<()> {
        let to = if done { Status::Sent } else { Status::Failed };
        self.change(id, &[Status::Sending], to)
    }

    /// Un envoi en cours n'aura pas de réponse.
    pub fn give_up(&mut self) -> io::Result<()> {
        match self.sending() {
            Some(id) => self.sent(id, false),
            None => Ok(()),
        }
    }

    fn sending(&self) -> Option<u32> {
        let mut messages = self.messages.iter();
        let found = messages.find(|message| message.status == Status::Sending);
        found.map(|message| message.id)
    }

    /// Le prochain message à envoyer, s'il n'y en a pas déjà un en route.
    pub fn next(&mut self, now: i64) -> io::Result<Option<Message>> {
        if self.sending().is_some() {
            return Ok(None);
        }
        let mut waiting = self.messages.iter_mut();
        let Some(message) = waiting.find(|message| message.status == Status::Waiting) else {
            return Ok(None);
        };
        let stale = now.saturating_sub(message.at) > STALE;
        message.status = if stale {
            Status::Failed
        } else {
            Status::Sending
        };
        let message = (!stale).then(|| message.clone());
        self.save()?;
        Ok(message)
    }

    /// Fait ce que l'appli Messages demande.
    pub fn obey(&mut self, order: Order, now: i64) -> io::Result<()> {
        match order {
            Order::Send(number, text) => self.add(Status::Waiting, now, number, text),
            Order::Retry(id) => {
                let found = self.messages.iter_mut().find(|message| message.id == id);
                if let Some(message) = found
                    && message.status == Status::Failed
                {
                    message.at = now;
                    message.status = Status::Waiting;
                    return self.save();
                }
                Ok(())
            }
            Order::Erase(id) => {
                let gone = |m: &Message| m.id == id && m.status != Status::Sending;
                self.messages.retain(|message| !gone(message));
                self.save()
            }
            Order::Forget(number) => {
                let wanted = national(&number);
                let gone =
                    |m: &Message| national(&m.number) == wanted && m.status != Status::Sending;
                self.messages.retain(|message| !gone(message));
                self.save()
            }
            Order::Seen(number) => {
                let wanted = national(&number);
                let mut changed = false;
                for message in &mut self.messages {
                    if message.status == Status::New && national(&message.number) == wanted {
                        message.status = Status::Read;
                        changed = true;
                    }
                }
                if changed { self.save() } else { Ok(()) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::Folder;

    const NOW: i64 = 1_798_900_000;
    const LOU: &str = "+33639984127";

    fn statuses(store: &Store) -> Vec<Status> {
        store
            .messages
            .iter()
            .map(|message| message.status)
            .collect()
    }

    #[test]
    fn a_message_waits_leaves_and_survives_a_restart() -> io::Result<()> {
        let folder = Folder::new("messages")?;
        let path = folder.0.join("messages.txt");
        let mut store = Store::open(path.clone())?;
        let send = |text: &str| Order::Send("0639984127".to_owned(), text.to_owned());
        store.obey(send("un"), NOW)?;
        store.obey(send("deux"), NOW)?;
        let first = store.next(NOW)?.map(|message| (message.id, message.text));
        assert_eq!(first, Some((1, "un".to_owned())));
        // Un à la fois.
        assert_eq!(store.next(NOW)?, None);
        store.sent(1, true)?;
        assert!(store.next(NOW)?.is_some());
        // Le téléphone s'éteint pendant l'envoi du second.
        let mut store = Store::open(path)?;
        assert_eq!(statuses(&store), [Status::Sent, Status::Failed]);
        store.obey(Order::Retry(2), NOW)?;
        // Il a attendu trop longtemps.
        assert_eq!(store.next(NOW + 2 * STALE)?, None);
        assert_eq!(statuses(&store), [Status::Sent, Status::Failed]);
        Ok(())
    }

    #[test]
    fn a_conversation_is_read_then_forgotten() -> io::Result<()> {
        let folder = Folder::new("lus")?;
        let path = folder.0.join("messages.txt");
        let mut store = Store::open(path.clone())?;
        for _ in 0..2 {
            // La puce redonne le même.
            store.receive(NOW, LOU.to_owned(), "Tu passes ?".to_owned())?;
        }
        store.receive(NOW, "Banque".to_owned(), "Code 1234".to_owned())?;
        assert_eq!(statuses(&store), [Status::New, Status::New]);
        // Le même numéro, écrit autrement.
        store.obey(Order::Seen("0639984127".to_owned()), NOW)?;
        assert_eq!(statuses(&store), [Status::Read, Status::New]);
        store.obey(Order::Forget("0639984127".to_owned()), NOW)?;
        assert_eq!(statuses(&store), [Status::New]);
        let mode = fs::metadata(path)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        Ok(())
    }
}
