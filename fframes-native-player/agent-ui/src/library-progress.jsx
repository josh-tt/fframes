import { Check, ChevronRight } from "lucide-react";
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
    {name:"File discovery",status:row.library_offline ? "Offline" : scan?.state==="paused" ? "Paused" : scan?.state==="stopped" ? "Stopped" : scan?.state==="queued" ? "Queued" : scan?.state==="scanning" ? "Running" : scan?.state==="failed" ? "Failed" : "Catalog available",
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
const completed = new Set(["Ready","Up to date","Finished with errors","Finished without evidence","Catalog available"]);
export function scanComplete(stages) {
  return stages.some(s=>completed.has(s.status)) &&
    stages.every(s=>completed.has(s.status) || ["Off for library","No eligible files"].includes(s.status));
}
export function folderLabel(stages) {
  if (scanComplete(stages)) return "Ready";
  // A file name is transient between worker batches. Summarize coverage in
  // pipeline order and leave current-file activity and errors in the footer.
  const inProgress = s => s.status === "Running" ||
    (s.status==="Queued" && s.ready > 0 && s.waiting > 0);
  const stage = stages.find(s=>s.status==="Running") ?? stages.find(inProgress)
    ?? stages.find(s=>!completed.has(s.status) && s.error && !s.failed) ?? stages.find(s=>["Pending","Queued","Remaining","Checking saved results"].includes(s.status))
    ?? stages.find(s=>["Pausing","Paused","Library paused","Waiting for global resume","Stopped","Offline"].includes(s.status));
  if (!stage) return stages.some(s=>["Ready","Up to date"].includes(s.status)) &&
    stages.every(s=>["Catalog available","Ready","Up to date","Off for library","No eligible files"].includes(s.status))
    ? "Ready" : stages.some(s=>s.mode==="harmonic" && ["Ready","Up to date"].includes(s.status)) ? "Harmony · ready" : "Index details";
  if (stage.status==="Checking saved results") return "Checking";
  if (stage.status==="Offline") return "Offline";
  return stage.name+" · "+(inProgress(stage) && stage.total ? Math.floor(100*stage.ready/stage.total)+"%" :
    ["Remaining","Pending"].includes(stage.status) ? "incomplete" : stage.status.toLowerCase());
}
const descriptions = {
  catalog: "Reads duration, sample rate and embedded file tags.",
  analysis: "Estimates tempo and detects individual hits in the audio.",
  semantic: "Finds similar sounds and lets you search by description.",
  harmonic: "Identifies notes and chords for harmonic matching.",
  tags: "Adds searchable labels based on the sound’s characteristics."
};
const enableActions = {semantic:"clap", harmonic:"harmony", tags:"tags"};
export function FolderDetails({stages,onEnable,control,local=[],library,root=true,onRetry}) {
  return <div className="index-card">{stages.map(s=>{
    const done = completed.has(s.status);
    const status = done ? "Ready" : s.status;
    const retry = root && s.failed>0 && s.mode!=="tags" && onRetry && s.enabled!==false;
    const enable = s.status==="Off for library" && enableActions[s.mode];
    const paused=local.includes(s.mode), verb=paused?"Resume":"Pause";
    const stageLabel=s.mode==="catalog"?"Discovery and metadata":s.name;
    const unavailable = (s.unavailable ?? 0) + (s.data?.without_evidence ?? 0);
    const counts = s.total==null ? "" : [
      count(s.ready)+" / "+count(s.total)+" ready",
      s.waiting>0 && !["Remaining","Pending"].includes(status) && !s.data?.cached_only && s.enabled!==false && count(s.waiting)+(s.status==="Finished without evidence" ? " without tag evidence" : s.mode==="tags" ? " awaiting tags" : " pending"),
      unavailable>0 && count(unavailable)+" unavailable"
    ].filter(Boolean).join(" · ");
    const progress = counts + (s.failed>0 ? " · "+count(s.failed)+" failed" : "");
    const details = [s.error, typeof s.data?.active_source==="string" && s.data.active_source,
      s.data?.hits_total>0 && count(s.data.hits_done)+" / "+count(s.data.hits_total)+" hits in current file",
      s.data?.awaiting_hits>0 && count(s.data.awaiting_hits)+" awaiting hit detection",
      unavailable>0 && "No usable tag evidence for these files.", s.note,
      s.mode==="semantic" && s.total==null && s.status!=="Offline" && "No folder-level count available."
    ].filter(Boolean);
    const detail = details[0] ?? "";
    const [path,...message] = detail.split(" · ");
    const short = [path.split("/").pop(), ...message].join(" · ");
    const brief = {
      "Off for library":"Off", "Checking saved results":"Checking", "No report yet":"Unknown",
      "No eligible files":"Empty", "Model unavailable":"Unavailable", "Waiting for global resume":"Paused",
      "Library paused":"Paused", "Waiting for audio analysis":"Waiting", "Waiting for embeddings":"Waiting",
      "Waiting for hit detection":"Waiting", "Worker error":"Error", "Remaining":"Incomplete", "Pending":"Incomplete"
    }[status] ?? status;
    const percent = status==="Running" && s.total ? Math.floor(100*(s.ready+(s.failed??0))/s.total)+"%" : null;
    const failures = done && s.failed>0;
    const canControl = !enable && s.mode && control && s.enabled!==false && !done &&
      (paused || status==="Running" || status==="Queued");
    return <section key={s.name}>
      <details>
        <summary className="index-heading" title={s.name+" · "+status}>
          <ChevronRight size={13}/><b>{s.name}</b>
          {unavailable>0 && done && !failures ? <span className="index-unavailable">{count(unavailable)} unavailable</span> : done && !failures ? <Check className="index-check" size={15} aria-label="Ready"/> : <span className={failures ? "index-failed" : ""}>{failures ? count(s.failed)+" failed" : percent ?? brief}</span>}
        </summary>
        <div className="index-expanded">
          <p>{descriptions[s.mode] ?? "Finds audio files in this library and tracks changes."}</p>
          {!s.mode && <small>Last library scan · {s.lastScan ? new Date(s.lastScan*1000).toLocaleString(undefined,{dateStyle:"medium",timeStyle:"short"}) : "Not recorded"}</small>}
          {!enable && (status!==brief || percent) && <small>{status}</small>}
          {progress && (!enable || s.ready>0) && <small title={progress}>{failures ? counts : progress}</small>}
          {(short || (canControl && s.mode!=="catalog")) && <small className="index-detail" title={details.join("\n")}>{short}</small>}

          {!s.mode && status==="Paused" && local.includes("catalog") && <Button size="xs" variant="outline" onClick={()=>control("catalog",true)}>Resume discovery and metadata</Button>}
          {canControl && <Button size="xs" variant="outline" aria-label={verb+" "+stageLabel+" · "+library} onClick={()=>control(s.mode,paused)}>{verb}</Button>}
          {enable && <Button size="xs" variant="outline" aria-label={"Enable "+s.name+" for this library"} onClick={()=>onEnable(enable)}>Enable for library</Button>}
          {retry && <>
            {done && paused && <Button size="xs" variant="outline" onClick={()=>control(s.mode,true)}>Resume</Button>}
            <Button size="xs" variant="outline" disabled={s.held || s.status==="Running"} onClick={()=>onRetry(({analysis:"audio",catalog:"metadata"})[s.mode]??s.mode)}>Retry {count(s.failed)} failed</Button>
          </>}
        </div>
      </details>
    </section>;
  })}</div>;
}
