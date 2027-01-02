//! Un livre EPUB : des pages web dans une archive ZIP.

use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

use zip::ZipArchive;

use crate::{
    book::{Block, Book, Chapter, Kind, tidy},
    markup::{Token, attribute, decoded, tokens},
};

/// Une page plus grande est une erreur, ou un piège.
const LARGEST_PAGE: u64 = 8_000_000;
/// Tout le texte d'un livre.
const LARGEST_TEXT: usize = 24_000_000;

type Archive = ZipArchive<BufReader<File>>;

/// Une entrée de la table des matières : l'ancre dans sa page, et le titre.
type Entry = (Option<String>, String);

/// Lit un livre. `None` s'il est abîmé ou verrouillé.
pub fn read(path: &Path) -> Option<Book> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
    let container = page(&mut archive, "META-INF/container.xml")?;
    let root = tokens(&container)
        .into_iter()
        .find_map(|token| match token {
            Token::Open(name, attributes) if name == "rootfile" => {
                attribute(attributes, "full-path")
            }
            _ => None,
        })?;
    let package = Package::read(&page(&mut archive, &root)?, &root);
    let locks = page(&mut archive, "META-INF/encryption.xml").unwrap_or_default();
    if locked(&locks).any(|path| package.pages.contains(&path)) {
        return None;
    }
    let contents = package
        .contents
        .iter()
        .find_map(|path| {
            let entries = contents(&page(&mut archive, path)?, path);
            (!entries.is_empty()).then_some(entries)
        })
        .unwrap_or_default();

    let mut book = Book {
        title: package.title,
        author: package.author,
        chapters: Vec::new(),
    };
    let mut read = 0;
    for path in &package.pages {
        // Une page absente n'empêche pas de lire les autres.
        let Some(text) = page(&mut archive, path) else {
            continue;
        };
        read += text.len();
        if read > LARGEST_TEXT {
            break;
        }
        let entries = contents.get(path).map_or_default(Vec::as_slice);
        add_page(&mut book.chapters, &text, entries, contents.is_empty());
    }
    Some(book)
}

/// Les fichiers chiffrés. Les polices le sont parfois dans un livre sans verrou.
fn locked(locks: &str) -> impl Iterator<Item = String> {
    tokens(locks).into_iter().filter_map(|token| match token {
        Token::Open(name, attributes) if name == "cipherreference" => {
            Some(resolved("", &attribute(attributes, "URI")?))
        }
        _ => None,
    })
}

