import { FolderDetails, folderStages, folderLabel, scanComplete } from "./library-progress";
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Tabs, TabsList, TabsTrigger, TabsContent } from "@/components/ui/tabs";
import { ProjectPane, EditorPane, PluginChainPane } from "./media-panes";
import { createRoot } from "react-dom/client";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Folder,
  AudioLines,
  Volume2,
  List,
  Grid2x2,
  Settings2,
  Search, ChevronDown, ListFilter,
  Plus,
  MoreHorizontal, Pause, Play, RefreshCw, CircleAlert, Check, LoaderCircle, Clock3,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  NativeSelect,
  NativeSelectOption,
} from "@/components/ui/native-select";
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from "@/components/ui/input-group";
import { Spinner } from "@/components/ui/spinner";
import {
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemMedia,
  ItemTitle,
} from "@/components/ui/item";
import {
  Breadcrumb,
  BreadcrumbList,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbPage,
  BreadcrumbSeparator,
  BreadcrumbEllipsis,
} from "@/components/ui/breadcrumb";
import {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem, DropdownMenuRadioGroup, DropdownMenuRadioItem,
} from "@/components/ui/dropdown-menu";
const send = (op, data = {}) =>
  window.ipc?.postMessage(JSON.stringify({ op, ...data }));
function Path({ parts }) {
  const end = parts.length - 1,
    collapsed = parts.length > 3;
  return (
    <Breadcrumb aria-label="Library path">
      <BreadcrumbList className="library-path">
        {parts.map((name, i) => {
          if (collapsed && i > 1 && i < end) return null;
          return (
            <Fragment key={i}>
              {i > 0 && <BreadcrumbSeparator />}
              <BreadcrumbItem className="min-w-0 max-w-full">
                {i === end ? (
                  <BreadcrumbPage title={name} className="truncate">{name}</BreadcrumbPage>
                ) : collapsed && i === 1 ? (
                  <DropdownMenu>
                    <DropdownMenuTrigger aria-label="Parent folders">
                      <BreadcrumbEllipsis />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent>
                      {parts.slice(1, end).map((p, n) => (
                        <DropdownMenuItem
                          key={n}
                          onClick={() => send("crumb", { i: n + 1 })}
                        >
                          {p}
                        </DropdownMenuItem>
                      ))}
                    </DropdownMenuContent>
                  </DropdownMenu>
                ) : (
                  <BreadcrumbLink
                    title={name}
                    className="truncate"
                    render={<button type="button" />}
                    onClick={() => send("crumb", { i })}
                  >
                    {name}
                  </BreadcrumbLink>
                )}
              </BreadcrumbItem>
            </Fragment>
          );
        })}
      </BreadcrumbList>
    </Breadcrumb>
  );
}
function FooterDivider() {
  const drag = useRef(null);
  function resize(el, height) {
    const footer = el.parentElement;
    const max = Math.max(60, footer.parentElement.clientHeight * .72);
    footer.style.flexBasis = Math.min(max, Math.max(60, height))+"px";
  }
  return <div className="index-divider" role="separator" tabIndex={0} aria-label="Resize indexing details"
    onPointerDown={e=>{
      if (e.button!==0) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      drag.current = e.clientY + e.currentTarget.parentElement.offsetHeight;
    }}
    onPointerMove={e=>{
      if (drag.current!==null) resize(e.currentTarget,drag.current-e.clientY);
    }}
    onLostPointerCapture={()=>{drag.current=null}}
    onDoubleClick={e=>e.currentTarget.parentElement.style.removeProperty("flex-basis")}
    onKeyDown={e=>{
      if (!["ArrowUp","ArrowDown"].includes(e.key)) return;
      e.preventDefault();
      resize(e.currentTarget,e.currentTarget.parentElement.offsetHeight+(e.key==="ArrowUp"?24:-24));
    }}/>;
}

