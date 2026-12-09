import { useState } from "react";
import { Brain, ChevronDown, Check, Gauge, X } from "lucide-react";
import { InputGroupButton, InputGroupInput } from "@/components/ui/input-group";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

const providers = { codex: "Codex", claude: "Claude" };
const label = value =>
  ({ xhigh: "Extra high", ultrafast: "Ultrafast" })[value] ||
  value.charAt(0).toUpperCase() + value.slice(1);

function Selector({ name, current, value, onChange, icon: Icon, children }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={<InputGroupButton size="sm" variant="outline" className={Icon ? "model-option" : "min-w-0 shrink"} />}
        aria-label={name + ", " + current}
        title={name + " · " + current}
      >
        {Icon && <Icon className="option-icon" />}
        <span className="truncate full-choice">{current}</span>
        {!Icon && <span className="truncate compact-choice">{current.replace(/^GPT-([0-9.]+)[ -]/, "$1 ")}</span>}
        <ChevronDown />
      </DropdownMenuTrigger>
      <DropdownMenuContent
        side="top"
        align="start"
        className="w-52 max-w-[calc(100vw-1rem)]"
      >
        <DropdownMenuRadioGroup value={value} onValueChange={onChange}>
          {children}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function Choice({ value, children }) {
  return (
    <DropdownMenuRadioItem value={value} closeOnClick>
      {children}
    </DropdownMenuRadioItem>
  );
}

export function ModelSelector({ models, selection, onChange }) {
  const [custom, setCustom] = useState(null);
  const { provider, model, effort, speed } = selection;
  const selected = models.find(m => m.provider === provider && m.id === model);
  function choose(nextProvider, id) {
    setCustom(null);
    if (nextProvider !== provider || id !== model)
      onChange({
        provider: nextProvider,
        model: id,
        effort: null,
        speed: null,
      });
  }
  if (custom) {
    const apply = () =>
      custom.id.trim() && choose(custom.provider, custom.id.trim());
    return (
      <div className="model-controls flex min-w-0 items-center gap-1">
        <InputGroupInput
          autoFocus
          aria-label="Custom model ID"
          placeholder={providers[custom.provider] + " model ID"}
          value={custom.id}
          onChange={e => setCustom({ ...custom, id: e.target.value })}
          onKeyDown={e => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === "Enter") {
              e.preventDefault();
              apply();
            }
            if (e.key === "Escape") setCustom(null);
          }}
        />
        <InputGroupButton
          aria-label="Apply model"
          disabled={!custom.id.trim()}
          onClick={apply}
        >
          <Check />
        </InputGroupButton>
        <InputGroupButton
          aria-label="Cancel model change"
          onClick={() => setCustom(null)}
        >
          <X />
        </InputGroupButton>
      </div>
    );
  }
  return (
    <div className="model-controls flex min-w-0 items-center gap-1">
      <Selector
        name="Provider and model"
        current={selected?.label || model || providers[provider]}
        value={provider + ":" + model}
        onChange={key => {
          const split = key.indexOf(":");
          choose(key.slice(0, split), key.slice(split + 1));
        }}
      >
        {Object.entries(providers).map(([p, title], index) => (
          <DropdownMenuGroup key={p}>
            {index > 0 && <DropdownMenuSeparator />}
            <DropdownMenuLabel>{title}</DropdownMenuLabel>
            <Choice value={p + ":"}>{title} default</Choice>
            {models
              .filter(m => m.provider === p)
              .map(m => (
                <Choice key={m.id} value={p + ":" + m.id}>
                  {m.label}
                </Choice>
              ))}
            {provider === p && model && !selected && (
              <Choice value={p + ":" + model}>
                <span className="truncate">{model}</span>
              </Choice>
            )}
            <DropdownMenuItem
              onClick={() =>
                setCustom({ provider: p, id: provider === p ? model : "" })
              }
            >
              Custom {title} model…
            </DropdownMenuItem>
          </DropdownMenuGroup>
        ))}
      </Selector>
      {!!selected?.efforts.length && (
        <Selector
          icon={Brain}
          name="Reasoning effort"
          current={label(effort || "default")}
          value={effort || "default"}
          onChange={v =>
            onChange({ ...selection, effort: v === "default" ? null : v })
          }
        >
          <DropdownMenuGroup>
            <DropdownMenuLabel>Reasoning effort</DropdownMenuLabel>
            <Choice value="default">
              Default
              {selected.default_effort &&
                " (" + label(selected.default_effort) + ")"}
            </Choice>
            {selected.efforts.map(e => (
              <Choice key={e} value={e}>
                {label(e)}
              </Choice>
            ))}
          </DropdownMenuGroup>
        </Selector>
      )}
      {!!selected?.speeds.length && (
        <Selector
          icon={Gauge}
          name="Speed"
          current={label(speed || "standard")}
          value={speed || "standard"}
          onChange={v =>
            onChange({ ...selection, speed: v === "standard" ? null : v })
          }
        >
          <DropdownMenuGroup>
            <DropdownMenuLabel>Speed</DropdownMenuLabel>
            <Choice value="standard">Standard</Choice>
            {selected.speeds.map(s => (
              <Choice key={s} value={s}>
                {label(s)}
              </Choice>
            ))}
          </DropdownMenuGroup>
          <p className="px-2 py-1 text-xs text-muted-foreground">
            Faster speeds may use more credits.
          </p>
        </Selector>
      )}
    </div>
  );
}