fn page(archive: &mut Archive, path: &str) -> Option<String> {
    let file = archive.by_name(path).ok()?;
    let mut bytes = Vec::new();
    file.take(LARGEST_PAGE).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Ce que dit la fiche du livre.
#[derive(Debug, Default)]
struct Package {
    title: String,
    author: String,
    /// Les pages, dans l'ordre de lecture.
    pages: Vec<String>,
    /// Où chercher la table des matières.
    contents: Vec<String>,
}

impl Package {
    fn read(text: &str, root: &str) -> Self {
        let mut package = Self::default();
        let mut files = HashMap::new();
        let mut inside = String::new();
        for token in tokens(text) {
            match token {
                Token::Open(name, attributes) => {
                    let value = |wanted| attribute(attributes, wanted);
                    if name == "item"
                        && let (Some(id), Some(link)) = (value("id"), value("href"))
                    {
                        let path = resolved(root, &link);
                        let navigation = value("properties")
                            .is_some_and(|all| all.split(' ').any(|one| one == "nav"));
                        let old = value("media-type")
                            .is_some_and(|kind| kind == "application/x-dtbncx+xml");
                        if navigation {
                            package.contents.insert(0, path.clone());
                        } else if old {
                            package.contents.push(path.clone());
                        }
                        files.insert(id, path);
                    }
                    if name == "itemref"
                        && value("linear").as_deref() != Some("no")
                        && let Some(path) = value("idref").and_then(|id| files.get(&id))
                    {
                        package.pages.push(path.clone());
                    }
                    inside = name;
                }
                Token::Text(text) => {
                    let place = match &*inside {
                        "title" => &mut package.title,
                        "creator" => &mut package.author,
                        _ => continue,
                    };
                    if place.is_empty() {
                        *place = tidy(&decoded(text));
                    }
                }
                Token::Close(_) => inside.clear(),
            }
        }
        package
    }
}

/// Un lien, vu depuis la page qui le contient. Son ancre est laissée de côté.
fn resolved(from: &str, link: &str) -> String {
    let link = link.split('#').next().unwrap_or_default();
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in link.split('/') {
        match part {
            ".." => drop(parts.pop()),
            "." | "" => {}
            part => parts.push(part),
        }
    }
    unescaped(&parts.join("/"))
}

/// « %20 » est une espace.
fn unescaped(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| str::from_utf8(code).ok());
        let code = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = code.and_then(|_| after.get(2..)).unwrap_or(after);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// La table des matières : pour chaque page, ce qui y commence. Les deux formats se lisent
/// ensemble : dans l'un, le titre est dans le lien, et dans l'autre, il le précède.
fn contents(text: &str, path: &str) -> HashMap<String, Vec<Entry>> {
    let mut entries: HashMap<String, Vec<Entry>> = HashMap::new();
    let mut add = |link: &str, title: &str| {
        let title = tidy(title);
        if title.is_empty() {
            return;
        }
        let anchor = link.split_once('#').map(|(_, anchor)| unescaped(anchor));
        let list = entries.entry(resolved(path, link)).or_default();
        if list.iter().all(|(known, _)| *known != anchor) {
            list.push((anchor, title));
        }
    };
    let (mut title, mut link, mut listed) = (String::new(), None, true);
    for token in tokens(text) {
        match token {
            // Une page peut aussi lister ses images ou les pages du livre imprimé.
            Token::Open(name, attributes) if name == "nav" => {
                listed = attribute(attributes, "epub:type").is_none_or(|kind| kind == "toc");
            }
            Token::Open(name, attributes) if name == "a" => {
                title.clear();
                link = attribute(attributes, "href").filter(|_| listed);
            }
            Token::Open(name, _) if name == "navlabel" => title.clear(),
            Token::Open(name, attributes) if name == "content" => {
                if let Some(link) = attribute(attributes, "src") {
                    add(&link, &title);
                }
            }
            Token::Close(name) if name == "a" => {
                if let Some(link) = link.take() {
                    add(&link, &title);
                }
            }
            Token::Text(text) => title.push_str(&decoded(text)),
            _ => {}
        }
    }
    entries
}

/// Ajoute une page aux chapitres. `every` : sans table des matières, chaque page en est un.
fn add_page(chapters: &mut Vec<Chapter>, text: &str, entries: &[Entry], every: bool) {
    let start = entries.iter().find(|(anchor, _)| anchor.is_none());
    if every || start.is_some() || chapters.is_empty() {
        let title = start.map_or_default(|(_, title)| title.clone());
        let blocks = Vec::new();
        chapters.push(Chapter { title, blocks });
    }
    let mut writer = Writer {
        chapters,
        kind: Kind::Paragraph,
        text: String::new(),
    };
    // Ce qui ne se lit pas : on attend la fin de cette balise.
    let mut skipped: Option<String> = None;
    for token in tokens(text) {
        if let Some(name) = &skipped {
            if token == Token::Close(name.clone()) {
                skipped = None;
            }
            continue;
        }
        match token {
            Token::Open(name, attributes) => {
                let anchor = attribute(attributes, "id").or_else(|| attribute(attributes, "name"));
                let begins = |(id, _): &&Entry| id.is_some() && *id == anchor;
                if let Some((_, title)) = entries.iter().find(begins) {
                    writer.finish(Kind::Paragraph);
                    writer.begin(title);
                }
                match &*name {
                    "head" | "script" | "style" | "svg" | "math" => skipped = Some(name),
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => writer.finish(Kind::Heading),
                    "br" => writer.finish(if writer.kind == Kind::Heading {
                        Kind::Heading
                    } else {
                        Kind::Line
                    }),
                    "li" => {
                        writer.finish(Kind::Paragraph);
                        writer.text.push_str("• ");
                    }
                    name if is_block(name) => writer.finish(Kind::Paragraph),
                    _ => {}
                }
            }
            Token::Close(name) if is_block(&name) || name.starts_with('h') => {
                writer.finish(Kind::Paragraph);
            }
            Token::Close(_) => {}
            Token::Text(text) => writer.text.push_str(&decoded(text)),
        }
    }
    writer.finish(Kind::Paragraph);
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "li"
            | "ul"
            | "ol"
            | "blockquote"
            | "tr"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "aside"
            | "figure"
            | "figcaption"
            | "dt"
            | "dd"
            | "pre"
            | "hr"
            | "body"
    )
}

