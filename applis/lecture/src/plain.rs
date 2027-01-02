//! Un livre en texte seul.

use crate::book::{Block, Book, Chapter, Kind, tidy};

/// Lettres que l'ancien codage de Windows met entre 0x80 et 0x9f.
const WINDOWS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// Un vieux fichier : une lettre par octet.
fn old(bytes: &[u8]) -> String {
    let letter = |byte: &u8| {
        let special = byte.checked_sub(0x80).map(usize::from);
        let special = special.and_then(|index| WINDOWS.get(index));
        special.copied().unwrap_or(char::from(*byte))
    };
    bytes.iter().map(letter).collect()
}

pub fn read(bytes: &[u8]) -> Book {
    let text = str::from_utf8(bytes).map_or_else(|_| old(bytes), str::to_owned);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
    // Des lignes vides séparent les paragraphes, sinon chaque ligne en est un.
    let empty = lines.iter().filter(|line| line.trim().is_empty()).count();
    let wrapped = empty * 20 > lines.len();
    let mut chapters = vec![Chapter {
        title: "Début".to_owned(),
        ..Chapter::default()
    }];
    let mut paragraph = String::new();
    let mut alone = true;
    for line in lines.into_iter().chain([""]) {
        let line = line.trim();
        let spoken = line.starts_with(['—', '–']) || line.starts_with("- ");
        if !wrapped || line.is_empty() || spoken {
            finish(&mut chapters, &mut paragraph);
        }
        if alone && is_title(line) {
            chapters.push(Chapter {
                title: tidy(line),
                blocks: vec![Block {
                    kind: Kind::Heading,
                    text: tidy(line),
                }],
            });
        } else {
            paragraph.push(' ');
            paragraph.push_str(line);
        }
        alone = !wrapped || line.is_empty();
    }
    finish(&mut chapters, &mut paragraph);
    Book {
        chapters,
        ..Book::default()
    }
}

fn finish(chapters: &mut [Chapter], paragraph: &mut String) {
    let text = tidy(&std::mem::take(paragraph));
    if let Some(chapter) = chapters.last_mut().filter(|_| !text.is_empty()) {
        let kind = Kind::Paragraph;
        chapter.blocks.push(Block { kind, text });
    }
}

/// « Chapitre 3 », « XII », « PROLOGUE ».
fn is_title(line: &str) -> bool {
    if line.is_empty() || line.chars().count() > 60 || line.ends_with([',', ';']) {
        return false;
    }
    let line = line.to_lowercase();
    let first = line.split([' ', '.', ':']).next().unwrap_or_default();
    let named = [
        "chapitre",
        "chapter",
        "prologue",
        "épilogue",
        "préface",
        "acte",
    ];
    let roman = line
        .trim_end_matches('.')
        .chars()
        .all(|c| "ivxlc".contains(c));
    named.contains(&first) || roman
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_and_chapters_are_found() {
        let text = "Le titre\n\nChapitre I\n\nUne phrase\ncoupée en deux.\n— Ah !\n\nII.\n\nFin.\n";
        let book = read(text.as_bytes());
        let titles: Vec<_> = book.chapters.iter().map(|c| &*c.title).collect();
        assert_eq!(titles, ["Début", "Chapitre I", "II."]);
        let second = book
            .chapters
            .get(1)
            .map(|c| c.blocks.iter().map(|b| &*b.text).collect());
        let expected = vec![
            "Chapitre I",
            "Une phrase coupée en deux.",
            "—\u{a0}Ah\u{a0}!",
        ];
        assert_eq!(second, Some(expected));
    }

    #[test]
    fn old_files_keep_their_accents() {
        let book = read(b"L\x92\xe9t\xe9\n\xabOui\xbb\n");
        let blocks = book.chapters.first().map_or_default(|c| c.blocks.clone());
        let texts: Vec<_> = blocks.iter().map(|block| &*block.text).collect();
        assert_eq!(texts, ["L’été", "«Oui»"]);
        assert!(read(b"").chapters.iter().all(|c| c.blocks.is_empty()));
    }
}
