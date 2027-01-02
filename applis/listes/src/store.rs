//! Les listes, et leur fichier.
//!
//! C'est du texte qui se lit sans l'appli : `# 2 Courses`, puis `[x] Lait` ou `[ ] Pain`.

use std::{
    cmp::Reverse,
    fs, io,
    path::{Path, PathBuf},
};

use appli::file;

/// Listes et lignes gardées, au plus.
pub const MOST_LISTS: usize = 50;
pub const MOST_ITEMS: usize = 300;
/// Couleurs de cartes.
pub const COLORS: u8 = 4;

/// Une chose à faire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub done: bool,
}

/// Une liste. Ses lignes gardent l'ordre où elles ont été ajoutées.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    pub name: String,
    /// Numéro de la couleur de sa carte.
    pub color: u8,
    pub items: Vec<Item>,
}

impl List {
    pub fn new(name: &str, color: u8) -> Self {
        Self {
            name: name.to_owned(),
            color: color % COLORS,
            items: Vec::new(),
        }
    }

    /// Combien de lignes sont cochées.
    pub fn done(&self) -> usize {
        self.items.iter().filter(|item| item.done).count()
    }

    pub fn left(&self) -> usize {
        self.items.len() - self.done()
    }

    pub fn is_finished(&self) -> bool {
        !self.items.is_empty() && self.left() == 0
    }

    /// Les lignes comme elles se montrent : ce qui reste, puis ce qui est fait.
    pub fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        order.sort_by_key(|index| self.items.get(*index).is_some_and(|item| item.done));
        order
    }

    /// Ajoute une ligne. Si elle y est déjà, elle est seulement décochée. Faux si la liste est
    /// pleine.
    pub fn add(&mut self, name: &str) -> bool {
        let same = |item: &&mut Item| item.name.to_lowercase() == name.to_lowercase();
        if let Some(item) = self.items.iter_mut().find(same) {
            item.done = false;
            return true;
        }
        if self.items.len() >= MOST_ITEMS {
            return false;
        }
        self.items.push(Item {
            name: name.to_owned(),
            done: false,
        });
        true
    }

    /// Décoche tout.
    pub fn restart(&mut self) {
        for item in &mut self.items {
            item.done = false;
        }
    }
}

/// La couleur la moins portée, pour une nouvelle liste.
pub fn next_color(lists: &[List]) -> u8 {
    let worn = |color: u8| lists.iter().filter(|list| list.color == color).count();
    let rarest = (0..COLORS).max_by_key(|color| (Reverse(worn(*color)), Reverse(*color)));
    rarest.unwrap_or(0)
}

/// Relit un fichier. Une ligne abîmée est ignorée.
pub fn parse(text: &str) -> Vec<List> {
    let mut lists: Vec<List> = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("# ") {
            let (color, name) = title.split_once(' ').unwrap_or(("", title));
            match color.parse() {
                Ok(color) => lists.push(List::new(name, color)),
                Err(_) => lists.push(List::new(title, 0)),
            }
            continue;
        }
        let (done, name) = match (line.strip_prefix("[x] "), line.strip_prefix("[ ] ")) {
            (Some(name), _) => (true, name),
            (_, Some(name)) => (false, name),
            _ => continue,
        };
        if let Some(list) = lists.last_mut() {
            list.items.push(Item {
                name: name.to_owned(),
                done,
            });
        }
    }
    lists
}

fn to_text(lists: &[List]) -> String {
    let line = |item: &Item| {
        let mark = if item.done { 'x' } else { ' ' };
        format!("[{mark}] {}\n", item.name)
    };
    let text = |list: &List| {
        let items: String = list.items.iter().map(line).collect();
        format!("# {} {}\n{items}", list.color, list.name)
    };
    lists.iter().map(text).collect()
}

/// Le fichier des listes.
pub struct Store(PathBuf);

impl Store {
    pub fn new(folder: &Path) -> Self {
        Self(folder.join("listes.txt"))
    }

    /// Un fichier absent ne contient rien. Illisible, il est mis de côté plutôt qu'écrasé.
    pub fn read(&self) -> Vec<List> {
        match fs::read(&self.0) {
            Ok(bytes) => parse(&String::from_utf8_lossy(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                eprintln!("{} : {e}", self.0.display());
                let aside = self.0.with_extension("illisible");
                if let Err(e) = fs::rename(&self.0, &aside) {
                    eprintln!("{} : {e}", aside.display());
                }
                Vec::new()
            }
        }
    }

    pub fn write(&self, lists: &[List]) -> io::Result<()> {
        file::replace(&self.0, to_text(lists).as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_reads_back_and_survives_damage() {
        let text = "# 1 Courses\n[x] Lait\n[ ] Pain de campagne\n# 0 7 choses\n";
        let lists = parse(text);
        assert_eq!(to_text(&lists), text);
        assert_eq!(lists.last().map(|list| &*list.name), Some("7 choses"));
        let damaged = format!("[ ] perdu\n\0\0\n{text}[y] rien\n# Sans couleur\n");
        let read = parse(&damaged);
        assert_eq!(read.get(..2), Some(&*lists));
        assert_eq!(read.last(), Some(&List::new("Sans couleur", 0)));
    }

    #[test]
    fn done_lines_go_down_and_come_back() {
        let mut list = List::new("Courses", 0);
        assert!(["Lait", "Pain", "Café"].iter().all(|name| list.add(name)));
        if let Some(item) = list.items.first_mut() {
            item.done = true;
        }
        assert_eq!((list.order(), list.left()), (vec![1, 2, 0], 2));
        // La même chose, tapée encore une fois, est à refaire.
        assert!(list.add("lait"));
        assert_eq!((list.order(), list.items.len()), (vec![0, 1, 2], 3));
    }

    #[test]
    fn colors_take_turns() {
        let mut lists = Vec::new();
        for expected in [0, 1, 2, 3, 0] {
            let color = next_color(&lists);
            assert_eq!(color, expected);
            lists.push(List::new("x", color));
        }
        lists.remove(1);
        assert_eq!(next_color(&lists), 1);
    }
}
