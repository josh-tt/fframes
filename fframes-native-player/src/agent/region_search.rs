//! Search placed audio by the project asset's display name.
use fframes::SampleArrangement;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub(crate) fn search(
    song: &SampleArrangement,
    names: HashMap<&str, &str>,
    query: &str,
    asset_id: Option<&str>,
    offset: usize,
) -> Result<Value, String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Err("Enter part of a sample name".into());
    }
    let mut groups = BTreeMap::new();
    let mut rows = Vec::new();
    let mut muted = 0;
    let mut total = 0;
    for (i, t) in song.tracks.iter().enumerate() {
        for r in &t.regions {
            let id = r.sample.as_str();
            let name = names.get(id).copied().unwrap_or(id);
            if !name.to_lowercase().contains(&needle) {
                continue;
            }
            total += 1;
            muted += usize::from(r.mix.muted);
            *groups.entry((name, id)).or_insert(0usize) += 1;
            if asset_id == Some(id) {
                rows.push((r.start, r.id.as_str(), i, t, r.mix.muted))
            }
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
    let rows:Vec<_>=rows.into_iter().skip(offset).take(10).map(|(start,id,i,t,m)|json!({"id":id,"asset_id":asset_id,"track":format!("A{} {}",i+1,t.name),"track_id":t.id,"start_seconds":start,"muted":m})).collect();
    Ok(
        json!({"query":query,"total":total,"muted":muted,"unmuted":total-muted,"groups":groups.into_iter().map(|((name,id),count)|json!({"name":name,"asset_id":id,"count":count})).collect::<Vec<_>>(),"rows":rows}),
    )
}
