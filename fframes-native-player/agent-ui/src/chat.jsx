import React, { useState, useEffect, useRef, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import { Streamdown } from "streamdown";
import { Plus, Lightbulb, ChevronDown, ArrowUp, Square } from "lucide-react";
import {
  CodeBlock,
  CodeBlockHeader,
  CodeBlockTitle,
  CodeBlockActions,
  CodeBlockCopyButton,
  CodeBlockContent,
} from "./ui/code-block";
import { Message, MessageContent } from "./ui/message";
import { Bubble, BubbleContent } from "./ui/bubble";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
  InputGroupTextarea,
  InputGroupInput,
} from "./ui/input-group";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
} from "./ui/dropdown-menu";
import {
  Trace,
  TraceLine,
  TraceTitle,
  TraceCollapsible,
  TraceCollapsibleTrigger,
  TraceCollapsibleContent,
} from "./ui/trace";
import { Marker, MarkerContent } from "./ui/marker";
import { Button } from "./ui/button";
const send = (command, args = {}) =>
  window.ipc.postMessage(JSON.stringify({ command, ...args }));
function TraceSection({ title, children, defaultOpen }) {
  return (
    <Trace>
      <TraceCollapsible defaultOpen={defaultOpen}>
        <TraceCollapsibleTrigger>
          <TraceLine>
            <TraceTitle>{title}</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent>{children}</TraceCollapsibleContent>
      </TraceCollapsible>
    </Trace>
  );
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
const replyComponents = {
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
            <CodeBlockCopyButton value={value} />
          </CodeBlockActions>
        </CodeBlockHeader>
        <CodeBlockContent lineNumbers>{value}</CodeBlockContent>
      </CodeBlock>
    );
  },
};
function Reply({ text, running }) {
  return (
    <Message>
      <MessageContent>
        <Streamdown
          mode={running ? "streaming" : "static"}
          components={replyComponents}
          controls={false}
          allowedElements={replyElements}
          unwrapDisallowed
          skipHtml
        >
          {text}
        </Streamdown>
      </MessageContent>
    </Message>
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
                <MessageContent>
                  <Bubble variant="muted" align="end">
                    <BubbleContent>{t.text}</BubbleContent>
                  </Bubble>
                </MessageContent>
              </Message>
              {(t.text.includes("@") || t.affected.length > 0) && (
                <TraceSection title="Targets">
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
                </TraceSection>
              )}
              <small>
                {t.provider === "codex" ? "Codex" : "Claude"}
                {t.plan ? " · Plan" : ""} · {t.status}
              </small>
              {t.activity.length > 0 && (
                <TraceSection
                  key={t.status === "failed" ? "error" : "activity"}
                  defaultOpen={t.status === "failed"}
                  title={`Activity · ${t.activity.length}`}
                >
                  {t.activity.map((v, i) => (
                    <div key={i}>{v}</div>
                  ))}
                </TraceSection>
              )}
              {t.answer &&
                (t.plan ? (
                  <TraceSection title="Plan" defaultOpen>
                    <Reply running={t.status === "running"} text={t.answer} />
                  </TraceSection>
                ) : (
                  <Reply running={t.status === "running"} text={t.answer} />
                ))}

              {t.affected.length > 0 && (
                <small>Changed {t.affected.length} regions</small>
              )}
              {t.plan && t.status === "complete" && (
                <Button
                  onClick={() => send("implement_agent_plan", { id: t.id })}
                >
                  Implement
                </Button>
              )}
              {s.undo === t.id && (
                <Marker>
                  <MarkerContent>
                    <Button
                      onClick={() => send("undo_agent_turn", { id: t.id })}
                    >
                      Undo
                    </Button>
                  </MarkerContent>
                </Marker>
              )}
            </article>
          ))}
      </section>
      {s.error && <aside role="alert">{s.error}</aside>}
      {queue.length > 0 && (
        <Trace className="queue">
          <small>
            {queue.length} queued{" "}
            {s.history.paused && (
              <Button onClick={() => send("resume_agent_queue")}>Resume</Button>
            )}
          </small>
          <ul>
            {queue.map(t => (
              <li key={t.id}>
                <TraceLine className="queue-item">
                  <TraceTitle>{t.text}</TraceTitle>
                  <Button
                    onClick={() => {
                      setEdit(t.id);
                      write(t.text);
                      ta.current.focus();
                    }}
                  >
                    Edit
                  </Button>
                  <Button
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
        </Trace>
      )}
      {s.history?.paused && !queue.length && (
        <Button onClick={() => send("resume_agent_queue")}>Resume queue</Button>
      )}
      <InputGroup className="composer">
        {edit && (
          <small>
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
        {hint && word && (
          <div className="suggest">
            {matches.map((v, i) => (
              <Button
                className={i === choice ? "chosen" : ""}
                key={v}
                onClick={() => insert(v)}
              >
                {v}
              </Button>
            ))}
          </div>
        )}
        <InputGroupTextarea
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
        <InputGroupAddon align="block-end" className="composer-footer">
          <div className="tools">
            <DropdownMenu>
              <DropdownMenuTrigger
                aria-label="Insert reference"
                title="Insert reference"
                render={
                  <InputGroupButton
                    className="reference-button"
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
              <Lightbulb /> Plan
            </InputGroupButton>
          </div>
          <div className="tools">
            <Popover>
              <PopoverTrigger
                aria-label="Provider and model"
                render={<InputGroupButton />}
              >
                <span className="model-name">
                  {model || (provider === "codex" ? "Codex" : "Claude")}
                </span>
                <ChevronDown />
              </PopoverTrigger>
              <PopoverContent side="top" align="end" className="popup">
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
                  <InputGroupInput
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
              </PopoverContent>
            </Popover>
            {busy && (
              <Button aria-label="Stop" onClick={() => send("stop_agent_turn")}>
                <Square size={14} />
              </Button>
            )}
            <InputGroupButton
              className="send"
              aria-label={busy ? "Queue message" : "Send"}
              disabled={!text.trim()}
              onClick={submit}
            >
              <ArrowUp />
            </InputGroupButton>
          </div>
        </InputGroupAddon>
      </InputGroup>
    </main>
  );
}
createRoot(document.getElementById("root")).render(<App />);
