"""Generate the Agent command reference. Requires Python 3.11+, no app/runtime dependency."""
import argparse
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "AGENT_TOOL_AUDIT.toml"
DOC = SOURCE.with_suffix(".md")
DISPOSITIONS = {"Partial", "Available", "Missing", "Explicit live", "Keep out"}


def mapping(row, mode):
    return row.get("both", row.get(mode))


def load():
    catalog = tomllib.loads(SOURCE.read_text(encoding="utf-8"))
    if catalog["version"] != 1:
        raise ValueError("Unsupported catalog version")
    seen = set()
    for section in ("command", "provider_only"):
        for row in catalog[section]:
            name = row["name"]
            allowed = {"name", "domain", "note", "both", "plan", "edit"}
            if section == "command":
                allowed.add("disposition")
            if row.keys() - allowed or (section, name) in seen:
                raise ValueError(f"Unknown field or duplicate entry for {name}")
            seen.add((section, name))
            if not row["note"].strip() or row["domain"] not in catalog["domains"]:
                raise ValueError(f"Missing rationale or undefined domain for {name}")
            if "both" in row and ("edit" in row or "plan" in row):
                raise ValueError(f"Ambiguous mode mapping for {name}")
            for mode in ("plan", "edit"):
                m = mapping(row, mode)
                if m is not None and (set(m) != {"tool", "args"} or not isinstance(m["args"], dict)):
                    raise ValueError(f"Invalid {mode} mapping for {name}")
            if section == "command":
                status = row["disposition"]
                if status not in DISPOSITIONS or bool(mapping(row, "edit")) != (status in {"Available","Partial"}):
                    raise ValueError(f"Invalid disposition or missing mapping for {name}")
    return catalog


def label(m):
    return f"`{m['tool']}`" if m else "—"


def render(c):
    lines = [
        "# Agent access to native session commands", "",
        "<!-- Generated from AGENT_TOOL_AUDIT.toml by tools/command_catalog.py. -->", "",
        "Edit [the TOML catalog](AGENT_TOOL_AUDIT.toml), then run `python3 fframes-native-player/tools/command_catalog.py` from the repository root. CI checks the document and validates each example call against the schema advertised by that mode. Sample IDs and argument values in the TOML are test fixtures. The catalog describes access. Changing it grants no permissions.", "",
        "Each command belongs to one domain according to what it controls. Domain does not determine permissions or undo. A dash means that mode cannot call a corresponding tool. Plan can inspect Edit schemas for feasibility without executing edits.", "",
        "**Available** means covered. **Partial** identifies a narrower mapping. **Missing** recommends adding a capability. **Explicit live** recommends a future action only when requested because it immediately changes playback, transport or selection. **Keep out** recommends leaving the operation with the host or user. Recommendations are separate from callable tools.", "",
        "## Domains", "", "| Domain | Responsibility |", "|---|---|",
    ]
    for domain, definition in c["domains"].items():
        lines.append(f"| {domain} | {definition} |")
    for domain in c["domains"]:
        lines.extend(["", f"## {domain.title()}", "", "| Native command | Plan tool | Edit tool | Disposition | Scope or next step |", "|---|---|---|---|---|"])
        for r in c["command"]:
            if r["domain"] == domain:
                edit = mapping(r,"edit")
                name = label(edit)
                if edit and "property" in edit["args"] and r["name"] != "set-region-property":
                    name += f" (`{edit['args']['property']}`)"
                lines.append(f"| `{r['name']}` | {label(mapping(r,'plan'))} | {name} | {r['disposition']} | {r['note']} |")
    lines.extend(["", "## Additional provider operations", "", "| Domain | Plan tool | Edit tool | Purpose |", "|---|---|---|---|"])
    for r in c["provider_only"]:
        lines.append(f"| {r['domain']} | {label(mapping(r,'plan'))} | {label(mapping(r,'edit'))} | {r['note']} |")
    return "\n".join(lines)+"\n"


def validate_advertised(c, mode, tools):
    # Only CI and verification use this dependency. Rendering docs is stdlib-only.
    from jsonschema import Draft202012Validator
    actual = {t["name"]: t["inputSchema"] for t in tools}
    used = set()
    for row in c["command"] + c["provider_only"]:
        m = mapping(row, mode)
        if m is None:
            continue
        name = m["tool"]
        if name not in actual:
            raise ValueError(f"{row['name']}: {name} is not advertised in {mode}")
        schema = actual[name]
        Draft202012Validator.check_schema(schema)
        errors = list(Draft202012Validator(schema).iter_errors(m["args"]))
        if errors:
            raise ValueError(f"{row['name']} → {mode}.{name}: {errors[0].message}")
        used.add(name)
    if used != actual.keys():
        raise ValueError(f"Unclassified {mode} tools: {actual.keys()-used}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    content = render(load())
    if args.check:
        if content != DOC.read_text(encoding="utf-8"):
            raise SystemExit("Stale AGENT_TOOL_AUDIT.md. Run tools/command_catalog.py.")
    else:
        DOC.write_bytes(content.encode("utf-8"))
