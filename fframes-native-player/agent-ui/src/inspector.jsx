import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

import { Card, CardContent } from "@/components/ui/card";
import {
  Collapsible,
  CollapsibleTrigger,
  CollapsibleContent,
} from "@/components/ui/collapsible";
import { Switch } from "@/components/ui/switch";
import {
  ChevronRight,
  Minus,
  Plus,
  LockKeyhole,
  AudioLines,
} from "lucide-react";

const post = m => window.ipc?.postMessage(JSON.stringify(m));
function Field({
  label,
  value,
  unit = "",
  change,
  preview,
  cancel,
  disabled = false,
  caption = label,
  nudge,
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
      : (unit && Number.isInteger(value)
          ? value.toFixed(1)
          : displayValue(label, value)) + unit;
  return (
    <div data-inspector={control || label} className="row">
      <span title={caption}>{caption}</span>
      <div className={nudge ? "adjust" : "field"}>
        {nudge && (
          <Button
            size="icon-xs"
            variant="ghost"
            disabled={disabled}
            aria-label="Decrease region gain"
            onClick={() => nudge("-1")}
          >
            <Minus />
          </Button>
        )}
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
          <Button
            variant="ghost"
            size="xs"
            title={String(value ?? "Mixed") + unit}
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
          </Button>
        )}
        {nudge && (
          <Button
            size="icon-xs"
            variant="ghost"
            disabled={disabled}
            aria-label="Increase region gain"
            onClick={() => nudge("1")}
          >
            <Plus />
          </Button>
        )}
      </div>
    </div>
  );
}
function displayValue(label, value) {
  const text = String(value);
  if (label === "Sample key" || label === "Track" || !/^-?\d+\.\d+$/.test(text))
    return text;
  const n = Number(text);
  return String(
    n && Math.abs(n) < 0.001 ? Number(n.toPrecision(3)) : Number(n.toFixed(3))
  );
}

const propertyGroups = {
  General: ["Mute", "Pan"],
  Source: ["Sample key", "Load sample"],
  Placement: [
    "Start s",
    "Start BBT",
    "Anchor",
    "Duration s",
    "Length BBT",
    "Offset s",
    "Trim start Δ s",
    "Trim end Δ s",
  ],
  Playback: [
    "Playback",
    "Source BPM",
    "Follow Tempo",
    "Fit to bars",
    "Rate ×",
    "Reverse",
  ],
  Pitch: ["Transpose (st)", "Fine Tune (¢)"],
  Fades: ["Fade in s", "Fade out s", "Fade curve"],
  Ducking: [
    "Voice",
    "Ducking",
    "Depth dB",
    "Attack s",
    "Hold s",
    "Release s",
    "Merge gap s",
  ],
};
const groupByLabel = new Map(
  Object.entries(propertyGroups).flatMap(([name, labels]) =>
    labels.map(label => [label, name])
  )
);

// Match FadeCurve::gain. Reserve enough space to see even a short de-click fade.
function fadePreview(start, end, curve) {
  if (start === "Mixed" || end === "Mixed") return "Mixed";
  const a = Number(start) || 0,
    b = Number(end) || 0;
  if (!a && !b) return null;
  if (curve === "Mixed") return "Mixed";
  const width = seconds => (seconds ? 15 + (12 * seconds) / Math.max(a, b) : 0);
  const left = width(a),
    right = width(b);
  function gain(t) {
    switch (curve) {
      case "EqualPower":
        return Math.sin((t * Math.PI) / 2);
      case "SCurve":
        return (1 - Math.cos(t * Math.PI)) / 2;
      case "Exponential":
        return t ? 10 ** (3 * (t - 1)) : 0;
      default:
        return t;
    }
  }
  const points = Array.from({ length: 65 }, (_, x) => {
    const t = x < left ? x / left : x > 64 - right ? (64 - x) / right : 1;
    return x + "," + (14 - 12 * gain(t)).toFixed(2);
  }).join(" ");
  const description = [
    a && "Fade in " + start + " s",
    b && "Fade out " + end + " s",
  ]
    .filter(Boolean)
    .join(", ");
  return {
    description,
    graphic: (
      <svg className="fade-preview" viewBox="-1 0 66 16" aria-hidden="true">
        <title>{description}</title>
        <polygon
          points={"0,14 " + points + " 64,14"}
          fill="currentColor"
          fillOpacity=".16"
        />
        <polyline
          points={points}
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          fill="none"
        />
      </svg>
    ),
  };
}

