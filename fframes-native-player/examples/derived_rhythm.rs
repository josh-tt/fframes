//! Pipe a completed `session analyze-rhythm-grid status` response into this example.
//! Request 16 subdivisions and bands on a 4/4 loop with beat one at zero.
//! Only the first bar is summarized. Density comes from the entire native grid.
use std::io;

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Response {
    report: Grid,
}

#[derive(Deserialize)]
struct Grid {
    subdivision: usize,
    first_grid_line_seconds: f64,
    offset: usize,
    accent: Vec<f64>,
    bands_dbfs: Vec<[Option<f64>; 5]>,
    band_edges_hz: [u32; 6],
    density: f64,
}

fn summarize(grid: &Grid) -> Result<Value, &'static str> {
    if grid.subdivision != 16 || grid.offset != 0 || grid.first_grid_line_seconds != 0.0 {
        return Err("Expected a sixteenth-note grid starting at beat one at zero");
    }
    let accents = grid.accent.get(..16).ok_or("Need a full bar of accents")?;
    let bands = grid
        .bands_dbfs
        .get(..16)
        .ok_or("Need a full bar of bands")?;
    let peak = accents.iter().copied().fold(0.0, f64::max);
    let strongest: Vec<_> = accents
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| (peak > 0.0 && v == peak).then_some(i + 1))
        .collect();
    let pattern: String = accents
        .iter()
        .map(|v| char::from(b'0' + (v.clamp(0.0, 1.0) * 9.0).round() as u8))
        .collect();

    // Combine linear power. Averaging dB would underweight short, strong hits.
    let mut power = [0.0; 5];
    for step in bands {
        for (sum, db) in power.iter_mut().zip(step) {
            if let Some(level) = db {
                *sum += 10_f64.powf(level / 10.0);
            }
        }
    }
    let max_power = power.iter().copied().fold(0.0, f64::max);
    let dominant: Vec<_> = grid
        .band_edges_hz
        .windows(2)
        .zip(power)
        .filter_map(|(edges, p)| (max_power > 0.0 && p == max_power).then_some(edges))
        .collect();
    Ok(json!({
        "first_bar": {
            "accent_0_to_9": pattern,
            "strongest_steps_1_based": strongest,
            "dominant_bands_hz": dominant
        },
        "whole_grid_density": grid.density
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let response: Response = serde_json::from_reader(io::stdin().lock())?;
    println!("{}", summarize(&response.report)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silent() -> Grid {
        Grid {
            subdivision: 16,
            first_grid_line_seconds: 0.0,
            offset: 0,
            accent: vec![0.0; 32],
            bands_dbfs: vec![[None; 5]; 32],
            band_edges_hz: [0, 60, 160, 500, 4000, 22050],
            density: 0.0,
        }
    }

    #[test]
    fn silence_has_no_winner() {
        let result = summarize(&silent()).unwrap();
        assert_eq!(result["first_bar"]["strongest_steps_1_based"], json!([]));
        assert_eq!(result["first_bar"]["dominant_bands_hz"], json!([]));
    }

    #[test]
    fn first_bar_preserves_ties_and_sums_power() {
        let mut grid = silent();
        grid.accent[0] = 0.8;
        grid.accent[8] = 0.8;
        grid.accent[16] = 1.0;
        grid.density = 0.25;
        for step in &mut grid.bands_dbfs {
            step[1] = Some(-20.0);
        }
        grid.bands_dbfs[0][0] = Some(-5.0);
        grid.bands_dbfs[16][2] = Some(0.0);
        let result = summarize(&grid).unwrap();
        let bar = &result["first_bar"];
        assert_eq!(bar["accent_0_to_9"], "7000000070000000");
        assert_eq!(bar["strongest_steps_1_based"], json!([1, 9]));
        assert_eq!(bar["dominant_bands_hz"], json!([[0, 60]]));
        assert_eq!(result["whole_grid_density"], 0.25);
    }

    #[test]
    fn rejects_partial_or_shifted_input() {
        let mut grid = silent();
        grid.offset = 128;
        assert!(summarize(&grid).is_err());
        grid.offset = 0;
        grid.accent.truncate(15);
        assert!(summarize(&grid).is_err());
    }
}
