import { useEffect, useLayoutEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  AudioLines,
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
    overscan: 3,
  });
  const rows = list.getVirtualItems(),
    first = (rows[0]?.index || 0) * cols,
    last = ((rows.at(-1)?.index ?? 0) + 1) * cols;
  useLayoutEffect(() => {
    if (!detail) post("range", { first, last });
  }, [first, last, detail?.key, cols, s.total]);
  useLayoutEffect(() => {
    if (vp.current && Math.abs(vp.current.scrollTop - s.scroll) > 1)
      vp.current.scrollTop = s.scroll;
  }, [s.scroll, detail?.key]);
  useEffect(() => list.measure(), [cols, h]);
  return (
    <>
      <header>
        {detail && (
          <Cmd label="Back to project media" onClick={() => project("back")}>
            <ChevronLeft />
          </Cmd>
        )}
        <strong>{detail ? "Used in" : "Project media"}</strong>
        <i />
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
              project("scroll", "", { y: e.currentTarget.scrollTop })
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
            {!s.total && <p>Import audio to add the first sample.</p>}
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
  return (
    <form
      onSubmit={e => {
        e.preventDefault();
        post("field", { kind, id, value: ref.current.value });
      }}
    >
      <Input
        autoFocus
        aria-label={id || "Value"}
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
export function EditorPane({ s }) {
  const group = c =>
    c.text || c.key.startsWith('ProcessView("back')
      ? ""
      : c.key.startsWith("ProcessView")
        ? "Source"
        : c.key.includes("plugin") || c.key.startsWith("LaneMode")
          ? "Plug-ins"
          : /"(?:play|stop|import|place|replace|groove|previous|cancel)"/.test(
                c.key
              )
            ? "Preview results"
            : "Processing";
  let last = "";
  return (
    <>
      <header>
        <strong>Sample Editor</strong>
      </header>
      {s.field && (
        <Field key={JSON.stringify(s.field.slice(0, 2))} field={s.field} />
      )}
      {s.error && <p role="alert">{s.error}</p>}
      <div className="scroll editor-controls" aria-label="Sample processing">
        {s.controls?.map((c, i) => {
          const g = group(c);
          const heading = g && g !== last;
          if (g) last = g;
          return c.text ? (
            <p key={i}>{c.label}</p>
          ) : (
            <div
              key={c.key}
              className={c.key.startsWith("LaneMode") ? "lane-mode" : undefined}
            >
              {heading && <h3>{g}</h3>}
              <Button
                className="pane-action"
                size="sm"
                variant={c.active ? "secondary" : "ghost"}
                onClick={() => post("editor", { key: c.key, label: c.label })}
              >
                {c.label || "View analysis"}
              </Button>
            </div>
          );
        })}
      </div>
    </>
  );
}
