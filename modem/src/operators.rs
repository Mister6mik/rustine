//! Les opérateurs français, reconnus aux cinq premiers chiffres de leurs cartes.
//!
//! Ces nombres sont publics et communs à tous les clients d'un opérateur.

/// Un opérateur.
#[derive(Debug, PartialEq, Eq)]
pub struct Operator {
    /// Son nom.
    pub name: &'static str,
    /// Le point d'accès que son réseau 4G demande dès l'inscription, avec son nom
    /// d'utilisateur et son mot de passe, publics eux aussi.
    pub access: (&'static str, &'static str, &'static str),
}

const KNOWN: [(&[&str], Operator); 4] = [
    (
        &["20815", "20816"],
        Operator {
            name: "Free",
            access: ("free", "", ""),
        },
    ),
    (
        &["20801", "20802"],
        Operator {
            name: "Orange",
            access: ("orange", "orange", "orange"),
        },
    ),
    (
        &["20809", "20810", "20811", "20813"],
        Operator {
            name: "SFR",
            access: ("sl2sfr", "", ""),
        },
    ),
    (
        &["20820", "20821", "20888"],
        Operator {
            name: "Bouygues Telecom",
            access: ("mmsbouygtel.com", "", ""),
        },
    ),
];

/// L'opérateur de ces cinq chiffres, s'il est connu.
pub fn of(code: &str) -> Option<&'static Operator> {
    let mut known = KNOWN.iter();
    known.find_map(|(codes, operator)| codes.contains(&code).then_some(operator))
}
