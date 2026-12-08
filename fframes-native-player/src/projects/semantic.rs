//! Machine-local semantic model and library jobs. All file and model work runs off the UI thread.
use super::{FileStamp,file_analysis,library::{Catalog,Source}};
use fframes_embeddings::{Encoder,Result,pack,storage::{Row,Store},SAMPLE_RATE};
use serde::{Serialize,Deserialize};
use serde_json::{Value,json};
use std::{path::{Path,PathBuf},sync::{Arc,Mutex,Weak,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};

#[derive(Clone,Debug,Default,PartialEq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Settings {
    pub enabled:bool,
    pub strength:Option<u8>,
    pub description:String
}
impl Settings {
    pub fn amount(&self)->u8 {if self.enabled {self.strength.unwrap_or(50)}else{0}}
    pub fn validate(&self)->std::result::Result<(),String>{
        if self.strength.unwrap_or(50)>100 || self.description.len()>4096 {return Err("Semantic strength must be 0–100 and description at most 4096 bytes".into());}
        Ok(())
    }
}

#[derive(Clone,Debug,Deserialize)]
#[serde(tag="action",rename_all="snake_case",deny_unknown_fields)]
pub enum Action { Install,Remove, Index{library:String,files:bool,hits:bool},Retry,Clear{library:String},Cancel,Refresh }

#[derive(Debug,Default)]
pub struct Jobs {
    stop:Arc<AtomicBool>, busy:Arc<AtomicBool>,state:Arc<Mutex<Value>>, catalog:Weak<Catalog>,
    next:Option<Instant>,paused:bool
}
impl Drop for Jobs {fn drop(&mut self){self.stop.store(true,Ordering::Relaxed);}}
pub fn pcm(path:&Path)->Result<Vec<f32>>{
    let sound=fframes::media::PreloadedAudioData::decode_raw_file_stereo(Some(SAMPLE_RATE as u32),&path.to_owned()).map_err(|e|format!("{e:?}"))?;
    let mut samples=sound.samples.into_owned();
    if let Some(right)=sound.right{for(l,r) in samples.iter_mut().zip(right.iter()){*l=(*l+*r)*0.5;}}
    Ok(samples)
}

pub fn catalog_stamp(c:&Catalog,s:&Source)->Option<String>{
    serde_json::to_string(c.get(&s.library).ok()?.file_stamps.as_ref()?.get(&s.path)?).ok()
}
pub fn check_current(c:&Catalog,s:&Source,path:&Path)->bool{
    c.get(&s.library).ok().and_then(|l|l.file_stamps.as_ref()?.get(&s.path)).is_some_and(|x|Some(*x)==FileStamp::read(path))
}
fn hit_bounds(db:Option<&rusqlite::Connection>,src:&Source,stamp:&str)->Result<Vec<(usize,usize)>>{
    use rusqlite::OptionalExtension;
    let Some(db)=db else{return Ok(vec![])};
    let data:Option<String>=db.query_row("SELECT data FROM records WHERE library=? AND path=? AND stamp=? AND version=?",rusqlite::params![src.library,src.path,stamp,file_analysis::VERSION],|r|r.get(0)).optional()?;
    let Some(data)=data else{return Ok(vec![])};
    let data:Value=serde_json::from_str(&data)?;
    Ok(data["analysis"]["slices"].as_array().into_iter().flatten().filter_map(|s|Some(((s["start_seconds"].as_f64()?*48000.).round() as usize,(s["end_seconds"].as_f64()?*48000.).round() as usize))).collect())
}

