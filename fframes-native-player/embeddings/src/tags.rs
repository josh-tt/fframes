//! Experimental local labels. Only prompt text and encoder revision key the cache.
use crate::{DIM, Encoder, Result, cosine, normalize, pack};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    pub id: String,
    pub display: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub parent: Option<String>,
    pub prompts: Vec<String>,
    pub threshold: f32,
}
pub fn pilot() -> Vec<Term> {
    serde_json::from_str(include_str!("../../tag-research/pilot-v1.json"))
        .expect("bundled vocabulary")
}
pub struct Recipe {
    pub term: Term,
    pub first: Vec<f32>,
    pub mean: Vec<f32>,
}
pub fn prepare(
    db: &Connection,
    prefs: &Path,
    terms: Vec<Term>,
    mut pace: impl FnMut() -> Result<()>,
) -> Result<Vec<Recipe>> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS prompts(model TEXT,prompt TEXT,vector BLOB,PRIMARY KEY(model,prompt)) WITHOUT ROWID")?;
    let mut encoder = None;
    let mut out = vec![];
    for term in terms.into_iter().filter(|t| !t.prompts.is_empty()) {
        let mut mean = vec![0.; DIM];
        let mut first = vec![];
        for prompt in &term.prompts {
            pace()?;
            let key = params![pack::REVISION, prompt];
            let bytes: Option<Vec<u8>> = db
                .query_row(
                    "SELECT vector FROM prompts WHERE model=? AND prompt=?",
                    key,
                    |r| r.get(0),
                )
                .optional()?;
            let v = if let Some(blob) = bytes.filter(|v| v.len() == DIM * 4) {
                normalize(
                    blob.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes(*b))
                        .collect(),
                )?
            } else {
                if encoder.is_none() {
                    encoder = Some(Encoder::for_indexing(prefs)?);
                }
                let v = encoder.as_mut().unwrap().text(prompt)?;
                let blob: Vec<_> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
                db.execute(
                    "INSERT OR REPLACE INTO prompts VALUES(?,?,?)",
                    params![pack::REVISION, prompt, blob],
                )?;
                v
            };
            if first.is_empty() {
                first.clone_from(&v);
            }
            for (m, x) in mean.iter_mut().zip(v) {
                *m += x;
            }
        }
        out.push(Recipe {
            term,
            first,
            mean: normalize(mean)?,
        });
    }
    Ok(out)
}
pub fn classify<'a>(recipes: &'a [Recipe], audio: &[f32], single: bool) -> Vec<(&'a str, f32)> {
    let mut out = vec![];
    let mut best = None;
    for r in recipes {
        let score = cosine(if single { &r.first } else { &r.mean }, audio);
        if score < r.term.threshold {
            continue;
        }
        let id = r.term.id.as_str();
        if matches!(
            id.split('.').next(),
            Some(
                "instrument"
                    | "source"
                    | "articulation"
                    | "technique"
                    | "part"
                    | "function"
                    | "action"
                    | "motion"
            )
        ) {
            if best.is_none_or(|(_, v)| score > v) {
                best = Some((id, score));
            }
        } else {
            out.push((id, score));
        }
    }
    out.extend(best);
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pilot_ids() {
        let ts = pilot();
        assert_eq!(ts.iter().filter(|t| !t.prompts.is_empty()).count(), 47);
        for t in &ts {
            assert_eq!(ts.iter().filter(|x| x.id == t.id).count(), 1);
            if let Some(p) = &t.parent {
                assert!(ts.iter().any(|x| &x.id == p))
            }
        }
    }
}
