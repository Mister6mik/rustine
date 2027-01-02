//! Ce que le téléphone garde : les messages, le carnet de contacts et l'état du réseau.
//!
//! Le système écrit les messages, et cette appli lui envoie ses demandes. Le carnet est à elle :
//! elle le remplace d'un coup.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use appli::file;
use commun::{
    contacts::{self, Contact},
    messages::{self, Message, Order, Status, national},
    modem::{Card, Phase, State},
};

/// Une conversation avec un numéro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// Le numéro, sous sa forme française s'il en a une.
    pub number: String,
    /// Le dernier message.
    pub last: Message,
    /// Combien ne sont pas lus.
    pub unread: usize,
}

/// Envoie une demande au système.
pub type Sender = Box<dyn FnMut(&Order) -> io::Result<()>>;

/// Tout ce que l'appli montre.
pub struct Book {
    messages_path: PathBuf,
    contacts_path: PathBuf,
    state_path: PathBuf,
    /// Les contacts lus dans la carte SIM.
    pub copy_path: PathBuf,
    send: Sender,
    stamps: [Option<SystemTime>; 3],
    pub messages: Vec<Message>,
    pub contacts: Vec<Contact>,
    pub state: State,
    pub threads: Vec<Thread>,
}

fn stamp(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|info| info.modified()).ok()
}

impl Book {
    /// Ce que garde ce téléphone.
    pub fn system() -> Self {
        let paths = [messages::path(), contacts::path(), messages::state_path()];
        Self::new(paths, Box::new(Order::send))
    }

    pub fn new([messages_path, contacts_path, state_path]: [PathBuf; 3], send: Sender) -> Self {
        let copy_path = state_path.with_file_name("carte");
        let mut book = Self {
            copy_path,
            messages_path,
            contacts_path,
            state_path,
            send,
            stamps: [None; 3],
            messages: Vec::new(),
            contacts: Vec::new(),
            state: State::default(),
            threads: Vec::new(),
        };
        book.refresh();
        book
    }

    /// Relit ce qui a changé. Renvoie vrai s'il y a du nouveau.
    pub fn refresh(&mut self) -> bool {
        let paths = [&self.messages_path, &self.contacts_path, &self.state_path];
        let stamps = paths.map(|path| stamp(path));
        let old = std::mem::replace(&mut self.stamps, stamps);
        let [messages, contacts, state] = [0, 1, 2].map(|at| old.get(at) != stamps.get(at));
        if messages {
            self.messages = messages::read(&self.messages_path).unwrap_or_else(|e| {
                eprintln!("messages : {e}");
                Vec::new()
            });
            self.sort();
        }
        if contacts {
            self.contacts = contacts::read(&self.contacts_path).unwrap_or_else(|e| {
                eprintln!("carnet : {e}");
                Vec::new()
            });
        }
        if state {
            let text = fs::read_to_string(&self.state_path).unwrap_or_default();
            self.state = State::parse(&text);
        }
        messages || contacts || state
    }

    /// Range les messages par conversation, la plus récente d'abord.
    fn sort(&mut self) {
        let mut threads: Vec<Thread> = Vec::new();
        for message in &self.messages {
            let number = national(&message.number);
            let unread = usize::from(message.status == Status::New);
            if let Some(thread) = threads.iter_mut().find(|thread| thread.number == number) {
                thread.last = message.clone();
                thread.unread += unread;
            } else {
                threads.push(Thread {
                    number,
                    last: message.clone(),
                    unread,
                });
            }
        }
        threads.sort_by_key(|thread| std::cmp::Reverse(thread.last.id));
        self.threads = threads;
    }

    pub fn contact(&self, number: &str) -> Option<&Contact> {
        contacts::of(&self.contacts, number)
    }

    /// Le nom de la personne, ou son numéro.
    pub fn name(&self, number: &str) -> String {
        let contact = self
            .contact(number)
            .filter(|contact| !contact.name.is_empty());
        contact.map_or_else(
            || messages::readable(number),
            |contact| contact.name.clone(),
        )
    }

    /// Les messages écrits à ce numéro avec ce texte : leur rang et leur heure.
    pub fn outgoing(&self, number: &str, text: &str) -> Vec<(u32, i64)> {
        let number = national(number);
        let same =
            |m: &&Message| !m.is_received() && m.text == text && national(&m.number) == number;
        let found = self.messages.iter().filter(same);
        found.map(|message| (message.id, message.at)).collect()
    }

    /// Demande quelque chose au système. Renvoie faux s'il ne répond pas.
    pub fn ask(&mut self, order: &Order) -> bool {
        let sent = (self.send)(order);
        if let Err(e) = &sent {
            // Ni le numéro ni le texte ne vont dans le journal.
            eprintln!("demande : {e}");
        }
        sent.is_ok()
    }

    /// Remplace le carnet.
    pub fn keep_contacts(&mut self, mut wanted: Vec<Contact>) -> io::Result<()> {
        // Un carnet illisible paraît vide : le remplacer le perdrait.
        contacts::read(&self.contacts_path)?;
        wanted.sort_by_key(|contact| contacts::sorted(&contact.name));
        file::replace(&self.contacts_path, contacts::to_text(&wanted).as_bytes())?;
        self.contacts = wanted;
        Ok(())
    }

    /// Pourquoi aucun message ne peut partir pour l'instant.
    pub fn trouble(&self) -> Option<&'static str> {
        match (self.state.phase, self.state.card, &self.state.network) {
            (Phase::On, Card::Ready, Some(_)) => None,
            (Phase::Off, ..) => Some("Le réseau mobile est éteint. Il s'allume dans les Réglages."),
            (Phase::Starting, ..) => Some("Le réseau mobile s'allume."),
            (_, Card::Unknown | Card::Ready, _) => Some("Le téléphone cherche le réseau."),
            (_, Card::Absent, _) => Some("Il n'y a pas de carte SIM dans le téléphone."),
            (_, Card::Pin, _) => Some("La carte SIM attend son code, dans les Réglages."),
            (_, Card::Puk, _) => Some("La carte SIM est bloquée. Les Réglages disent quoi faire."),
            (_, Card::Broken, _) => Some("La carte SIM ne se lit pas."),
        }
    }
}
