import React, { useState, useEffect, useRef, useLayoutEffect } from "react";
import {ActivityPage} from "./activity";
import {copyChatText} from "./clipboard";
import {CitationContext, CitationText, plainCitationText} from "./media-citation";
import { createRoot } from "react-dom/client";
import { Streamdown, defaultComponents } from "streamdown";
import {
  Plus,
  Lightbulb,
  ArrowUp,
  Square,
  Route,
  ListTodo,
  Activity,
  Crosshair,
  GlobeIcon,
  ArrowUpRightIcon,
  Copy,
  Check,
} from "lucide-react";
import {
  CodeBlock,
  CodeBlockHeader,
  CodeBlockTitle,
  CodeBlockActions,
  CodeBlockCopyButton,
  CodeBlockContent,
} from "@/components/ui/code-block";
import {
  Message,
  MessageContent,
  MessageFooter,
} from "@/components/ui/message";
import { Bubble, BubbleContent } from "@/components/ui/bubble";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
  InputGroupTextarea,
} from "@/components/ui/input-group";
import { ModelSelector } from "./model-selector";
import {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
} from "@/components/ui/dropdown-menu";
import {
  Trace,
  TraceLine,
  TraceIcon,
  TraceTitle,
  TraceCollapsible,
  TraceCollapsibleTrigger,
  TraceCollapsibleContent,
} from "@/components/ui/trace";
import { Marker, MarkerContent } from "@/components/ui/marker";
import { Item } from "@/components/ui/item";
import { Button } from "@/components/ui/button";
const send = (command, args = {}) =>
  window.ipc.postMessage(JSON.stringify({ command, ...args }));