/// Le chapitre en train de s'écrire.
struct Writer<'a> {
    chapters: &'a mut Vec<Chapter>,
    kind: Kind,
    text: String,
}

impl Writer<'_> {
    /// Finit le morceau en cours. Le suivant sera de cette sorte.
    fn finish(&mut self, next: Kind) {
        let text = tidy(&std::mem::take(&mut self.text));
        let kind = std::mem::replace(&mut self.kind, next);
        if text.is_empty() || text == "•" {
            return;
        }
        if let Some(chapter) = self.chapters.last_mut() {
            if kind == Kind::Heading && chapter.title.is_empty() {
                chapter.title.clone_from(&text);
            }
            chapter.blocks.push(Block { kind, text });
        }
    }

    fn begin(&mut self, title: &str) {
        let title = title.to_owned();
        let blocks = Vec::new();
        self.chapters.push(Chapter { title, blocks });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_followed() {
        for (from, link, path) in [
            (
                "OEBPS/content.opf",
                "Text/un%20deux.xhtml#a",
                "OEBPS/Text/un deux.xhtml",
            ),
            ("a/b/toc.ncx", "../c.html", "a/c.html"),
            ("toc.ncx", "../../c%", "c%"),
        ] {
            assert_eq!(resolved(from, link), path);
        }
    }

    #[test]
    fn a_page_can_hold_several_chapters() {
        let page = "<html><head><title>non</title></head><body><h1>Le livre</h1><h2 id='c1'>I<br/>La mer</h2><p>Un<i>e</i> eau.<br>Bleue.</p><a name=\"c2\"></a><h2>II</h2><ul><li>Un<li></li></ul></body>";
        let entry = |anchor: &str, title: &str| (Some(anchor.to_owned()), title.to_owned());
        let entries = [entry("c1", "La mer"), entry("c2", "II")];
        let mut chapters = Vec::new();
        add_page(&mut chapters, page, &entries, false);
        let titles: Vec<_> = chapters.iter().map(|c| &*c.title).collect();
        assert_eq!(titles, ["Le livre", "La mer", "II"]);
        let blocks = chapters.get(1).map_or_default(|c| c.blocks.clone());
        let blocks: Vec<_> = blocks.iter().map(|b| (b.kind, &*b.text)).collect();
        assert_eq!(
            blocks,
            [
                (Kind::Heading, "I"),
                (Kind::Heading, "La mer"),
                (Kind::Paragraph, "Une eau."),
                (Kind::Line, "Bleue."),
            ]
        );
        assert_eq!(chapters.get(2).map(|c| c.blocks.len()), Some(2));
    }

    #[test]
    fn both_kinds_of_contents_are_read() {
        let old = "<ncx><navMap><navPoint><navLabel><text>Un</text></navLabel><content src='a.html#x'/></navPoint></navMap></ncx>";
        let new = "<nav epub:type='toc'><ol><li><a href='a.html#x'>U<b>n</b></a></li></ol></nav><nav epub:type='page-list'><a href='a.html#p1'>1</a></nav>";
        let expected = HashMap::from([(
            "t/a.html".to_owned(),
            vec![(Some("x".to_owned()), "Un".to_owned())],
        )]);
        assert_eq!(contents(old, "t/toc.ncx"), expected);
        assert_eq!(contents(new, "t/nav.xhtml"), expected);
    }
}

