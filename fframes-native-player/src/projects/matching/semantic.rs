use super::{search::{Cache,Input,Interval},*};
use super::super::{library::included,semantic::{blend,catalog_stamp,check_current}};
use fframes_embeddings::{Encoder,combined,cosine,storage::Store};
use rusqlite::OptionalExtension;
use std::sync::atomic::{AtomicBool,AtomicUsize,Ordering};
use std::collections::BTreeMap;

pub(super) fn run(input:Input,cache:&mut Cache,stop:&AtomicBool,progress:&AtomicUsize)->Result<Value>{
    query(input,cache,stop,progress).map_err(|e|e.to_string())
}

fn query(input:Input,cache:&mut Cache,stop:&AtomicBool,progress:&AtomicUsize)->fframes_embeddings::Result<Value>{
    let q=&input.q;
    let store=Store::open(&input.prefs)?;
    let mut reference=Value::Null;
    let mut vector=None;
    let mut stamp=None;
    if !input.source.library.is_empty(){
        let src=&input.source;
        let st=catalog_stamp(&input.catalog,src).ok_or("Refresh the reference library")?;
        let current=input.catalog.indexed_path(src)?;
        if !check_current(&input.catalog,src,&current){return Err("Reference changed; refresh its library".into());}
        let row=store.rows(&src.library,&src.path,&st,q.slice.is_some() || q.source_hit)?.into_iter().find(|r|{
            if let Some(t)=input.offset{let i=(t*48000.) as usize;r.start<=i && i<r.end}
            else{r.slice==q.slice.map_or(-1,|s|s as i64)}
        }).ok_or("Reference has no current semantic embedding. Index its library and requested hits.")?;
        reference=json!(Interval{source:src.clone(),slice:usize::try_from(row.slice).ok(),start:row.start as f64/48000.,end:row.end as f64/48000.});
        stamp=Some(st);vector=Some(row.vector);
    }
    if !q.semantic.description.trim().is_empty(){
        let text=Encoder::open(&input.prefs)?.text(&q.semantic.description)?;
        vector=Some(match vector{Some(a)=>combined(&a,&text)?,None=>text});
    }
    let vector=vector.ok_or("Choose a reference or enter a description")?;
    let hits=q.hits.unwrap_or(!reference["slice"].is_null());
    let acoustic=q.semantic.amount()<100 && q.use_analysis || q.radius.is_some() || q.rules().iter().any(|r|r.required);
    let mut acoustic_rows=BTreeMap::new();
    if acoustic{
        let mut req=input.clone();
        req.q.semantic.enabled=false;
        if q.semantic.amount()==100 && q.radius.is_none(){req.q.criteria=Some(q.rules().into_iter().filter(|r|r.required).collect());}
        let result=super::search::acoustic(req,cache,stop,progress,true)?;
        for v in result["results"].as_array().into_iter().flatten(){
            let i:Interval=serde_json::from_value(v["interval"].clone())?;
            acoustic_rows.insert((i.source,i.slice),v.clone());
        }
    }
    let meta=if q.tag.is_some(){Some(rusqlite::Connection::open_with_flags(input.prefs.join("audio-file-metadata.sqlite"),rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?)}else{None};
    let mut rows=Vec::new();let mut scores=Vec::new();let mut eligible=0;let mut indexed=0;
    for lib in &input.catalog.libraries{
        if !input.inc.iter().any(|s|s.library==lib.id){continue;}
        for path in &lib.files{
            if stop.load(Ordering::Relaxed){return Err("Cancelled".into());}
            if !included(&input.inc,&input.exc,&lib.id,path)||!input.catalog.owns(lib,path)||q.name.as_ref().is_some_and(|s|!path.to_lowercase().contains(&s.to_lowercase())){continue;}
            let src=Source{library:lib.id.clone(),path:path.clone()};
            let Some(st)=catalog_stamp(&input.catalog,&src)else{continue};
            if let (Some(meta),Some(tag))=(&meta,&q.tag){
                let v:Option<String>=meta.query_row("SELECT json_extract(data,'$.audio_file_metadata.tags') FROM records WHERE library=? AND path=? AND stamp=?",rusqlite::params![lib.id,path,st],|r|r.get(0)).optional()?.flatten();
                let tags:Value=serde_json::from_str(v.as_deref().unwrap_or("null"))?;
                if !tags.as_object().is_some_and(|m|m.values().any(|v|v.as_str().is_some_and(|v|v.to_lowercase().contains(&tag.to_lowercase())))){continue;}
            }
            eligible+=1;
            let data=store.rows(&lib.id,path,&st,hits)?;
            if data.is_empty(){continue;}
            let Ok(real)=input.catalog.indexed_path(&src)else{continue;};
            if !check_current(&input.catalog,&src,&real){continue;}
            indexed+=1;
            for r in data {
                let slice=usize::try_from(r.slice).ok();
                if src==input.source && reference["slice"]==json!(slice){continue;}
                let orig=acoustic_rows.remove(&(src.clone(),slice));
                if acoustic && orig.is_none(){continue;}
                let a=orig.as_ref().and_then(|v|v["score"].as_f64()).unwrap_or(0.);
                let s=f64::from(cosine(&vector,&r.vector));
                let mut result=orig.unwrap_or_else(||json!({"interval":Interval{source:src.clone(),slice,start:r.start as f64/48000.,end:r.end as f64/48000.},"source_stamp":st,"audition_available":true}));
                result["semantic_score"]=json!(s);result["acoustic_score"]=if acoustic{json!(a)}else{Value::Null};
                scores.push((a,s));rows.push(result);progress.fetch_add(1,Ordering::Relaxed);
            }
        }
    }
    let ranked=blend(&scores,if acoustic{q.semantic.amount()}else{100});
    for (r,s) in rows.iter_mut().zip(ranked){r["score"]=json!(s);}
    rows.sort_by(|a,b|b["score"].as_f64().unwrap().total_cmp(&a["score"].as_f64().unwrap()));
    rows.truncate(q.k);
    Ok(json!({"status":"complete","reference":reference,"reference_stamp":stamp,"query":q,"criteria":q.rules(),"results":rows,"coverage":{"eligible_files":eligible,"indexed_files":indexed,"pending_files":eligible-indexed},"evidence_used":{"semantic":true,"measurements":acoustic}}))
}