function durationLabel(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60;
  return h ? `${h}h ${m}m ${s % 60}s` : m ? `${m}m ${s % 60}s` : `${s}s`;
}
function WorkingTime({start}) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (start == null) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [start]);
  return start == null ? "Working…" : "Working for " + durationLabel(now - start);
}
function TraceSection({ title, children, defaultOpen, status, action, icon: Icon = Activity }) {
  const trigger = (
    <TraceCollapsibleTrigger>
      <TraceLine status={status}>
        <TraceIcon><Icon /></TraceIcon>
        <TraceTitle>{title}</TraceTitle>
      </TraceLine>
    </TraceCollapsibleTrigger>
  );
  return (
    <Trace>
      <TraceCollapsible defaultOpen={defaultOpen}>
        {action ? <div className="flex items-center justify-between gap-2">{trigger}{action}</div> : trigger}
        <TraceCollapsibleContent>{children}</TraceCollapsibleContent>
      </TraceCollapsible>
    </Trace>
  );
}
function TurnTargets({refs}) {
  const count=refs?.selected?.length ?? 0;
  const tracks=Object.entries(refs?.tracks ?? {});
  const libraries=Object.keys(refs?.libraries ?? {});
  const cycle=refs?.cycle;
  if (!count && !tracks.length && !libraries.length && !cycle) return null;
  return <TraceSection title="Targets" icon={Crosshair}>
    {count>0 && <div>{count} selected {count===1?"region":"regions"}</div>}
    {tracks.map(([alias,id])=><div key={alias}>{alias} · {id}</div>)}
    {libraries.map(label=><div key={label}>Library · {label}</div>)}
    {cycle && <div>Cycle · {cycle.start_seconds}–{cycle.end_seconds} s</div>}
  </TraceSection>;
}
function regionTime(seconds) {
  const ms=Math.round(seconds*1000);
  return Math.floor(ms/60000)+":"+String(Math.floor(ms/1000)%60).padStart(2,"0")+"."+String(ms%1000).padStart(3,"0");
}
function RegionSearch({query}) {
  const [asset,setAsset]=useState(null), [offset,setOffset]=useState(0), [result,setResult]=useState(null);
  useEffect(()=>{
    const receive=({detail:[[q,id,page],data]})=>{if(q===query && id===asset && page===offset)setResult(data)};
    window.addEventListener("region-search",receive);
    send("search_regions_by_sample_name",{query,asset_id:asset,offset});
    return ()=>window.removeEventListener("region-search",receive);
  },[query,asset,offset]);
  if(!result)return <small>Finding matching regions…</small>;
  if(result.error)return <small role="alert">{result.error}</small>;
  return <TraceSection defaultOpen title={result.total+" matching regions · "+result.unmuted+" unmuted · "+result.muted+" muted"} icon={GlobeIcon}>
    <Trace>{result.groups.map(g=><TraceCollapsible key={g.asset_id} open={asset===g.asset_id} onOpenChange={open=>{setAsset(open?g.asset_id:null);setOffset(0)}}>
      <TraceCollapsibleTrigger><TraceLine><TraceTitle>{g.name} · {g.count}</TraceTitle></TraceLine></TraceCollapsibleTrigger>
      <TraceCollapsibleContent><Trace>{asset===g.asset_id && result.rows.filter(r=>r.asset_id===asset).map(r=><a key={r.id} href={"#region-"+encodeURIComponent(r.id)} onClick={e=>{e.preventDefault();send("reveal_region",{id:r.id,locate:true})}}>
        <TraceLine><TraceTitle><span className="tabular-nums">{regionTime(r.start_seconds)}</span>{" · "+r.track+(r.muted?" · Muted":"")}</TraceTitle><TraceIcon><ArrowUpRightIcon/></TraceIcon></TraceLine>
      </a>)}{g.count>10 && <div><Button variant="ghost" size="xs" disabled={!offset} onClick={()=>setOffset(n=>n-10)}>Previous 10</Button><Button variant="ghost" size="xs" disabled={offset+10>=g.count} onClick={()=>setOffset(n=>n+10)}>Next 10</Button></div>}</Trace></TraceCollapsibleContent>
    </TraceCollapsible>)}</Trace>
  </TraceSection>;
}
function ReferencedRegions({source,undo}) {
  return source ? <ChangedRegions turn={source} undo={undo} defaultOpen/> : <small>Original edit unavailable.</small>;
}
function ChangedRegions({turn, undo, defaultOpen=false}) {
  const [open,setOpen]=useState(defaultOpen), [limit,setLimit]=useState(10), [result,setResult]=useState(null);
  useEffect(()=>{
    if (!open) return;
    const receive=({detail:[id,data]})=>{if(id===turn.id)setResult(data)};
    window.addEventListener("turn-regions",receive);
    send("list_agent_turn_regions",{turn:turn.id});
    return ()=>window.removeEventListener("turn-regions",receive);
  },[open,turn.id,undo]);
  const rows=result?.rows||[];
  const groups=new Map();
  for(const row of rows) {
    if(!groups.has(row.group)) groups.set(row.group,[]);
    groups.get(row.group).push(row);
  }
  let remaining=limit;
  return <Trace><TraceCollapsible open={open} onOpenChange={next=>{setOpen(next);setLimit(10);setResult(null)}}>
    <TraceCollapsibleTrigger><TraceLine><TraceIcon><GlobeIcon/></TraceIcon><TraceTitle>Changed {turn.affected.length} {turn.affected.length===1?"region":"regions"}</TraceTitle></TraceLine></TraceCollapsibleTrigger>
    <TraceCollapsibleContent><Trace>
      {!result && <span>Loading regions…</span>}
      {result?.error && <span role="alert">{result.error}</span>}
      {[...groups].sort(([a],[b])=>a.localeCompare(b)).map(([group,items])=>{
        const visible=items.sort((a,b)=>(a.start_seconds??Infinity)-(b.start_seconds??Infinity)).slice(0,remaining);
        remaining-=visible.length;
        return visible.length>0 && <React.Fragment key={group}>
          {(groups.size>1 || group!=="Changed") && <TraceLine><TraceTitle>{group} · {items.length}</TraceTitle></TraceLine>}
          {visible.map(r=>{
            const time=regionTime(r.start_seconds||0);
            if (!r.available) return <TraceLine key={r.id}><TraceTitle>Region unavailable</TraceTitle></TraceLine>;
            const title=time+" · "+r.track+" · "+r.sample;
            return <a key={r.id} href={"#region-"+encodeURIComponent(r.id)} title={title}
              onClick={e=>{e.preventDefault();send("reveal_region",{id:r.id,locate:true})}}>
              <TraceLine><TraceTitle><span className="tabular-nums">{time}</span>{" · "+r.track+" · "+r.sample}<span className="sr-only"> (go to region)</span></TraceTitle>
                <TraceIcon><ArrowUpRightIcon/></TraceIcon></TraceLine>
            </a>
          })}
        </React.Fragment>
      })}
      {limit<rows.length && <Button size="xs" variant="ghost" className="self-start" onClick={()=>setLimit(n=>n+10)}>Show {Math.min(10,rows.length-limit)} more</Button>}
    </Trace></TraceCollapsibleContent>
  </TraceCollapsible></Trace>;
}
const replyElements = [
  "p",
  "em",
  "strong",
  "del",
  "code",
  "pre",
  "ul",
  "ol",
  "li",
  "blockquote",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "br",
  "hr",
  "table",
  "thead",
  "tr",
  "th",
  "td",
  "tbody",
];
// Link explicit bar and clock positions in prose. Markdown code stays literal.
const positionPattern = /\bbars?\s+([1-9]\d*)(?:\s*[-–—]\s*[1-9]\d*)?\b(?!\.\d)|(?<![\w:])(?:(\d+):)?(\d+):([0-5]\d)(\.\d+)?(?![\w:])/gi;
function findPositions(text) {
  const parts = [];
  let end = 0;
  // A continuation must immediately follow a bar and a list separator.
  const nextBar = /(\s*,\s*(?:(?:and|or)\s+)?|\s+(?:and|or)\s+)([1-9]\d*)\b(?![.:]\d|\s*(?:%|dB\b|BPM\b|Hz\b|seconds?\b|beats?\b|tracks?\b|regions?\b))/iy;
  function add(start,label,dest,title,ariaLabel) {
    parts.push({start, end:start+label.length, dest, title, ariaLabel});
    end = start + label.length;
  }
  for (const m of text.matchAll(positionPattern)) {
    if (m.index < end) continue;
    if (!m[1]) {
      add(m.index,m[0],{seconds:Number(m[2] || 0)*3600 + Number(m[3])*60 + Number(m[4]) + Number(m[5] || 0)},"Go to " + m[0]);
      continue;
    }
    const bar=Number(m[1]);
    if (!Number.isSafeInteger(bar)) continue;
    add(m.index,m[0],{bar,beat:1},"Go to bar " + bar);
    if (!/^bars\b/i.test(m[0])) continue;
    while (true) {
      nextBar.lastIndex=end;
      const next=nextBar.exec(text);
      if (!next || !Number.isSafeInteger(Number(next[2]))) break;
      add(end+next[1].length,next[2],{bar:Number(next[2]),beat:1},"Go to bar " + next[2],"Bar " + next[2]);
    }
  }
  return parts;
}
// Markdown emphasis can split a single bar phrase into several text nodes.
// Read across emphasis, then place each control around its number in the original formatting.
function positionChildren(children) {
  let text="";
  const emphasis = child => ["strong","em","del"].includes(child?.props?.node?.tagName ?? child?.type);
  function collect(child) {
    if(typeof child==="string") text+=child;
    else if(emphasis(child)) React.Children.forEach(child.props.children,collect);
    else text+="\0"; // Never read across inline code, links or block boundaries.
  }
  React.Children.forEach(children,collect);
  const positions=findPositions(text);
  let offset=0;
  const plain=value=>value.includes("{{ref:")?<CitationText text={value} fallback={v=>v}/>:value;
  function render(child) {
    if(emphasis(child)) {
      const Tag=child.props.node?.tagName ?? child.type;
      return <Tag>{React.Children.map(child.props.children,render)}</Tag>;
    }
    if(typeof child!=="string"){offset++;return child;}
    const start=offset;offset+=child.length;
    let last=0;const out=[];
    for(const pos of positions) {
      if(pos.end<=start || pos.end>offset) continue;
      const from=Math.max(0,pos.start-start), to=pos.end-start;
      out.push(plain(child.slice(last,from)),<button key={pos.end} type="button"
        className="cursor-pointer underline decoration-muted-foreground/60 decoration-dotted underline-offset-4 hover:decoration-solid focus-visible:outline-ring"
        aria-label={pos.ariaLabel ?? (pos.start<start ? pos.title : undefined)} title={pos.title}
        onClick={()=>send("seek",pos.dest)}>{child.slice(from,to)}</button>);
      last=to;
    }
    return out.length?[...out,plain(child.slice(last))]:plain(child);
  }
  return React.Children.map(children,render);
}
const positionComponents = Object.fromEntries(["p","li","td","th","h1","h2","h3","h4","h5","h6"].map(tag => {
  const Component = defaultComponents[tag] || tag;
  return [tag, ({node, children, ...props}) => <Component {...(defaultComponents[tag] ? {node} : {})} {...props}>
    {positionChildren(children)}
  </Component>];
}));
const replyComponents = {
  ...positionComponents,
  code({node,children,...props}) {
    const Code=defaultComponents.code;
    if(typeof children==="string" && /^\{\{ref:[A-Za-z0-9_-]+\}\}$/.test(children)) return <CitationText text={children} fallback={v=>v}/>;
    return <Code node={node} {...props}>{children}</Code>;
  },
  pre({ node }) {
    const code = node.children.find(child => child.tagName === "code");
    const value = (code?.children || [])
      .map(child => child.value || "")
      .join("")
      .replace(/\n$/, "");
    const language = code?.properties?.className
      ?.find(name => name.startsWith("language-"))
      ?.slice(9);
    return (
      <CodeBlock size="sm">
        <CodeBlockHeader>
          <CodeBlockTitle>{language || "Code"}</CodeBlockTitle>
          <CodeBlockActions>
            <CodeBlockCopyButton value={value} copyText={copyChatText} />
          </CodeBlockActions>
        </CodeBlockHeader>
        <CodeBlockContent lineNumbers>{value}</CodeBlockContent>
      </CodeBlock>
    );
  },
};
function CopyReply({ text }) {
  const [copied, setCopied] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <>
    <Button
      variant="ghost"
      size="icon-sm"
      aria-label={copied ? "Copied reply" : "Copy reply"}
      title={copied ? "Copied" : "Copy reply"}
      onClick={async () => {
        try {
          setFailed(false);
          await copyChatText(text);
          setCopied(true);
        } catch {
          setFailed(true);
          setCopied(false);
        }
      }}
    >
      {copied ? <Check /> : <Copy />}
    </Button>
    {failed && <small role="alert">Couldn’t copy reply.</small>}
    </>
  );
}
function Reply({ text, running, turn }) {
  return (
    <CitationContext.Provider value={turn}><Streamdown
      mode={running ? "streaming" : "static"}
      components={replyComponents}
      controls={false}
      allowedElements={replyElements}
      unwrapDisallowed
      skipHtml
    >
      {text}
    </Streamdown></CitationContext.Provider>
  );
}
// Keep the tested prompts as editable user text, independent of Agent settings.
const newSongPrompt =
  "Make me a 6 minute moody house song with 48 tracks. Develop one cohesive musical idea throughout the song. Establish a recognizable groove and musical identity, then evolve it through variation, layering, subtraction, tension and release. Maintain musical continuity between sections, with elements that carry through transitions and ideas that return in developed forms.";
