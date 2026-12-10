
import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { Pause, Play, MoreHorizontal } from "lucide-react";
import { Button } from "@/components/ui/button";
const count = n => n.toLocaleString();
export function folderStages(row, view) {
  const native=view.stageReports?.[[row.source.library,row.source.path].filter(Boolean).join("/")];
  if(native) return native;
  const p = row.folder_progress ?? {}, id = row.source.library;
  const make = (name, mode, data, enabled, error) => {
    const total = data?.total, ready = data?.ready ?? 0, failed = data?.failed ?? 0;
    const waiting = Math.max(0, (total ?? 0) - ready - failed);
    const status = row.library_offline ? "Offline" : (mode==="semantic" && view.clapInstalled===false || mode==="harmonic" && view.harmonyInstalled===false) ? "Model unavailable" : enabled === false ? "Off for library"
      // Machine-wide controls govern remaining work. They do not undo this folder's results.
      : total != null && !waiting && (!error || failed > 0) ? (!total ? "No eligible files" : failed ? "Finished with errors" : "Ready")
      : total == null && !error ? "No report yet"
      : view.indexing?.[mode] === "stopped" ? "Stopped"
      : view.indexing?.[mode] === "paused" || data?.paused ? "Paused"
      : data?.active_source ? "Running" : error && !failed ? "Worker error"
      : total == null ? "No report yet" : !total ? "No eligible files"
      : waiting && mode==="tags" && view.tagStatus==="idle" ? "Incomplete" : waiting ? "Pending" : failed ? "Finished with errors" : "Ready";
    return {name, mode, enabled, status, total, ready, failed, waiting, data, error};
  };
  const base = (key, ready) => p.total == null || row.library_offline ? null : ({
    total:p.total,ready,failed:p[key+"_failed"],active_source:p[key+"_active"] || null
  });
  const clap = view.clapLibraries?.[id], harmony = view.harmonyLibraries?.[id], tags = view.tagLibraries?.[id];
  // Persisted counts are library-wide. Only use them as this row's progress at the root.
  const savedClap = Number.isSafeInteger(clap?.indexed) && Number.isSafeInteger(clap?.errors) && Number.isSafeInteger(clap?.pending)
    ? {ready:clap.indexed, failed:clap.errors, total:clap.indexed+clap.errors+clap.pending, awaiting_hits:clap.hit_files_without_bounds} : null;
  const clapData = p.semantic ?? (!row.library_offline && row.source.path==="" ? savedClap : null) ?? (!row.library_offline && view.clapLibraries && (!clap || (!clap.files && !clap.hits && clap.vectors===0)) && p.total != null
    ? {total:p.total, ready:0, cached_only:true} : null);
  const scan = row.source.path ? null : view.scans?.[id];
  return [
    {name:"File discovery",status:row.library_offline ? "Offline" : scan?.state==="paused" ? "Paused" : scan?.state==="stopped" ? "Stopped" : scan?.state==="scanning" ? "Running" : scan?.state==="failed" ? "Failed" : "Catalog available",
      error:scan?.error, note:scan?.state==="scanning" ? "Scanning the library. The file count is not known yet." : undefined},
    make("Metadata","catalog",base("metadata",p.metadata),true,p.metadata_error),
    make("Audio analysis","analysis",base("analysis",p.analyzed),true,p.analysis_error),
    {...make("CLAP embeddings","semantic",clapData,view.clapLibraries ? !!(clap?.files || clap?.hits) : undefined),
      note:!clapData && !row.library_offline && row.source.path && savedClap
        ? "Library total · "+count(savedClap.ready)+" / "+count(savedClap.total)+" ready" : undefined},
    make("Harmony","harmonic",p.harmonic,view.harmonyLibraries ? !!harmony?.enabled : undefined),
    make("Derived tags","tags",p.derived,view.tagLibraries ? !!(tags?.acoustic || tags?.experimental || tags?.models?.length) : undefined)
  ];
}
export function folderLabel(stages) {
  // A file name is transient between worker batches. Summarize coverage in
  // pipeline order and leave current-file activity and errors in the footer.
  const inProgress = s => s.status === "Running" ||
    (["Pending","Remaining","Queued"].includes(s.status) && s.ready > 0 && s.waiting > 0);
  const stage = stages.find(s=>s.status==="Running") ?? stages.find(inProgress)
    ?? stages.find(s=>s.failed || s.error) ?? stages.find(s=>["Pending","Queued","Remaining","Checking saved results"].includes(s.status))
    ?? stages.find(s=>["Pausing","Paused","Library paused","Waiting for global resume","Stopped","Offline"].includes(s.status));
  if (!stage) return stages.some(s=>["Ready","Up to date"].includes(s.status)) &&
    stages.every(s=>["Catalog available","Ready","Up to date","Off for library","No eligible files"].includes(s.status))
    ? "Ready" : stages.some(s=>s.mode==="harmonic" && ["Ready","Up to date"].includes(s.status)) ? "Harmony · ready" : "Index details";
  if (stage.status==="Offline") return "Offline";
  return stage.name+" · "+(inProgress(stage) && stage.total ? Math.floor(100*stage.ready/stage.total)+"%" :
    stage.failed ? count(stage.failed)+" failed" : stage.status==="Pending" ? "queued" : stage.status.toLowerCase());
}
export function FolderDetails({stages,onEnableHarmony,control,local=[],library,root=true,onRetry}) {
  return <div className="index-card">{stages.map(s=>{
    const enableHarmony = s.mode==="harmonic" && s.status==="Off for library";
    const paused=local.includes(s.mode), verb=paused?"Resume":"Pause";
    const stageLabel=s.mode==="catalog"?"Discovery and metadata":s.name;
    const progress = s.total==null ? "" : [
      count(s.ready)+" / "+count(s.total)+" ready",
      s.waiting>0 && !s.data?.cached_only && s.enabled!==false && count(s.waiting)+(s.status==="Finished without evidence" ? " without tag evidence" : s.mode==="tags" ? " awaiting tags" : " pending"),
      s.data?.without_evidence>0 && count(s.data.without_evidence)+" without tag evidence",
      s.failed>0 && count(s.failed)+" failed"
    ].filter(Boolean).join(" · ");
    const details = [s.error, typeof s.data?.active_source==="string" && s.data.active_source,
      s.data?.hits_total>0 && count(s.data.hits_done)+" / "+count(s.data.hits_total)+" hits in current file",
      s.data?.awaiting_hits>0 && count(s.data.awaiting_hits)+" awaiting hit detection",
      s.note, s.mode==="catalog" && "Shares a worker with file discovery.",
      s.mode==="semantic" && s.total==null && s.status!=="Offline" && "No folder-level count available."
    ].filter(Boolean);
    const detail = details[0] ?? "";
    const [path,...message] = detail.split(" · ");
    const short = [path.split("/").pop(), ...message].join(" · ");
    const full = [s.name+" · "+s.status,progress,...details].filter(Boolean).join("\n");
    const compactStatus = ({"Off for library":"Off","Catalog available":"Available","Model unavailable":"Unavailable","Finished with errors":"Errors"})[s.status] ?? s.status;

    return <section key={s.name} title={full}>
      <div className="index-heading"><b>{s.name}</b><span title={s.status}><i className="index-wide">{s.status}</i><i className="index-compact">{compactStatus}</i></span>
        {s.mode && s.enabled!==false && control && (root && s.failed>0 && s.mode!=="tags" ?
          <DropdownMenu><DropdownMenuTrigger render={<Button size="icon-xs" variant="ghost"/>} aria-label={stageLabel+" actions · "+library}><MoreHorizontal size={14}/></DropdownMenuTrigger>
            <DropdownMenuContent align="end"><DropdownMenuItem onClick={()=>control(s.mode,paused)}>{verb} {stageLabel}</DropdownMenuItem>
            <DropdownMenuItem disabled={s.held || s.status==="Running"} onClick={()=>onRetry?.(({analysis:"audio",catalog:"metadata"})[s.mode]??s.mode)}>Retry {count(s.failed)} failed</DropdownMenuItem></DropdownMenuContent></DropdownMenu>
          : <Button size="icon-xs" variant="ghost" title={verb+" "+stageLabel+" · "+library} aria-label={verb+" "+stageLabel+" · "+library} onClick={()=>control(s.mode,paused)}>{paused?<Play size={12}/>:<Pause size={12}/>}</Button>)}
        {enableHarmony && <Button size="xs" variant="outline" title="Enable Harmony for this library" aria-label="Enable Harmony for this library" onClick={onEnableHarmony}>Enable</Button>}</div>
      <small className="index-count">{progress ? <><i className="index-wide">{progress}</i><i className="index-compact">{count(s.ready)} / {count(s.total)} ready{s.failed>0 && " · "+count(s.failed)+" failed"}</i></> : short}</small>
      {s.mode && <small className="index-detail" title={details.join("\n")}>{progress && short}</small>}
    </section>;
  })}</div>;
}
