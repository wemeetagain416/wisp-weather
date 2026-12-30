//! The icon sets. All are drawn by assets/draw.py.

use wisp_plugin_api::{self as api, Art, IconFormat, IconImage};

use crate::forecast::Sky;

const COLOR: &[u8] = include_bytes!("icons/color.rgba");
const PIXEL: &[u8] = include_bytes!("icons/pixel.rgba");
const OUTLINE: &[u8] = include_bytes!("icons/outline.mask");
const SOLID: &[u8] = include_bytes!("icons/solid.mask");

/// Pictures in a set, one for each `Sky`.
pub const SKIES: usize = 10;
const SIDE: usize = 48;
/// The pixel art's own size.
const DOTS: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Set {
    #[default]
    Color,
    Outline,
    Solid,
    Pixel,
}

/// A set as Wisp gets it. Those with colors of their own have one for a light
/// dock too; the others take Wisp's color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shelf(pub Set, bool);

impl Shelf {
    pub const fn new(set: Set, light: bool) -> Self {
        Self(set, light && matches!(set, Set::Color | Set::Pixel))
    }

    /// The number Wisp knows a picture by. Never the same in two shelves.
    pub const fn id(self, sky: usize) -> u16 {
        (1 + sky + SKIES * (2 * self.0 as usize + self.1 as usize)) as u16
    }

    /// A pixel's premultiplied color.
    fn pixel(self, sky: usize, x: usize, y: usize) -> [u8; 4] {
        let tone = sky + if self.1 { SKIES } else { 0 };
        let color = |sheet: &[u8], side: usize, x: usize, y: usize| {
            let at = ((tone * side + y) * side + x) * 4;
            [sheet[at], sheet[at + 1], sheet[at + 2], sheet[at + 3]]
        };
        match self.0 {
            Set::Color => color(COLOR, SIDE, x, y),
            Set::Pixel => color(PIXEL, DOTS, x * DOTS / SIDE, y * DOTS / SIDE),
            Set::Outline => [OUTLINE[(sky * SIDE + y) * SIDE + x]; 4],
            Set::Solid => [SOLID[(sky * SIDE + y) * SIDE + x]; 4],
        }
    }

    pub fn image(self, sky: usize) -> Result<IconImage, api::Error> {
        let mask = matches!(self.0, Set::Outline | Set::Solid);
        let mut pixels = Vec::with_capacity(SIDE * SIDE * 4);
        for at in 0..SIDE * SIDE {
            let pixel = self.pixel(sky, at % SIDE, at / SIDE);
            pixels.extend_from_slice(if mask { &pixel[..1] } else { &pixel });
        }
        IconImage::new(SIDE, if mask { IconFormat::Mask } else { IconFormat::Rgba }, &pixels)
    }
}

/// The picture on a piece of its sky, for the dock card.
pub fn tile(set: Set, sky: Sky) -> Result<Art, api::Error> {
    const TILE: usize = 60;
    const EDGE: usize = (TILE - SIDE) / 2;
    let (top, bottom) = match sky {
        Sky::Clear | Sky::Partly => ([74, 158, 236], [28, 104, 196]),
        Sky::ClearNight | Sky::PartlyNight => ([44, 56, 112], [16, 22, 54]),
        Sky::Cloudy | Sky::Fog => ([104, 120, 148], [66, 80, 106]),
        Sky::Rain => ([74, 92, 128], [42, 54, 84]),
        Sky::Snow | Sky::Ice => ([108, 134, 176], [66, 88, 128]),
        Sky::Storm => ([74, 72, 108], [36, 34, 62]),
    };
    let shelf = Shelf::new(set, false);
    let mut rgb = Vec::with_capacity(TILE * TILE * 3);
    for at in 0..TILE * TILE {
        let (x, y) = (at % TILE, at / TILE);
        let inside = (EDGE..EDGE + SIDE).contains(&x) && (EDGE..EDGE + SIDE).contains(&y);
        let pixel = if inside { shelf.pixel(sky as usize, x - EDGE, y - EDGE) } else { [0; 4] };
        for channel in 0..3 {
            let back = (top[channel] * (TILE - y) + bottom[channel] * y) / TILE;
            rgb.push((usize::from(pixel[channel]) + back * (255 - usize::from(pixel[3])) / 255).min(255) as u8);
        }
    }
    Art::new(TILE, &rgb)
}

/// What Wisp has got. It takes 32 icons for as long as the plugin runs, and
/// none of them twice, so a set is only sent once it is used.
#[derive(Default)]
pub struct Sent(Vec<Shelf>);

impl Sent {
    /// Whether `shelf` still has to be sent, or nothing if there is no room
    /// for it left.
    pub fn need(&mut self, shelf: Shelf) -> Option<bool> {
        if self.0.contains(&shelf) {
            return Some(false);
        }
        if (self.0.len() + 1) * SKIES > api::MAX_ICONS {
            return None;
        }
        self.0.push(shelf);
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forecast::sky;

    const SETS: [Set; 4] = [Set::Color, Set::Outline, Set::Solid, Set::Pixel];

    #[test]
    fn wisp_takes_every_picture() {
        let mut ids = Vec::new();
        for set in SETS {
            for light in [false, true] {
                let shelf = Shelf::new(set, light);
                for sky in 0..SKIES {
                    assert!(shelf.image(sky).unwrap().pixels().iter().any(|value| *value > 0));
                    ids.push(shelf.id(sky));
                }
            }
            for code in [0, 2, 3, 45, 61, 73, 66, 95] {
                tile(set, sky(code, true)).unwrap();
                tile(set, sky(code, false)).unwrap();
            }
        }
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 6 * SKIES, "two of the sets are the same on a light dock");
        assert_eq!((COLOR.len(), PIXEL.len()), (20 * 48 * 48 * 4, 20 * 16 * 16 * 4));
        assert_eq!((OUTLINE.len(), SOLID.len()), (10 * 48 * 48, 10 * 48 * 48));
    }

    #[test]
    fn sends_a_set_once_and_stops_when_full() {
        let mut sent = Sent::default();
        let [color, outline, solid, pixel] = SETS.map(|set| Shelf::new(set, false));
        assert_eq!(
            [color, color, outline, solid].map(|shelf| sent.need(shelf)),
            [Some(true), Some(false), Some(true), Some(true)]
        );
        assert_eq!((sent.need(pixel), sent.need(outline)), (None, Some(false)));
    }
}
