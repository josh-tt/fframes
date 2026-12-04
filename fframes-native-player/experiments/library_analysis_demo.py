"""Make a local listening report from the open app. No analysis is done in Python.
Usage: library_analysis_demo.py PLAYER OUTPUT.html LIBRARY_ID RELPATH [LIBRARY_ID RELPATH ...]
"""
import html
import json
from pathlib import Path
import subprocess
import sys

player, output, *pairs = sys.argv[1:]
if not pairs or len(pairs) % 2:
    sys.exit(__doc__)
def read(*args):
    return json.loads(subprocess.check_output([player, 'session', *args]))
esc = html.escape
roots = {lib['id']: Path(lib['root']) for lib in read('list-libraries')['libraries']}
cards = []
for lib, path in zip(pairs[::2], pairs[1::2]):
    record = read('get-library-sample-analysis', lib, path)
    if record['audio_file_analysis_status'] != 'ready':
        sys.exit(f'{path}: {record["audio_file_analysis_status"]}')
    meta = read('get-library-sample-metadata', lib, path)
    data = record['audio_file_analysis']
    summary = data['summary']
    duration = summary['duration_seconds']
    marks = ''.join(f'<line x1="{t/duration*1000:.3f}" x2="{t/duration*1000:.3f}" y1="0" y2="40"/>' for t in data['onset_seconds'])
    rows = ''.join(f'<tr><th>{esc(k)}</th><td>{v:.4g}</td></tr>' if isinstance(v,(int,float)) else f'<tr><th>{esc(k)}</th><td>Unavailable</td></tr>' for k,v in summary.items())
    cards.append(f"""<article><h2>{esc(Path(path).name)}</h2><audio controls preload="none" src="{esc((roots[lib]/path).as_uri())}"></audio>
<p>Detected attacks across {duration:.2f} seconds</p><svg viewBox="0 0 1000 40" preserveAspectRatio="none" aria-label="Onset positions">{marks}</svg>
<table>{rows}</table><details><summary>All measured fields and onset times</summary><pre>{esc(json.dumps(record,indent=2))}</pre></details>
<details><summary>Authored metadata and source format</summary><pre>{esc(json.dumps(meta,indent=2))}</pre></details></article>""")
Path(output).write_text("""<!doctype html><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>Library analysis listening demo</title><style>
*{box-sizing:border-box}body{font:16px system-ui;margin:3vw;background:#172123;color:#e2edea}main{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,350px),1fr));gap:1rem}article{background:#243234;padding:1.25rem;border-radius:12px;min-width:0}h2{font-size:1.1rem;overflow-wrap:anywhere}svg,audio,table{width:100%}svg{height:42px;background:#182728;stroke:#98dcc8}table{font-size:.85rem;border-collapse:collapse;margin:1em 0}td,th{padding:.3em;border-bottom:1px solid #425556}th{text-align:left;font-weight:400}td{text-align:right;font-variant-numeric:tabular-nums}pre{overflow:auto}summary{cursor:pointer;padding:.4em 0}</style>
<h1>Library analysis listening demo</h1><p>Play each original file and compare its measured attacks, spectrum and pitch. Expand either record to see exactly what the AI receives.</p><main>"""+''.join(cards)+'</main>')
