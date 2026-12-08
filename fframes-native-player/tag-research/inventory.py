"""Read local catalog metadata only. Emit aggregate counts without paths or sample names."""
import argparse
import csv
import json
import sqlite3
from collections import Counter, defaultdict
from contextlib import closing
from pathlib import Path

HOME = Path.home() / "Library/Application Support"
HERE = Path(__file__).resolve().parent


def reader(path):
    return closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True))


def ni(path):
    groups = defaultdict(set)
    modes = defaultdict(set)
    with reader(path) as db:
        db.execute("BEGIN")
        wav = dict(db.execute("SELECT id,file_name FROM k_sound_info WHERE lower(file_ext)='wav'"))
        for i, a, b, c in db.execute("""
            SELECT t.sound_info_id,c.category,c.subcategory,c.subsubcategory
            FROM k_sound_info_category t JOIN k_category c ON c.id=t.category_id
        """):
            if i in wav:
                groups[wav[i]].add(" > ".join(x for x in (a, b, c) if x))
        for i, name in db.execute("""
            SELECT t.sound_info_id,m.name FROM k_sound_info_mode t JOIN k_mode m ON m.id=t.mode_id
        """):
            if i in wav:
                modes[wav[i]].add(name)
    paths = set(wav.values())
    assert None not in paths and "" not in paths
    return paths, groups, modes


def logic(path, library):
    terms = Counter()
    coverage = Counter()
    with reader(path) as db:
        for (data,) in db.execute("SELECT data FROM records WHERE library=?", (library,)):
            coverage["records"] += 1
            apple = (json.loads(data).get("audio_file_metadata") or {}).get("apple") or {}
            fields = apple.get("loop_properties") or {}
            for key in ("category", "subcategory", "genre"):
                if fields.get(key):
                    coverage[key] += 1
                    terms["Loop " + key, fields[key]] += 1
            descriptors = set(apple.get("descriptors") or [])
            coverage["descriptors"] += bool(descriptors)
            for label in descriptors:
                terms["Loop descriptor", label] += 1
            grouped = apple.get("tag_groups") or {}
            coverage["grouped"] += bool(grouped)
            for group, tags in grouped.items():
                if group in {"Maintenance", "PlugIns", "Artist", "Soundpack"}:
                    continue
                for label in {t["label"] for t in tags}:
                    terms[group, label] += 1
    return terms, coverage


def write(name, header, rows):
    with name.open("w", newline="", encoding="utf-8") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(header)
        writer.writerows(rows)


def main(args):
    args.out.mkdir(parents=True, exist_ok=True)
    battery = ni(args.battery)
    maschine = ni(args.maschine)
    both = [battery[0] | maschine[0]]
    for a, b in zip(battery[1:], maschine[1:]):
        both.append({p: a.get(p, set()) | b.get(p, set()) for p in a.keys() | b.keys()})
    rows = []
    for name, (paths, cats, modes) in zip(("Battery 4", "Maschine 2", "Union"), (battery, maschine, both)):
        print(name, len(paths), len(cats), len(modes), len(cats.keys() & modes.keys()))
    print("Shared paths", len(battery[0] & maschine[0]))
    for i, field in enumerate(("Category", "Mode"), 1):
        counts = [Counter(label for values in src[i].values() for label in values)
                  for src in (battery, maschine, both)]
        print(field, *(len(x) for x in counts))
        for label in sorted(counts[-1]):
            rows.append([field, label, *(c[label] for c in counts)])
    write(args.out / "ni-terms.csv", ["field", "term", "battery_paths", "maschine_paths", "union_paths"], rows)
    terms, coverage = logic(args.logic, args.library)
    print("Logic", dict(coverage))
    assert coverage["records"], "Select the Logic library ID from list-libraries"
    write(args.out / "logic-terms.csv", ["field", "term", "records"],
          ((field, term, n) for (field, term), n in sorted(terms.items())))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key, name in (("battery", "Battery 4"), ("maschine", "Maschine 2")):
        parser.add_argument("--" + key, type=Path, default=HOME / "Native Instruments" / name / "komplete.db3")
    parser.add_argument("--logic", type=Path, default=HOME / "fframes Projects/audio-file-metadata.sqlite")
    parser.add_argument("--library", required=True, help="Registered Logic library ID")
    parser.add_argument("--out", type=Path, default=HERE)
    args = parser.parse_args()
    main(args)
