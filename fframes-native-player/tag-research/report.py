"""Summarise the disposable tag_eval database using positive Logic evidence only."""
import collections, csv, json, pathlib, sqlite3, sys
root = pathlib.Path(__file__).parent
db = sqlite3.connect(sys.argv[1])
meta = sqlite3.connect(pathlib.Path(sys.argv[2]).as_uri() + "?mode=ro", uri=True)
mapping = {(r["field"], r["source_term"]): r["proposed_ids"].split(";")
           for r in csv.DictReader((root/"crosswalk.csv").open()) if r["catalog"] == "Logic"}
seen = collections.defaultdict(set)
for path, stamp, raw in meta.execute("SELECT path,stamp,json_extract(data,'$.audio_file_metadata.apple') FROM records WHERE library=?", (sys.argv[3],)):
    a = json.loads(raw or "{}") or {}
    lp = a.get("loop_properties") or {}
    fields = [("Loop "+k, lp.get(k)) for k in ("category","subcategory")]
    for k, vals in (a.get("tag_groups") or {}).items():
        fields.extend((k, v.get("label")) for v in vals)
    for key in fields:
        for tag in mapping.get(key, []):
            seen[tag.strip()].add((path, stamp))
out = csv.writer(sys.stdout, lineterminator="\n")
out.writerow(["id","authored_clues","single_predictions","single_overlap","mean_predictions","mean_overlap"])
pred = collections.defaultdict(set)
for p,s,single,t in db.execute("SELECT path,stamp,single,term FROM predictions"):
    pred[t,single].add((p,s))
for t in json.loads((root/"pilot-v1.json").read_text()):
    if t["prompts"]:
        k=t["id"]
        out.writerow([k,len(seen[k]),*[n for i in [1,0] for n in (len(pred[k,i]),len(pred[k,i]&seen[k]))]])