function FolderStatus({stages,name,tab,inspected,onClick}) {
  const running = stages.find(stage=>stage.status==="Running");
  const checking = stages.some(stage=>stage.status==="Checking saved results");
  const issue = stages.find(stage=>stage.failed || stage.error || stage.unavailable || stage.data?.without_evidence ||
    ["Failed","Offline","Worker error","Model unavailable","Incomplete"].includes(stage.status));
  const paused = stages.some(stage=>["Paused","Pausing","Library paused","Waiting for global resume","Stopped"].includes(stage.status));
  const complete = scanComplete(stages);
  const moving = running || checking;
  const Icon = moving ? LoaderCircle : issue ? CircleAlert : complete ? Check : paused ? Pause : Clock3;
  const percent = running?.total ? Math.floor(100*(running.ready+(running.failed??0))/running.total) : null;
  const label = moving ? folderLabel(stages) : issue ? issue.name+" · "+(issue.failed ? issue.failed+" failed" : issue.status) : folderLabel(stages);
  return <button className="index-status" title={label+" · Show details"} tabIndex={tab}
    aria-label={"Index details for "+name} aria-description={label} aria-pressed={inspected}
    aria-controls="library-index-footer" onClick={onClick}>
    {percent!=null && <span>{percent}%</span>}
    <Icon size={14} className={moving ? "index-spinner" : issue ? "index-warning" : complete ? "index-check" : ""}/>
  </button>;
}