impl Jobs {
    pub fn status(&self)->Value{self.state.lock().unwrap().clone()}
    pub fn update(&mut self,prefs:&Path,c:&Arc<Catalog>) {
        if self.paused || self.busy.load(Ordering::Acquire) || !prefs.join("audio-file-embeddings.sqlite").exists(){return;}
        let changed=!Weak::ptr_eq(&self.catalog,&Arc::downgrade(c));
        if changed || self.next.is_none_or(|t|Instant::now()>=t){
            let _=self.start(prefs.to_owned(),c.clone(),Action::Refresh);
        }
    }
    pub fn start(&mut self,prefs:PathBuf,c:Arc<Catalog>,action:Action)->std::result::Result<Value,String>{
        if matches!(action,Action::Cancel){
            self.stop.store(true,Ordering::Relaxed);self.paused=true;return Ok(self.status());
        }
        if self.busy.swap(true,Ordering::AcqRel){return Err("A semantic job is already running".into());}
        self.paused=matches!(action,Action::Remove);
        self.catalog=Arc::downgrade(&c);
        self.next=Some(Instant::now()+Duration::from_secs(120));
        self.stop=Arc::new(AtomicBool::new(false));
        let stop=self.stop.clone();let busy=self.busy.clone();let state=self.state.clone();
        let queued=json!({"status":"running","installed":pack::installed(&prefs)});
        *state.lock().unwrap()=queued.clone();
        let result=std::thread::Builder::new().name("library-semantic-index".into()).spawn(move||{
            let mut report=json!({});
            let result=(||->Result<()>{
                let mut db=Store::open(&prefs)?;
                let check=||->Result<()> {if stop.load(Ordering::Relaxed){Err("Cancelled".into())}else{Ok(())}};
                match &action {
                    Action::Install=>pack::install(&prefs,|bytes|{check()?;*state.lock().unwrap()=json!({"status":"installing","bytes":bytes,"total":pack::TOTAL_BYTES});Ok(())})?,
                    Action::Remove=>pack::remove(&prefs)?,
                    Action::Index{library,files,hits}=>{c.get(library)?;db.configure(library,*files,*hits)?;}
                    Action::Clear{library}=>{c.get(library)?;db.configure(library,false,false)?;db.retire(library,None)?;}
                    _=>{}
                }
                let mut encoder=None;
                let bounds_db=rusqlite::Connection::open_with_flags(prefs.join("audio-file-analysis.sqlite"),rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok();
                for (library,files,hits) in db.libraries()? {
                    let Ok(l)=c.get(&library) else {db.retire(&library,None)?;db.configure(&library,false,false)?;continue;};
                    if (files||hits) && pack::installed(&prefs) {
                        for path in db.paths(&library)?{if l.files.binary_search(&path).is_err(){db.retire(&library,Some(&path))?;}}
                        for (i,path) in l.files.iter().enumerate(){
                            check()?;
                            if i%16==0{*state.lock().unwrap()=json!({"status":"indexing","library":library,"processed":i,"total":l.files.len()});}
                            let src=Source{library:library.clone(),path:path.clone()};
                            let Some(stamp)=catalog_stamp(&c,&src)else{continue};
                            if !c.owns(l,path){continue;}
                            let bounds=if hits{hit_bounds(bounds_db.as_ref(),&src,&stamp)?}else{vec![]};
                            let signature=serde_json::to_string(&(files,hits,&bounds))?;
                            if db.current(&library,path,&stamp,&signature)?{continue;}
                            let work=(||->Result<Vec<Row>>{
                                let real=c.indexed_path(&src)?;
                                if !check_current(&c,&src,&real){return Err("Source changed; refresh library".into());}
                                let audio=pcm(&real)?;
                                if encoder.is_none(){encoder=Some(Encoder::open(&prefs)?);}
                                let e=encoder.as_mut().unwrap();
                                let mut rows=vec![];
                                let mut encode=|slice,start,end:usize|->Result<()>{
                                    let end=end.min(audio.len());
                                    let clip=audio.get(start..end).ok_or("Invalid source bounds")?;
                                    rows.push(Row{slice,start,end,vector:e.audio(clip,check)?});Ok(())
                                };
                                if files{encode(-1,0,audio.len())?;}
                                for (ix,&(s,e)) in bounds.iter().enumerate(){encode(ix as i64,s,e)?;}
                                if !check_current(&c,&src,&real){return Err("Source changed during indexing".into());}
                                Ok(rows)
                            })();
                            check()?;
                            match work{Ok(rows)=>db.replace(&library,path,&stamp,&signature,&rows,None)?,Err(e)=>db.replace(&library,path,&stamp,&signature,&[],Some(&e.to_string()))?}
                        }
                    }
                    let (done,vectors,errors)=db.counts(&library)?;
                    report[&library]=json!({"files":files,"hits":hits,"indexed":done-errors,"vectors":vectors,"errors":errors,"pending":l.files.len().saturating_sub(done)});
                }
                Ok(())
            })();
            *state.lock().unwrap()=json!({"status":if stop.load(Ordering::Relaxed){"cancelled"}else if result.is_err(){"failed"}else{"complete"},"error":result.err().map(|e|e.to_string()),"installed":pack::installed(&prefs),"revision":pack::REVISION,"libraries":report,"storage_bytes":prefs.join("audio-file-embeddings.sqlite").metadata().map_or(0,|m|m.len())});
            busy.store(false,Ordering::Release);
        });
        if let Err(e)=result{self.busy.store(false,Ordering::Release);return Err(e.to_string());}
        Ok(queued)
    }
}

/// Blend equally ranked values identically. Endpoints retain the native score order.
pub fn blend(scores:&[(f64,f64)],amount:u8)->Vec<f64>{
    if amount==100{return scores.iter().map(|s|(1.+s.1)*0.5).collect();}
    if amount==0{return scores.iter().map(|s|s.0).collect();}
    fn ranks(input:impl Iterator<Item=f64>)->Vec<f64>{
        let mut sorted=input.enumerate().collect::<Vec<_>>();
        sorted.sort_by(|a,b|a.1.total_cmp(&b.1));
        let n=sorted.len();let mut result=vec![0.;n];let mut first=0;
        while first<n{
            let last=first+sorted[first..].partition_point(|x|x.1==sorted[first].1);
            let rank=if n<2{1.}else{(first+last-1) as f64/(2.*(n-1) as f64)};
            for (ix,_) in &sorted[first..last]{result[*ix]=rank;}
            first=last;
        }
        result
    }
    let a=ranks(scores.iter().map(|s|s.0));
    let b=ranks(scores.iter().map(|s|s.1));
    let t=f64::from(amount)*0.01;
    a.iter().zip(b).map(|(a,b)|a*(1.-t)+b*t).collect()
}

pub(super) fn rank_replacements<'a>(
    prefs:&Path,catalog:&Catalog,path:&Path,origin:Option<&Source>,choices:Vec<(&'a Source,f64)>,
    settings:&Settings,has_acoustic:bool,required_seconds:f64
)->Result<Vec<&'a Source>>{
    let db=Store::open(prefs)?;
    let mut encoder=Encoder::open(prefs)?;
    // A project-owned copy can differ from its current library original.
    let cached=if let Some(src)=origin && let Some(st)=catalog_stamp(catalog,src)
        && let Ok(library_path)=catalog.indexed_path(src)
        && check_current(catalog,src,&library_path) && std::fs::read(&library_path)?==std::fs::read(path)? {
        db.rows(&src.library,&src.path,&st,false)?.pop().map(|r|r.vector)
    }else{None};
    let audio=match cached {Some(v)=>v,None=>encoder.audio(&pcm(path)?,||Ok(()))?};
    let query=if settings.description.trim().is_empty(){audio}else{fframes_embeddings::combined(&audio,&encoder.text(&settings.description)?)?};
    let count=choices.len();let mut eligible=Vec::new();let mut scores=Vec::new();let mut indexed=0;
    for (source,score) in choices {
        let Some(st)=catalog_stamp(catalog,source)else{continue};
        if let Ok(real)=catalog.indexed_path(source) && check_current(catalog,source,&real)
            && let Some(row)=db.rows(&source.library,&source.path,&st,false)?.pop(){
            indexed+=1;
            if (row.end as f64+1.)/48000. >= required_seconds {
                scores.push((score,f64::from(fframes_embeddings::cosine(&query,&row.vector))));
                eligible.push(source);
            }
        }
    }
    if eligible.is_empty(){return Err(format!("No semantic alternatives cover the selected regions ({indexed}/{count} candidates indexed, {required_seconds:.3}s required)").into());}
    let scores=blend(&scores,if has_acoustic{settings.amount()}else{100});
    let mut ranked:Vec<_>=eligible.into_iter().zip(scores).collect();
    ranked.sort_by(|a,b|b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    Ok(ranked.into_iter().map(|r|r.0).collect())
}
