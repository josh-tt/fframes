import React, { useState, useEffect, useRef, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
const markdownPlugins = [remarkGfm];
import { Popover } from "@base-ui/react/popover";
import {
  Message,
  MessageContent,
  QueueItem,
  PromptInputTools,
} from "./elements";
const send = (command, args = {}) =>
  window.ipc.postMessage(JSON.stringify({ command, ...args }));
function Popup({ label, title, children }) {
  return (
    <Popover.Root>
      <Popover.Trigger title={title} aria-label={title}>
        {label}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="top" align="start" sideOffset={6}>
          <Popover.Popup className="popup">{children}</Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
function App() {
  const [s, state] = useState({}),
    [text, write] = useState(""),
    [edit, setEdit] = useState(null),
    [plan, setPlan] = useState(false),
    [provider, setProvider] = useState("codex"),
    [model, setModel] = useState(""),
    [hint, setHint] = useState(false),
    [choice, choose] = useState(0);
  const ta = useRef(),
    sc = useRef(),
    atEnd = useRef(true),
    pending = useRef(null);
  useEffect(() => {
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
        setProvider(c.provider);
        setPlan(c.plan);
        if (document.activeElement?.id !== "agent-model") setModel(c.model);
      }
    };
    send("get_agent_chat");
    return () => {
      delete window.agentState;
      delete window.agentSubmitted;
    };
  }, []);
  const turns = s.history?.turns || [],
    queue = turns.filter(t => t.status === "queued"),
    busy = turns.some(t => t.status === "running");
  useLayoutEffect(() => {
    if (atEnd.current && sc.current)
      sc.current.scrollTop = sc.current.scrollHeight;
  }, [s]);
  const entries = [
      "@selected",
      "@cycle",
      ...(s.tracks || []).map(t => "@" + t),
    ],
    word = text
      .slice(0, ta.current?.selectionStart ?? text.length)
      .match(/(?:^|\s)(@\w*)$/)?.[1];
  const matches =
    hint && word
      ? entries
          .filter(v => v.toLowerCase().startsWith(word.toLowerCase()))
          .slice(0, 8)
      : [];
  function insert(v) {
    let end = ta.current?.selectionStart ?? text.length;
    let from = word ? end - word.length : end;
    let a = text.slice(0, from);
    if (a && !/\s$/.test(a)) a += " ";
    const pre = a + v.split(" ")[0] + " ";
    write(pre + text.slice(end));
    setHint(false);
    requestAnimationFrame(() => {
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
      edit ? { id: edit, text } : { text, provider, model, plan }
    );
  }
  return (
    <main>
      <header>Agent</header>
      <section
        ref={sc}
        className="transcript"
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
            <article key={t.id}>
              <Message align="end">
                <MessageContent>{t.text}</MessageContent>
              </Message>
              {(t.text.includes("@") || t.affected.length > 0) && (
                <details>
                  <summary>Targets</summary>
                  <div>{t.refs.selected.length} selected regions</div>
                  {Object.entries(t.refs.tracks).map(([k, v]) => (
                    <div key={k}>
                      {k} · {v}
                    </div>
                  ))}
                  {t.refs.cycle && (
                    <div>
                      Cycle · {t.refs.cycle.start_seconds}–
                      {t.refs.cycle.end_seconds} s
                    </div>
                  )}
                </details>
              )}
              <small>
                {t.provider === "codex" ? "Codex" : "Claude"}
                {t.plan ? " · Plan" : ""} · {t.status}
              </small>
              {t.activity.length > 0 && (
                <details open={t.status === "failed" || undefined}>
                  <summary>Activity · {t.activity.length}</summary>
                  {t.activity.map((v, i) => (
                    <div key={i}>{v}</div>
                  ))}
                </details>
              )}
              {t.answer && (
                <Message>
                  <MessageContent>
                    <Markdown
                      remarkPlugins={markdownPlugins}
                      allowedElements={[
                        "p",
                        "em",
                        "strong",
                        "code",
                        "pre",
                        "ul",
                        "ol",
                        "li",
                        "blockquote",
                        "h1",
                        "h2",
                        "h3",
                        "br",
                        "hr",
                        "table",
                        "thead",
                        "tr",
                        "th",
                        "td",
                        "tbody",
                      ]}
                      unwrapDisallowed
                    >
                      {t.answer}
                    </Markdown>
                  </MessageContent>
                </Message>
              )}
              {t.affected.length > 0 && (
                <small>Changed {t.affected.length} regions</small>
              )}
              {t.plan && t.status === "complete" && (
                <button
                  onClick={() => send("implement_agent_plan", { id: t.id })}
                >
                  Implement
                </button>
              )}
              {s.undo === t.id && (
                <button onClick={() => send("undo_agent_turn", { id: t.id })}>
                  Undo
                </button>
              )}
            </article>
          ))}
      </section>
      {s.error && <aside role="alert">{s.error}</aside>}
      {queue.length > 0 && (
        <div className="queue">
          <small>
            {queue.length} queued{" "}
            {s.history.paused && (
              <button onClick={() => send("resume_agent_queue")}>Resume</button>
            )}
          </small>
          <ul>
            {queue.map(t => (
              <QueueItem key={t.id}>
                <span>{t.text}</span>
                <button
                  onClick={() => {
                    setEdit(t.id);
                    write(t.text);
                    ta.current.focus();
                  }}
                >
                  Edit
                </button>
                <button
                  aria-label="Remove queued message"
                  title="Remove queued message"
                  onClick={() =>
                    send("remove_queued_agent_message", { id: t.id })
                  }
                >
                  ×
                </button>
              </QueueItem>
            ))}
          </ul>
        </div>
      )}
      {s.history?.paused && !queue.length && (
        <button onClick={() => send("resume_agent_queue")}>Resume queue</button>
      )}
      <div className="composer">
        {edit && (
          <small>
            Editing queued message{" "}
            <button
              onClick={() => {
                setEdit(null);
                write("");
              }}
            >
              Cancel
            </button>
          </small>
        )}
        {hint && word && (
          <div className="suggest">
            {matches.map((v, i) => (
              <button
                className={i === choice ? "chosen" : ""}
                key={v}
                onClick={() => insert(v)}
              >
                {v}
              </button>
            ))}
          </div>
        )}
        <textarea
          ref={ta}
          aria-label="Message"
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
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                choose(
                  (choice + (e.key === "ArrowDown" ? 1 : -1) + matches.length) %
                    matches.length
                );
                return;
              }
              if (e.key === "Tab") {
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
        <footer>
          <PromptInputTools>
            <Popup label="+" title="Insert reference">
              {entries.map(v => (
                <Popover.Close key={v} onClick={() => insert(v)}>
                  {v}
                </Popover.Close>
              ))}
            </Popup>
            <button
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
              Plan
            </button>
          </PromptInputTools>
          <PromptInputTools>
            <Popup
              label={model || (provider === "codex" ? "Codex" : "Claude")}
              title="Provider and model"
            >
              <label>
                Provider
                <select
                  value={provider}
                  onChange={e => {
                    setProvider(e.target.value);
                    setModel("");
                    send("set_agent_composer", {
                      provider: e.target.value,
                      model: "",
                      plan: null,
                    });
                  }}
                >
                  <option value="codex">Codex</option>
                  <option value="claude">Claude</option>
                </select>
              </label>
              <label>
                Model
                <input
                  id="agent-model"
                  onBlur={() =>
                    send("set_agent_composer", {
                      provider: null,
                      model,
                      plan: null,
                    })
                  }
                  placeholder="Provider default"
                  value={model}
                  onChange={e => {
                    setModel(e.target.value);
                  }}
                />
              </label>
            </Popup>
            {busy && (
              <button aria-label="Stop" onClick={() => send("stop_agent_turn")}>
                ■
              </button>
            )}
            <button
              className="send"
              aria-label={busy ? "Queue message" : "Send"}
              disabled={!text.trim()}
              onClick={submit}
            >
              ↑
            </button>
          </PromptInputTools>
        </footer>
      </div>
    </main>
  );
}
createRoot(document.getElementById("root")).render(<App />);
