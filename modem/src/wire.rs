//! Les messages entre la puce et Rustine : une question, puis sa réponse, en morceaux.
//!
//! Un morceau porte l'en-tête de 16 octets du noyau, le numéro de la demande, puis un bout du
//! contenu. Le contenu est une suite d'éléments : leur nombre, puis pour chacun sa longueur et
//! ses octets, complétés à un multiple de quatre. Tout ce qui arrive ici vient de la puce : rien
//! n'est cru sur parole.

/// En-tête du noyau, puis numéro de la demande.
const HEADER: usize = 16;
const HEAD: usize = HEADER + 4;
/// Ce qu'un morceau peut porter, et sa taille totale.
const PIECE: usize = 0xd80;
pub const FRAME: usize = HEAD + PIECE;
/// Une demande plus longue est abandonnée.
const LONGEST: usize = 0x4400;
/// Éléments au plus dans une demande.
const ELEMENTS: usize = 16;
/// La puce mène au plus cinq demandes à la fois.
const SLOTS: usize = 5;
/// D'autres morceaux suivent.
const MORE: u32 = 1 << 31;
/// Marque le numéro d'une demande dans sa réponse.
const ANSWER: u32 = 0xffff_0000;

/// Nombre de 32 bits à cet endroit.
pub fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// Une demande complète.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    header: [u8; HEADER],
    pub operation: u32,
    /// `None` si le contenu est incompréhensible.
    pub elements: Option<Vec<Vec<u8>>>,
}

/// Recolle les morceaux des demandes.
#[derive(Debug, Default)]
pub struct Assembler {
    slots: [Vec<u8>; SLOTS],
}

impl Assembler {
    /// Ajoute un morceau. Renvoie la demande s'il était le dernier.
    pub fn push(&mut self, frame: &[u8]) -> Option<Request> {
        let header: &[u8; HEADER] = frame.first_chunk()?;
        let operation = word(frame, HEADER)?;
        let piece = frame.get(HEAD..)?;
        let slot = usize::try_from(word(header, 12)?).ok()?;
        let content = self.slots.get_mut(slot)?;
        if content.len() + piece.len() > LONGEST {
            content.clear();
            return None;
        }
        content.extend(piece);
        if word(header, 0)? & MORE != 0 {
            return None;
        }
        let content = std::mem::take(content);
        Some(Request {
            header: *header,
            operation,
            elements: split(&content),
        })
    }
}

/// Sépare les éléments d'un contenu.
fn split(content: &[u8]) -> Option<Vec<Vec<u8>>> {
    let count = usize::try_from(word(content, 0)?).ok()?;
    if count > ELEMENTS {
        return None;
    }
    let (mut elements, mut at) = (Vec::with_capacity(count), 4);
    for _ in 0..count {
        let length = usize::try_from(word(content, at)?).ok()?;
        let end = at.checked_add(4)?.checked_add(length)?;
        elements.push(content.get(at + 4..end)?.to_vec());
        at = end.checked_next_multiple_of(4)?;
    }
    Some(elements)
}

impl Request {
    /// Les morceaux de la réponse.
    pub fn answer(&self, elements: &[Vec<u8>]) -> Vec<Vec<u8>> {
        let mut content = length(elements.len()).to_vec();
        for element in elements {
            content.extend(length(element.len()));
            content.extend(element);
            content.resize(content.len().next_multiple_of(4), 0);
        }
        let first = word(&self.header, 0).unwrap_or_default() & !MORE;
        // Le canal de réponse suit toujours celui de la demande.
        let channel = word(&self.header, 8).unwrap_or_default().wrapping_add(1);
        let last = content.chunks(PIECE).len().saturating_sub(1);
        let frame = |(number, piece): (usize, &[u8])| {
            let more = if number < last { MORE } else { 0 };
            let mut frame = Vec::with_capacity(HEAD + piece.len());
            frame.extend((first | more).to_le_bytes());
            frame.extend(length(HEAD + piece.len()));
            frame.extend(channel.to_le_bytes());
            frame.extend(self.header.iter().skip(12));
            frame.extend((self.operation | ANSWER).to_le_bytes());
            frame.extend(piece);
            frame
        };
        content.chunks(PIECE).enumerate().map(frame).collect()
    }
}

fn length(length: usize) -> [u8; 4] {
    u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes()
}

/// Ce qu'une puce enverrait, pour les essais.
#[cfg(test)]
pub mod tests {
    use super::*;

    /// Les morceaux d'une demande, comme la puce les envoie.
    pub fn ask(operation: u32, elements: &[&[u8]]) -> Vec<Vec<u8>> {
        let mut header = [0; HEADER];
        header[8] = 14;
        header[12] = 2;
        let request = Request {
            header,
            operation,
            elements: None,
        };
        let elements: Vec<_> = elements.iter().map(|e| e.to_vec()).collect();
        let mut frames = request.answer(&elements);
        for frame in &mut frames {
            frame.splice(HEADER..HEAD, operation.to_le_bytes());
            frame.splice(8..12, 14_u32.to_le_bytes());
        }
        frames
    }

    /// Relit une réponse.
    pub fn read(frames: &[Vec<u8>]) -> Option<(u32, Vec<Vec<u8>>)> {
        let mut assembler = Assembler::default();
        let request = frames.iter().find_map(|frame| assembler.push(frame))?;
        Some((request.operation, request.elements?))
    }

    #[test]
    fn a_long_request_arrives_in_pieces() {
        let data: Vec<u8> = (0..=255).cycle().take(9001).collect();
        let frames = ask(0x1004, &[&[1, 0, 0, 0], &data]);
        assert_eq!(frames.len(), 3);
        assert!(frames.iter().all(|frame| frame.len() <= FRAME));
        let (operation, elements) = read(&frames).unwrap_or_default();
        assert_eq!((operation, elements.get(1)), (0x1004, Some(&data)));
    }

    #[test]
    fn an_answer_keeps_the_slot_and_changes_the_channel() {
        let mut assembler = Assembler::default();
        let frames = ask(0x1005, &[&[1, 0, 0, 0]]);
        let request = frames.iter().find_map(|frame| assembler.push(frame));
        let answer = request.map(|request| request.answer(&[vec![9]]));
        let answer = answer
            .and_then(|mut answer| answer.pop())
            .unwrap_or_default();
        let words: Vec<_> = (0..8).filter_map(|n| word(&answer, n * 4)).collect();
        assert_eq!(words, [0, 32, 15, 2, 0xffff_1005, 1, 1, 9]);
    }

    #[test]
    fn nonsense_is_refused() {
        let mut assembler = Assembler::default();
        assert_eq!(assembler.push(&[0; 12]), None);
        let mut wrong_slot = ask(0x1001, &[]).pop().unwrap_or_default();
        wrong_slot.splice(12..16, 7_u32.to_le_bytes());
        assert_eq!(assembler.push(&wrong_slot), None);
        for content in [&[][..], &[1, 0, 0, 0], &[1, 0, 0, 0, 255, 255, 255, 255]] {
            assert_eq!(split(content), None);
        }
        assert_eq!(split(&[200, 0, 0, 0]), None);
        // Une suite sans fin ne remplit pas la mémoire.
        let mut endless = ask(0x1004, &[&[0; 3000]]).pop().unwrap_or_default();
        endless.splice(0..4, MORE.to_le_bytes());
        for _ in 0..50 {
            assert_eq!(assembler.push(&endless), None);
        }
        assert!(assembler.slots.iter().all(|slot| slot.len() <= LONGEST));
    }
}
