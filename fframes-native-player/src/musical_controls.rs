//! Independent transport fields. A drag previews a value and saves once on release.
use fframes::MusicalGrid;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum GridField {
    Tempo,
    Meter,
}

impl GridField {
    pub fn value(self, grid: MusicalGrid) -> String {
        match self {
            Self::Tempo => grid.bpm.to_string(),
            Self::Meter => format!("{}/{}", grid.numerator, grid.denominator),
        }
    }

    pub fn parse(self, mut grid: MusicalGrid, text: &str) -> Result<MusicalGrid, String> {
        match self {
            Self::Tempo => grid.bpm = text.parse().map_err(|_| "Enter a BPM such as 127.5")?,
            Self::Meter => {
                let hint = "Enter a time signature such as 6/8";
                let (n, d) = text.split_once('/').ok_or(hint)?;
                grid.numerator = n.parse().map_err(|_| hint)?;
                grid.denominator = d.parse().map_err(|_| hint)?;
            }
        }
        grid.validate()?;
        Ok(grid)
    }

    pub fn drag(self, mut grid: MusicalGrid, dy: f32, shift: bool) -> MusicalGrid {
        let steps = (dy / 6.).trunc() as i32;
        match self {
            Self::Tempo => {
                grid.bpm =
                    (grid.bpm + f64::from(steps) * if shift { 0.1 } else { 1. }).clamp(1., 999.)
            }
            Self::Meter if shift => {
                grid.denominator = 1u8 << (grid.denominator.ilog2() as i32 + steps).clamp(0, 5)
            }
            Self::Meter => grid.numerator = (i32::from(grid.numerator) + steps).clamp(1, 64) as u8,
        }
        if self == Self::Tempo && steps != 0 {
            grid.bpm = (grid.bpm * 1e9).round() / 1e9;
        }
        grid
    }
}

pub(crate) enum GridEdit {
    Drag {
        field: GridField,
        initial: MusicalGrid,
        pending: MusicalGrid,
        origin_y: f32,
        fine: bool,
        moved: bool,
    },
    Text {
        field: GridField,
        text: String,
        replace: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_field_preserves_the_other_value() {
        let grid = GridField::Meter
            .parse(MusicalGrid::default(), "7/8")
            .unwrap();
        let grid = GridField::Tempo.parse(grid, "127.5").unwrap();
        assert_eq!((grid.numerator, grid.denominator), (7, 8));
        assert_eq!(GridField::Tempo.drag(grid, 12., true).bpm, 127.7);
        let meter = GridField::Meter.drag(grid, -6., false);
        assert_eq!(
            (meter.numerator, meter.denominator, meter.bpm),
            (6, 8, 127.5)
        );
        let meter = GridField::Meter.drag(meter, 6., true);
        assert_eq!(
            (meter.numerator, meter.denominator, meter.bpm),
            (6, 16, 127.5)
        );
        assert!(GridField::Meter.parse(grid, "3/5").is_err());
        assert!(GridField::Tempo.parse(grid, "NaN").is_err());
    }
}