function groupSummary(name, fields) {
  const get = key => fields.find(f => f.label === key)?.value;
  switch (name) {
    case "Fades":
      return fadePreview(
        get("Fade in s"),
        get("Fade out s"),
        get("Fade curve")
      );
    case "Playback":
      return get("Playback");
    case "Placement":
      return get("Start BBT");
    case "Pitch": {
      const pitch = get("Transpose (st)");
      return pitch && pitch !== "Mixed"
        ? displayValue("", pitch) + " st"
        : pitch;
    }
    case "Ducking":
      return get("Ducking");
  }
}

// Preserve the native property index even when fields move between groups.
function groupsFor(rows) {
  const groups = new Map();
  let effect;
  rows.forEach((row, index) => {
    const { label, value, action } = row;
    const entry = { ...row, index };
    if (!action && !value) {
      effect = label === "Placement" ? null : label;
      groups.set(label, { heading: index, fields: [] });
      return;
    }
    const group =
      effect ||
      (value === "Use" ? "Source" : (groupByLabel.get(label) ?? "Placement"));
    if (!groups.has(group)) groups.set(group, { fields: [] });
    groups.get(group).fields.push(entry);
  });
  return groups;
}

function PropertyRow({ row, send, locked }) {
  const { index, label, value, action } = row;
  const control = "p" + index;
  const act = value => send("property", { index, label, value });
  if (action === "input")
    return (
      <Field
        control={control}
        label={label}
        value={value === "Mixed" ? null : value}
        disabled={locked}
        change={act}
      />
    );
  if (value === "+" && action)
    return (
      <Button
        className="add"
        size="xs"
        variant="ghost"
        data-inspector={control}
        disabled={locked}
        onClick={() => act("")}
      >
        <Plus />
        {label}
      </Button>
    );
  return (
    <div data-inspector={control} className="row">
      <span title={label}>{label}</span>
      {!action ? (
        <span className="readout" title={value}>
          {displayValue(label, value)}
        </span>
      ) : ["On", "Off"].includes(value) ? (
        <Switch
          size="sm"
          aria-label={label}
          checked={value === "On"}
          disabled={locked}
          onCheckedChange={() => act("")}
        />
      ) : (
        <Button
          size="xs"
          variant="ghost"
          className="value"
          aria-label={label + " " + value}
          disabled={locked}
          onClick={() => act("")}
        >
          {value}
        </Button>
      )}
    </div>
  );
}

function Disclosure({
  name,
  summary,
  control,
  children,
  open,
  onChange,
  locked,
}) {
  const detail = name === "Fades" && open ? null : summary;
  const description = detail?.description ?? detail;
  return (
    <Collapsible open={open} onOpenChange={onChange}>
      <CollapsibleTrigger
        className="disclosure"
        aria-label={name}
        aria-description={description}
        data-inspector={control}
      >
        <strong>{name}</strong>
        <span title={description}>{detail?.graphic ?? detail}</span>
        {locked && <LockKeyhole aria-label="Locked" />}
        <ChevronRight aria-hidden="true" />
      </CollapsibleTrigger>
      <CollapsibleContent>
        <CardContent className="fields">{children}</CardContent>
      </CollapsibleContent>
    </Collapsible>
  );
}

