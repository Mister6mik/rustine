//! Ce que la puce demande sur le téléphone : des réglages du fabricant, par leur nom.

use std::{collections::HashMap, fs};

use crate::wire::Request;

const FILES: [&str; 4] = [
    "/vendor/build.prop",
    "/vendor/default.prop",
    "/vendor/odm/etc/build.prop",
    "/vendor/odm/build.prop",
];
/// Android ne garde pas de valeur plus longue.
const LONGEST: usize = 91;

/// Les réglages du fabricant.
#[derive(Debug, Default)]
pub struct Properties(HashMap<String, String>);

impl Properties {
    /// Lit ceux du téléphone. Un fichier absent n'est pas une erreur.
    pub fn load() -> Self {
        let mut properties = Self::default();
        for file in FILES {
            // Un octet illisible dans un commentaire ne doit pas tout faire perdre.
            let text = fs::read(file).unwrap_or_default();
            properties.add(&String::from_utf8_lossy(&text));
        }
        properties.add_boot(&fs::read_to_string("/proc/cmdline").unwrap_or_default());
        properties
    }

    fn add(&mut self, text: &str) {
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            if let Some((key, value)) = line.split_once('=') {
                let (key, value) = (key.trim().to_owned(), value.trim().to_owned());
                // Comme sous Android, le premier fichier qui en parle a raison.
                self.0.entry(key).or_insert(value);
            }
        }
    }

    /// Ceux que le programme de démarrage donne au noyau.
    fn add_boot(&mut self, line: &str) {
        for word in line.split_whitespace() {
            let word = word.strip_prefix("androidboot.");
            if let Some((key, value)) = word.and_then(|word| word.split_once('=')) {
                self.0.insert(format!("ro.boot.{key}"), value.to_owned());
            }
        }
    }

    /// Une valeur, vide si elle n'existe pas.
    fn get(&self, key: &str) -> &str {
        let found = self.0.get(key).or_else(|| {
            // `ro.product.model` est rangé sous le nom de la partition qui le donne.
            let rest = key.strip_prefix("ro.product.")?;
            ["product", "odm", "vendor", "system_ext", "system"]
                .iter()
                .find_map(|part| self.0.get(&format!("ro.product.{part}.{rest}")))
        });
        let value = found.map_or("", String::as_str);
        value.get(..LONGEST).unwrap_or(value)
    }

    /// Répond à une demande. Le nom demandé est rendu aussi, pour le récit.
    pub fn answer(&self, request: &Request) -> (Vec<Vec<u8>>, String) {
        let number = |value: i32| value.to_le_bytes().to_vec();
        match (request.operation, &request.elements) {
            (0x400f, Some(elements)) => {
                let key = elements.first().map_or(&[][..], Vec::as_slice);
                let key = key.split(|b| *b == 0).next().unwrap_or_default();
                let key =
                    String::from_utf8_lossy(key).replace(|c: char| !c.is_ascii_graphic(), "?");
                let value = self.get(&key);
                let length = i32::try_from(value.len()).unwrap_or_default();
                let text = value.bytes().chain([0]).collect();
                (vec![number(length), text], key)
            }
            // Réglage de puissance selon la position du téléphone : aucun.
            (0x4010, _) => (vec![number(0), number(0)], "puissance".to_owned()),
            (other, _) => (vec![number(-2)], format!("{other:#x}, inconnue")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Assembler, tests::ask};

    fn answer(operation: u32, key: &[u8]) -> Option<(Vec<Vec<u8>>, String)> {
        let mut properties = Properties::default();
        properties.add("# bla=1\nro.a=1\nro.product.vendor.model=Essai\nro.a=2\n");
        properties.add_boot("quiet androidboot.mode=normal");
        let mut assembler = Assembler::default();
        let frames = ask(operation, &[key]);
        let request = frames.iter().find_map(|frame| assembler.push(frame))?;
        Some(properties.answer(&request))
    }

    #[test]
    fn answers_with_the_maker_settings() {
        let value = |key: &str| {
            let elements = answer(0x400f, key.as_bytes()).map(|(elements, _)| elements);
            let mut elements = elements.unwrap_or_default();
            let text = elements.pop().unwrap_or_default();
            (elements, String::from_utf8_lossy(&text).into_owned())
        };
        assert_eq!(value("ro.a\0xx"), (vec![vec![1, 0, 0, 0]], "1\0".into()));
        assert_eq!(value("ro.product.model").1, "Essai\0");
        assert_eq!(value("ro.boot.mode").1, "normal\0");
        assert_eq!(value("# bla"), (vec![vec![0; 4]], "\0".into()));
        let unknown = answer(0x4000, b"").map(|(elements, _)| elements);
        assert_eq!(unknown, Some(vec![vec![0xfe, 255, 255, 255]]));
    }
}
