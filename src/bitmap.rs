//! Schwarz-Weiß-Raster: ein Byte je Druckpunkt, 1 = schwarz.

#[derive(Clone, PartialEq, Debug)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Bitmap {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, data: vec![0; w * h] }
    }

    fn map(w: usize, h: usize, at: impl Fn(usize, usize) -> u8) -> Self {
        let mut out = Self::new(w, h);
        for y in 0..h {
            for x in 0..w {
                out.data[y * w + x] = at(x, y);
            }
        }
        out
    }

    /// Vierteldrehung im Uhrzeigersinn.
    pub fn rotate_cw(&self) -> Self {
        Self::map(self.h, self.w, |x, y| self.data[(self.h - x - 1) * self.w + y])
    }

    /// Vierteldrehung gegen den Uhrzeigersinn.
    pub fn rotate_ccw(&self) -> Self {
        Self::map(self.h, self.w, |x, y| self.data[x * self.w + (self.w - y - 1)])
    }

    pub fn rotate_180(&self) -> Self {
        Self { w: self.w, h: self.h, data: self.data.iter().rev().copied().collect() }
    }

    /// Behält die mittleren `max` Zeilen (mehr erreicht der Druckkopf nicht).
    pub fn crop_rows(self, max: usize) -> Self {
        if self.h <= max {
            return self;
        }
        let off = (self.h - max) / 2 * self.w;
        Self { w: self.w, h: max, data: self.data[off..off + max * self.w].to_vec() }
    }
}
