//! Where somebody stuck something on a texture, each place on its own: kept as short text.
//!
//! One place is `x y size turn`, and `;` parts them. x, y and size are in thousandths of the tile,
//! where 0 0 is the upper left corner, and turn is in degrees.

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stamp {
    /// The middle, 0 to 1.
    pub x: f32,
    pub y: f32,
    /// How wide the whole picture of the sticker is, in tiles.
    pub size: f32,
    /// Clockwise.
    pub turn: f32,
}

/// Every one is laid over the whole texture, so there cannot be hundreds.
pub const MOST: usize = 40;
/// One in the middle, as a new box has it.
pub const FIRST: &str = "500 500 400 0";
pub const SMALLEST: f32 = 0.02;

pub fn write(stamps: &[Stamp]) -> String {
    stamps.iter().map(|s| format!("{:.0} {:.0} {:.0} {:.0}", s.x * 1000.0, s.y * 1000.0, s.size * 1000.0, s.turn.rem_euclid(360.0))).collect::<Vec<_>>().join("; ")
}

pub fn read(text: &str) -> Result<Vec<Stamp>, String> {
    let list = text.split(';').map(str::trim).filter(|s| !s.is_empty()).enumerate().map(|(k, s)| {
        let n: Vec<f32> = s.split_whitespace().map_while(|x| x.parse().ok().filter(|x: &f32| x.is_finite())).collect();
        let [x, y, size, turn] = n[..] else { return Err(format!("place {} is not understood. Write \"x y size turn\" in thousandths of the tile and degrees, for example \"{FIRST}\"", k + 1)) };
        if s.split_whitespace().count() != 4 { return Err(format!("place {} needs exactly four numbers", k + 1)) }
        Ok(Stamp { x: (x / 1000.0).rem_euclid(1.0), y: (y / 1000.0).rem_euclid(1.0), size: (size / 1000.0).clamp(SMALLEST, 1.0), turn: turn.rem_euclid(360.0) })
    }).collect::<Result<Vec<_>, String>>()?;
    if list.len() > MOST { return Err(format!("at most {MOST} places")) }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let list = vec![Stamp { x: 0.25, y: 0.5, size: 0.3, turn: 45.0 }, Stamp { x: 0.999, y: 0.0, size: 1.0, turn: 359.0 }];
        assert_eq!(write(&list), "250 500 300 45; 999 0 1000 359");
        for (a, b) in read(&write(&list)).unwrap().iter().zip(&list) { assert!((a.x - b.x).abs() + (a.y - b.y).abs() + (a.size - b.size).abs() < 1e-4 && a.turn == b.turn) }
        assert_eq!(read("").unwrap(), vec![]);
        assert_eq!(read(FIRST).unwrap().len(), 1);
        // Beyond the border it goes on at the other side.
        assert!((read("1250 -100 5000 -90").unwrap()[0].x - 0.25).abs() < 1e-5);
        for bad in ["1 2 3", "1 2 3 4 5", "a b c d", "1 2 inf 4"] { assert!(read(bad).is_err(), "{bad}") }
        assert!(read(&"1 1 100 0;".repeat(MOST + 1)).is_err());
    }
}
