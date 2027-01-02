//! Lit les balises d'un livre, même mal fermées : rien n'est supposé juste.

/// Un morceau de page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token<'a> {
    /// Une balise ouvrante : son nom sans préfixe, en minuscules, et ses attributs.
    Open(String, &'a str),
    /// Une balise fermante. Une balise vide s'ouvre, puis se ferme.
    Close(String),
    Text(&'a str),
}

/// Découpe une page. Les commentaires et les déclarations sont sautés.
pub fn tokens(mut rest: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    while !rest.is_empty() {
        let Some(start) = rest.find('<') else {
            tokens.push(Token::Text(rest));
            break;
        };
        let (text, tag) = rest.split_at(start);
        if !text.is_empty() {
            tokens.push(Token::Text(text));
        }
        let end = if tag.starts_with("<!--") {
            "-->"
        } else if tag.starts_with("<![CDATA[") {
            "]]>"
        } else {
            ">"
        };
        let Some((inside, after)) = tag.split_once(end) else {
            break;
        };
        rest = after;
        if let Some(text) = inside.strip_prefix("<![CDATA[") {
            tokens.push(Token::Text(text));
            continue;
        }
        let inside = inside.strip_prefix('<').unwrap_or(inside);
        if inside.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = inside.strip_prefix('/') {
            tokens.push(Token::Close(local(name)));
            continue;
        }
        let (inside, empty) = match inside.strip_suffix('/') {
            Some(inside) => (inside, true),
            None => (inside, false),
        };
        let (name, attributes) = inside
            .split_once(char::is_whitespace)
            .unwrap_or((inside, ""));
        let name = local(name);
        tokens.push(Token::Open(name.clone(), attributes));
        if empty {
            tokens.push(Token::Close(name));
        }
    }
    tokens
}

/// Un nom sans son préfixe : « dc:title » est un « title ».
fn local(name: &str) -> String {
    let name = name.trim();
    let name = name.rsplit(':').next().unwrap_or(name);
    name.to_ascii_lowercase()
}

/// La valeur d'un attribut, telle qu'elle est écrite dans la page.
pub fn attribute(attributes: &str, wanted: &str) -> Option<String> {
    let mut rest = attributes;
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.trim().rsplit(char::is_whitespace).next()?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, next) = after.get(1..)?.split_once(quote)?;
        if name.eq_ignore_ascii_case(wanted) {
            return Some(decoded(value));
        }
        rest = next;
    }
    None
}

/// Remplace « &eacute; », « &#233; » et « &#xe9; » par leur lettre.
pub fn decoded(text: &str) -> String {
    let mut clear = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        clear.push_str(before);
        let named = after
            .split_once(';')
            .and_then(|(name, next)| Some((entity(name)?, next)));
        if let Some((letter, next)) = named {
            clear.push(letter);
            rest = next;
        } else {
            clear.push('&');
            rest = after;
        }
    }
    clear + rest
}

/// Les lettres qui ont un nom, chacune après le sien.
const NAMES: &str = "amp& lt< gt> quot\" apos' nbsp\u{a0} laquo« raquo» eacuteé egraveè \
    ecircê eumlë agraveà acircâ aumlä ccedilç icircî iumlï ocircô oumlö ugraveù ucircû \
    uumlü Eacute\u{c9} Egrave\u{c8} Ecirc\u{ca} Agrave\u{c0} Acirc\u{c2} Ccedil\u{c7} \
    Icirc\u{ce} Ocirc\u{d4} oelig\u{153} OElig\u{152} aeligæ AEligÆ hellip\u{2026} \
    mdash\u{2014} ndash\u{2013} lsquo\u{2018} rsquo\u{2019} ldquo\u{201c} rdquo\u{201d} \
    deg° middot· times× euro€ shy\u{ad} thinsp\u{2009} copy© sect§ ordmº ntildeñ";

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(number) => u32::from_str_radix(number, 16),
            None => number.parse(),
        };
        return char::from_u32(code.ok()?);
    }
    NAMES.split(' ').find_map(|pair| {
        let letter = pair.strip_prefix(name)?;
        let mut letters = letter.chars();
        letters.next().filter(|_| letters.next().is_none())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tags_and_survives_bad_ones() {
        let page = "<?xml?><!DOCTYPE html><P class='a'>Un <!-- <b> --><br/>deux</p><dc:title>x";
        let open = |name: &str, attributes| Token::Open(name.to_owned(), attributes);
        let close = |name: &str| Token::Close(name.to_owned());
        assert_eq!(
            tokens(page),
            [
                open("p", "class='a'"),
                Token::Text("Un "),
                open("br", ""),
                close("br"),
                Token::Text("deux"),
                close("p"),
                open("title", ""),
                Token::Text("x"),
            ]
        );
        for bad in [
            "<",
            "<a",
            "a<b",
            "<!--",
            "< >",
            "</",
            "<![CDATA[x",
            "é<é é='é",
        ] {
            tokens(bad);
        }
    }

    #[test]
    fn reads_attributes_and_letters() {
        let attributes = r#"xml:id="a" href = 'b&amp;c' title="d"#;
        assert_eq!(attribute(attributes, "href").as_deref(), Some("b&c"));
        assert_eq!(attribute(attributes, "title"), None);
        assert_eq!(attribute("é=é", "é"), None);
        assert_eq!(
            decoded("&laquo;&nbsp;&#201;t&#xe9; &amp; &rien; & fin&"),
            "«\u{a0}Été & &rien; & fin&"
        );
        assert_eq!(decoded("&#0;&#xffffffff;").chars().count(), 13);
    }
}
