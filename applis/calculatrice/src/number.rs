//! Nombres décimaux à 18 chiffres : 0,1 + 0,2 donne exactement 0,3.

use std::cmp::Ordering;

/// Chiffres gardés pendant les calculs.
const DIGITS: u32 = 18;
/// 10 puissance [`DIGITS`].
const FULL: i128 = 10_i128.pow(DIGITS);
/// Au-delà, le nombre est refusé.
const LARGEST: i32 = 99;
/// Chiffres montrés au plus.
pub const SHOWN: i32 = 12;
/// Chiffres montrés devant une puissance de dix.
const SHORT: i32 = 8;

/// Un nombre : `digits` × 10^`power`. Toujours le plus court possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number {
    digits: i128,
    power: i32,
}

/// Pourquoi un calcul n'a pas de résultat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Division par zéro.
    Zero,
    /// Résultat trop grand.
    Large,
}

impl Number {
    pub const ZERO: Self = Self {
        digits: 0,
        power: 0,
    };

    /// Arrondit à 18 chiffres et retire les zéros de la fin. Un nombre trop petit vaut zéro.
    fn new(mut digits: i128, mut power: i32) -> Result<Self, Trouble> {
        while digits.abs() >= FULL * 10 {
            digits /= 10;
            power += 1;
        }
        if digits.abs() >= FULL {
            digits = halved(digits, 10);
            power += 1;
        }
        while digits != 0 && digits % 10 == 0 {
            digits /= 10;
            power += 1;
        }
        let number = Self { digits, power };
        match number.order() {
            _ if digits == 0 => Ok(Self::ZERO),
            order if order > LARGEST => Err(Trouble::Large),
            order if order < -LARGEST => Ok(Self::ZERO),
            _ => Ok(number),
        }
    }

    /// Lit « -12,5 » ou « 1,5e20 ».
    pub fn parse(text: &str) -> Option<Self> {
        let (text, power) = match text.split_once('e') {
            Some((text, power)) => (text, power.parse().ok()?),
            None => (text, 0),
        };
        let (whole, decimals) = text.split_once(',').unwrap_or((text, ""));
        if decimals.starts_with(['+', '-']) || decimals.len() > 200 {
            return None;
        }
        let digits = format!("{whole}{decimals}").parse().ok()?;
        let shift = i32::try_from(decimals.len()).ok()?;
        Self::new(digits, i32::checked_sub(power, shift)?).ok()
    }

    /// Puissance de dix du premier chiffre.
    fn order(self) -> i32 {
        let length = self.digits.unsigned_abs().checked_ilog10().unwrap_or(0);
        self.power.saturating_add(length.cast_signed())
    }

    pub fn negated(self) -> Self {
        Self {
            digits: -self.digits,
            ..self
        }
    }

    pub fn plus(self, other: Self) -> Result<Self, Trouble> {
        let (high, low) = if self.power >= other.power {
            (self, other)
        } else {
            (other, self)
        };
        if high == Self::ZERO {
            return Ok(low);
        }
        let gap = high.power.abs_diff(low.power);
        // Avec un tel écart, le petit ne change aucun des 18 chiffres.
        if gap > 2 * DIGITS {
            return Ok(if high.order() > low.order() {
                high
            } else {
                low
            });
        }
        // D'abord le plus grand, autant que possible, puis le petit perd le reste.
        let lifted = gap.min(DIGITS);
        let digits =
            high.digits * 10_i128.pow(lifted) + halved(low.digits, 10_i128.pow(gap - lifted));
        Self::new(digits, high.power - lifted.cast_signed())
    }

    pub fn times(self, other: Self) -> Result<Self, Trouble> {
        Self::new(self.digits * other.digits, self.power + other.power)
    }

    pub fn over(self, other: Self) -> Result<Self, Trouble> {
        if other.digits == 0 {
            return Err(Trouble::Zero);
        }
        let length = self.digits.unsigned_abs().checked_ilog10().unwrap_or(0);
        let lifted = 2 * DIGITS - length;
        let digits = halved(self.digits * 10_i128.pow(lifted), other.digits);
        Self::new(digits, self.power - other.power - lifted.cast_signed())
    }

    /// Un centième.
    pub fn percent(self) -> Self {
        Self::new(self.digits, self.power - 2).unwrap_or(Self::ZERO)
    }

    /// Le même, arrondi à `count` chiffres.
    fn rounded(self, count: i32) -> Self {
        let length = self.digits.unsigned_abs().checked_ilog10().unwrap_or(0) + 1;
        let extra = length.cast_signed() - count;
        match extra.cmp(&0) {
            Ordering::Greater => {
                let digits = halved(self.digits, 10_i128.pow(extra.unsigned_abs()));
                Self::new(digits, self.power + extra).unwrap_or(self)
            }
            _ => self,
        }
    }

    /// Écriture que [`Self::parse`] relit sans perte.
    pub fn raw(self) -> String {
        match self.power {
            0 => self.digits.to_string(),
            power => format!("{}e{power}", self.digits),
        }
    }

