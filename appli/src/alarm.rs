//! Les réveils : ce que l'appli Réveil confie au système, qui sonne à l'heure même si elle est
//! fermée.

use crate::clock::Clock;

/// Réveils confiés au plus : ils doivent tenir dans un message.
pub const MOST: usize = 20;
/// Taille d'un réveil dans un message.
const BYTES: usize = 11;
/// Minutes d'une journée.
pub const DAY: u16 = 24 * 60;

/// Un réveil qui doit sonner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Alarm {
    /// Minute de la journée, heure de Paris.
    pub minute: u16,
    /// Jours où il sonne, un bit par jour, lundi en premier. Aucun : il sonne une fois.
    pub days: u8,
    /// Moment où il sonne s'il ne sonne qu'une fois, en secondes depuis 1970.
    pub once: i64,
}

impl Alarm {
    /// Prochaine sonnerie après ce moment.
    #[must_use]
    pub fn next(&self, after: i64) -> Option<i64> {
        if self.days == 0 {
            return Some(self.once).filter(|once| *once > after);
        }
        (0..=7).find_map(|ahead| {
            let moment = Clock::moment(after, ahead, self.minute);
            let chosen = self.days >> Clock::at(moment).weekday() & 1 == 1;
            (chosen && moment > after).then_some(moment)
        })
    }

    pub(crate) fn encode(&self) -> [u8; BYTES] {
        let mut bytes = [0; BYTES];
        let minute = self.minute.to_le_bytes();
        let fields = minute.into_iter().chain([self.days]);
        for (byte, value) in bytes.iter_mut().zip(fields.chain(self.once.to_le_bytes())) {
            *byte = value;
        }
        bytes
    }

    /// `None` si un réveil n'a pas de sens, ou s'il y en a trop.
    pub(crate) fn decode_all(bytes: &[u8]) -> Option<Vec<Self>> {
        let (alarms, rest) = bytes.as_chunks::<BYTES>();
        if !rest.is_empty() || alarms.len() > MOST {
            return None;
        }
        let read = |[low, high, days, once @ ..]: &[u8; BYTES]| {
            let minute = u16::from_le_bytes([*low, *high]);
            let once = i64::from_le_bytes(*once);
            // Cinq mille ans : au-delà, le calcul des dates déborderait.
            let sane = minute < DAY && *days < 128 && (0..1 << 37).contains(&once);
            sane.then_some(Self {
                minute,
                days: *days,
                once,
            })
        };
        alarms.iter().map(read).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRIDAY: i64 = 1_798_830_779; // vendredi 1er janvier 2027, 20:12

    #[test]
    fn rings_on_the_chosen_days() {
        let next = |days| {
            let alarm = Alarm {
                minute: 7 * 60 + 15,
                days,
                once: 0,
            };
            alarm.next(FRIDAY).map(|next| {
                let clock = Clock::at(next);
                assert_eq!(clock.time(), "07:15");
                (clock.weekday_name(), (next - FRIDAY) / 86_400)
            })
        };
        assert_eq!(next(0b111_1111), Some(("Samedi", 0)));
        assert_eq!(next(0b001_1111), Some(("Lundi", 2)));
        // Aujourd'hui seulement : l'heure est passée, c'est la semaine prochaine.
        assert_eq!(next(0b001_0000), Some(("Vendredi", 6)));
    }

    #[test]
    fn a_single_ring_does_not_come_back() {
        let alarm = Alarm {
            once: FRIDAY,
            ..Alarm::default()
        };
        assert_eq!(alarm.next(FRIDAY - 1), Some(FRIDAY));
        assert_eq!(alarm.next(FRIDAY), None);
    }

    #[test]
    fn nonsense_is_refused() {
        let good = Alarm {
            minute: 1439,
            days: 127,
            once: FRIDAY,
        };
        let all = [good; MOST + 1].map(|alarm| alarm.encode()).concat();
        let most = all.get(BYTES..).unwrap_or_default();
        assert_eq!(Alarm::decode_all(most), Some(vec![good; MOST]));
        assert_eq!(Alarm::decode_all(&all), None);
        assert_eq!(Alarm::decode_all(&[0; 10]), None);
        for bad in [
            Alarm {
                minute: DAY,
                ..good
            },
            Alarm { days: 128, ..good },
            Alarm { once: -1, ..good },
            Alarm {
                once: i64::MAX,
                ..good
            },
        ] {
            assert_eq!(Alarm::decode_all(&bad.encode()), None);
        }
    }
}
