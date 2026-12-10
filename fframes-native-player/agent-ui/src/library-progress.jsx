const count = n => n.toLocaleString();
export function folderStages(row, view) {
  const p = row.folder_progress ?? {}, id = row.source.library;
  const make = (name, mode, data, enabled, error) => {
    const total = data?.total, ready = data?.ready ?? 0, failed = data?.failed ?? 0;
    const waiting = Math.max(0, (total ?? 0) - ready - failed);
    const status = row.library_offline ? "Offline" : (mode==="semantic" && view.clapInstalled===false || mode==="harmonic" && view.harmonyInstalled===false) ? "Model unavailable" : enabled === false ? "Off for library"
      : view.indexing?.[mode] === "stopped" ? "Stopped"
      : view.indexing?.[mode] === "paused" || data?.paused ? "Paused"
      : data?.active_source ? "Running" : error && !failed ? "Worker error"
      : total == null ? "No report yet" : !total ? "No eligible files"
      : waiting && mode==="tags" && view.tagStatus==="idle" ? "Idle" : waiting ? "Pending" : failed ? "Finished with errors" : "Ready";
    return {name, status, total, ready, failed, waiting, data, error};
  };
  const base = (key, ready) => p.total == null || row.library_offline ? null : ({
    total:p.total,ready,failed:p[key+"_failed"],active_source:p[key+"_active"] || null
  });
  const clap = view.clapLibraries?.[id], harmony = view.harmonyLibraries?.[id], tags = view.tagLibraries?.[id];
  const scan = view.scans?.[id];
  return [
    {name:"File discovery",status:row.library_offline ? "Offline" : scan?.state==="scanning" ? (view.indexing?.catalog==="paused" ? "Paused" : "Running") : scan?.state==="failed" ? "Failed" : "Catalog available",
      error:scan?.error, note:scan?.state==="scanning" ? "Scanning the library. The file count is not known yet." : undefined},
    make("Metadata","catalog",base("metadata",p.metadata),true,p.metadata_error),
    make("Audio analysis","analysis",base("analysis",p.analyzed),true,p.analysis_error),
    make("CLAP embeddings","semantic",p.semantic,view.clapLibraries ? !!(clap?.files || clap?.hits) : undefined),
    make("Harmony","harmonic",p.harmonic,view.harmonyLibraries ? !!harmony?.enabled : undefined),
    make("Derived tags","tags",p.derived,view.tagLibraries ? !!(tags?.acoustic || tags?.experimental || tags?.models?.length) : undefined)
  ];
}
export function folderLabel(stages) {
  const stage = stages.find(s=>s.status==="Running") ?? stages.find(s=>s.failed || s.error)
    ?? stages.find(s=>["Pending","Paused","Stopped","Offline"].includes(s.status));
  if (!stage) return stages.some(s=>s.status==="Ready") ? "Index details" : "Index status";
  if (stage.status==="Offline") return "Offline";
  return stage.name+" · "+(stage.status==="Running" && stage.total ? Math.floor(100*stage.ready/stage.total)+"%" :
    stage.failed ? count(stage.failed)+" failed" : stage.status.toLowerCase());
}
export function FolderDetails({stages}) {
  return <div className="index-card">
      {stages.map(s=><section key={s.name}><div><b>{s.name}</b><span>{s.status}</span></div>
        {s.total!=null && <small>{count(s.ready)} / {count(s.total)} ready{s.waiting>0 && " · "+count(s.waiting)+(s.status==="Idle" ? " without tag evidence" : " pending")}{s.failed>0 && " · "+count(s.failed)+" failed"}</small>}
        {typeof s.data?.active_source==="string" && <small>{s.data.active_source}</small>}
        {s.data?.hits_total>0 && <small>{count(s.data.hits_done)} / {count(s.data.hits_total)} hits in current file</small>}
        {s.data?.awaiting_hits>0 && <small>{count(s.data.awaiting_hits)} awaiting hit detection</small>}
        {s.note && <small>{s.note}</small>}{s.error && <small>{s.error}</small>}
      </section>)}
    </div>;
}
