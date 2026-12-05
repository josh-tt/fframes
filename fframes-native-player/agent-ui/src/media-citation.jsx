import React, {createContext, useContext, useEffect, useRef, useState} from "react";
import {Volume2} from "lucide-react";
import {Button} from "@/components/ui/button";
import {HoverCard, HoverCardTrigger, HoverCardContent} from "@/components/ui/hover-card";
import {Tooltip, TooltipTrigger, TooltipContent, TooltipProvider} from "@/components/ui/tooltip";

export const CitationContext = createContext(null);
export const tokenPattern = /\{\{ref:([A-Za-z0-9_-]+)\}\}/g;
export function plainCitationText(text, citations) {
  return text.replace(tokenPattern,(raw,key)=>citations?.[key]?.label ?? "Sample unavailable");
}
function CardLine({text, className=""}) {
  const ref=useRef(null);
  const [clipped,setClipped]=useState(false);
  useEffect(()=>{
    const el=ref.current;
    const measure=()=>setClipped(el.scrollWidth>el.clientWidth);
    measure();
    const observer=new ResizeObserver(measure);
    observer.observe(el);
    return ()=>observer.disconnect();
  },[text]);
  return <Tooltip disabled={!clipped}>
    <TooltipTrigger render={<span/>} ref={ref} tabIndex={clipped?0:undefined} className={"block truncate "+className}>{text}</TooltipTrigger>
    <TooltipContent className="max-w-[min(20rem,90vw)] break-all">{text}</TooltipContent>
  </Tooltip>;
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
  const parent=path=>(path||"").split(/[\\/]/).slice(0,-1).filter(Boolean).join(" / ");
  const folder=[details?.library_name,parent(details?.path)].filter(Boolean).join(" / ");
  const channels=properties?.channels;
  const audio=[duration!=null && Number(duration.toFixed(3))+" s",
    properties?.sample_rate_hz>0 && properties.sample_rate_hz/1000+" kHz",
    channels>0 && (channels===1?"Mono":channels===2?"Stereo":channels+" ch")].filter(Boolean).join(" · ");
  return <HoverCard open={open} onOpenChange={(next,event)=>{
    if(event.reason==="trigger-press") return; // capture handles pin and unpin, even when already hovered
    if(!next && pinned.current && !["outside-press","escape-key","close-press"].includes(event.reason)) return;
    if(!next) pinned.current=false;
    setOpen(next);
  }}>
    <HoverCardTrigger delay={10} closeDelay={100} onFocus={e=>{if(e.currentTarget.matches(":focus-visible")) setOpen(true)}}
      onClickCapture={()=>{pinned.current=!pinned.current;setOpen(pinned.current)}}
      render={<Button variant="secondary" size="xs" className="inline-flex max-w-full align-baseline" />}>
      <span className="truncate">{refData.label}</span>
    </HoverCardTrigger>
    <HoverCardContent className="flex w-64 max-w-[90vw] flex-col gap-1"><TooltipProvider>
      <CardLine text={refData.label} className="font-medium"/>
      {!details ? <span>Loading details…</span> : details.error ? <span role="alert">{details.error}</span> : <>
        {folder && <CardLine text={folder} className="text-muted-foreground"/>}
        {!folder && details.project_path && <CardLine text={["Project",parent(details.project_path)].filter(Boolean).join(" / ")} className="text-muted-foreground"/>}
        {audio && <CardLine text={audio} className="text-xs text-muted-foreground"/>}
        {details.sample_count != null && <span>{details.sample_count} samples</span>}
        {tags.length > 0 && <details><summary>File tags</summary><dl className="max-h-40 overflow-auto">{tags.map(([k,v])=><React.Fragment key={k}><dt>{k}</dt><dd>{String(v)}</dd></React.Fragment>)}</dl></details>}
        {!details.project_path && !details.library_available && <span>Source unavailable</span>}
        <div className="flex flex-wrap gap-1">
          {details.can_audition && <Button size="icon-sm" variant="ghost" aria-label="Audition sample" onClick={()=>command("audition")}><Volume2/></Button>}
          {details.library_available && <Button size="xs" variant="outline" onClick={()=>command("library")}>Show in Libraries</Button>}
          {details.project_path && <Button size="xs" variant="outline" onClick={()=>command("project")}>Used in Project</Button>}
        </div>
      </>}
    </TooltipProvider></HoverCardContent>
  </HoverCard>;
}
export function CitationText({text, fallback}) {
  const turn=useContext(CitationContext);
  const parts=[];let end=0;
  for(const m of text.matchAll(tokenPattern)) {
    const c=turn?.citations?.[m[1]];

    parts.push(<React.Fragment key={'t'+m.index}>{fallback(text.slice(end,m.index))}</React.Fragment>,
      c ? <Chip key={m.index} turn={turn.id} token={m[1]} refData={c}/> : <span key={m.index} className="text-muted-foreground">{turn?.status==="running"?"Sample":"Sample unavailable"}</span>);
    end=m.index+m[0].length;
  }
  return parts.length ? [...parts,fallback(text.slice(end))] : fallback(text);
}
