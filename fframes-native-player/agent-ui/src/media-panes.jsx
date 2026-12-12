import { AutomationEditor } from "./automation-editor";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Search, AudioLines, Play, Square, X, SlidersHorizontal,
  ChevronLeft,
  ChevronDown,
  ChevronRight,
  Plus,
  Volume2,
  MoreHorizontal,
  LayoutGrid,
  List,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { NativeSelect, NativeSelectOptGroup, NativeSelectOption } from "@/components/ui/native-select";
import { InputGroup, InputGroupAddon, InputGroupInput } from "@/components/ui/input-group";
import { Input } from "@/components/ui/input";
const post = (op, data) =>
  window.ipc?.postMessage(JSON.stringify({ op, ...data }));
const project = (action, key = "", extra = {}) =>
  post("project", { action, key, ...extra });
function Cmd({ children, label, onClick, active, ...props }) {
  return (
    <Button
      size={label ? "icon-sm" : "xs"}
      variant={active ? "secondary" : "ghost"}
      aria-label={label}
      aria-pressed={active}
      onClick={onClick}
      {...props}
    >
      {children}
    </Button>
  );
}
export function ProjectPane({ s }) {
  const vp = useRef(null),
    cols = s.cols || 1,
    h = s.grid ? 80 : 44,
    detail = s.detail;
  const list = useVirtualizer({
    count: detail ? 0 : Math.ceil(s.total / cols),
    estimateSize: () => h,
    getScrollElement: () => vp.current,
    overscan: 7,
  });
  const rows = list.getVirtualItems();
  const scrollSeq = useRef(s.scrollAck ?? 0);
  const edit = useRef(s.ack ?? 0);
  const [query, setQuery] = useState(s.query ?? "");
  useLayoutEffect(() => {
    if ((s.ack ?? 0) >= edit.current) setQuery(s.query ?? "");
  }, [s.query, s.ack]);
  useLayoutEffect(() => list.measure(), [cols, h]);
  useLayoutEffect(() => {
    if (vp.current && (s.scrollAck ?? 0) >= scrollSeq.current &&
        Math.abs(vp.current.scrollTop - s.scroll) > 1)
      vp.current.scrollTop = s.scroll;
  }, [s.scroll, s.scrollAck, detail?.key, s.query, cols, h]);
  return (
    <>
      <header>
        {detail && (
          <Cmd label="Back to project media" onClick={() => project("back")}>
            <ChevronLeft />
          </Cmd>
        )}
        {detail ? <><strong>Used in</strong><i /></> : (
          <InputGroup className="media-search">
            <InputGroupInput
              autoCapitalize="none" autoCorrect="off" spellCheck={false} autoComplete="off"
              aria-label="Search project media"
              placeholder="Search…"
              value={query}
              onFocus={() => project("focus", "", { active: true })}
              onBlur={() => project("focus", "", { active: false })}
              onKeyDown={e => {
                if (e.key === "ArrowDown" && s.total) {
                  e.preventDefault();
                  vp.current.focus({ preventScroll: true });
                  project("browse", "", { next: true });
                }
              }}
              onChange={e => {
                setQuery(e.target.value);
                project("query", "", { q: e.target.value, seq: ++edit.current });
              }}
            />
            <InputGroupAddon><Search className="search-icon" /></InputGroupAddon>
          </InputGroup>
        )}
        {!detail && (
          <Cmd label="Import audio" onClick={() => project("import")}>
            <Plus />
          </Cmd>
        )}
        <Cmd
          label="Auto-preview"
          active={s.auto}
          onClick={() => project("auto")}
        >
          <Volume2 />
        </Cmd>
        {detail ? (
          <Cmd label="Sample actions" onClick={() => project("menu")}>
            <MoreHorizontal />
          </Cmd>
        ) : (
          <Cmd
            label={s.grid ? "List view" : "Grid view"}
            onClick={() => project("layout")}
          >
            {s.grid ? <List /> : <LayoutGrid />}
          </Cmd>
        )}
      </header>
      {detail ? (
        <>
          <div className="asset-name">{detail.key}</div>
          <div className="pane-tools">
            <Cmd
              disabled={detail.missing}
              onClick={() => project("play", detail.key)}
            >
              {s.playing === detail.key ? "Stop" : "Audition"}
            </Cmd>
            <Cmd onClick={() => project("editor")}>Sample Editor</Cmd>
            <Cmd onClick={() => project("harmony")}>Harmony</Cmd>
            {detail.missing && (
              <Cmd onClick={() => project("relink")}>Relink…</Cmd>
            )}
            <Cmd active={s.locate} onClick={() => project("locate")}>
              Locate playhead
            </Cmd>
          </div>
          <div
            className="scroll"
            tabIndex={0}
            onKeyDown={e => {
              if (e.key === "Escape") project("back");
              if (["ArrowUp", "ArrowDown"].includes(e.key)) {
                e.preventDefault();
                project("browse", "", { next: e.key === "ArrowDown" });
              }
            }}
          >
            {!s.groups?.length && <p>No placements in Arrange.</p>}
            {s.groups?.map(g => (
              <section key={g.id}>
                <Button
                  className="pane-action"
                  size="sm"
                  variant="ghost"
                  onClick={() => project("track", g.id)}
                >
                  {g.expanded ? <ChevronDown /> : <ChevronRight />}
                  {g.info.name} · {g.info.regions}
                </Button>
                {g.placements?.map(([id, label]) => (
                  <Button
                    key={id}
                    className="pane-action placement"
                    size="sm"
                    variant="ghost"
                    onClick={e =>
                      project("region", id, {
                        shift: e.shiftKey,
                        primary: e.ctrlKey || e.metaKey,
                      })
                    }
                  >
                    {label}
                  </Button>
                ))}
              </section>
            ))}
          </div>
        </>
      ) : (
        <>
          <div className="section">
            Audio files <span>{s.total}</span>
          </div>
          <div
            className="scroll"
            tabIndex={0}
            aria-label="Project audio files"
            ref={vp}
            onScroll={e =>
              project("scroll", "", { y: e.currentTarget.scrollTop, seq: ++scrollSeq.current })
            }
            onKeyDown={e => {
              if (["ArrowDown", "ArrowUp"].includes(e.key)) {
                e.preventDefault();
                vp.current.focus({ preventScroll: true });
                project("browse", "", { next: e.key === "ArrowDown" });
              }
              if (e.key === "Enter" && e.target === vp.current && s.highlight)
                project("inspect", s.highlight);
            }}
          >
            {!s.total && <p>{s.query?.trim() ? "No matches" : "Import audio to add the first sample."}</p>}
            <div style={{ height: list.getTotalSize(), position: "relative" }}>
              {rows.map(row => (
                <div
                  className="stripe"
                  key={row.index}
                  style={{
                    height: h,
                    transform: `translateY(${row.start}px)`,
                    gridTemplateColumns: `repeat(${cols},minmax(0,1fr))`,
                  }}
                >
                  {Array.from({ length: cols }, (_, j) => {
                    const f = s.rows[row.index * cols + j - s.first];
                    return (
                      f && (
                        <div
                          key={f.key}
                          className={
                            "project-file " +
                            (s.highlight === f.key ? "highlight" : "")
                          }
                        >
                          <Cmd
                            label={"Audition " + f.key}
                            disabled={f.missing}
                            onClick={() => project("play", f.key)}
                          >
                            <AudioLines />
                          </Cmd>
                          <button
                            className="file-info"
                            onClick={() => project("inspect", f.key)}
                          >
                            <span>{f.key}</span>
                            <small>
                              {f.missing
                                ? "Missing"
                                : `${f.duration_seconds?.toFixed(2)} s · ${f.sample_rate} Hz`}
                            </small>
                          </button>
                        </div>
                      )
                    );
                  })}
                </div>
              ))}
            </div>
          </div>
        </>
      )}
    </>
  );
}
function Field({ field }) {
  const [kind, id, start] = field;
  const ref = useRef(null);
  const name=({plugin_auto:"Automation points",plugin_automation:"Automation points",plugin_fx_auto:"Effect automation points",plugin_tail:"Release tail",plugin_tempo:"Processing tempo (BPM)",plugin_name:"Take name",plugin_search:"Find plug-ins",audio_job:"Processing request"})[kind] || (id && !/^[{[]/.test(id)?id:"Value");
  const Editor=/^\s*[\[{]/.test(start)? "textarea" : Input;
  return (
    <form
      onSubmit={e => {
        e.preventDefault();
        post("field", { kind, id, value: ref.current.value });
      }}
    >
      <label htmlFor="sample-editor-field" className="edit-field-label">{name}</label>
      <Editor id="sample-editor-field"
        autoFocus
        aria-label={name}
        defaultValue={start}
        ref={ref}
        onKeyDown={e => {
          if (e.key === "Escape") post("field", { kind, id });
        }}
      />
      <Cmd type="submit">Apply</Cmd>
      <Cmd type="button" onClick={() => post("field", { kind, id })}>
        Cancel
      </Cmd>
    </form>
  );
}
import {Slider} from "@base-ui/react/slider";
let parameterSeq=0;
function menuAnchor(event) {
  const rect = event.currentTarget.getBoundingClientRect();
  return {x: rect.left, y: rect.bottom};
}
const invoke = (c, data) => c && post("editor", {key:c.key, label:c.label, ...data});
const toolGroup=k=>["hpss","sines","transients","nmf"].includes(k)?"Separate a sound":["other","nmf_cross","audio_transport","nmf_filter","nmf_morph"].includes(k)?"Work with two sounds":"More tools";
const pluginName = id => id.split("/").pop().replace(/\.(vst3|component)$/i,"");
function Parameter({c,ack,input,onFocus,point,live}) {
  const {key,descriptor:d0}=c.param,raw=point?.value??c.param.raw, d=d0||{}, lo=d.min??0, hi=d.max??100;
  const name=d.name||key.replaceAll("_"," "), unit=d.min==null?"%":d.unit;
  const [local,set]=useState(null);
  const [pending,setPending]=useState(null);
  const confirmed=Number((lo+raw*(hi-lo)).toFixed(5));
  const shown=local??(pending&&pending.seq>(ack??0)?pending.value:confirmed);
  const lastSend=useRef(0);
  const commit=v=>{
    if(v!=="" && Number.isFinite(+v)){
      const value=Math.max(lo,Math.min(hi,+v)),seq=++parameterSeq;
      setPending({seq,value});
      invoke(c,{pointBeat:point?.beat,raw:(value-lo)/(hi-lo),param:key,plugin:c.param.plugin,stageId:c.param.stageId,input,seq});
    }
    set(null);
  };
  if(d.choices?.length){
    const cur=d.choices.reduce((a,b)=>Math.abs(a.raw-raw)<Math.abs(b.raw-raw)?a:b);
    return <label className="param-choice" onFocusCapture={onFocus} onPointerDownCapture={onFocus}>{name}{d.toggle && d.choices.length===2?
      <input type="checkbox" checked={cur===d.choices[1]} onChange={e=>commit(lo+(hi-lo)*d.choices[+e.target.checked].raw)}/>:
      <select aria-label={name} value={cur.raw} onChange={e=>commit(lo+(hi-lo)*+e.target.value)}>{d.choices.map(o=><option key={o.raw} value={o.raw}>{o.name}</option>)}</select>}</label>;
  }
  return <div className="plug-param" onFocusCapture={onFocus} onPointerDownCapture={onFocus}><div><span title={name}>{name}{point?` · beat ${Number(point.beat.toFixed(3))}`:""}</span><label><input aria-label={name+" value"} type="number" step="any" min={lo} max={hi} value={shown}
    onChange={e=>set(e.target.value)} onBlur={()=>local!==null&&commit(local)} onKeyDown={e=>{if(e.key==="Enter")e.currentTarget.blur()}}/>{unit}</label></div>
    <Slider.Root className="dial-slider" value={Number(shown)||0} min={lo} max={hi} step={(hi-lo)/1000}
      onValueChange={v=>{if(live&&performance.now()-lastSend.current>45){lastSend.current=performance.now();commit(v)}set(v)}} onValueCommitted={commit}>
      <Slider.Control className="dial-hit"><Slider.Track className="dial-track"><Slider.Indicator className="dial-fill"/></Slider.Track>
      <Slider.Thumb className="dial-thumb" getAriaLabel={()=>name}/></Slider.Control>
    </Slider.Root>
  </div>;
}
export function PluginChainPane({ s }) {
  const controls = s.controls || [];
  const selected = s.selectedFx == null ? 0 : s.selectedFx + 1;
  const pluginButton = (kind, label) => {
    const control = controls.find(item => item.kind === kind);
    if (!control) return null;
    const opensMenu = kind !== "plugin_revise";
    return (
      <button type="button" aria-haspopup={opensMenu ? "menu" : undefined}
        onClick={event => invoke(control, opensMenu ? menuAnchor(event) : undefined)}>
        {label}
      </button>
    );
  };
  const effects = controls.filter(item => item.kind === "plugin_fx_open");
  return (
    <section className="processing-dock plugin-chain-panel" aria-label="Plug-ins">
      <header><strong>Plug-ins</strong></header>
      <div className="dock-body rack-chain">
        {s.chain?.map((id, index) => (
          <div className="chain-slot" key={index + id}><button type="button" aria-pressed={selected === index}
            title={pluginName(id)} disabled={index > 0 && !effects[index - 1]}
            onClick={() => {
              if (selected === index) return;
              if (index === 0) post("select-primary-plugin", { input: s.input });
              else invoke(effects[index - 1]);
            }}>
            <i>{String(index + 1).padStart(2, "0")}</i>{pluginName(id)}
          </button>{controls.some(c=>c.kind==="plugin_remove"&&c.index===index)&&<button type="button" className="remove-slot" aria-label={"Remove "+pluginName(id)} title={"Remove "+pluginName(id)} onClick={()=>invoke(controls.find(c=>c.kind==="plugin_remove"&&c.index===index))}><X size={13}/></button>}</div>
        ))}
        {!s.topToolbar&&(s.bind
          ? <button type="button" aria-haspopup="menu"
              onClick={event => post("bind", { next: "plugins", ...menuAnchor(event) })}>
              Add plug-in…
            </button>
          : pluginButton("plugins", s.chain?.length ? "Change plug-in…" : "Add plug-in…"))}
        {!s.topToolbar&&pluginButton("plugin_add_effect", "Add effect…")}
        {!s.topToolbar&&!controls.some(item => item.kind === "plugin_render") && pluginButton("plugin_revise", "Edit take settings")}
      </div>
    </section>
  );
}

function TempoInput({tempo,commit,close}) {
  const ref=useRef(null);
  useLayoutEffect(()=>{ref.current?.focus();ref.current?.select()},[]);
  return <form className="tempo-entry" onSubmit={e=>{
    e.preventDefault();
    const n=ref.current.valueAsNumber;
    if(ref.current.reportValidity()&&Number.isFinite(n)){commit(n);close()}
  }}>
    <Input ref={ref} type="number" aria-label="Processing tempo in BPM" title="Processing tempo in BPM · Enter to save, Escape to cancel"
      required min={1} max={999} step="any" defaultValue={tempo} onBlur={close}
      onKeyDown={e=>{if(e.key==="Escape"){e.preventDefault();e.stopPropagation();close()}}}/>
    <span aria-hidden="true">BPM</span>
  </form>;
}

function SampleMenu({ label, groups }) {
  const available=groups.filter(g=>g.items.length);
  return <NativeSelect size="sm" aria-label={label} value="" disabled={!available.length} onChange={event=>{
    const [g,i]=event.target.value.split(":").map(Number);
    available[g]?.items[i]?.run(menuAnchor(event));
  }}>
    <NativeSelectOption value="" disabled>{label}</NativeSelectOption>
    {available.map((group,g)=><NativeSelectOptGroup key={group.label} label={group.label}>
      {group.items.map((item,i)=><NativeSelectOption key={i} value={g+":"+i}>{item.label}</NativeSelectOption>)}
    </NativeSelectOptGroup>)}
  </NativeSelect>;
}

// Measure the device rack itself: the chain and inspector can consume window width.
function ParameterPages({name,items,render,children}) {
  const box=useRef(null),[columns,setColumns]=useState(1),[anchor,setAnchor]=useState(0);
  useLayoutEffect(()=>{
    const measure=()=>setColumns(Math.max(1,Math.min(4,Math.floor((box.current.clientWidth+20)/260))));
    measure();
    const observer=new ResizeObserver(measure);observer.observe(box.current);
    return ()=>observer.disconnect();
  },[]);
  const pages=Math.ceil(items.length/columns),page=Math.min(Math.floor(anchor/columns),Math.max(0,pages-1));
  const start=page*columns;
  return <div ref={box} className="rack-device paged-device">
    <div className="rack-device-head"><strong title={name}>{name}</strong>{children}
      {pages>1&&<nav aria-label="Parameter pages" className="param-pages">
        <Button variant="ghost" size="icon-xs" aria-label="Previous parameters" disabled={!page} onClick={()=>setAnchor(start-columns)}><ChevronLeft/></Button>
        <span aria-live="polite">{start+1}–{Math.min(start+columns,items.length)} of {items.length}</span>
        <Button variant="ghost" size="icon-xs" aria-label="Next parameters" disabled={page+1>=pages} onClick={()=>setAnchor(start+columns)}><ChevronRight/></Button>
      </nav>}
    </div>
    <div className="rack-faders" style={{"--param-columns":columns}}>{render(items.slice(start,start+columns))}</div>
    {!items.length&&<small>No matching parameters</small>}
  </div>
}

export function EditorPane({s}){
  const toolbar=s.panel==="toolbar";
  const splitControls=s.panel==="controls";
  const topToolbar=splitControls&&s.topToolbar;
  const showDetails=!splitControls||s.showDetails!==false;
  const [wideViewport,setWide]=useState(()=>window.matchMedia("(min-width: 660px)").matches);
  useEffect(()=>{const mq=window.matchMedia("(min-width: 660px)");const update=()=>setWide(mq.matches);mq.addEventListener("change",update);return ()=>mq.removeEventListener("change",update)},[]);
  const wide=splitControls||wideViewport;
  const [chosenStage,setStage]=useState(0),[localExpanded,expand]=useState(false),[audition,setAudition]=useState("take"),[pluginQuery,setPluginQuery]=useState("");
  const [toolsSource,setToolsSource]=useState(null);
  const [localOut,setOut]=useState(0),[apply,setApply]=useState(false),[localSearch,setSearch]=useState("");
  const out=topToolbar||toolbar?(s.previewOutput??0):localOut;
  const expanded=topToolbar||toolbar?s.allParameters:localExpanded;
  const search=topToolbar||toolbar?(s.parameterFilter??""):localSearch;
  useEffect(()=>{setOut(0);setApply(false)},[s.job,s.source]);
  const cs=s.controls||[], all=k=>cs.filter(c=>c.kind===k), one=k=>all(k)[0], outputs=all("play"), idx=outputs[out]?.index??0;
  const btn=(c,name,cls)=>{
    if(!c)return null;
    const opensMenu=["plugins","plugin_add_effect"].includes(c.kind);
    return <button type="button" key={c.key} className={cls||"dock-row"}
      aria-haspopup={opensMenu?"menu":undefined}
      onClick={event=>invoke(c,opensMenu?menuAnchor(event):undefined)}>{name||c.label}</button>;
  };
  const params=cs.filter(c=>c.param), picker=one("plugin_close");
  const consumed=new Set(["plugin_remove","label","back","plugins","input","plugin_render","cancel","listen","stop","play","place","import","replace","groove","plugin_pick","plugin_close","plugin_search","plugin_add_effect","plugin_fx_open","plugin_param","plugin_fx_param","plugin_revise"]);
  const other=cs.filter(c=>!consumed.has(c.kind));
  const menu=(label,items)=>items.some(c=>!c.text)&&<label className="tool-picker"><select aria-label={label} value="" onChange={e=>invoke(items.find(c=>c.key===e.target.value))}>
    <option value="" disabled>{label}</option>{items.filter(c=>!c.text).map(c=><option key={c.key} value={c.key}>{c.label}</option>)}</select></label>;
  const automation=other.filter(c=>["lane","plugin_automation","plugin_fx_auto"].includes(c.kind));
  const setup=other.filter(c=>c.kind?.startsWith("plugin_")&&!automation.includes(c));
  const laneNames=new Set((s.lanes||[]).map(l=>(l.stage?"FX "+l.stage+" · ":"")+l.name+(l.mode==="mixed"?" · Mixed":"")));
  const options=new Map();
  const laneKey=(stage,name)=>JSON.stringify([stage,name]);
  const stageFor=c=>c.kind==="plugin_param"?0:(s.selectedFx??0)+1;
  for(const l of s.lanes||[])options.set(laneKey(l.stage,l.name),l);
  for(const c of params){const stage=stageFor(c),name=c.param.key,k=laneKey(stage,name);
    options.set(k,{...options.get(k),stage,name,display:c.param.descriptor?.name});}
  const [focus,setFocus]=useState(null);
  const sourceId=JSON.stringify([s.input,s.chain]);
  const selectedKey=(focus?.source===sourceId&&options.has(focus.key)?focus.key:options.keys().next().value)??"";
  const selected=options.get(selectedKey);
  const choose=k=>{const l=options.get(k);if(!l)return;
    setFocus({source:sourceId,key:k});if(s.focus?.[0]!==l.stage||s.focus?.[1]!==l.name)post("focus-param",{input:s.input,stage:l.stage,param:l.name});};
  const remote=JSON.stringify(s.focus??null);
  useEffect(()=>{const f=JSON.parse(remote);if(f)setFocus({source:sourceId,key:laneKey(...f)})},[sourceId,remote]);
  const firstStage=selected?.stage,firstName=selected?.name;
  useEffect(()=>{if(!toolbar&&firstName&&!s.focus&&focus?.source!==sourceId)post("focus-param",{input:JSON.parse(sourceId)[0],stage:firstStage,param:firstName})},[sourceId,firstStage,firstName]);
  const laneIndex=(s.lanes||[]).findIndex(l=>l.stage===selected?.stage&&l.name===selected?.name);
  const fields=items=>items.filter(c=>(c.param.descriptor?.name||c.param.key).toLowerCase().includes(search.toLowerCase())).map(c=><Parameter key={JSON.stringify([c.param.plugin,c.param.stageId,c.param.key,s.input])} c={c} ack={s.ack} input={s.input} live={Boolean(s.sampleAutomation?.live)} point={s.focus?.[0]===stageFor(c)&&s.focus?.[1]===c.param.key?s.point:null} onFocus={()=>choose(laneKey(stageFor(c),c.param.key))}/>);
  const destinations=cs.filter(c=>["import","replace","place","groove"].includes(c.kind)&&c.index===idx);
  const stage=Math.min(splitControls?(s.selectedFx==null?0:s.selectedFx+1):chosenStage,Math.max(0,(s.chain?.length||1)-1));
  const stageParams=params.filter(c=>stageFor(c)===stage);
  const rank=c=>({delay_time_ms:0,feedback:1,wet_dry_mix:2,wet_mix:2,cutoff:0,resonance:1,mix:2}[c.param.key]??(c.param.descriptor?.choices?.length?20:10));
  const quick=[...stageParams].sort((a,b)=>rank(a)-rank(b)).slice(0,3);
  useEffect(()=>{setStage(0);expand(false);setSearch("");setPluginQuery("")},[sourceId]);
  useEffect(()=>{expand(false);setSearch("")},[stage]);
  const pickStage=i=>{setStage(i);expand(false);setSearch("");if(i>0)invoke(all("plugin_fx_open")[i-1])};
  const sourceAvailable=Boolean(one("listen")||s.bind);
  const takeSelected=Boolean(outputs[out]&&(audition==="take"||!sourceAvailable));
  const audTarget=audition==="take"&&outputs[out]?outputs[out]:one("listen")||outputs[out];
  const applyButton=useRef(null),choices=useRef(null);
  useEffect(()=>{if(!apply)return;
    choices.current?.querySelector("button")?.focus();
    const dismiss=e=>{if(e.type==="keydown"){if(e.key!=="Escape")return;e.preventDefault();applyButton.current?.focus();}
      else if(choices.current?.contains(e.target)||applyButton.current?.contains(e.target))return;
      setApply(false)};
    document.addEventListener("pointerdown",dismiss);document.addEventListener("keydown",dismiss);
    return ()=>{document.removeEventListener("pointerdown",dismiss);document.removeEventListener("keydown",dismiss)};
  },[apply]);
  const auto=(action,value)=>post("sample-automation",{input:s.input,action,value:value==null?undefined:String(value)});
  const state=s.sampleAutomation||{};
  const [tempoEdit,setTempoEdit]=useState(null);
  if (toolbar) {
    const display = options => post("sample-display-options", { input: s.input, ...options });
    const commands = items => items.filter(item => item && !item.text)
      .map(item => ({label:item.label, run:()=>invoke(item)}));
    const editPoints = selected?.stage ? one("plugin_fx_auto") : one("plugin_automation");
    const bindAction=(next,label)=>({label,run:anchor=>post("bind",{next,...anchor})});
    const named=(kind,label)=>one(kind)?[{label,run:anchor=>invoke(one(kind),anchor)}]:[];
    const actions=(pairs)=>pairs.flatMap(([kind,label])=>s.bind?[bindAction(kind,label)]:named(kind,label));
    const separate=actions([["hpss","Separate harmonic and percussive sounds"],["sines","Separate tones and residual"],["transients","Separate attack and body"],["nmf","Find recurring components"]]);
    const combine=actions([["other","Choose second file from project or library…"],["nmf_cross","Rebuild rhythm"],["audio_transport","Morph sounds"],["nmf_filter","Filter with second sound"],["nmf_morph","Morph spectral templates"]]);
    const menus=[
      {label:"Samples",groups:[{label:"Open a sample",items:[
          {label:"Open from Project Media…",run:anchor=>post("open-project-sample",anchor)},
          {label:"Open registered library file…",run:()=>post("open-library-sample")},
          {label:"Import audio file…",run:()=>post("import-project-sample")}]},
        {label:"Inspect library sample",items:commands([one("analyze"),one("matches")])},
        {label:"Separate this sample",items:separate},
        {label:"Work with a second sound",items:combine},
        {label:"Advanced",items:actions([["custom","Custom processing request…"]])}]},
      {label:"Plug-ins",groups:[
        {label:"Effect chain",items:[...(s.bind?[bindAction("plugins","Add plug-in…")]:named("plugins",s.chain?.length?"Change plug-in…":"Add plug-in…")),
          ...named("plugin_add_effect","Add effect…"),...commands(all("plugin_fx_up")),
          ...all("plugin_remove").map(c=>({label:"Remove "+pluginName(s.chain[c.index]),run:()=>invoke(c)}))]},
        {label:"Settings",items:commands([one("plugin_saved"),...(!one("plugin_render")?[one("plugin_revise")]:[])])},
        {label:"Parameter controls",items:s.showDetails!==false&&stageParams.length>3?[{label:expanded?"Show quick controls":"Show all parameters",run:()=>display({allParameters:!expanded})}]:[]},
        {label:"Instrument notes",items:commands([...all("plugin_note"),one("plugin_add")])}]},
      {label:"Grid",groups:[
        {label:"Processing tempo",items:one("plugin_tempo")?[{label:`Edit tempo · ${s.tempo} BPM…`,run:()=>setTempoEdit(sourceId)},...(s.songTempo!=null?[{label:`Use song tempo · ${s.songTempo} BPM`,run:()=>auto("song-tempo")}]:[])]:[]},
        {label:"Ruler",items:["seconds","beats"].map(u=>({label:(state.grid===u?"✓ ":"")+(u==="beats"?"Beats · "+(s.tempo||120)+" BPM":"Seconds"),run:()=>auto("grid",u)}))},
        {label:"Snap to grid",items:(state.grid==="beats"?[[0,"Off"],[1,"Quarter note"],[.5,"Eighth note"],[.25,"Sixteenth note"]]:[[0,"Off"],[.01,"10 ms"],[.1,"100 ms"],[.5,"500 ms"],[1,"1 second"]]).map(([n,label])=>({label:(n===state.snap?"✓ ":"")+label,run:()=>auto("snap",n)}))},
        ]},
      {label:"Automation",groups:[
        ...(s.point?[{label:"From selected point to next",items:["step","linear","smooth"].map(m=>({label:(m===(s.point.interpolation||"step")?"✓ ":"")+m[0].toUpperCase()+m.slice(1),run:()=>auto("segment",m)}))}]:[]),
        {label:"Edit curve",items:[...(editPoints?[{label:"Edit exact point values…",run:()=>invoke(editPoints)}]:one("plugin_revise")?[{label:"Enable plug-in controls",run:()=>invoke(one("plugin_revise"))}]:[]),...(!s.point?commands(all("lane").filter(c=>c.index===laneIndex)).map(c=>({...c,label:"Whole lane · "+c.label})):[])]},
        {label:"Show parameter lane",items:[...options].map(([key,lane])=>({label:(key===selectedKey?"✓ ":"")+(s.chain?.length>1?`${lane.stage+1} · `:"")+(lane.display||lane.name),run:()=>choose(key)}))}]},
      {label:"Shapes",groups:[
        ...(selected&&one("plugin_render")?[{label:state.shape_range?"Fill selected time range":s.point?"Fill to next point":"Fill sample",items:[["sine","Sine"],["triangle","Triangle"],["square","Square"],["saw","Saw up ↗"],["saw-down","Saw down ↘"],["pulse","Short pulse · 25%"],["staircase","Staircase · 4 steps"],["pump","Sidechain pump"],["envelope","Attack–release envelope"]].map(([k,label])=>({label,run:()=>auto("shape",k)}))}]:[]),
        ...(selected&&one("plugin_render")?[{label:"Shape repetitions",items:[1,2,4,8].map(n=>({label:((state.shape_cycles||1)===n?"✓ ":"")+n+(n===1?" cycle":" cycles"),run:()=>auto("cycles",n)}))},{label:"Shape depth",items:[.25,.5,1].map(n=>({label:((state.shape_depth??1)===n?"✓ ":"")+n*100+"%",run:()=>auto("depth",n)}))}]:[]),
      ]},
      {label:"Takes",groups:[
        {label:"Render settings",items:commands([one("plugin_name"),one("plugin_tail")])},
        {label:"Audition",items:commands([one("previous")])},
        {label:"Preview output",items:outputs.length>1?outputs.map((item,index)=>({label:(index===out?"✓ ":"")+item.label.replace(/^Listen · /,""),run:()=>display({output:index})})):[]}]}
    ];
    return <div className="sample-menu-bar" aria-label="Sample Editor menus">
      {wideViewport?menus.filter(m=>m.groups.some(g=>g.items.length)).map(m=>m.label==="Grid"&&one("plugin_tempo")?
        <div className="tempo-grid" key="Grid">{tempoEdit===sourceId?<TempoInput tempo={s.tempo} commit={n=>auto("tempo",n)} close={()=>setTempoEdit(null)}/>:<SampleMenu {...m} label={`Grid · ${s.tempo} BPM`}/>}</div>:
        <SampleMenu key={m.label} {...m}/>):tempoEdit===sourceId&&one("plugin_tempo")?<TempoInput tempo={s.tempo} commit={n=>auto("tempo",n)} close={()=>setTempoEdit(null)}/>:<SampleMenu label="Editor menu" groups={menus.flatMap(m=>m.groups)}/>}
      {wideViewport&&expanded&&stageParams.length>3&&<Input type="search" aria-label="Find parameter" placeholder="Find parameter…" value={search} onChange={event=>display({parameterFilter:event.target.value})}/>}
      <Button size="sm" variant="secondary" onClick={()=>post("editor-window",{action:"expand"})}>{s.expandedView?"Split view":"Expand"}</Button>
      <Button size="icon-sm" variant="ghost" aria-label="Close Sample Editor" onClick={()=>post("editor-window",{action:"close"})}><X/></Button>
    </div>;
  }
  if(["plugin_automation","plugin_fx_auto"].includes(s.field?.[0]))return <AutomationEditor key={JSON.stringify([s.input,s.field,s.chain])} controls={cs} focus={s.focus} beats={s.durationBeats} field={s.field} onSubmit={value=>post("field",{kind:s.field[0],id:s.field[1],value})} nativeError={s.error}/>;
  if(s.field&&s.field[0]!=="plugin_search")return <section className="processing-dock"><header><strong>Sample settings</strong></header><div className="dock-body">
    <Field key={JSON.stringify(s.field.slice(0,2))} field={s.field}/>{s.error&&<p role="alert">{s.error}</p>}</div></section>;
  if(s.bind&&!topToolbar)return <section className="processing-dock processing-start" aria-label="Sample processing">
    <header><strong>Sample processing</strong></header>
    <div className="start-body"><div className="start-source"><AudioLines size={17} aria-hidden="true"/><strong>{s.source}</strong></div>
    <p>Preview an effect or isolate part of this sound. Your source stays unchanged.</p>
    <div className="start-actions">{!splitControls&&<button className="start-effect" aria-haspopup="menu" onClick={event=>post("bind",{next:"plugins",...menuAnchor(event)})}><Plus size={15}/> Add plug-in</button>}
    <button className="start-tools" onClick={()=>{setToolsSource(s.source);post("bind",{next:"tools"})}}><SlidersHorizontal size={14}/> Sample tools</button></div></div></section>;
  if(toolsSource && toolsSource===s.source && !s.field){
    const tools=other.filter(c=>!c.text&&!setup.includes(c)&&!automation.includes(c)&&c.kind!=="previous");
    return <section className="processing-dock"><header><strong>Sample tools</strong><button className="dock-link" onClick={()=>setToolsSource(null)}>Back</button></header>
      <div className="dock-body tool-list">{["Separate a sound","Work with two sounds","More tools"].map(group=>tools.some(c=>toolGroup(c.kind)===group)&&<section key={group}><small>{group}</small>{tools.filter(c=>toolGroup(c.kind)===group).map(c=><button className="dock-row" key={c.key} onClick={()=>{setToolsSource(null);invoke(c)}}>{c.label}</button>)}</section>)}</div></section>;
  }
  const pluginResults=picker?all("plugin_pick").filter(c=>
    c.label.toLowerCase().includes(pluginQuery.trim().toLowerCase())):[];
  const dismissSearch=()=>{
    setPluginQuery("");
    post("dismiss-plugin-search");
  };
  return <section className={splitControls?`processing-dock rack-wide split-plugin-controls${!showDetails&&!picker?" waveform-footer-only":""}`:wide?"processing-dock rack-wide":"processing-dock"} aria-label="Sample processing">{(!topToolbar||picker)&&<header><strong>{picker?"Search plug-ins":wide?"Effects":"Sample processing"}</strong>{wide&&!picker&&<div className="rack-menus">{menu("Render settings",setup)}{menu("Sample tools",other.filter(c=>!setup.includes(c)&&!automation.includes(c)&&c.kind!=="notice"))}</div>}{picker?<button className="dock-link" onClick={dismissSearch}>Done</button>:btn(one("back"),"Back","dock-link")}</header>}
    {((showDetails&&!s.bind)||picker)&&<div className="dock-body">{!topToolbar&&<button className="source-context dock-source" disabled={!one("input")&&!s.bind} onClick={()=>s.bind?post("bind"):invoke(one("input"))}><AudioLines size={15}/><b>{s.source||"Choose source…"}</b>{one("input")&&<ChevronDown size={13}/>}</button>}


    {s.error&&<p role="alert">{s.error}</p>}
    {picker?<div onKeyDown={event=>{
      if(event.key==="Escape"){event.preventDefault();dismissSearch();}
    }}>
      <input autoFocus className="rack-search" aria-label="Search installed plug-ins"
        placeholder="Search installed plug-ins…" value={pluginQuery}
        onChange={event=>setPluginQuery(event.target.value)}
        onKeyDown={event=>{
          if(event.key==="Enter"&&pluginResults.length===1){event.preventDefault();invoke(pluginResults[0]);}
        }}/>
      <div className="plugin-results" aria-label="Matching plug-ins">
        {pluginResults.map(c=><button type="button" key={c.key} onClick={()=>invoke(c)}>
          <span>{pluginName(c.label)}</span><small>{/\.vst3$/i.test(c.label)?"VST3":/\.component$/i.test(c.label)?"AU":"Built-in"}</small>
        </button>)}
        {!pluginResults.length&&<p>No matching plug-ins</p>}
      </div>
    </div>:

    <>{wide?<div className="rack-work">
    {!splitControls&&<div className="rack-chain">{s.chain?.map((id,i)=><button key={i+id} aria-pressed={stage===i} onClick={()=>pickStage(i)}><i>{String(i+1).padStart(2,"0")}</i>{pluginName(id)}</button>)}{btn(one("plugins"),s.chain?.length?"Change plug-in…":"＋ Choose plug-in")}{btn(one("plugin_add_effect"),"＋ Add effect")}{!one("plugin_render")&&btn(one("plugin_revise"),"Edit take settings")}</div>}
    {stageParams.length>0&&<ParameterPages key={JSON.stringify([sourceId,stage,expanded,search])} name={pluginName(s.chain?.[stage]||"Parameters")} items={(expanded?stageParams:splitControls?[...quick,...stageParams.filter(c=>!quick.includes(c))]:quick).filter(c=>(c.param.descriptor?.name||c.param.key).toLowerCase().includes(search.toLowerCase()))} render={fields}>{!topToolbar&&stageParams.length>3&&<button aria-expanded={expanded} onClick={()=>{expand(!expanded);setSearch("")}}>{expanded?"Quick controls":"All parameters ("+stageParams.length+")"}</button>}{!topToolbar&&expanded&&<input aria-label="Find parameter" placeholder="Find parameter…" value={search} onChange={e=>setSearch(e.target.value)}/>}</ParameterPages>}</div>:<><small>Plug-in chain</small>{!s.chain?.length?btn(one("plugins"),"＋ Choose plug-in","dock-source"):s.chain.map((id,i)=><div className="stage-block" key={i+id}>
    {btn(i===0?one("plugins"):all("plugin_fx_open")[i-1],<><i>{String(i+1).padStart(2,"0")}</i><b>{pluginName(id)}</b><ChevronDown size={13}/></>,"dock-source")||<strong>{pluginName(id)}</strong>}
    {i===0&&params.length>12&&<input aria-label="Find parameter" placeholder="Find parameter…" value={search} onChange={e=>setSearch(e.target.value)}/>}
    {fields(params.filter(c=>i===0?c.kind==="plugin_param":c.kind==="plugin_fx_param"&&i===s.selectedFx+1))}
    </div>)}{!one("plugin_render")&&btn(one("plugin_revise"),"Edit take settings")}{btn(one("plugin_add_effect"),"＋ Add effect")}</>}
    {other.filter(c=>c.kind==="notice"&&!laneNames.has(c.label)).map((c,i)=><p key={i}>{c.label}</p>)}
    {!topToolbar&&(selected||automation.length>0)&&<section className="dock-automation"><strong>Automation lane</strong>
    {selected&&<div className="lane-pickers"><select aria-label="Displayed parameter" value={selectedKey} onChange={e=>choose(e.target.value)}>
      {[...options].map(([k,l])=><option key={k} value={k}>{s.chain?.length>1?(l.stage+1)+" · ":""}{l.display||l.name.replaceAll("_"," ")}{l.mode?" •":""}</option>)}</select>
      {laneIndex>=0&&all("lane").some(c=>c.index===laneIndex)&&menu("Curve · "+selected.mode,all("lane").filter(c=>c.index===laneIndex))}</div>}
    <small>{laneIndex>=0?"Showing the curve for this parameter":"No points for this parameter"}</small>
    {btn(selected?.stage?one("plugin_fx_auto"):one("plugin_automation"),laneIndex>=0?"Edit automation points…":"Add automation points…")}</section>}
    {!topToolbar&&<div className="lane-pickers dock-tools">{menu("Render settings",setup)}{menu("Sample tools",other.filter(c=>!setup.includes(c)&&!automation.includes(c)&&c.kind!=="notice"))}</div>}</>}
    </div>}{(!picker&&(topToolbar||outputs.length>0||s.jobError||["running","failed","cancelling"].includes(s.status)||one("plugin_render")||one("listen")||one("stop")))&&<footer><div role="status" className={"take-state "+(s.status==="failed"?"failed":s.status==="running"||s.dirty?"pending":outputs.length?"ready":"")}>{outputs.length?(s.dirty?"Preview out of date":"Preview ready"):s.status==="running"?`Rendering · ${s.progress??0}%`:s.status==="failed"?"Render failed":"No rendered take"}</div>
    {s.status==="running"&&<progress aria-label="Rendering preview" max={100} value={s.progress??0}/>}
    {s.error&&!s.field&&<p role="alert">{s.error}</p>}{s.jobError&&<p role="alert">{s.jobError}</p>}{!topToolbar&&outputs.length>1&&<select aria-label="Preview output" value={out} onChange={e=>setOut(+e.target.value)}>{outputs.map((c,i)=><option value={i} key={c.key}>{c.label.replace(/^Listen · /,"")}</option>)}</select>}
    <div className="audition-strip" role="group" aria-label="Audition">
      <ToggleGroup size="sm" spacing={0} variant="outline" aria-label="Audition source"
        value={[state.live?"live":audition==="region"&&state.region_id?"region":audition==="live"&&s.canLive?"live":takeSelected?"take":"source"]} onValueChange={items=>{if(items.length){if(state.live||s.auditionActive)auto("stop");setAudition(items[0])}}}>
        <ToggleGroupItem value="source" disabled={!sourceAvailable}>Source</ToggleGroupItem>
        {state.region_id&&<ToggleGroupItem value="region" title="Hear this placement with its Arrange edits, in isolation">Arrange region</ToggleGroupItem>}
        {s.canLive&&<ToggleGroupItem value="live" title="Loop the sample through the current effects">Live</ToggleGroupItem>}
        <ToggleGroupItem value="take" disabled={!outputs[out]} title={s.dirty?"Last rendered take":"Rendered take"}>Take</ToggleGroupItem>
      </ToggleGroup>
      <Button size="icon-sm" variant="outline" aria-label={state.live||s.auditionActive?"Stop audition":"Play audition"}
        disabled={!state.live&&!s.auditionActive&&!(audition==="region"&&state.region_id)&&!(audition==="live"&&s.canLive)&&!sourceAvailable&&!outputs[out]}
        onClick={()=>state.live||s.auditionActive?auto("stop"):audition==="region"&&state.region_id?auto("arrange-region"):audition==="live"&&s.canLive?auto("live"):s.bind?post("bind",{next:"listen"}):invoke(audTarget)}>
        {state.live||s.auditionActive?<Square/>:<Play/>}
      </Button>
    </div>
    <div className="render-actions">
      {one("cancel")&&<Button size="sm" variant="outline" onClick={()=>invoke(one("cancel"))}>{one("cancel").label}</Button>}
      {!s.chain?.length&&!one("plugin_render")&&!outputs.length&&(s.bind||one("plugins"))&&<Button size="sm" aria-haspopup="menu" onClick={event=>s.bind?post("bind",{next:"plugins",...menuAnchor(event)}):invoke(one("plugins"),menuAnchor(event))}>Add plug-in…</Button>}
      {(one("plugin_render")||!outputs.length)&&<Button size="sm" variant={outputs.length&&!s.dirty||!one("plugin_render")?"outline":"default"} disabled={!one("plugin_render")} onClick={()=>invoke(one("plugin_render"))}>Render preview</Button>}
      {destinations.length>0&&<Button ref={applyButton} size="sm" disabled={s.dirty} aria-expanded={apply} onClick={()=>setApply(!apply)}>Apply take…</Button>}</div>
    {apply&&!s.dirty&&destinations.length>0&&<div ref={choices} className="take-menu" role="group" aria-label="Apply take"><small>Apply take</small>{destinations.map(c=><button key={c.key} onClick={()=>{setApply(false);invoke(c)}}>{c.label.split(" · ")[0]}</button>)}</div>}</footer>}</section>
}