const promptSuggestions = [
  { label: "Write a song", text: newSongPrompt },
  {
    label: "Develop a groove",
    text: newSongPrompt +
      " Treat the supplied 16-bar groove as the central idea of the song. Start with an intro that hints at the groove, then build toward the full groove so its arrival feels earned. Develop it through a breakdown, a build, a varied return and an outro. Let phrases lead into the next section and resolve across transitions. Feel free to rearrange the supplied regions and bring in additional sounds from the library wherever they strengthen the song.",
  },
];

function App() {
  const [s, state] = useState({}),
    [text, write] = useState(""),
    [edit, setEdit] = useState(null),
    [plan, setPlan] = useState(false),
    [selection, setSelection] = useState({ provider: "codex", model: "", effort: null, speed: null }),
    [hint, setHint] = useState(false),
    [folderResults, setFolders] = useState({query:null,rows:[]}),
    [choice, choose] = useState(0);
  const ta = useRef(),
    sc = useRef(),
    atEnd = useRef(true),
    pending = useRef(null);
  useEffect(() => {
    window.agentFolders = (query,rows) => setFolders({query,rows});
    window.agentSubmitted = ok => {
      if (ok) {
        write("");
        setEdit(null);
      }
      pending.current = null;
    };
    window.agentState = v => {
      state(v);
      const c = v.history?.composer;
      if (c) {
        setSelection({ provider: c.provider, model: c.model, effort: c.effort ?? null, speed: c.speed ?? null });
        setPlan(c.plan);
      }
    };
    send("get_agent_chat");
    return () => {
      delete window.agentFolders;
      delete window.agentState;
      delete window.agentSubmitted;
    };
  }, []);
  const turns = s.history?.turns || [],
    queue = turns.filter(t => t.status === "queued"),
    active = turns.find(t => t.status === "running"),
    busy = Boolean(active);
  useLayoutEffect(() => {
    if (atEnd.current && sc.current)
      sc.current.scrollTop = sc.current.scrollHeight;
  }, [s]);
  const entries = ["@selected","@cycle","@library:",...(s.tracks || []).map(t=>"@"+t)];
  const before=text.slice(0,ta.current?.selectionStart ?? text.length);
  const word=before.match(/(?:^|\s)(@library:"[^"]*|@library:[^@\n"]*|@[\w./-]*)$/i)?.[1];
  const lib=word?.toLowerCase().startsWith("@library:");
  const query=lib ? word.slice(9).replace(/^"/,"") : word?.slice(1);
  useEffect(()=>{
    if(!hint || query===undefined || (!lib && query==="")) return;
    const timer=setTimeout(()=>send("search_agent_library_folders",{query}),75);
    return ()=>clearTimeout(timer);
  },[hint,query,lib]);
  const options=hint && word ? [
    ...(!lib ? entries.filter(v=>v.toLowerCase().startsWith(word.toLowerCase())).map(v=>({v})):[]),
    ...(query===folderResults.query ? folderResults.rows.map(row=>({v:row.label,row})):[])
  ]:[];
  const matches=options.slice(0,40);
  useLayoutEffect(() => {
    if (matches.length)
      document
        .getElementById(`mention-option-${choice % matches.length}`)
        ?.scrollIntoView({ block: "nearest" });
  }, [choice, matches.length]);
  function insert(option, browse=false) {
    const {v,row}=typeof option==="string"?{v:option}:option;
    let end = ta.current?.selectionStart ?? text.length;
    let from = word ? end - word.length : end;
    let a = text.slice(0, from);
    if (a && !/\s$/.test(a)) a += " ";
    const drill=browse || v==="@library:";
    const token=row ? (browse ? '@library:"'+row.label+'/' : "@library:"+JSON.stringify(row.label)) : v.split(" ")[0];
    const pre=a+token+(drill?"":" ");
    write(pre + text.slice(end));
    setHint(drill);choose(0);
    requestAnimationFrame(() => {
      if (!ta.current || ta.current.value !== pre + text.slice(end)) return;
      ta.current.focus();
      ta.current.setSelectionRange(pre.length, pre.length);
    });
  }
  function submit() {
    if (!text.trim() || pending.current) return;
    pending.current = true;
    setHint(false);
    send(
      edit ? "edit_queued_agent_message" : "send_agent_message",
      edit ? { id: edit, text } : { text, ...selection, plan }
    );
  }
  return (
    <main>
      <header>Agent</header>
      <section
        ref={sc}
        className="min-h-0 flex-1 overflow-auto px-4 py-6 text-sm"
        role="log"
        onScroll={() => {
          const n = sc.current;
          atEnd.current = n.scrollHeight - n.clientHeight - n.scrollTop < 32;
        }}
      >
        {!turns.length && (
          <div className="empty">
            <b>Work on this song</b>
            <p>
              Ask about the arrangement, or select regions and describe an edit.
            </p>
          </div>
        )}
        {turns
          .filter(t => t.status !== "queued")
          .map(t => (
            <article
              className="mx-auto mb-8 flex w-full max-w-md flex-col gap-4 last:mb-0"
              key={t.id}
            >
              <Message align="end">
                <MessageContent>
                  <Bubble variant="muted" align="end">
                    <BubbleContent className="whitespace-pre-wrap">
                      {plainCitationText(t.text,t.citations)}
                    </BubbleContent>
                  </Bubble>
                </MessageContent>
              </Message>
              <Message>
                <MessageContent className="gap-3">
                  <TurnTargets refs={t.refs}/>
                  {!t.region_list_from && <small className="text-xs text-muted-foreground">
                    {t.provider === "codex" ? "Codex" : "Claude"}
                    {t.plan && !t.region_list_from ? " · Plan" : ""}{t.status !== "complete" && t.status !== "running" ? " · " + t.status : ""}
                  </small>}
                  {t.status === "failed" && (
                    <div role="alert">Turn failed. {t.activity.at(-1)}</div>
                  )}
                  {(t.activity.length > 0 || t.status === "running" || t.elapsed_ms != null) && (
                    <TraceSection
                      defaultOpen={false}
                      status={t.status === "running" ? "running" : undefined}
                      title={t.status === "running" ? <WorkingTime start={t.started_at_ms} />
                        : t.status === "complete" && t.elapsed_ms != null ? "Worked for " + durationLabel(t.elapsed_ms)
                        : `Activity · ${t.activity.length}`}
                    >
                      {!t.activity.length && <div>No tool calls yet.</div>}
                      {t.recorded && t.status!=="running" && t.activity.length>0 ? <ActivityPage turn={t}/> : t.activity.map((v, i) => (
                        <div key={i}>{v}</div>
                      ))}
                    </TraceSection>
                  )}
                  {(t.status === "complete" || (t.plan && t.status === "running")) && !t.region_list_from && t.answer &&
                    (t.plan ? (
                      <TraceSection title="Plan" icon={Route} defaultOpen>
                        <Reply turn={t}
                          running={t.status === "running"}
                          text={t.answer}
                        />
                      </TraceSection>
                    ) : (
                      <Reply turn={t} running={t.status === "running"} text={t.answer} />
                    ))}

                  {t.audio_previews?.map((id,i)=>s.audio_previews?.[id] && <div key={id} className="flex items-center gap-2 text-sm">
                    <span className="text-muted-foreground">{s.audio_previews[id]}{t.audio_previews.length>1 && ` · Take ${i+1}`}</span>
                    <Button variant="outline" size="xs" onClick={()=>send("show_audio_processing_result",{id})}>Show in Sample Editor</Button>
                  </div>)}
                  {t.region_search && t.status==="complete" && <RegionSearch query={t.region_search}/>}
                  {t.region_list_from && <ReferencedRegions source={turns.find(v=>v.id===t.region_list_from)} undo={s.undo}/>}
                  {t.affected.length > 0 && <ChangedRegions turn={t} undo={s.undo}/>}
                  <MessageFooter className="gap-2 px-0">
                    {t.plan && !t.region_list_from && t.status === "complete" && (
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={() =>
                          send("implement_agent_plan", { id: t.id })
                        }
                      >
                        Implement
                      </Button>
                    )}
                    {s.undo === t.id && (
                      <Marker>
                        <MarkerContent>
                          <Button
                            variant="outline"
                            size="sm"
                            onClick={() =>
                              send("undo_agent_turn", { id: t.id })
                            }
                          >
                            Undo
                          </Button>
                        </MarkerContent>
                      </Marker>
                    )}
                    {t.status === "complete" && t.answer && (
                      <CopyReply text={plainCitationText(t.answer,t.citations)} />
                    )}
                  </MessageFooter>
                </MessageContent>
              </Message>
            </article>
          ))}
      </section>
      {s.error && <aside role="alert">{s.error}</aside>}
      {queue.length > 0 && (
        <Trace className="queue">
          <TraceSection title={queue.length + " queued"} icon={ListTodo} defaultOpen
            action={s.history.paused && <Button variant="outline" size="xs" aria-label="Resume queue" onClick={() => send("resume_agent_queue")}>Resume</Button>}>
          <ul>
            {queue.map(t => (
              <li key={t.id}>
                <TraceLine className="w-full">
                  <TraceTitle className="flex-1 whitespace-pre-wrap wrap-anywhere">{t.text}</TraceTitle>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      setEdit(t.id);
                      write(t.text);
                      ta.current.focus();
                    }}
                  >
                    Edit
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Remove queued message"
                    title="Remove queued message"
                    onClick={() =>
                      send("remove_queued_agent_message", { id: t.id })
                    }
                  >
                    ×
                  </Button>
                </TraceLine>
              </li>
            ))}
          </ul>
          </TraceSection>
        </Trace>
      )}
      <div className="mx-auto w-full max-w-lg px-3 pb-3 pt-1">
        {!text && !edit && (
          <div
            role="group"
            aria-label="Prompt suggestions"
            className="mb-1 flex scroll-fade-x gap-2 overflow-x-auto overscroll-x-contain py-1 scrollbar-none"
          >
            {promptSuggestions.map(suggestion => (
              <Button
                key={suggestion.label}
                type="button"
                variant="outline"
                size="sm"
                className="shrink-0"
                title={suggestion.text}
                onClick={() => {
                  setHint(false);
                  write(suggestion.text);
                  ta.current.focus();
                }}
              >
                {suggestion.label}
              </Button>
            ))}
          </div>
        )}
        <InputGroup className="has-disabled:opacity-100 has-disabled:bg-background dark:has-disabled:bg-input/30">
          {edit && (
            <small className="text-xs text-muted-foreground">
              Editing queued message{" "}
              <Button
                onClick={() => {
                  setEdit(null);
                  write("");
                }}
              >
                Cancel
              </Button>
            </small>
          )}
          {matches.length > 0 && (
            <div
              id="mention-options"
              role="listbox"
              aria-label="References"
              className="absolute bottom-full left-0 z-10 mb-1 grid max-h-[min(18rem,45vh)] w-56 max-w-full overflow-y-auto rounded-xl bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/10"
            >
              {matches.map((option, i) => (
                <Item
                  key={option.row ? option.row.library+"/"+option.row.path : option.v}
                  size="xs"
                  role="option"
                  id={`mention-option-${i}`}
                  aria-selected={i === choice % matches.length}
                  className="cursor-pointer flex-nowrap gap-2 rounded-lg px-2 py-1 text-left aria-selected:bg-accent aria-selected:text-accent-foreground"
                  onPointerMove={() => choose(i)}
                  onMouseDown={e => e.preventDefault()}
                  onClick={() => insert(option)}
                >
                  <span className="min-w-0 flex-1 truncate" title={option.v}>{option.row ? option.v.split("/").at(-1) : option.v.split(" ")[0]}</span>
                  <span className="truncate text-muted-foreground" title={option.v}>{option.row ? (option.row.path ? option.v.slice(0,option.v.lastIndexOf("/")) : "Pack") : option.v.split(" ").slice(1).join(" ")}</span>
                  {option.row && <button type="button" aria-label={"Browse "+option.v} onClick={e=>{e.stopPropagation();insert(option,true)}} className="px-1">›</button>}
                </Item>
              ))}
            </div>
          )}
          <InputGroupTextarea
            className="min-h-14 max-h-32 p-3 text-sm"
            ref={ta}
            aria-label="Message"
            aria-autocomplete="list"
            aria-controls={matches.length ? "mention-options" : undefined}
            aria-activedescendant={
              matches.length
                ? `mention-option-${choice % matches.length}`
                : undefined
            }
            onBlur={() => setHint(false)}
            placeholder={busy ? "Queue a message…" : "Ask about your song…"}
            value={text}
            onChange={e => {
              write(e.target.value);
              setHint(true);
              choose(0);
            }}
            onKeyDown={e => {
              if (e.nativeEvent.isComposing) return;
              if (matches.length) {
                if (e.key === "ArrowRight" && matches[choice % matches.length].row) {
                  e.preventDefault(); insert(matches[choice % matches.length], true); return;
                }
                if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                  e.preventDefault();
                  choose(
                    (choice +
                      (e.key === "ArrowDown" ? 1 : -1) +
                      matches.length) %
                      matches.length
                  );
                  return;
                }
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
                  e.preventDefault();
                  insert(matches[choice % matches.length]);
                  return;
                }
              }
              if (e.key === "Escape") setHint(false);
              if (
                e.key === "Enter" &&
                !e.shiftKey &&
                !e.nativeEvent.isComposing
              ) {
                e.preventDefault();
                submit();
              }
            }}
          />
          <InputGroupAddon align="block-end" className="agent-toolbar gap-1">
            <div className="flex min-w-0 items-center gap-1">
              <DropdownMenu>
                <DropdownMenuTrigger
                  aria-label="Insert reference"
                  title="Insert reference"
                  render={
                    <InputGroupButton
                      className="rounded-full"
                      variant="outline"
                      size="icon-sm"
                    />
                  }
                >
                  <Plus />
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start" className="popup">
                  {entries.map(v => (
                    <DropdownMenuItem key={v} onClick={() => insert(v)}>
                      {v}
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
              <InputGroupButton
                size="sm"
                variant={plan ? "secondary" : "ghost"}
                aria-label="Plan"
                title="Plan"
                aria-pressed={plan}
                onClick={() => {
                  setPlan(!plan);
                  send("set_agent_composer", {
                    provider: null,
                    model: null,
                    plan: !plan,
                  });
                }}
              >
                <Lightbulb /><span className="plan-label">Plan</span>
              </InputGroupButton>
            </div>
            <div className="ml-auto flex min-w-0 items-center gap-1">
              {/* Reserve Stop's space so starting a turn doesn't shift the model picker. */}
              <Button
                className={busy ? undefined : "invisible"}
                disabled={!busy}
                variant="ghost"
                size="icon-sm"
                aria-label="Stop"
                onClick={() => send("stop_agent_turn")}
              >
                <Square size={14} />
              </Button>
              <ModelSelector models={s.models ?? []} selection={selection}
                onChange={next => {
                  setSelection(next);
                  send("set_agent_composer", {
                    ...next, effort: next.effort || "default", speed: next.speed || "standard", plan: null,
                  });
                }}
              />
              <InputGroupButton
                className="rounded-full"
                size="icon-sm"
                variant="default"
                aria-label={busy ? "Queue message" : "Send"}
                disabled={!text.trim()}
                onClick={submit}
              >
                <ArrowUp />
              </InputGroupButton>
            </div>
          </InputGroupAddon>
        </InputGroup>
      </div>
    </main>
  );
}
createRoot(document.getElementById("root")).render(<App />);
