//! Des tailles de fichiers, écrites pour être lues.

/// Une taille : « 12 Ko », « 1,2 Mo ». L'espace est insécable.
#[must_use]
pub fn size(bytes: u64) -> String {
    if bytes < 1_000_000 {
        return format!("{}\u{a0}Ko", bytes.div_ceil(1000));
    }
    format!("{}\u{a0}Mo", millions(bytes))
}

/// La même, en millions d'octets et sans l'unité : « 0,7 ».
#[must_use]
pub fn millions(bytes: u64) -> String {
    let tenths = bytes.saturating_add(50_000) / 100_000;
    if tenths >= 1000 {
        return (tenths / 10).to_string();
    }
    format!("{},{}", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        for (bytes, text) in [
            (0, "0\u{a0}Ko"),
            (1, "1\u{a0}Ko"),
            (12_300, "13\u{a0}Ko"),
            (1_234_567, "1,2\u{a0}Mo"),
            (123_456_789, "123\u{a0}Mo"),
        ] {
            assert_eq!(size(bytes), text);
        }
        assert_eq!(millions(700_000), "0,7");
    }
}
