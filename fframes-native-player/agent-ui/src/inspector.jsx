import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

const post = m => window.ipc?.postMessage(JSON.stringify(m));
function Field({
  label,
  value,
  unit = "",
  change,
  preview,
  cancel,
  disabled = false,
  children,
  control,
}) {
  const [edit, setEdit] = useState(null),
    [drag, setDrag] = useState(null),
    gesture = useRef(null);
  const input = useRef(null),
    lastClick = useRef(-Infinity);
  useLayoutEffect(() => {
    if (edit !== null && input.current !== document.activeElement) {
      input.current?.focus();
      input.current?.select();
    }
  }, [edit]);
  function abort() {
    if (gesture.current?.moved) cancel?.();
    gesture.current = null;
    setDrag(null);
  }
  useEffect(
    () => () => {
      if (gesture.current?.moved) cancel?.();
    },
    []
  );
  const formatted =
    value == null
      ? "Mixed"
      : (unit && Number.isInteger(value) ? value.toFixed(1) : String(value)) +
        unit;
  return (
    <div
      data-inspector={control || label}
      className={label === "Track" ? "row track-title" : "row"}
    >
      <span>{label}</span>
      {edit !== null ? (
        <Input
          ref={input}
          aria-label={label}
          value={edit}
          onPointerDown={e => {
            if (preview && performance.now() - lastClick.current < 500) {
              e.preventDefault();
              lastClick.current = -Infinity;
              change("0");
              setEdit(null);
            }
          }}
          onChange={e => setEdit(e.target.value)}
          onBlur={() => setEdit(null)}
          onKeyDown={e => {
            if (e.key === "Enter") {
              change(edit);
              setEdit(null);
            } else if (e.key === "Escape") setEdit(null);
          }}
        />
      ) : (
        <button
          className="value"
          aria-label={label}
          disabled={disabled}
          onClick={e => {
            if (!preview || !e.detail)
              setEdit(value == null ? "" : String(value));
          }}
          onDoubleClick={() => {
            if (preview) {
              change("0");
              setEdit(null);
            }
          }}
          onKeyDown={e => {
            if (e.key === "Escape") abort();
          }}
          onPointerDown={e => {
            if (!preview || e.button !== 0) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            gesture.current = {
              y: e.clientY,
              start: Number(value),
              moved: false,
            };
          }}
          onPointerMove={e => {
            const g = gesture.current;
            if (!g) return;
            let dy = g.y - e.clientY;
            if (!g.moved && Math.abs(dy) < 3) return;
            g.moved = true;
            const pan = unit !== " dB";
            g.value = Math.max(
              pan ? -1 : -96,
              Math.min(pan ? 1 : 24, g.start + dy * (pan ? 0.01 : 0.25))
            );
            setDrag(g.value);
            preview(String(g.value));
          }}
          onPointerCancel={abort}
          onPointerUp={e => {
            const g = gesture.current;
            if (!g) return;
            gesture.current = null;
            setDrag(null);
            if (g.moved) {
              change(String(g.value));
            } else if (e.detail >= 2) {
              change("0");
              setEdit(null);
            } else {
              lastClick.current = performance.now();
              setEdit(String(value));
            }
          }}
        >
          {drag === null ? formatted : drag.toFixed(unit ? 1 : 2) + unit}
        </button>
      )}
      {children}
    </div>
  );
}
function Inspector({ s }) {
  const send = (op, args = {}) => post({ op, target: s.target, ...args }),
    t = s.track,
    r = s.region,
    scroller = useRef(null);
  useLayoutEffect(() => {
    let el = scroller.current;
    if (el && Math.abs(el.scrollTop - s.scroll) > 1) el.scrollTop = s.scroll;
  }, [s.scroll, s.target]);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    let frame = 0;
    const measure = () => {
      frame = 0;
      const clip = el.getBoundingClientRect(),
        bounds = {};
      document.querySelectorAll("[data-inspector]").forEach(node => {
        const r = node.getBoundingClientRect();
        if (el.contains(node) && (r.bottom <= clip.top || r.top >= clip.bottom))
          return;
        bounds[node.dataset.inspector] = [r.left, r.top, r.right, r.bottom];
      });
      send("geometry", {
        bounds,
        limit: Math.max(0, el.scrollHeight - el.clientHeight),
      });
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };
    const ob = new ResizeObserver(schedule);
    ob.observe(el);
    el.addEventListener("scroll", schedule);
    schedule();
    return () => {
      ob.disconnect();
      el.removeEventListener("scroll", schedule);
      cancelAnimationFrame(frame);
    };
  }, [s.target, s.region?.rows.length, s.error, s.track?.pool]);
  const field = (
    kind,
    label,
    value,
    unit = "",
    scrub = false,
    disabled = false
  ) => (
    <Field
      control={kind}
      label={label}
      value={value}
      unit={unit}
      disabled={disabled}
      change={value => send("set", { kind, value })}
      preview={scrub ? value => send("preview", { kind, value }) : null}
      cancel={() => send("cancel")}
    />
  );
  return (
    <>
      {s.master != null && (
        <>
          <h3 data-inspector="Master">Master</h3>
          {field("master_level", "Master level", s.master, " dB", true)}
        </>
      )}
      {t && (
        <>
          <Field
            label="Track"
            value={t.name}
            change={value => send("set", { kind: "track", value })}
          />
          <Button
            data-inspector="Sample libraries"
            className="pool"
            variant="secondary"
            size="xs"
            onClick={() => send("pool")}
          >
            {t.pool}
          </Button>
          {field("track_level", t.name + " level", t.track_level, " dB", true)}
          {field("track_pan", "Track pan", t.track_pan, "", true)}
          {field(
            "track_position",
            "Track position",
            t.track_position,
            "",
            false,
            t.locked
          )}
        </>
      )}
      {s.error && <p role="alert">{s.error}</p>}
      <div
        ref={scroller}
        className="regions"
        onScroll={e => send("scroll", { value: e.currentTarget.scrollTop })}
      >
        {r && (
          <>
            <h3 data-inspector="Region">
              {r.count === 1
                ? "Region · " + r.id
                : "Regions · " + r.count + " selected"}
              {r.locked ? " · Locked" : ""}
            </h3>
            <div data-inspector="Source" className="source">
              <span>Source</span>
              {r.count === 1 && (
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => send("editor")}
                >
                  Sample Editor
                </Button>
              )}
            </div>
            <div>{r.source}</div>
            <div className="gain">
              <Button
                size="icon-xs"
                variant="ghost"
                disabled={r.locked}
                aria-label="Decrease region gain"
                onClick={() => send("nudge", { value: "-1" })}
              >
                −
              </Button>
              <Field
                label="Gain"
                value={r.gain}
                unit=" dB"
                disabled={r.locked}
                change={value => send("gain", { value })}
              />
              <Button
                size="icon-xs"
                variant="ghost"
                disabled={r.locked}
                aria-label="Increase region gain"
                onClick={() => send("nudge", { value: "1" })}
              >
                +
              </Button>
            </div>
            {r.rows.map((row, index) => {
              const act = value =>
                send("property", { index, label: row.label, value });
              const key = index + row.label;
              return row.action === "input" ? (
                <Field
                  key={key}
                  control={"p" + index}
                  label={row.label}
                  value={row.value === "Mixed" ? null : row.value}
                  disabled={r.locked}
                  change={act}
                />
              ) : row.action ? (
                <div key={key} data-inspector={"p" + index} className="row">
                  <span>{row.label}</span>
                  <button
                    className="value"
                    disabled={r.locked}
                    onClick={() => act("")}
                  >
                    {row.value}
                  </button>
                </div>
              ) : row.value ? (
                <div data-inspector={"p" + index} className="row" key={key}>
                  <span>{row.label}</span>
                  {row.value}
                </div>
              ) : (
                <h3 data-inspector={"p" + index} key={key}>
                  {row.label}
                </h3>
              );
            })}
          </>
        )}
      </div>
    </>
  );
}
function App() {
  const [s, set] = useState(null);
  useEffect(() => {
    window.inspectorUpdate = set;
    post({ op: "ready" });
    return () => delete window.inspectorUpdate;
  }, []);
  return s && <Inspector key={s.target} s={s} />;
}
createRoot(document.getElementById("root")).render(<App />);