const kinds = { any: "Any Type", folders: "Folders", files: "Files" };
function Libraries({ s }) {
  const [kind, setKind] = useState(s.kind || "any");
  const [query, setQuery] = useState(s.query || ""),
    scroller = useRef(null),
    scrollSeq = useRef(0),
    drag = useRef(null),
    search = useRef(null),
    edit = useRef(s.ack ?? 0);
  useEffect(() => {
    if ((s.ack ?? 0) >= edit.current) {
      setQuery(s.query || "");
      setKind(s.kind || "any");
    }
  }, [s.query, s.ack, s.kind]);
  function updateSearch(q, type) {
    setQuery(q);
    setKind(type);
    send("query", { q, kind: type, seq: ++edit.current });
  }
  const cols = s?.cols || 1,
    h = s?.grid ? 94 : 42;
  const virtual = useVirtualizer({
    count: Math.ceil((s?.total || 0) / cols),
    getScrollElement: () => scroller.current,
    estimateSize: () => h,
    overscan: 4,
  });
  const items = virtual.getVirtualItems(),
    first = (items[0]?.index || 0) * cols,
    last = ((items.at(-1)?.index ?? 0) + 1) * cols;
  useLayoutEffect(() => {
    // Keep a full viewport requested while the search worker has no rows.
    if (s) send("range", items.length ? { first, last } : { first: 0, last: 32 });
  }, [first, last, s?.total, cols]);
  const scope = JSON.stringify([s?.location,s?.query,s?.kind]);
  const [pinned, pin] = useState(null);
  const showDetails = (r, i) => {
    pin({row:r, scope});
    send("index-detail", {i, source:r.source});
  };
  const same = (a,b) => a?.library === b?.library && a?.path === b?.path;
  // Discovery runs before the catalog can publish a browsable folder.
  const registering = Object.entries(s.scans ?? {}).filter(([id, scan]) =>
    !Object.hasOwn(s.libraryNames ?? {}, id) && ["scanning", "queued", "paused", "failed"].includes(scan.state)
  );
  const entryCount = s.total + (!s.location && !s.query ? registering.length : 0);
  const visibleFolders = s.rows.filter(r => r.membership != null);
  const current = !s.query && s.location && same(s.location,s.currentFolder?.source) ? s.currentFolder : null;
  const initialFolder = current ?? visibleFolders.find(r => same(r.source,s.selected)) ?? visibleFolders[0];
  const pinnedRow = pinned?.scope === scope
    ? (current && same(current.source,pinned.row.source) ? current : null) ?? s.rows.find(r=>same(r.source,pinned.row.source))
      ?? (same(s.indexDetail?.source,pinned.row.source) ? s.indexDetail : pinned.row)
    : initialFolder;
  useEffect(() => {
    if (pinned?.scope === scope) return;
    if (current) { pin({row:current,scope}); send("index-detail",{}); }
    else if (initialFolder) showDetails(initialFolder, s.first + s.rows.indexOf(initialFolder));
    else send("index-detail",{});
  }, [scope, pinned?.scope, initialFolder?.source.library, initialFolder?.source.path]);
  useLayoutEffect(() => {
    if (
      s && (s.scrollAck == null || s.scrollAck >= scrollSeq.current) &&
      scroller.current &&
      Math.abs(scroller.current.scrollTop - s.scroll) > 1
    )
      scroller.current.scrollTop = s.scroll;
  }, [s?.scroll, scope, s?.scrollAck]);
  useEffect(() => {
    virtual.measure();
  }, [cols, h]);
  useEffect(() => {
    if (s?.focus) search.current?.focus();
    else if (document.activeElement === search.current) search.current?.blur();
  }, [s?.focus]);
  const [active, setActive] = useState(0);
  const pendingFocus = useRef(null);
  function go(index) {
    if (!s?.total) return;
    const n = Math.max(0, Math.min(index, s.total - 1));
    setActive(n);
    pendingFocus.current = n;
    virtual.scrollToIndex(Math.floor(n / cols), { align: "auto" });
    focusPending();
  }
  function focusPending() {
    if (pendingFocus.current == null) return;
    const el = scroller.current?.querySelector(
      '[data-index="' + pendingFocus.current + '"]'
    );
    if (el) {
      pendingFocus.current = null;
      el.focus({ preventScroll: true });
    }
  }
  useLayoutEffect(() => {
    const had =
      scroller.current?.contains(document.activeElement) ||
      pendingFocus.current != null;
    pendingFocus.current = had ? 0 : null;
    setActive(0);
  }, [scope]);
  useLayoutEffect(focusPending);
  function keys(e, i, folder, d) {
    if (e.altKey || e.metaKey || e.ctrlKey) return;
    const page =
      Math.max(1, Math.floor(scroller.current.clientHeight / h)) * cols;
    const to = {
      ArrowDown: i + cols,
      ArrowUp: i - cols,
      Home: 0,
      End: s.total - 1,
      PageDown: i + page,
      PageUp: i - page,
    };
    if (cols > 1) {
      to.ArrowLeft = i - 1;
      to.ArrowRight = i + 1;
    }
    if (e.key in to) {
      e.preventDefault();
      go(to[e.key]);
      return;
    }
    if (e.key === "ArrowLeft" && s.crumbs.length > 1) {
      e.preventDefault();
      pendingFocus.current = 0;
      send("back");
    }
    if (e.key === "ArrowRight" && folder) {
      e.preventDefault();
      pendingFocus.current = 0;
      send("folder", d);
    }
  }
  if (!s) return null;
  function button(op, label, icon) {
    const chosen = {
      grid: s.grid,
      list: !s.grid,
      song: !s.targetTrack,
      track: s.targetTrack,
    }[op];
    return (
      <Button
        size={typeof icon === "string" ? "xs" : "icon-xs"}
        variant={chosen ? "secondary" : "ghost"}
        aria-pressed={chosen}
        aria-label={label}
        onClick={() => send(op)}
      >
        <span className="truncate">{icon}</span>
      </Button>
    );
  }
  function row(i) {
    const r = s.rows[i - s.first];
    if (!r) return null;
    const d = { i, source: r.source },
      folder = r.membership != null,
      p = r.folder_progress,
      summary = r.library_offline
        ? "Offline · cached metadata"
        : p
          ? `Analysis ${p.analyzed}/${p.total} · Metadata ${p.metadata}/${p.total} · ${p.failed} failed`
          : r.metadata_summary;
    const state = r.library_offline ? "offline" : p?.state;
    const stages = folder ? folderStages(r,s) : null;

    const inspected = folder && same(r.source,pinnedRow?.source);

    const tab =
      (active >= first && active < last ? active : first) === i ? 0 : -1;
    const main = (<button
          className="main"
          title={s.grid ? r.name : undefined}
          data-index={i}
          tabIndex={
            (active >= first && active < last ? active : first) === i ? 0 : -1
          }
          onFocus={()=>setActive(i)}
          onKeyDown={e => keys(e, i, folder, d)}
          aria-description={r.name + " " + summary}
          onClick={e => {
            if (folder || e.detail === 0) send(folder ? "folder" : "listen", d);
          }}
          onPointerDown={e => {
            if (!folder && e.button === 0) {
              drag.current = { x: e.clientX, y: e.clientY };
              e.currentTarget.setPointerCapture(e.pointerId);
            }
          }}
          onPointerCancel={() => (drag.current = null)}
          onPointerUp={e => {
            const start = drag.current;
            drag.current = null;
            if (!start || folder) return;
            if (Math.hypot(e.clientX - start.x, e.clientY - start.y) > 5)
              send("drop", { ...d, x: e.clientX, y: e.clientY });
            else send("listen", d);
          }}
        >
          <ItemMedia variant="icon" className="icon">
            {folder ? <Folder /> : <AudioLines />}
          </ItemMedia>
          <ItemContent
            className={folder ? "folder-content min-w-0" : "min-w-0"}
          >
            <ItemTitle className="title">
              {folder ? r.name : r.name.split("/").at(-1)}
            </ItemTitle>
            {summary && !folder && (
              <ItemDescription className="summary" data-state={state}>
                {summary}
              </ItemDescription>
            )}
          </ItemContent>
        </button>);
    return (
      <Item
        role="listitem"
        size="xs"
        data-inspected={inspected || undefined}
        aria-posinset={i + 1}
        aria-setsize={s.total}
        className={
          "entry " +
          (s.selected?.library === r.source.library &&
          s.selected?.path === r.source.path
            ? "selected"
            : "")
        }
        key={JSON.stringify(r.source)}
      >
        {main}
        {folder && <FolderStatus stages={stages} name={r.name} tab={tab} inspected={inspected}
          onClick={()=>showDetails(r,i)}/>}
        <ItemActions>
          {folder ? (
            <Checkbox
              tabIndex={tab}
              checked={r.membership === "full"}
              indeterminate={r.membership === "partial"}
              aria-label={`Include ${r.name} in ${s.targetTrack ? s.track : "song pool"}`}
              onCheckedChange={() => send("include", d)}
            />
          ) : (
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label="Sample options"
              tabIndex={tab}
              onClick={() => send("options", d)}
            >
              <MoreHorizontal />
            </Button>
          )}
        </ItemActions>
      </Item>
    );
  }
  const libraryId=pinnedRow?.source.library, libraryName=s.libraryNames?.[libraryId] ?? libraryId;
  const local=s.scopes?.libraries?.[libraryId] ?? [], libraryHeld=local.includes("all");
  const pinnedStages=pinnedRow ? folderStages(pinnedRow,s) : [];
  const scanState=s.scans?.[libraryId]?.state;
  const requested=["scanning","queued","paused"].includes(scanState);
  const refreshLabel="Refresh library · "+libraryName;
  const canPause = s.pausableLibraries?.includes(libraryId) ??
    (scanState==="scanning" || scanState==="queued" || pinnedStages.some(stage=>["Running","Queued"].includes(stage.status)));
  const showGlobal = s.scopes?.global || (s.pausableLibraries?.length ?? canPause) ||
    Object.values(s.scans ?? {}).some(scan=>scan.state==="scanning" || scan.state==="queued");
  const libraryAction=libraryHeld ? "Resume library" : "Pause library";
  const LibraryIcon=libraryHeld ? Play : Pause;
  const control=(group,paused)=>send("index-control",{library:libraryId,group,operation:paused?"resume":"pause"});
  const globalAction=s.scopes?.global?"Resume all indexing":"Pause all indexing";
  return (
    <>
      <header>
        <InputGroup className="media-search">
          <InputGroupInput
            autoCapitalize="none" autoCorrect="off" spellCheck={false} autoComplete="off"
            onKeyDown={e => {
              if (e.key === "ArrowDown" && s.total) {
                e.preventDefault();
                go(0);
              }
            }}
            onFocus={() => send("focus", { active: true })}
            onBlur={() => send("focus", { active: false })}
            ref={search}
            aria-label="Search libraries"
            placeholder="Search…"
            aria-description="Search by name, note:A4 or bpm:170..174"
            value={query}
            onChange={e => updateSearch(e.target.value, kind)}
          />
          <InputGroupAddon>
            {s.pending ? <Spinner aria-label="Searching" /> : <Search className="search-icon" />}
          </InputGroupAddon>
          <InputGroupAddon align="inline-end">
            <DropdownMenu>
              <DropdownMenuTrigger render={
                <InputGroupButton variant="ghost" className="pr-1.5! text-xs"
                  aria-label={"Search type: " + kinds[kind]} title={kinds[kind]}>
                  <span className="type-name">{kinds[kind]}</span>
                  <ChevronDown className="size-3 type-name" />
                  <ListFilter className="type-icon size-3.5" />
                </InputGroupButton>
              } />
              <DropdownMenuContent align="end" sideOffset={8} alignOffset={-4}>
                <DropdownMenuRadioGroup value={kind} onValueChange={value => updateSearch(query, value)}>
                  {Object.entries(kinds).map(([value, label]) => (
                    <DropdownMenuRadioItem closeOnClick key={value} value={value}>{label}</DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          </InputGroupAddon>
        </InputGroup>
        {showGlobal ? <Button size="icon-xs" variant="ghost" aria-label={globalAction} title={globalAction} onClick={()=>send("index-control",{group:"all",operation:s.scopes?.global?"resume":"pause"})}>{s.scopes?.global?<Play/>:<Pause/>}</Button> : <span aria-hidden="true" className="size-6 shrink-0"/>}
        {button("add", "Add library", <Plus />)}
        {button("pool", "Library options", <MoreHorizontal />)}
      </header>
      {s.scopes?.global && <small className="index-global-note">Indexing paused for all libraries</small>}
      <div className="pool-bar">
        <label htmlFor="pool-target">Include in</label>
        <NativeSelect
          id="pool-target"
          size="sm"
          value={s.targetTrack ? "track" : "song"}
          onChange={e => send(e.target.value)}
        >
          <NativeSelectOption value="song">Song pool</NativeSelectOption>
          <NativeSelectOption value="track">
            {s.track}
            {s.inherited ? " · Inherited" : ""}
          </NativeSelectOption>
        </NativeSelect>
        <span className="spacer" />
        {s.auditioning && button("stop", "Stop preview", <Volume2 />)}
        <DropdownMenu>
          <DropdownMenuTrigger
            aria-label="View options"
            render={<Button variant="ghost" size="icon-xs" />}
          >
            <Settings2 size={16} />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            {["list", "grid"].map(k => (
              <DropdownMenuItem key={k} onClick={() => send(k)}>
                {k === "list" ? <List /> : <Grid2x2 />}
                {k === "list" ? "List" : "Grid"}
                {(k === "grid") === s.grid ? " ✓" : ""}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <div className="section">
        {s.crumbs.length > 1 ? (
          <Path parts={s.crumbs} />
        ) : (
          <span>{s.query ? "Search results" : "Library folders"}</span>
        )}
        <span className="count" aria-label={entryCount + " entries"}>
          {entryCount.toLocaleString()}
        </span>
      </div>
      {registering.length > 0 && (
        <div className="registrations" role="status">
          {registering.map(([id, scan]) => (
            <div key={id} title={scan.error || scan.root}>
              <Folder size={16} />
              <strong>{scan.root?.split(/[\\/]/).filter(Boolean).at(-1) || id}</strong>
              <span>{scan.state === "failed" ? "Scan failed" : scan.state === "paused" ? "Scan paused" : scan.state === "queued" ? "Queued" : "Discovering files…"}</span>
            </div>
          ))}
        </div>
      )}
      <div
        className="scroll"
        role="list"
        aria-label="Library results"
        ref={scroller}
        onScroll={e => {send("scroll", { y: e.currentTarget.scrollTop, seq: scrollSeq.current = Math.max(scrollSeq.current, s.scrollAck ?? 0) + 1 });}}
      >
        {!s.pending && (s.error || (!s.total && !registering.length)) && (
          <p>{s.error || "No matches"}</p>
        )}
        <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
          {items.map(v => (
            <div
              className={"stripe " + (s.grid ? "grid library-cards" : "")}
              key={v.index}
              style={{
                transform: `translateY(${v.start}px)`,
                height: h,
                gridTemplateColumns: `repeat(${cols},minmax(0,1fr))`,
              }}
            >
              {Array.from(
                { length: Math.min(cols, s.total - v.index * cols) },
                (_, j) => row(v.index * cols + j)
              )}
            </div>
          ))}
        </div>
      </div>
      <footer id="library-index-footer" className="index-footer" aria-label="Library indexing">
        <FooterDivider/>
        <header><strong title={pinnedRow?.name}>{pinnedRow?.source.path ? (libraryName+" / "+pinnedRow.name) : (pinnedRow?.name ?? "Library folders")}</strong>
          {pinnedRow && (libraryHeld || canPause) && <Button size="icon-xs" variant="ghost" title={libraryAction+" · "+libraryName}
            aria-label={libraryAction+" · "+libraryName}
            onClick={()=>control("all",libraryHeld)}>
            <LibraryIcon/>
          </Button>}
          {pinnedRow && <Button size="icon-xs" variant="ghost" aria-label={refreshLabel}
            title={requested ? "Refresh "+scanState+" · "+libraryName : refreshLabel}
            disabled={requested} onClick={()=>send("refresh-library",{library:libraryId})}>
            <RefreshCw/>
          </Button>}
        </header>
        {pinnedRow ? <FolderDetails stages={pinnedStages} library={libraryName} root={!pinnedRow.source.path} local={local} control={control}
          onRetry={group=>send("retry-index-stage",{library:libraryId,group})} onEnable={stage=>send("enable-folder-"+stage,{library:libraryId})}/>
          : <div className="index-card"><small>{registering.length ? (registering[0][1].error || "Waiting for file discovery.") : "No folder in this view."}</small></div>}
      </footer>
    </>
  );
}
function MediaSidebar() {
  const [s, set] = useState(null);
  useEffect(() => {
    window.libraryUpdate = (next, rows) => set(old => next.tab === "project"
      ? { ...next, rows: rows ?? next.rows ?? old?.rows ?? [] }
      : next);
    send("ready");
    return () => delete window.libraryUpdate;
  }, []);
  if (!s && window.lowerEditorTabs) return null;
  if (s?.tab === "lower-editor") {
    return (
      <Tabs
        className="lower-editor-tabs"
        value={s.active}
        onValueChange={tab => send("lower-editor-tab", { tab })}
      >
        <TabsList aria-label="Lower editor">
          <TabsTrigger value="harmony">Harmony</TabsTrigger>
          <TabsTrigger value="sample">Sample Editor</TabsTrigger>
        </TabsList>
      </Tabs>
    );
  }
  if (s?.tab === "editor") return s.panel === "chain" ? <PluginChainPane s={s} /> : <EditorPane s={s} />;
  const tab = s?.tab || "libraries";
  return (
    <Tabs
      value={tab}
      onValueChange={t => send("tab", { tab: t })}
      className="media-tabs"
    >
      <TabsList variant="line" aria-label="Media browser">
        {[
          ["libraries", "Libraries"],
          ["project", "Project Media"],
        ].map(([v, label]) => (
          <TabsTrigger key={v} value={v}>
            {label}
          </TabsTrigger>
        ))}
      </TabsList>
      {s && (
        <TabsContent className="pane-content" value={tab} key={tab}>
          {tab === "project" ? (
            <ProjectPane s={s} />
          ) : (
            <Libraries s={s} />
          )}
        </TabsContent>
      )}
    </Tabs>
  );
}
createRoot(document.getElementById("root")).render(<MediaSidebar />);
