use fframes_embeddings::{Result, harmonic::*};
fn main() -> Result<()> {
    let d = tempfile::tempdir()?;
    install(d.path())?;
    let mut net = Detector::open(d.path())?;
    for file in std::env::args().skip(1) {
        let raw = std::fs::read(&file)?;
        let truth = std::fs::read(std::path::Path::new(&file).with_extension("ref"))?;
        let mut pred = vec![0u8; truth.len()];
        let mut stream = net.stream();
        let mut emit = |f: Frame| {
            for p in f.pitches {
                for t in [2 * f.tick, 2 * f.tick + 1] {
                    if t == 2 * f.tick + 1 && t as usize * 441 > raw.len() / 4 / 882 * 882 {
                        continue;
                    }
                    if let Some(c) = pred.get_mut(t as usize * 88 + p.midi as usize - 21) {
                        *c = (10 + p.cents / 20) as u8
                    }
                }
            }
        };
        let now = std::time::Instant::now();
        for b in raw.chunks(4093 * 4) {
            stream.push(
                &b.chunks_exact(4)
                    .map(|s| f32::from_le_bytes(s.try_into().unwrap()))
                    .collect::<Vec<_>>(),
                &mut emit,
            )?
        }
        stream.finish(&mut emit)?;
        let mut tp = 0;
        let mut diff = 0;
        let mut fine = 0;
        for (a, b) in pred.iter().zip(truth) {
            if *a != 0 && b != 0 {
                tp += 1;
                if *a != b {
                    fine += 1
                }
            } else if *a != b {
                diff += 1
            }
        }
        println!(
            "{file} {tp} active matches, {diff} different, {fine} tuning mismatches, {:?}",
            now.elapsed()
        );
        assert!(diff * 99 <= 2 * tp);
        assert_eq!(fine, 0);
    }
    Ok(())
}
