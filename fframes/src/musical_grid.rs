//! Fixed-tempo coordinates for an arrangement whose placements are stored in seconds.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MusicalGrid {
    /// Tempo in quarter notes per minute.
    pub bpm: f64,
    pub numerator: u8,
    pub denominator: u8,
}

impl Default for MusicalGrid {
    fn default() -> Self {
        Self {
            bpm: 120.,
            numerator: 4,
            denominator: 4,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnapDivision {
    #[default]
    Off,
    Bar,
    Beat,
    Eighth,
    Sixteenth,
    ThirtySecond,
    EighthTriplet,
    Adaptive,
}

impl SnapDivision {
    pub const ALL: [Self; 8] = [
        Self::Off,
        Self::Bar,
        Self::Beat,
        Self::Eighth,
        Self::Sixteenth,
        Self::ThirtySecond,
        Self::EighthTriplet,
        Self::Adaptive,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Adaptive => "Adaptive",
            Self::Off => "Off",
            Self::Bar => "Bar",
            Self::Beat => "Beat",
            Self::Eighth => "1/8",
            Self::Sixteenth => "1/16",
            Self::ThirtySecond => "1/32",
            Self::EighthTriplet => "1/8 Triplet",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MusicalPosition {
    pub bar: u64,
    pub beat: u64,
    pub tick: u64,
}

impl MusicalGrid {
    pub fn validate(self) -> Result<(), String> {
        if !(1.0..=999.).contains(&self.bpm)
            || !(1..=64).contains(&self.numerator)
            || ![1, 2, 4, 8, 16, 32].contains(&self.denominator)
        {
            return Err("Use 1–999 BPM and a meter such as 4/4 or 7/8 (numerator 1–64).".into());
        }
        Ok(())
    }
    pub fn quarter(self) -> f64 {
        60. / self.bpm
    }
    pub fn beat(self) -> f64 {
        self.quarter() * 4. / f64::from(self.denominator)
    }
    pub fn bar(self) -> f64 {
        self.beat() * f64::from(self.numerator)
    }
    pub fn division(self, snap: SnapDivision) -> Option<f64> {
        use SnapDivision::*;
        Some(match snap {
            Off | Adaptive => return None,
            Bar => self.bar(),
            Beat => self.beat(),
            Eighth => self.quarter() / 2.,
            Sixteenth => self.quarter() / 4.,
            ThirtySecond => self.quarter() / 8.,
            EighthTriplet => self.quarter() / 3.,
        })
    }
    pub fn snap(self, seconds: f64, division: SnapDivision) -> f64 {
        let Some(step) = self.division(division) else {
            return seconds;
        };
        let start = (seconds / self.bar()).floor() * self.bar();
        let relative = seconds - start;
        let lower = (relative / step).floor() * step;
        let upper = (lower + step).min(self.bar());
        start
            + if relative - lower < upper - relative {
                lower
            } else {
                upper
            }
    }
    /// One-based bars and denominator beats, with 960 ticks per quarter for display.
    pub fn position(self, seconds: f64) -> MusicalPosition {
        let ticks = (seconds / self.quarter() * 960.).round() as u64;
        let per_beat = 3840 / u64::from(self.denominator);
        let beats = ticks / per_beat;
        MusicalPosition {
            bar: beats / u64::from(self.numerator) + 1,
            beat: beats % u64::from(self.numerator) + 1,
            tick: ticks % per_beat,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn beat_labels_and_divisions_follow_the_denominator_at_fractional_tempo() {
        for (numerator, denominator) in [(4, 4), (3, 4), (6, 8), (7, 8)] {
            let g = MusicalGrid {
                bpm: 137.25,
                numerator,
                denominator,
            };
            for bar in 1..=32 {
                for beat in 1..=u64::from(numerator) {
                    let at = (bar - 1) as f64 * g.bar() + (beat - 1) as f64 * g.beat();
                    assert_eq!(g.position(at), MusicalPosition { bar, beat, tick: 0 });
                    assert!((g.snap(at + g.beat() * 0.12, SnapDivision::Beat) - at).abs() < 1e-10);
                }
            }
            let triplet = g.quarter() / 3.;
            assert!(
                (g.snap(g.bar() + triplet * 1.1, SnapDivision::EighthTriplet) - g.bar() - triplet)
                    .abs()
                    < 1e-10
            );
            assert_eq!(g.snap(43.01, SnapDivision::Off), 43.01);
        }
        let g = MusicalGrid::default();
        assert_eq!(g.position(16.).bar, 9);
        assert_eq!(g.position(24.).bar, 13);
    }
}
