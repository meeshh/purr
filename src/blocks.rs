//! Block elements (U+2580–U+259F), drawn to fill the whole cell instead of taken from the font.
//!
//! A font's block glyphs span its ascent and descent, which is shorter than the line height, so rows of
//! `▀ ▄ █` leave gaps between them. Programs draw QR codes (`npx expo start`) and pictures with these
//! characters, and the gaps make a QR code unreadable to a camera.

/// A filled rectangle, in eighths of the cell: left, top, right, bottom.
type Eighths = (u32, u32, u32, u32);

const UPPER_LEFT: u8 = 1;
const UPPER_RIGHT: u8 = 2;
const LOWER_LEFT: u8 = 4;
const LOWER_RIGHT: u8 = 8;

/// How a block element covers its cell: a rectangle, a uniform shade or a set of quadrants.
enum Shape {
    Rect(Eighths),
    Shade(u8),
    Quadrants(u8),
}

fn shape(c: char) -> Option<Shape> {
    let n = c as u32;
    Some(match n {
        0x2580 => Shape::Rect((0, 0, 8, 4)),
        // Lower one eighth through lower seven eighths, then the full block.
        0x2581..=0x2588 => Shape::Rect((0, 8 - (n - 0x2580), 8, 8)),
        // Left seven eighths through left one eighth.
        0x2589..=0x258F => Shape::Rect((0, 0, 8 - (n - 0x2588), 8)),
        0x2590 => Shape::Rect((4, 0, 8, 8)),
        0x2591 => Shape::Shade(64),
        0x2592 => Shape::Shade(128),
        0x2593 => Shape::Shade(192),
        0x2594 => Shape::Rect((0, 0, 8, 1)),
        0x2595 => Shape::Rect((7, 0, 8, 8)),
        0x2596..=0x259F => Shape::Quadrants(QUADRANTS[(n - 0x2596) as usize]),
        _ => return None,
    })
}

/// ▖ ▗ ▘ ▙ ▚ ▛ ▜ ▝ ▞ ▟, in code point order.
const QUADRANTS: [u8; 10] = [
    LOWER_LEFT,
    LOWER_RIGHT,
    UPPER_LEFT,
    UPPER_LEFT | LOWER_LEFT | LOWER_RIGHT,
    UPPER_LEFT | LOWER_RIGHT,
    UPPER_LEFT | UPPER_RIGHT | LOWER_LEFT,
    UPPER_LEFT | UPPER_RIGHT | LOWER_RIGHT,
    UPPER_RIGHT,
    UPPER_RIGHT | LOWER_LEFT,
    UPPER_RIGHT | LOWER_LEFT | LOWER_RIGHT,
];

/// The coverage of `c` over a `w`×`h` cell, one byte per pixel in rows from the top, or `None` when `c`
/// isn't a block element.
pub fn coverage(c: char, w: u32, h: u32) -> Option<Vec<u8>> {
    let shape = shape(c)?;
    // Edges round to whole pixels, so neighbouring cells meet without a seam.
    let at = |eighths: u32, size: u32| (eighths * size + 4) / 8;
    let filled = |x: u32, y: u32| match shape {
        Shape::Rect((l, t, r, b)) => x >= at(l, w) && x < at(r, w) && y >= at(t, h) && y < at(b, h),
        Shape::Shade(_) => true,
        Shape::Quadrants(q) => {
            let right = x >= at(4, w);
            let lower = y >= at(4, h);
            let bit = match (lower, right) {
                (false, false) => UPPER_LEFT,
                (false, true) => UPPER_RIGHT,
                (true, false) => LOWER_LEFT,
                (true, true) => LOWER_RIGHT,
            };
            q & bit != 0
        }
    };
    let alpha = if let Shape::Shade(a) = shape { a } else { 255 };
    Some((0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| if filled(x, y) { alpha } else { 0 }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cell as rows of `#` (covered) and `.` (not).
    fn picture(c: char, w: u32, h: u32) -> Vec<String> {
        let cov = coverage(c, w, h).unwrap();
        cov.chunks(w as usize).map(|row| row.iter().map(|&a| if a > 0 { '#' } else { '.' }).collect()).collect()
    }

    #[test]
    fn other_characters_come_from_the_font() {
        assert!(coverage('a', 4, 4).is_none());
        assert!(coverage('─', 4, 4).is_none());
    }

    #[test]
    fn halves_fill_the_cell_to_its_edges() {
        assert_eq!(picture('▀', 2, 4), ["##", "##", "..", ".."]);
        assert_eq!(picture('▄', 2, 4), ["..", "..", "##", "##"]);
        assert_eq!(picture('█', 2, 3), ["##", "##", "##"]);
        assert_eq!(picture('▌', 4, 1), ["##.."]);
        assert_eq!(picture('▐', 4, 1), ["..##"]);
    }

    #[test]
    fn upper_and_lower_halves_meet_on_odd_heights() {
        let upper = picture('▀', 1, 5);
        let lower = picture('▄', 1, 5);
        for (u, l) in upper.iter().zip(&lower) {
            assert_ne!(u, l, "each row belongs to exactly one half");
        }
    }

    #[test]
    fn eighths_grow_from_their_edge() {
        assert_eq!(picture('▁', 1, 8), [".", ".", ".", ".", ".", ".", ".", "#"]);
        assert_eq!(picture('▇', 1, 8), [".", "#", "#", "#", "#", "#", "#", "#"]);
        assert_eq!(picture('▉', 8, 1), ["#######."]);
        assert_eq!(picture('▏', 8, 1), ["#......."]);
        assert_eq!(picture('▔', 1, 8)[0], "#");
        assert_eq!(picture('▕', 8, 1), [".......#"]);
    }

    #[test]
    fn quadrants() {
        assert_eq!(picture('▖', 2, 2), ["..", "#."]);
        assert_eq!(picture('▚', 2, 2), ["#.", ".#"]);
        assert_eq!(picture('▟', 2, 2), [".#", "##"]);
        assert_eq!(picture('▛', 2, 2), ["##", "#."]);
    }

    #[test]
    fn shades_cover_the_cell_partly() {
        let light = coverage('░', 2, 2).unwrap();
        let dark = coverage('▓', 2, 2).unwrap();
        assert!(light.iter().all(|&a| a > 0 && a < dark[0]));
    }
}
