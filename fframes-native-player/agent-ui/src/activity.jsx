import React, {useEffect, useState} from "react";
import {Button} from "@/components/ui/button";
import {Trace, TraceCollapsible, TraceCollapsibleContent, TraceCollapsibleTrigger, TraceLine, TraceTitle} from "@/components/ui/trace";
import {CitationContext, CitationText} from "./media-citation";

const send = (command, args) => window.ipc.postMessage(JSON.stringify({command,...args}));
const labels = {
  search_library_samples:"Searched library", get_library_sample_metadata:"Inspected sample metadata",
  get_project_asset_metadata:"Inspected project metadata", get_library_sample_analysis:"Read sample analysis",
  import_library_sample:"Imported samples", place_sample_regions:"Placed regions",
  set_region_property:"Updated region properties", get_agent_activity:"Read previous activity",
  list_project_assets:"Listed project samples", get_song:"Read song", list_regions:"Listed regions"
};
function title(g) {
  const name=labels[g.tool] ?? g.tool.replaceAll("_"," ");
  const query=g.query ? " “"+g.query+"”" : "";
  if(g.failed) return name+query+" · failed";
  const count=g.tool==="search_library_samples" ? " · "+g.items+" returned" :
    g.items>1 ? " · "+g.items : "";
  return name+query+count;
}
function summary(row) {
  const {args:a,result:r}=row;
  const meta=r?.audio_file_metadata?.apple;
  const tags=r?.audio_file_metadata?.tags;
  const seconds=r?.audio_file_properties?.duration_seconds;
  const fields=[Number.isFinite(seconds) && Number(seconds.toFixed(3))+" s",tags?.bpm && tags.bpm+" BPM",tags?.musical_key,a.property && a.property+" "+a.value, a.name, !row.reference && a.query, !row.reference && r?.name,
    r?.asset_id && !row.reference && r.asset_id, r?.status, r?.matched_tags?.join?.(", "),
    meta?.descriptors?.join?.(", ")];
  return fields.filter(v=>typeof v==="string" && v).join(" · ");
}
function ActivityRow({turn,row}) {
  const [showJson,setShowJson]=useState(false);
  const ref=row.reference;
  return <div className="min-w-0 break-words text-sm text-muted-foreground">
    {row.failed ? <span className="text-destructive">{String(row.result?.error||"Call failed")}</span> :
      ref ? <CitationContext.Provider value={{id:turn.id,citations:{[row.token]:ref}}}>
        {row.rank && <span>{row.rank}. </span>}
        <CitationText text={"{{ref:"+row.token+"}}"} fallback={v=>v}/>
        {summary(row) && <div className="text-xs">{summary(row)}</div>}
        {row.available===false && <span> · unavailable</span>}
      </CitationContext.Provider> :
      row.region_id ? <Button variant="link" size="xs" className="max-w-full" disabled={!row.region_available}
        onClick={()=>send("reveal_region",{id:row.region_id,locate:true})}>
        <span className="truncate">{row.region_available?(row.track_name||"Go to region"):"Region unavailable"}{row.start!=null && " · "+row.start+" "+row.unit}{row.sample_name && " · "+row.sample_name}</span></Button> :
      <span>{summary(row)||row.tool.replaceAll("_"," ")}</span>}
    <details onToggle={e=>setShowJson(e.currentTarget.open)}>
      <summary className="w-fit cursor-pointer text-xs">View JSON{row.ms != null && " · "+row.ms+" ms"}</summary>
      {showJson && <pre className="max-h-60 overflow-auto whitespace-pre-wrap break-all text-xs">{JSON.stringify({tool:row.tool,arguments:row.args,pool:row.pool,matches:row.matches,result:row.result},null,2)}</pre>}
    </details>
  </div>;
}
function Group({turn,g}) {
  const [open,setOpen]=useState(false);
  return <TraceCollapsible open={open} onOpenChange={setOpen}>
    <TraceCollapsibleTrigger>
      <TraceLine status={g.failed?"error":undefined}><TraceTitle className="whitespace-normal break-words">{title(g)}</TraceTitle></TraceLine>
    </TraceCollapsibleTrigger>
    <TraceCollapsibleContent>
      {open && <ActivityPage turn={turn} group={g.group}/>}
    </TraceCollapsibleContent>
  </TraceCollapsible>;
}
export function ActivityPage({turn,group=null}) {
  const [offset,setOffset]=useState(0);
  const [page,setPage]=useState(null);
  useEffect(()=>{
    setPage(null);
    const receive=({detail:[[id,g,start],data]})=>{
      if(id===turn.id && g===group && start===offset) setPage(data);
    };
    window.addEventListener("agent-activity",receive);
    send("get_agent_activity",{turn_id:turn.id,group,offset});
    return ()=>window.removeEventListener("agent-activity",receive);
  },[turn.id,turn.committed,group,offset]);
  if(!page) return <span>Loading activity…</span>;
  if(page.error) return <Trace><span>{page.error}</span>{turn.activity.map((a,i)=><div key={i}>{a}</div>)}</Trace>;
  return <Trace>
    {group===null && page.outcome!=="no draft applied" && <span className="text-xs capitalize">{page.outcome}</span>}
    {page.truncated && <span>Some details were truncated.</span>}
    {page.groups.map(g=><Group key={g.group} g={g} turn={turn}/>)}
    {page.rows.map((row,i)=><ActivityRow key={offset+i} turn={turn} row={row}/>)}
    {page.total>10 && <div className="flex flex-wrap items-center gap-1">
      {offset>0 && <Button variant="ghost" size="xs" onClick={()=>setOffset(offset-10)}>Previous 10</Button>}
      <span className="text-xs">{offset+1}–{Math.min(offset+10,page.total)} of {page.total}</span>
      {offset+10<page.total && <Button variant="ghost" size="xs" onClick={()=>setOffset(offset+10)}>Next 10</Button>}
    </div>}
  </Trace>;
}
