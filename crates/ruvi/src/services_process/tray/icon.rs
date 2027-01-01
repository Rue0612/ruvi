//! Ruvi's mark at 16 pixels (`docs/brand/svg/ruvi-icon-16-dark.svg`). It is
//! the logo, so it keeps its colors in every theme.

/// Width, height and ARGB bytes, as `IconPixmap` wants them.
pub(super) type Pixmap = (i32, i32, Vec<u8>);

/// Each pixel of the mark: ` ` is clear, `.` the ground, `w` the letter,
/// `o` the cursor and `d` its shade.
const ART: [&str; SIDE] = [
    "  ............  ",
    " .............. ",
    "........oooooo..",
    "........oooooo..",
    "........oooooo..",
    "....www.oooooo..",
    "...ww..woooooo..",
    "...ww...oooooo..",
    "...ww...oooooo..",
    "...ww...oooooo..",
    "...ww...oooooo..",
    "...ww...oooooo..",
    "...ww...dooood..",
    "........ddoodd..",
    " .......ddoodd. ",
    "  ............  ",
];
const SIDE: usize = 16;
/// The sizes a bar can choose from, in times 16 pixels.
const SCALES: [usize; 3] = [1, 2, 3];

const fn color(pixel: u8) -> [u8; 4] {
    match pixel {
        b'.' => [0xff, 0x17, 0x18, 0x1c],
        b'w' => [0xff, 0xec, 0xe9, 0xe2],
        b'o' => [0xff, 0xe2, 0x85, 0xfe],
        b'd' => [0xff, 0x9a, 0x3f, 0xb8],
        _ => [0; 4],
    }
}

pub(super) fn pixmaps() -> Vec<Pixmap> {
    SCALES.into_iter().filter_map(scaled).collect()
}

fn scaled(scale: usize) -> Option<Pixmap> {
    let side = i32::try_from(SIDE * scale).ok()?;
    let rows = ART.iter().flat_map(|row| std::iter::repeat_n(row, scale));
    let pixels = rows.flat_map(|row| row.bytes().flat_map(|p| std::iter::repeat_n(p, scale)));
    Some((side, side, pixels.flat_map(color).collect()))
}
