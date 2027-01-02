//! Le calcul en cours : ce qui est tapé, et son résultat.

use crate::number::{Number, SHOWN, Trouble, grouped};

/// Longueur maximale d'un calcul, en nombres et en signes.
const LONGEST: usize = 60;

/// Une opération.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Plus,
    Minus,
    Times,
    Over,
}

impl Operation {
    pub const ALL: [Self; 4] = [Self::Over, Self::Times, Self::Minus, Self::Plus];

    /// Le signe à l'écran.
    pub fn sign(self) -> &'static str {
        match self {
            Self::Plus => "+",
            Self::Minus => "\u{2212}",
            Self::Times => "×",
            Self::Over => "÷",
        }
    }
}

/// Une touche.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Digit(char),
    Comma,
    Percent,
    Operation(Operation),
    /// Retire le dernier signe.
    Erase,
    /// Vide la ligne.
    Clear,
    Equal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    /// Un nombre tel que tapé, ou tel que [`Number::raw`] l'écrit.
    Number {
        text: String,
        percent: bool,
    },
    Operation(Operation),
}

/// Un calcul.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    items: Vec<Item>,
    /// « = » a fixé le résultat.
    fixed: bool,
}

impl Line {
    /// Repart d'un résultat.
    pub fn from_number(number: Number) -> Self {
        Self {
            items: vec![Item::Number {
                text: number.raw(),
                percent: false,
            }],
            fixed: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn is_fixed(&self) -> bool {
        self.fixed
    }

    /// L'opération en cours : la dernière tapée.
    pub fn operation(&self) -> Option<Operation> {
        if self.fixed {
            return None;
        }
        self.items.iter().rev().find_map(|item| match item {
            Item::Operation(operation) => Some(*operation),
            Item::Number { .. } => None,
        })
    }

    /// Traite une touche. Renvoie vrai si « = » vient de terminer un calcul.
    pub fn press(&mut self, key: Key) -> bool {
        match key {
            Key::Clear => *self = Self::default(),
            Key::Erase => self.erase(),
            Key::Equal => return self.fix(),
            Key::Digit(_) | Key::Comma if self.fixed => {
                *self = Self::default();
                self.press(key);
            }
            Key::Digit(digit) => self.digit(digit),
            Key::Comma => {
                let text = self.number();
                if let Some(text) = text
                    && !text.contains([',', 'e'])
                {
                    if matches!(text.as_str(), "" | "-") {
                        text.push('0');
                    }
                    text.push(',');
                }
            }
            Key::Percent => {
                self.resume();
                if let Some(Item::Number { text, percent }) = self.items.last_mut() {
                    *percent |= Number::parse(text).is_some();
                }
            }
            Key::Operation(operation) => {
                self.resume();
                self.operate(operation);
            }
        }
        false
    }

    /// Continue avec le résultat, s'il est fixé.
    fn resume(&mut self) {
        if self.fixed
            && let Ok(number) = self.result()
        {
            *self = Self::from_number(number);
        }
    }

    /// Le nombre en train d'être tapé, ou un nouveau. `None` s'il est complet.
    fn number(&mut self) -> Option<&mut String> {
        if !matches!(self.items.last(), Some(Item::Number { .. })) {
            if self.items.len() >= LONGEST {
                return None;
            }
            self.items.push(Item::Number {
                text: String::new(),
                percent: false,
            });
        }
        match self.items.last_mut() {
            Some(Item::Number {
                text,
                percent: false,
            }) => Some(text),
            _ => None,
        }
    }

    fn digit(&mut self, digit: char) {
        let Some(text) = self.number() else {
            return;
        };
        if matches!(text.as_str(), "0" | "-0") {
            text.pop();
        }
        if !text.contains('e') && digits(text) < SHOWN.unsigned_abs() as usize {
            text.push(digit);
        }
    }

    fn operate(&mut self, operation: Operation) {
        let minus = operation == Operation::Minus;
        // « 5 × − » : le signe attend un nombre négatif. Une autre opération le remplace.
        if let Some(Item::Number { text, .. }) = self.items.last_mut() {
            if text == "-" {
                if minus {
                    return;
                }
                self.items.pop();
            } else if text.ends_with(',') {
                text.pop();
            }
        }
        let room = self.items.len() < LONGEST;
        match self.items.last_mut() {
            None | Some(Item::Operation(Operation::Times | Operation::Over)) if minus => {
                self.minus();
            }
            Some(Item::Operation(last)) => *last = operation,
            Some(Item::Number { .. }) if room => {
                self.items.push(Item::Operation(operation));
            }
            None | Some(Item::Number { .. }) => {}
        }
    }

    fn minus(&mut self) {
        if let Some(text) = self.number() {
            text.push('-');
        }
    }

    fn erase(&mut self) {
        if std::mem::take(&mut self.fixed) {
            return;
        }
        match self.items.last_mut() {
            Some(Item::Number { percent, .. }) if *percent => *percent = false,
            // Un résultat repris s'en va d'un bloc : tous ses chiffres ne sont pas montrés.
            Some(Item::Number { text, .. }) if text.len() > 1 && !is_result(text) => {
                text.pop();
            }
            _ => {
                self.items.pop();
            }
        }
    }

    fn fix(&mut self) -> bool {
        if self.fixed || self.result().is_err() {
            return false;
        }
        while let Some(last) = self.items.last_mut() {
            match last {
                Item::Number { text, .. } if text != "-" => {
                    if text.ends_with(',') {
                        text.pop();
                    }
                    break;
                }
                _ => {
                    self.items.pop();
                }
            }
        }
        let calculates = |item: &Item| {
            matches!(
                item,
                Item::Operation(_) | Item::Number { percent: true, .. }
            )
        };
        self.fixed = self.items.iter().any(calculates);
        self.fixed
    }

    /// Le résultat. Ce qui n'est pas fini ne compte pas.
    ///
    /// # Errors
    ///
    /// Division par zéro, ou résultat trop grand.
    pub fn result(&self) -> Result<Number, Trouble> {
        let mut total = Number::ZERO;
        let mut term = Term::default();
        let mut operation = Operation::Plus;
        for item in &self.items {
            match item {
                Item::Operation(next) => operation = *next,
                Item::Number { text, percent } => {
                    let Some(mut value) = Number::parse(text) else {
                        continue;
                    };
                    if *percent {
                        value = value.percent();
                    }
                    match operation {
                        Operation::Times => term.multiply(value.times(term.value)?),
                        Operation::Over => term.multiply(term.value.over(value)?),
                        Operation::Plus | Operation::Minus => {
                            total = total.plus(term.amount(total)?)?;
                            term = Term {
                                value,
                                minus: operation == Operation::Minus,
                                percent: *percent,
                            };
                        }
                    }
                }
            }
        }
        // Un pourcentage seul n'a rien à quoi s'appliquer.
        if self.items.len() == 1 {
            return Ok(term.value);
        }
        total.plus(term.amount(total)?)
    }

    /// Le calcul, comme il s'écrit.
    pub fn shown(&self) -> String {
        let items: Vec<_> = self.items.iter().map(Item::shown).collect();
        items.join(" ")
    }

    /// Écriture pour le fichier.
    pub fn save(&self) -> String {
        let mut text = Vec::new();
        for item in &self.items {
            text.push(match item {
                Item::Operation(operation) => operation.sign().to_owned(),
                Item::Number { text, percent } => {
                    format!("{text}{}", if *percent { "%" } else { "" })
                }
            });
        }
        if self.fixed {
            text.push("=".to_owned());
        }
        text.join(" ")
    }

    /// Relit [`Self::save`]. Un texte abîmé donne `None`.
    pub fn load(text: &str) -> Option<Self> {
        let mut line = Self::default();
        for word in text.split_whitespace().take(LONGEST + 2) {
            if word == "=" {
                line.fixed = line.result().is_ok();
                break;
            }
            let after_number = matches!(line.items.last(), Some(Item::Number { .. }));
            let operation = Operation::ALL.into_iter().find(|x| x.sign() == word);
            line.items.push(match operation {
                Some(operation) if after_number => Item::Operation(operation),
                None if !after_number => {
                    let (text, percent) = match word.strip_suffix('%') {
                        Some(text) => (text, true),
                        None => (word, false),
                    };
                    if text != "-" {
                        Number::parse(text)?;
                    }
                    Item::Number {
                        text: text.to_owned(),
                        percent,
                    }
                }
                _ => return None,
            });
        }
        Some(line)
    }
}

/// Un terme de la somme.
struct Term {
    value: Number,
    minus: bool,
    /// « 15 % » seul : une part de ce qui précède.
    percent: bool,
}

impl Default for Term {
    fn default() -> Self {
        Self {
            value: Number::ZERO,
            minus: false,
            percent: false,
        }
    }
}

impl Term {
    fn multiply(&mut self, value: Number) {
        self.value = value;
        self.percent = false;
    }

    /// Ce qu'il ajoute à `total`.
    fn amount(&self, total: Number) -> Result<Number, Trouble> {
        let value = if self.percent && total != Number::ZERO {
            total.times(self.value)?
        } else {
            self.value
        };
        Ok(if self.minus { value.negated() } else { value })
    }
}

fn digits(text: &str) -> usize {
    text.chars().filter(char::is_ascii_digit).count()
}

fn is_result(text: &str) -> bool {
    text.contains('e') || digits(text) > SHOWN.unsigned_abs() as usize
}

impl Item {
    fn shown(&self) -> String {
        match self {
            Self::Operation(operation) => operation.sign().to_owned(),
            Self::Number { text, percent } => {
                let number = Number::parse(text).filter(|_| is_result(text));
                let text = number.map_or_else(|| grouped(text), Number::shown);
                format!("{text}{}", if *percent { "\u{a0}%" } else { "" })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tape un calcul : « < » efface un signe, « C » vide la ligne.
    fn typed(keys: &str) -> Line {
        let mut line = Line::default();
        for c in keys.chars().filter(|c| *c != ' ') {
            line.press(match c {
                '+' => Key::Operation(Operation::Plus),
                '-' => Key::Operation(Operation::Minus),
                '*' => Key::Operation(Operation::Times),
                '/' => Key::Operation(Operation::Over),
                '%' => Key::Percent,
                ',' => Key::Comma,
                '=' => Key::Equal,
                '<' => Key::Erase,
                'C' => Key::Clear,
                digit => Key::Digit(digit),
            });
        }
        line
    }

    fn result(keys: &str) -> String {
        let result = typed(keys).result();
        result.map_or_else(|e| format!("{e:?}"), Number::shown)
    }

    #[test]
    fn calculates_as_in_a_shop() {
        for (keys, expected) in [
            ("48*12,5", "600"),
            ("600-15%", "510"),
            ("600+15%", "690"),
            ("600+200-15%", "680"),
            ("200*15%", "30"),
            ("15%", "0,15"),
            ("100+50*10%", "105"),
            ("2+3*4", "14"),
            ("20-12/4*2", "14"),
            ("0,1+0,2", "0,3"),
            ("780/0", "Zero"),
            ("780/0,5", "1\u{202f}560"),
            // Ce qui n'est pas fini ne compte pas.
            ("600-", "600"),
            ("600*-", "600"),
            ("", "0"),
            ("-5+2", "\u{2212}3"),
            ("6*-2", "\u{2212}12"),
            ("6*-/2", "3"),
            ("6+-*2", "12"),
            ("10/3=*3", "10"),
            ("5=7", "57"),
            ("2+3=7", "7"),
            ("2+3=+1", "6"),
            ("2+3==<4", "36"),
        ] {
            assert_eq!(result(keys), expected, "{keys}");
        }
    }

    #[test]
    fn writes_what_was_typed() {
        for (keys, expected) in [
            ("1560/2", "1\u{202f}560 ÷ 2"),
            ("600-15%", "600 \u{2212} 15\u{a0}%"),
            ("007,50", "7,50"),
            (",5", "0,5"),
            ("1,,2", "1,2"),
            ("12,+", "12 +"),
            ("15%<", "15"),
            ("15%3", "15\u{a0}%"),
            ("12<<<4", "4"),
            ("12+3C", ""),
            ("1234567890123", "123\u{202f}456\u{202f}789\u{202f}012"),
            ("2/3=+1", "0,66666666667 + 1"),
            ("2/3=+1<<<", ""),
        ] {
            assert_eq!(typed(keys).shown(), expected, "{keys}");
        }
        assert_eq!(typed("2+3*").operation(), Some(Operation::Times));
        assert_eq!(typed("2+3=").operation(), None);
    }

    #[test]
    fn comes_back_as_it_was() {
        for keys in ["", "600-15%", "600-", "2/3=", "2/3=*", "5*-", "12,", "1/0"] {
            let line = typed(keys);
            assert_eq!(Line::load(&line.save()), Some(line), "{keys}");
        }
        for text in ["12 12", "× 3", "abc", "3 + +"] {
            assert_eq!(Line::load(text), None, "{text}");
        }
    }
}
