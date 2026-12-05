import React, {createContext, useContext, useEffect, useRef, useState} from "react";
import {Volume2} from "lucide-react";
import {Button} from "@/components/ui/button";
import {Popover, PopoverTrigger, PopoverContent, PopoverTitle} from "@/components/ui/popover";

export const CitationContext = createContext(null);
export const tokenPattern = /\{\{ref:([0-9a-f]{32})\}\}/g;
export function plainCitationText(text, citations) {
  return text.replace(tokenPattern,(raw,key)=>citations?.[key]?.label ?? raw);
}
function Chip({turn, token, refData}) {
  const [open,setOpen]=useState(false), [details,setDetails]=useState(null);
  const pinned=useRef(false);
  const command=action=>window.ipc.postMessage(JSON.stringify({command:"agent_media_citation",turn,token,action}));
  useEffect(()=>{
    if(!open) return;
    const receive=e=>{
      const [[id,key],result]=e.detail;
      if(id===turn && key===token) setDetails(result);
    };
    window.addEventListener("citation-detail",receive);
    command("details");
    return ()=>window.removeEventListener("citation-detail",receive);
  },[turn,token,open]);
  const properties=details?.metadata?.audio_file_properties;
  const duration=details?.duration_seconds ?? properties?.duration_seconds;
  const authored=details?.metadata?.audio_file_metadata;
  const tags=[...Object.entries(authored?.tags || {}),...Object.entries(authored?.broadcast_wave || {}).map(([k,v])=>["BWF "+k,v])];
  return <Popover open={open} onOpenChange={(next,event)=>{
    if(event.reason==="trigger-press") return; // capture handles pin and unpin, even when already hovered
    if(!next && pinned.current && !["outside-press","escape-key","close-press"].includes(event.reason)) return;
    if(!next) pinned.current=false;
    setOpen(next);
  }}>
    <PopoverTrigger openOnHover delay={300} closeDelay={200} onFocus={e=>{if(e.currentTarget.matches(":focus-visible")) setOpen(true)}}
      onClickCapture={()=>{pinned.current=!pinned.current;setOpen(pinned.current)}}
      render={<Button variant="secondary" size="xs" className="inline-flex max-w-full align-baseline" />}>
      <span className="truncate">{refData.label}</span>
    </PopoverTrigger>
    <PopoverContent initialFocus={false} className="max-w-[90vw] gap-2 break-words">
      <PopoverTitle>{refData.label}</PopoverTitle>
      {!details ? <span>Loading details…</span> : details.error ? <span role="alert">{details.error}</span> : <>
        {details.library_name && <span>{details.library_name}{details.path && " / " + details.path}</span>}
        {details.project_path && <span>Project · {details.project_path}</span>}
        {duration != null && <span>{Number(duration.toFixed(3))} s</span>}
        {properties?.sample_rate_hz > 0 && <span>{properties.sample_rate_hz} Hz · {properties.channels} ch</span>}
        {details.sample_count != null && <span>{details.sample_count} samples</span>}
        {tags.length > 0 && <details><summary>File tags</summary><dl className="max-h-40 overflow-auto">{tags.map(([k,v])=><React.Fragment key={k}><dt>{k}</dt><dd>{String(v)}</dd></React.Fragment>)}</dl></details>}
        {!details.project_path && !details.library_available && <span>Source unavailable</span>}
        <div className="flex flex-wrap gap-1">
          {details.can_audition && <Button size="icon-sm" variant="ghost" aria-label="Audition sample" onClick={()=>command("audition")}><Volume2/></Button>}
          {details.library_available && <Button size="xs" variant="outline" onClick={()=>command("library")}>Show in Libraries</Button>}
          {details.project_path && <Button size="xs" variant="outline" onClick={()=>command("project")}>Used in Project</Button>}
        </div>
      </>}
    </PopoverContent>
  </Popover>;
}
export function CitationText({text, fallback}) {
  const turn=useContext(CitationContext);
  const parts=[];let end=0;
  for(const m of text.matchAll(tokenPattern)) {
    const c=turn?.citations?.[m[1]];
    if(!c) continue;
    parts.push(<React.Fragment key={'t'+m.index}>{fallback(text.slice(end,m.index))}</React.Fragment>,
      <Chip key={m.index} turn={turn.id} token={m[1]} refData={c}/>);
    end=m.index+m[0].length;
  }
  return parts.length ? [...parts,fallback(text.slice(end))] : fallback(text);
}
