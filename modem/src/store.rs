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

    /// Change les messages, et les remet comme avant si cela ne peut pas s'écrire : ce qui n'est
    /// qu'en mémoire serait perdu au prochain arrêt, alors qu'on l'aurait dit gardé.
    fn write<T>(&mut self, change: impl FnOnce(&mut Vec<Message>) -> T) -> io::Result<T> {
        let before = self.messages.clone();
        let result = change(&mut self.messages);
        if let Err(e) = self.save() {
            self.messages = before;
            return Err(e);
        }
        Ok(result)
    }

    fn add(&mut self, status: Status, at: i64, number: String, text: String) -> io::Result<()> {
        self.write(|messages| {
            let last = messages.iter().map(|message| message.id).max();
            messages.push(Message {
                id: last.unwrap_or(0).wrapping_add(1),
                status,
                at,
                number,
                text,
            });
            let extra = messages.len().saturating_sub(MOST);
            messages.drain(..extra);
        })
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
                // Même si cela ne s'écrit pas : le message est bel et bien parti, ou non.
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
        let waiting = |message: &Message| message.status == Status::Waiting;
        if !self.messages.iter().any(waiting) {
            return Ok(None);
        }
        self.write(|messages| {
            let message = messages.iter_mut().find(|message| waiting(message))?;
            let stale = now.saturating_sub(message.at) > STALE;
            message.status = if stale {
                Status::Failed
            } else {
                Status::Sending
            };
            (!stale).then(|| message.clone())
        })
    }

    /// Fait ce que l'appli Messages demande.
    pub fn obey(&mut self, order: Order, now: i64) -> io::Result<()> {
        match order {
            Order::Send(number, text) => self.add(Status::Waiting, now, number, text),
            Order::Retry(id) => self.write(|messages| {
                let wanted = |m: &&mut Message| m.id == id && m.status == Status::Failed;
                if let Some(message) = messages.iter_mut().find(wanted) {
                    message.at = now;
                    message.status = Status::Waiting;
                }
            }),
            Order::Erase(id) => {
                let gone = |m: &Message| m.id == id && m.status != Status::Sending;
                self.write(|messages| messages.retain(|message| !gone(message)))
            }
            Order::Forget(number) => {
                let wanted = national(&number);
                let gone =
                    |m: &Message| national(&m.number) == wanted && m.status != Status::Sending;
                self.write(|messages| messages.retain(|message| !gone(message)))
            }
            Order::Seen(number) => {
                let wanted = national(&number);
                let fresh = |m: &Message| m.status == Status::New && national(&m.number) == wanted;
                if !self.messages.iter().any(fresh) {
                    return Ok(());
                }
                self.write(|messages| {
                    for message in messages.iter_mut().filter(|message| fresh(message)) {
                        message.status = Status::Read;
                    }
                })
            }
            // Le service s'en charge : les messages n'y sont pour rien.
            Order::Copy(_) => Ok(()),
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
    fn nothing_stays_only_in_memory() -> io::Result<()> {
        let folder = Folder::new("messages-pleins")?;
        let inside = folder.0.join("dossier");
        fs::create_dir(&inside)?;
        let mut store = Store::open(inside.join("messages.txt"))?;
        // Sans son dossier, rien ne s'écrit, comme quand la mémoire est pleine.
        fs::remove_dir(&inside)?;
        let receive = |store: &mut Store| store.receive(NOW, LOU.to_owned(), "Salut".to_owned());
        let order = Order::Send(LOU.to_owned(), "Oui".to_owned());
        for _ in 0..2 {
            assert!(receive(&mut store).is_err());
            assert!(store.obey(order.clone(), NOW).is_err());
        }
        assert_eq!(statuses(&store), []);
        fs::create_dir(&inside)?;
        receive(&mut store)?;
        store.obey(order, NOW)?;
        fs::remove_dir_all(&inside)?;
        // Il ne part pas non plus tant que son départ ne peut pas s'écrire.
        assert!(store.next(NOW).is_err());
        assert_eq!(statuses(&store), [Status::New, Status::Waiting]);
        Ok(())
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