    /// Écriture à montrer : 12 chiffres au plus, ou une puissance de dix.
    pub fn shown(self) -> String {
        let order = self.order();
        let digits = (SHOWN - (-order).max(0)).clamp(1, SHOWN);
        let number = self.rounded(digits);
        let order = number.order();
        if (-7..SHOWN).contains(&order) {
            return number.plain();
        }
        let number = self.rounded(SHORT);
        let power: String = number.order().to_string().chars().map(raised).collect();
        let mantissa = Self {
            power: number.power - number.order(),
            ..number
        };
        format!("{} × 10{power}", mantissa.plain())
    }

    fn plain(self) -> String {
        let mut text = self.digits.unsigned_abs().to_string();
        let sign = if self.digits < 0 { "-" } else { "" };
        for _ in 0..self.power {
            text.push('0');
        }
        let decimals = usize::try_from(-self.power).unwrap_or(0);
        while text.len() <= decimals {
            text.insert(0, '0');
        }
        if decimals > 0 {
            text.insert(text.len() - decimals, ',');
        }
        grouped(&format!("{sign}{text}"))
    }
}

/// Divise en arrondissant au plus proche.
fn halved(digits: i128, by: i128) -> i128 {
    let (quotient, rest) = (digits / by, digits % by);
    let up = rest.unsigned_abs() >= by.unsigned_abs().div_ceil(2);
    let away = if (digits < 0) == (by < 0) { 1 } else { -1 };
    quotient + if up { away } else { 0 }
}

/// Sépare les milliers de la partie entière, et pose un vrai signe moins.
pub fn grouped(text: &str) -> String {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => ("\u{2212}", rest),
        None => ("", text),
    };
    let whole = text.find(',').unwrap_or(text.len());
    let mut result = sign.to_owned();
    for (index, c) in text.char_indices() {
        if index > 0 && index < whole && (whole - index).is_multiple_of(3) {
            result.push('\u{202f}');
        }
        result.push(c);
    }
    result
}

const RAISED: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];

fn raised(c: char) -> char {
    let digit = c.to_digit(10).and_then(|digit| usize::try_from(digit).ok());
    digit
        .and_then(|digit| RAISED.get(digit).copied())
        .unwrap_or('⁻')
}

/// Le signe normal d'un signe en exposant, que les polices n'ont pas tous.
pub fn lowered(c: char) -> Option<char> {
    if c == '⁻' {
        return Some('\u{2212}');
    }
    let digit = RAISED.iter().position(|raised| *raised == c)?;
    char::from_digit(u32::try_from(digit).ok()?, 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(text: &str) -> Number {
        let found = Number::parse(text);
        assert!(found.is_some(), "{text}");
        found.unwrap_or(Number::ZERO)
    }

    fn shown(result: Result<Number, Trouble>) -> String {
        result.map_or_else(|e| format!("{e:?}"), Number::shown)
    }

    #[test]
    fn decimals_are_exact() {
        assert_eq!(shown(number("0,1").plus(number("0,2"))), "0,3");
        assert_eq!(shown(number("3,7").times(number("3"))), "11,1");
        assert_eq!(shown(number("1").plus(number("-0,9"))), "0,1");
        let third = number("1").over(number("3"));
        assert_eq!(shown(third), "0,33333333333");
        assert_eq!(shown(third.and_then(|x| x.times(number("3")))), "1");
        assert_eq!(shown(number("2").over(number("3"))), "0,66666666667");
        assert_eq!(shown(number("-7").over(number("2"))), "\u{2212}3,5");
        assert_eq!(shown(number("7").over(number("0"))), "Zero");
    }

    #[test]
    fn long_numbers_use_powers_of_ten() {
        let big = number("999999999999");
        assert_eq!(big.shown(), "999\u{202f}999\u{202f}999\u{202f}999");
        assert_eq!(shown(big.plus(number("1"))), "1 × 10¹²");
        assert_eq!(shown(big.times(big)), "1 × 10²⁴");
        assert_eq!(number("1234000000000").shown(), "1,234 × 10¹²");
        assert_eq!(shown(number("1").over(big)), "1 × 10⁻¹²");
        assert_eq!(number("0,000001").shown(), "0,000001");
        assert_eq!(number("1560").shown(), "1\u{202f}560");
        assert_eq!(number("1,5e99").times(number("10")), Err(Trouble::Large));
        assert_eq!(number("1e99").plus(number("1e-99")), Ok(number("1e99")));
        // Un écart de 20 : le petit n'arrondit que le dernier chiffre.
        assert_eq!(number("1e20").plus(number("1")), Ok(number("1e20")));
        assert_eq!(shown(number("1e20").plus(number("-1e20"))), "0");
    }

    #[test]
    fn raw_text_loses_nothing() {
        for text in ["0", "-12,5", "1560", "1,23456789012345678", "1e-9", "3e40"] {
            assert_eq!(Number::parse(&number(text).raw()), Some(number(text)));
        }
        for text in ["", "-", "1,-2", "abc", "1e", "1,2,3"] {
            assert_eq!(Number::parse(text), None, "{text}");
        }
    }
}