function Inspector({ s, sections, setSections }) {
  const send = (op, args = {}) => post({ op, target: s.target, ...args }),
    t = s.track,
    r = s.region,
    scroller = useRef(null);
  useLayoutEffect(() => {
    let el = scroller.current;
    if (el && Math.abs(el.scrollTop - s.scroll) > 1) el.scrollTop = s.scroll;
  }, [s.scroll, s.target, r?.rows.length]);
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
        if (!r.height || r.bottom <= clip.top || r.top >= clip.bottom) return;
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
    ob.observe(el.firstElementChild);
    el.addEventListener("scroll", schedule);
    schedule();
    return () => {
      ob.disconnect();
      el.removeEventListener("scroll", schedule);
      cancelAnimationFrame(frame);
    };
  }, [s.target, s.region?.rows.length, s.error, s.track?.pool, sections]);
  const field = (
    kind,
    label,
    value,
    unit = "",
    scrub = false,
    disabled = false,
    caption = label
  ) => (
    <Field
      control={kind}
      caption={caption}
      label={label}
      value={value}
      unit={unit}
      disabled={disabled}
      change={value => send("set", { kind, value })}
      preview={scrub ? value => send("preview", { kind, value }) : null}
      cancel={() => send("cancel")}
    />
  );
  const disclosure = (key, initial = false) => ({
    open: sections[key] ?? initial,
    onChange: open => setSections(prev => ({ ...prev, [key]: open })),
  });
  const groups = groupsFor(r?.rows ?? []);
  const fields = name =>
    groups
      .get(name)
      ?.fields.map(row => (
        <PropertyRow
          key={name === "Add effect" ? row.label : row.index + row.label}
          row={row}
          send={send}
          locked={r.locked}
        />
      ));
  const order = Object.keys(propertyGroups).filter(name => name !== "General");
  const effects = [...groups.keys()].filter(
    name => name !== "Add effect" && !Object.hasOwn(propertyGroups, name)
  );
  const renderGroup = name => {
    const group = groups.get(name);
    if (!group?.fields.length) return null;
    return (
      <Disclosure
        key={name}
        name={name}
        summary={groupSummary(name, group.fields)}
        control={group.heading == null ? undefined : "p" + group.heading}
        {...disclosure("group:" + name)}
      >
        {fields(name)}
      </Disclosure>
    );
  };
  return (
    <div
      ref={scroller}
      className="regions"
      onScroll={e => send("scroll", { value: e.currentTarget.scrollTop })}
    >
      <div className="stack">
        {s.error && <p role="alert">{s.error}</p>}
        {s.master != null && (
          <Card size="sm">
            <Disclosure
              name="Master"
              control="Master"
              summary={displayValue("", s.master) + " dB"}
              {...disclosure("Master", !t && !r)}
            >
              {field("master_level", "Master level", s.master, " dB", true)}
            </Disclosure>
          </Card>
        )}
        {t && (
          <Card size="sm">
            <Disclosure
              name="Track"
              control="Track"
              summary={t.name}
              locked={t.locked}
              {...disclosure("Track", true)}
            >
              <Field
                label="Track"
                caption="Name"
                value={t.name}
                change={value => send("set", { kind: "track", value })}
              />
              <div className="row" data-inspector="Sample libraries">
                <span>Roll pool</span>
                <Button
                  className="value"
                  title={t.pool}
                  variant="ghost"
                  size="xs"
                  onClick={() => send("pool")}
                >
                  {t.pool}
                </Button>
              </div>
              {field(
                "track_level",
                t.name + " level",
                t.track_level,
                " dB",
                true,
                false,
                "Level"
              )}
              {field(
                "track_pan",
                "Track pan",
                t.track_pan,
                "",
                true,
                false,
                "Pan"
              )}
              {field(
                "track_position",
                "Track position",
                t.track_position,
                "",
                false,
                t.locked,
                "Position"
              )}
            </Disclosure>
          </Card>
        )}
        {r && (
          <Card size="sm">
            <Disclosure
              name={r.count === 1 ? "Region" : "Regions"}
              control="Region"
              summary={r.count === 1 ? r.source : r.count + " selected"}
              locked={r.locked}
              {...disclosure("Region", true)}
            >
              <Field
                label="Gain"
                value={r.gain}
                unit=" dB"
                disabled={r.locked}
                change={value => send("gain", { value })}
                nudge={value => send("nudge", { value })}
              />
              {fields("General")}
              <div className="groups">{order.map(renderGroup)}</div>
              <div data-inspector="Source" className="source">
                {r.count === 1 ? (
                  <Button
                    variant="secondary"
                    size="xs"
                    onClick={() => send("editor")}
                  >
                    <AudioLines />
                    Sample Editor
                  </Button>
                ) : (
                  <span title={r.source}>{r.source}</span>
                )}
              </div>
            </Disclosure>
          </Card>
        )}
        {(groups.has("Add effect") || effects.length > 0) && (
          <Card size="sm">
            <Disclosure
              name="Region Effects"
              control="Region Effects"
              summary={effects.length ? undefined : "None"}
              locked={r.locked}
              {...disclosure("Region Effects", true)}
            >
              <div className="groups effects">
                {renderGroup("Add effect")}
                {effects.map(renderGroup)}
              </div>
            </Disclosure>
          </Card>
        )}
      </div>
    </div>
  );
}
function App() {
  const [s, set] = useState(null);
  const [sections, setSections] = useState({});
  useEffect(() => {
    window.inspectorUpdate = set;
    post({ op: "ready" });
    return () => delete window.inspectorUpdate;
  }, []);
  return (
    s && (
      <Inspector
        key={s.target}
        s={s}
        sections={sections}
        setSections={setSections}
      />
    )
  );
}
createRoot(document.getElementById("root")).render(<App />);
