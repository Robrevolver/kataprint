//! Etiketten: Maße und Druckrichtung der bekannten Rollen.

pub const DOTS_PER_MM: f32 = 8.0;
pub const HEAD_DOTS: usize = 384;

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Label {
    /// Nummer aus dem Chip der Rolle, 0 = unbekannt.
    pub id: u16,
    pub length_mm: u16,
    pub width_mm: u16,
    /// Liegt die Breite (statt der Länge) quer zum Druckkopf?
    pub width_on_head: bool,
    pub turn_180: bool,
    pub round: bool,
    pub paper_type: u8,
}

impl Label {
    /// Häufigstes Etikett, bis der Drucker die eingelegte Rolle meldet.
    pub const DEFAULT: Label = Label {
        id: 0,
        length_mm: 40,
        width_mm: 30,
        width_on_head: false,
        turn_180: false,
        round: false,
        paper_type: 1,
    };

    /// Was der Drucker meldet, ergänzt um Druckrichtung und Form aus der Liste.
    pub fn from_roll(id: u16, length_mm: u8, width_mm: u8, paper_type: u8) -> Option<Label> {
        if let Some(known) = lookup(id) {
            return Some(Label { paper_type, ..known });
        }
        (length_mm > 0 && width_mm > 0).then_some(Label {
            id,
            length_mm: length_mm.into(),
            width_mm: width_mm.into(),
            paper_type,
            ..Label::DEFAULT
        })
    }

    /// Kommt das Etikett von Haus aus im Querformat?
    pub fn is_landscape(&self) -> bool {
        self.length_mm >= self.width_mm
    }

    /// Breite und Höhe in mm, so wie man das Etikett gestaltet.
    pub fn size_mm(&self, landscape: bool) -> (f32, f32) {
        let (a, b) = (f32::from(self.length_mm), f32::from(self.width_mm));
        if landscape { (a.max(b), a.min(b)) } else { (a.min(b), a.max(b)) }
    }

    pub fn size_dots(&self, landscape: bool) -> (usize, usize) {
        let (w, h) = self.size_mm(landscape);
        ((w * DOTS_PER_MM) as usize, (h * DOTS_PER_MM) as usize)
    }

    /// Streifen links/rechts und oben/unten in mm, die der Druckkopf nicht erreicht.
    pub fn unreachable_mm(&self, landscape: bool) -> (f32, f32) {
        let across = if self.width_on_head { self.width_mm } else { self.length_mm };
        let strip = (f32::from(across) - HEAD_DOTS as f32 / DOTS_PER_MM).max(0.0) / 2.0;
        let turned = landscape != self.is_landscape();
        if self.width_on_head == turned { (strip, 0.0) } else { (0.0, strip) }
    }
}

fn lookup(id: u16) -> Option<Label> {
    include_str!("../assets/etiketten.csv").lines().find_map(|line| {
        let v: Vec<u16> = line.split(';').map_while(|p| p.trim().parse().ok()).collect();
        let &[nr, length_mm, width_mm, dir, turn, shape, paper] = v.as_slice() else { return None };
        (nr == id).then_some(Label {
            id,
            length_mm,
            width_mm,
            width_on_head: dir == 0,
            turn_180: turn == 1,
            round: shape == 3,
            paper_type: paper as u8,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bekannte_und_unbekannte_rollen() {
        let l = Label::from_roll(5497, 40, 30, 1).unwrap();
        assert_eq!((l.length_mm, l.width_mm, l.width_on_head), (40, 30, false));
        assert_eq!(l.size_dots(true), (320, 240));
        assert_eq!(l.size_dots(false), (240, 320));
        assert!(Label::from_roll(111, 78, 25, 1).unwrap().width_on_head);
        assert_eq!(Label::from_roll(9, 50, 20, 1).unwrap().length_mm, 50);
        assert!(Label::from_roll(0, 0, 0, 0).is_none());
    }

    #[test]
    fn nicht_erreichbarer_rand() {
        let l = Label { length_mm: 50, width_mm: 80, ..Label::DEFAULT };
        assert_eq!(l.unreachable_mm(false), (1.0, 0.0));
        assert_eq!(l.unreachable_mm(true), (0.0, 1.0));
        let l = Label { length_mm: 90, width_mm: 50, width_on_head: true, ..Label::DEFAULT };
        assert_eq!(l.unreachable_mm(true), (0.0, 1.0));
        assert_eq!(l.unreachable_mm(false), (1.0, 0.0));
    }
}
