//! Le haut-parleur : quels interrupteurs l'allument, et la sortie qui le nourrit.
//!
//! Sur le Wiko, la puce audio a trois sorties analogiques, et un amplificateur à part que
//! commande `Ext_Speaker_Amp_Switch`. Le fabricant ne dit pas à laquelle il est branché.

use std::{fs, io, path::Path};

use crate::{
    control::Mixer,
    pcm::{CHANNELS, Output, PERIOD, PERIODS},
};

pub(crate) const MIXER: &str = "/dev/snd/controlC0";
const OUTPUT: &str = "/dev/snd/pcmC0D0p";
/// Numéro du chemin retenu après un essai. Sans ce fichier, c'est le premier.
pub const CHOICE: &str = "/data/haut-parleur";

/// Un chemin vers le haut-parleur : ses interrupteurs, dans l'ordre où les fermer.
#[derive(Debug, PartialEq, Eq)]
pub struct Route {
    /// Ce qui le distingue, en quelques mots.
    pub name: &'static str,
    switches: &'static [&'static str],
}

impl Route {
    /// Tous les chemins connus, du plus probable au moins probable.
    pub const ALL: &'static [Self] = &[
        Self {
            name: "sortie ligne et amplificateur",
            switches: &["Speaker_Amp_Switch", "Ext_Speaker_Amp_Switch"],
        },
        Self {
            name: "sortie casque et amplificateur",
            switches: &[
                "Audio_Amp_L_Switch",
                "Audio_Amp_R_Switch",
                "Ext_Speaker_Amp_Switch",
            ],
        },
        Self {
            name: "sortie écouteur et amplificateur",
            switches: &[
                "Voice_Amp_Switch",
                "Receiver_Speaker_Switch",
                "Ext_Speaker_Amp_Switch",
            ],
        },
        Self {
            name: "écouteur seul",
            switches: &["Voice_Amp_Switch"],
        },
    ];

    /// Le chemin qui porte ce numéro, à partir de 1.
    #[must_use]
    pub fn numbered(text: &str) -> Option<&'static Self> {
        let index = text.trim().parse::<usize>().ok()?.checked_sub(1)?;
        Self::ALL.get(index)
    }

    /// Le chemin retenu, ou le plus probable.
    #[must_use]
    pub fn chosen() -> Option<&'static Self> {
        let text = fs::read_to_string(CHOICE).unwrap_or_default();
        Self::numbered(&text).or(Self::ALL.first())
    }
}

/// Gain des sorties de la puce. À 8 dB, leur valeur de départ, un son fort saturerait.
const GAINS: [&str; 5] = [
    "Lineout_PGAL_GAIN",
    "Lineout_PGAR_GAIN",
    "Headset_PGAL_GAIN",
    "Headset_PGAR_GAIN",
    "Handset_PGA_GAIN",
];

/// Le haut-parleur allumé. Il s'éteint quand on l'oublie.
pub struct Speaker {
    output: Output,
    mixer: Mixer,
    route: &'static Route,
}

impl Speaker {
    /// Silence qui vide la mémoire de la carte, en blocs.
    pub(crate) const TAIL: usize = PERIODS + 1;

    /// Allume le haut-parleur par ce chemin.
    ///
    /// # Errors
    ///
    /// Si la carte son est absente, occupée, ou refuse un réglage.
    pub fn open(route: &'static Route) -> io::Result<Self> {
        let mixer = Mixer::open(Path::new(MIXER))?;
        let output = Output::open(Path::new(OUTPUT))?;
        let speaker = Self {
            output,
            mixer,
            route,
        };
        // Si l'interface s'est arrêtée en plein son, il est resté allumé : la puce ignorerait
        // notre demande.
        speaker.turn_off();
        for gain in GAINS {
            speaker.mixer.choose(gain, "0Db")?;
        }
        // L'amplificateur s'allume dans le silence, et la carte a de quoi l'attendre.
        speaker.silence(PERIODS)?;
        for switch in route.switches {
            speaker.mixer.choose(switch, "On")?;
        }
        Ok(speaker)
    }

    fn turn_off(&self) {
        for switch in self.route.switches.iter().rev() {
            // Un interrupteur qui refuse n'empêche pas d'éteindre les autres.
            let _ = self.mixer.choose(switch, "Off");
        }
    }

    /// Joue ces échantillons, et finit le dernier bloc par du silence.
    ///
    /// # Errors
    ///
    /// Si la carte s'arrête.
    pub fn play(&self, samples: &[i16]) -> io::Result<()> {
        for part in samples.chunks(PERIOD * CHANNELS) {
            let mut block = [0; PERIOD * CHANNELS];
            for (place, sample) in block.iter_mut().zip(part) {
                *place = *sample;
            }
            self.output.write(&block)?;
        }
        Ok(())
    }

    /// Joue ce nombre de blocs de silence.
    ///
    /// # Errors
    ///
    /// Si la carte s'arrête.
    pub fn silence(&self, blocks: usize) -> io::Result<()> {
        for _ in 0..blocks {
            self.output.write(&[0; PERIOD * CHANNELS])?;
        }
        Ok(())
    }

    /// Attend que tout soit entendu.
    ///
    /// # Errors
    ///
    /// Si la carte s'arrête.
    pub fn finish(self) -> io::Result<()> {
        self.silence(Self::TAIL)
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // Avant d'arrêter la sortie, sinon on entend un claquement.
        self.turn_off();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_numbered_from_one() {
        let number = |text| Route::numbered(text).map(|route| route.switches.len());
        assert_eq!(number("1\n"), Some(2));
        assert_eq!(number("2"), Some(3));
        for wrong in ["", "0", "9", "un", "-1"] {
            assert_eq!(number(wrong), None, "{wrong}");
        }
    }
}
