use fframes_embeddings::{Encoder, Result, SAMPLE_RATE, cosine, pack};

#[test]
#[ignore = "requires FFRAMES_SEMANTIC_TEST_HOME and downloads the pinned model"]
fn native_model_parity() -> Result<()> {
    let home = std::path::PathBuf::from(std::env::var("FFRAMES_SEMANTIC_TEST_HOME")?);
    pack::install(&home, |_| Ok(()))?;
    let mut engine = Encoder::open(&home)?;
    let pcm = (0..SAMPLE_RATE * 6)
        .map(|i| {
            (0.4 * (i as f64 * 1000. * std::f64::consts::TAU / SAMPLE_RATE as f64).sin()) as f32
        })
        .collect::<Vec<_>>();
    let start = std::time::Instant::now();
    let a = engine.audio(&pcm, || Ok(()))?;
    let b = engine.audio(&pcm, || Ok(()))?;
    assert!(cosine(&a, &b) > 0.99999);
    let indexed = Encoder::for_indexing(&home)?.audio(&pcm, || Ok(()))?;
    let similarity = cosine(&a, &indexed);
    eprintln!("Index/query audio parity: {similarity}");
    assert!(similarity > 0.9999);
    let labels = [
        "a man speaking",
        "a woman speaking",
        "people talking",
        "music",
        "a piano",
        "a guitar",
        "drums",
        "white noise",
        "static",
        "a pure tone",
        "a beep",
        "silence",
        "a dog barking",
        "a siren",
        "rain",
    ];
    let mut scores = Vec::new();
    for label in labels {
        scores.push(
            (18.6612 * cosine(&a, &engine.text(&format!("This is a sound of {label}."))?)).exp(),
        );
    }
    let prob = scores[10] / scores.iter().sum::<f32>();
    eprintln!(
        "tone/beep probability {prob}, inference elapsed {:?}",
        start.elapsed()
    );
    assert!((prob - 0.7187).abs() < 0.01);
    Ok(())
}
