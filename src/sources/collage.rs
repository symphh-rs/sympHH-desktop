//! One picture made of several: what a credit that names several artists
//! shows, when a source has pictures of more than one of them.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

/// Width and height of a collage, in pixels: as large as the pictures it is
/// made of, which are asked for at this size.
const SIDE: u32 = 400;

/// The most pictures one collage shows.
pub const MOST: usize = 4;

/// Where the collage of `members` is kept: beside the first of them, under a
/// name of its own for these pictures in this order.
pub fn path(members: &[PathBuf]) -> PathBuf {
    let names: Vec<String> = members.iter().map(|member| member.to_string_lossy().into_owned()).collect();
    let name = format!("{:x}", md5::compute(format!("collage\n{}", names.join("\n"))));
    members.first().map_or_else(|| PathBuf::from(&name), |first| first.with_file_name(&name))
}

/// Where each of `count` pictures goes in the square, as `(x, y, width,
/// height)`: two side by side, three as one tall and two stacked, four as
/// quarters. More than that are not shown.
fn tiles(count: usize) -> Vec<(u32, u32, u32, u32)> {
    let half = SIDE / 2;
    match count.min(MOST) {
        0 => Vec::new(),
        1 => vec![(0, 0, SIDE, SIDE)],
        2 => vec![(0, 0, half, SIDE), (half, 0, half, SIDE)],
        3 => vec![(0, 0, half, SIDE), (half, 0, half, half), (half, half, half, half)],
        _ => vec![(0, 0, half, half), (half, 0, half, half), (0, half, half, half), (half, half, half, half)],
    }
}

/// Make one picture of `members` and keep it at `dest`. Each fills its place
/// with its middle, so a face in the centre stays in view.
pub fn build(members: &[PathBuf], dest: &Path) -> Result<()> {
    let mut whole = image::RgbImage::new(SIDE, SIDE);
    for (member, (x, y, width, height)) in members.iter().zip(tiles(members.len())) {
        // By what is in the file: covers are kept without a file extension.
        let bytes = std::fs::read(member).with_context(|| format!("reading {}", member.display()))?;
        let picture = image::load_from_memory(&bytes).with_context(|| format!("reading {}", member.display()))?;
        let tile = picture.resize_to_fill(width, height, image::imageops::FilterType::Triangle).to_rgb8();
        image::imageops::replace(&mut whole, &tile, x.into(), y.into());
    }
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 88).encode_image(&whole)?;
    super::store_cover(dest, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test's files.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("symphh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn pictures_share_the_square_between_them() {
        assert_eq!(tiles(2), [(0, 0, 200, 400), (200, 0, 200, 400)], "side by side");
        assert_eq!(tiles(3), [(0, 0, 200, 400), (200, 0, 200, 200), (200, 200, 200, 200)], "one tall, two stacked");
        assert_eq!(tiles(4), [(0, 0, 200, 200), (200, 0, 200, 200), (0, 200, 200, 200), (200, 200, 200, 200)]);
        assert_eq!(tiles(7), tiles(MOST), "the first few stand for the rest");
        for count in 2..=MOST {
            let area: u32 = tiles(count).iter().map(|(_, _, w, h)| w * h).sum();
            assert_eq!(area, SIDE * SIDE, "{count} pictures leave no gap");
        }
    }

    #[test]
    fn a_collage_is_named_for_its_pictures_in_their_order() {
        let [a, b, c] = ["/covers/a", "/covers/b", "/covers/c"].map(PathBuf::from);
        let pair = path(&[a.clone(), b.clone()]);
        assert_eq!(pair, path(&[a.clone(), b.clone()]));
        assert_ne!(pair, path(&[b.clone(), a.clone()]));
        assert_ne!(pair, path(&[a, b, c]));
        // Kept like any cover: beside the others, with a bare name.
        assert_eq!(pair.parent(), Some(Path::new("/covers")));
        assert!(pair.extension().is_none());
    }

    #[test]
    fn a_collage_shows_each_picture_in_its_place() {
        let dir = scratch("collage");
        let coloured = |name: &str, colour: [u8; 3]| {
            let path = dir.join(name);
            let picture = image::RgbImage::from_pixel(64, 48, image::Rgb(colour));
            picture.save_with_format(&path, image::ImageFormat::Png).unwrap();
            path
        };
        let members =
            vec![coloured("red", [220, 20, 20]), coloured("green", [20, 220, 20]), coloured("blue", [20, 20, 220])];
        let dest = path(&members);
        build(&members, &dest).unwrap();
        assert!(crate::sources::is_picture(&dest));
        let made = image::load_from_memory(&std::fs::read(&dest).unwrap()).unwrap().to_rgb8();
        assert_eq!(made.dimensions(), (SIDE, SIDE));
        // Which of red, green and blue is strongest at a point.
        let strongest = |x, y| {
            let pixel = made.get_pixel(x, y).0;
            (0..3).max_by_key(|&channel| pixel[channel]).unwrap()
        };
        assert_eq!(strongest(100, 200), 0, "the first fills the left half");
        assert_eq!(strongest(300, 100), 1, "the second is top right");
        assert_eq!(strongest(300, 300), 2, "the third is bottom right");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_picture_makes_no_collage() {
        let dir = scratch("collage-damaged");
        let (good, damaged) = (dir.join("good"), dir.join("damaged"));
        std::fs::write(&good, crate::sources::tiny_picture()).unwrap();
        std::fs::write(&damaged, vec![0u8; 4096]).unwrap();
        let dest = dir.join("collage");
        assert!(build(&[good, damaged], &dest).is_err());
        assert!(!dest.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
