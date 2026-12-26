//! Which colors a photo is made of, for finding photos by color, as Picasa's
//! `color:red` did. Told by the thumbnail, so by the photo with its edits.

use image::RgbaImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Color {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
    White,
    Gray,
    Black,
}

impl Color {
    pub const ALL: [Self; 10] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::White,
        Self::Gray,
        Self::Black,
    ];

    /// Picasa's word for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::White => "white",
            Self::Gray => "gray",
            Self::Black => "black",
        }
    }

    /// The color as it is shown for choosing.
    pub fn sample(self) -> [u8; 3] {
        match self {
            Self::Red => [220, 38, 38],
            Self::Orange => [245, 130, 32],
            Self::Yellow => [250, 210, 40],
            Self::Green => [46, 160, 67],
            Self::Blue => [45, 120, 230],
            Self::Purple => [130, 70, 200],
            Self::Pink => [240, 120, 180],
            Self::White => [250, 250, 250],
            Self::Gray => [140, 140, 140],
            Self::Black => [15, 15, 15],
        }
    }

    /// How much of a photo must have the color for the photo to count as
    /// one. A red coat is enough for red; nearly every photo has something
    /// dark, light or gray in it.
    fn enough(self) -> f32 {
        match self {
            Self::Red | Self::Yellow | Self::Purple | Self::Pink => 0.025,
            Self::Orange => 0.10,
            Self::Green | Self::Blue => 0.18,
            Self::White | Self::Black => 0.28,
            Self::Gray => 0.55,
        }
    }

    /// The color a pixel is closest to; `None` for the browns and skin tones
    /// that people would call by none of the names.
    fn of([r, g, b]: [u8; 3]) -> Option<Self> {
        let [r, g, b] = [r, g, b].map(|c| c as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        let saturation = if max > 0.0 { chroma / max } else { 0.0 };
        if max < 0.14 {
            return Some(Self::Black);
        }
        if saturation < 0.13 || chroma < 0.05 {
            return Some(if max > 0.75 { Self::White } else { Self::Gray });
        }
        let hue = if max == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        } * 60.0;
        let strong = saturation > 0.55 && max > 0.3;
        match hue {
            // Light reds are pink, unless they lean to skin.
            _ if !(12.0..345.0).contains(&hue) => match strong {
                true => Some(Self::Red),
                false => (max > 0.75 && saturation > 0.2 && !(5.0..180.0).contains(&hue)).then_some(Self::Pink),
            },
            ..43.0 => (saturation > 0.6 && max > 0.5).then_some(Self::Orange),
            ..66.0 => (saturation > 0.45 && max > 0.55).then_some(Self::Yellow),
            ..170.0 => (saturation > 0.2).then_some(Self::Green),
            ..255.0 => (saturation > 0.25).then_some(Self::Blue),
            ..295.0 => (saturation > 0.17 && max > 0.3).then_some(Self::Purple),
            _ => (saturation > 0.2 && max > 0.4).then_some(Self::Pink),
        }
    }
}

/// A set of colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Colors(u16);

impl Colors {
    pub fn with(self, color: Color) -> Self {
        Self(self.0 | 1 << color as u8)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every color of `wanted` is here.
    pub fn has(self, wanted: Self) -> bool {
        self.0 & wanted.0 == wanted.0
    }

    pub fn contains(self, color: Color) -> bool {
        self.has(Self::default().with(color))
    }

    /// The colors a picture is made of.
    pub fn of(img: &RgbaImage) -> Self {
        let mut counts = [0u32; Color::ALL.len()];
        let mut all = 0;
        for p in img.pixels().filter(|p| p.0[3] > 127) {
            all += 1;
            if let Some(color) = Color::of([p.0[0], p.0[1], p.0[2]]) {
                counts[color as usize] += 1;
            }
        }
        let enough = |c: &Color| counts[*c as usize] as f32 >= c.enough() * all.max(1) as f32;
        Color::ALL.into_iter().filter(enough).fold(Self::default(), Self::with)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_its_own_samples() {
        for color in Color::ALL {
            let img = RgbaImage::from_fn(10, 10, |_, _| {
                let [r, g, b] = color.sample();
                image::Rgba([r, g, b, 255])
            });
            assert_eq!(Colors::of(&img), Colors::default().with(color), "{color:?}");
        }
    }

    #[test]
    fn a_part_of_the_photo_is_enough_and_skin_is_no_color() {
        let img = RgbaImage::from_fn(10, 10, |x, y| match (x, y) {
            (0, _) => image::Rgba([210, 30, 30, 255]),
            (1..=4, _) => image::Rgba([60, 130, 220, 255]),
            _ => image::Rgba([224, 172, 145, 255]),
        });
        let found = Colors::of(&img);
        assert_eq!(found, Colors::default().with(Color::Red).with(Color::Blue));
        assert!(found.contains(Color::Red) && !found.contains(Color::Pink));
        assert!(found.has(Colors::default()) && !Colors::default().has(found));
    }
}