/// Un livre inventé, pour les essais.
#[cfg(test)]
pub mod sample {
    use std::{
        fs::File,
        io::{self, Write},
        path::Path,
    };

    use zip::{ZipWriter, write::SimpleFileOptions};

    const CONTAINER: &str =
        "<container><rootfiles><rootfile full-path=\"OEBPS/livre.opf\"/></rootfiles></container>";
    const PACKAGE: &str = "<package><metadata><dc:title>Le phare</dc:title><dc:creator>Anna Lise</dc:creator></metadata><manifest>\
        <item id='n' href='toc.ncx' media-type='application/x-dtbncx+xml'/>\
        <item id='c' href='couverture.xhtml'/><item id='a' href='un%20deux.xhtml'/><item id='b' href='trois.xhtml'/></manifest>\
        <spine toc='n'><itemref idref='c'/><itemref idref='a'/><itemref idref='b'/></spine></package>";
    const CONTENTS: &str = "<ncx><navMap>\
        <navPoint><navLabel><text>La lampe</text></navLabel><content src='un%20deux.xhtml'/></navPoint>\
        <navPoint><navLabel><text>Le vent</text></navLabel><content src='un%20deux.xhtml#vent'/></navPoint>\
        <navPoint><navLabel><text>L&#8217;aube</text></navLabel><content src='trois.xhtml'/></navPoint></navMap></ncx>";
    const LOCK: &str = "<encryption><EncryptedData><CipherData><CipherReference URI='OEBPS/trois.xhtml'/></CipherData></EncryptedData></encryption>";
    const FIRST: [&str; 3] = [
        "Le gardien montait chaque soir les deux cents marches, sans se presser, en comptant à voix basse. Arrivé en haut, il essuyait le verre avec un chiffon de laine et il allumait la lampe.",
        "« Encore une nuit ! » disait-il. Personne ne lui répondait : il n&rsquo;y avait là que la mer, et <i>parfois</i> un oiseau fatigué.",
        "— Tu vois quelque chose ? demandait sa fille, d'en bas.",
    ];
    const SECOND: &str = "Le vent se leva vers minuit. Il poussa d'abord la porte, puis les volets, puis toute la maison, et le phare se mit à chanter comme une bouteille.";

    /// Écrit le livre, verrouillé si l'on veut.
    pub fn write(path: &Path, locked: bool) -> io::Result<()> {
        let mut archive = ZipWriter::new(File::create(path)?);
        let first = FIRST
            .map(|text| format!("<p>{text}</p>"))
            .concat()
            .repeat(3);
        let second = format!("<p>{SECOND}</p>").repeat(6);
        let page = |body: &str| {
            format!(
                "<?xml version='1.0'?><html><head><title>x</title></head><body>{body}</body></html>"
            )
        };
        let mut files = vec![
            ("mimetype", "application/epub+zip".to_owned()),
            ("META-INF/container.xml", CONTAINER.to_owned()),
            ("OEBPS/livre.opf", PACKAGE.to_owned()),
            ("OEBPS/toc.ncx", CONTENTS.to_owned()),
            (
                "OEBPS/couverture.xhtml",
                page("<h1>Le phare</h1><p>Anna Lise</p>"),
            ),
            (
                "OEBPS/un deux.xhtml",
                page(&format!(
                    "<h2>La lampe</h2>{first}<h2 id='vent'>Le vent</h2>{second}"
                )),
            ),
            (
                "OEBPS/trois.xhtml",
                page("<h2>L’aube</h2><p>Au matin, la mer était plate.</p>"),
            ),
        ];
        if locked {
            files.push(("META-INF/encryption.xml", LOCK.to_owned()));
        }
        for (name, text) in files {
            archive.start_file(name, SimpleFileOptions::default())?;
            archive.write_all(text.as_bytes())?;
        }
        archive.finish()?;
        Ok(())
    }
}
