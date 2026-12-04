"""Build a standalone listening report from live analysis readback.
Usage: library_analysis_demo.py PLAYER OUTPUT.html LIBRARY_ID RELPATH [LIBRARY_ID RELPATH ...]
FFmpeg is only used to embed a browser-playable audition copy.
"""
import base64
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

roots = {lib['id']: Path(lib['root']) for lib in read('list-libraries')['libraries']}
cards = []
for lib, path in zip(pairs[::2], pairs[1::2]):
    record = read('get-library-sample-analysis', lib, path)
    if record['audio_file_analysis_status'] != 'ready' or record['analysis_version'] != 4:
        sys.exit(f'{path}: current analysis is not ready')
    meta = read('get-library-sample-metadata', lib, path)
    pcm = subprocess.check_output(['ffmpeg','-v','error','-i',str(roots[lib]/path),'-map','0:a:0','-ar','44100','-ac','2','-f','s16le','-'])
    # A seekable WAV with a known frame count also works from a local HTML file.
    import io, wave
    buf = io.BytesIO()
    with wave.open(buf,'wb') as w:
        w.setparams((2,2,44100,0,'NONE','')); w.writeframes(pcm)
    wav=base64.b64encode(buf.getvalue()).decode()
    data=json.dumps(record,allow_nan=False).replace('<','\\u003c')
    cards.append(f'''<article><h2>{html.escape(Path(path).name)}</h2>
<audio controls preload="metadata" src="data:audio/wav;base64,{wav}"></audio>
<p class="overview"></p><p class="estimate"></p><label>Measurement <select></select></label> <button>Audition selection</button>
<p class="bounds"></p><section></section><details><summary>File metadata and source properties</summary><pre>{html.escape(json.dumps(meta,indent=2))}</pre></details>
<details><summary>Exact live analysis record</summary><pre>{html.escape(json.dumps(record,indent=2))}</pre></details>
<script type="application/json">{data}</script></article>''')

template="""<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Listen to the library analysis</title><style>
*{box-sizing:border-box}body{font:16px system-ui;margin:auto;padding:3vw;max-width:1150px;background:#142122;color:#edf4ed}article,aside{margin:1rem 0;padding:1.2rem;background:#233435;border-radius:12px}audio{width:min(100%,40rem)}select,button{font:inherit;padding:.4em;color:inherit;background:#30484a;border:1px solid #709392;border-radius:6px}section{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,290px),1fr));gap:.7rem}h3{text-transform:capitalize;color:#ade5c5}th,td{text-align:left;padding:.3em;vertical-align:top;border-bottom:1px solid #435655;font-size:.84rem}th{font-weight:normal}td{font-variant-numeric:tabular-nums}summary{cursor:pointer;padding:.4em 0}pre{max-height:45vh;overflow:auto}h2{overflow-wrap:anywhere}.bars{display:flex;align-items:end;height:35px;gap:1px;min-width:90px}.bars i{background:#8ad7b3;flex:1}small{color:#bad0cb}
</style><h1>Listen to the library analysis</h1><p>Analysis v4 uses FluCoMa’s native MFCC, Chroma and SpectralShape clients. Chroma starts at A. Spectral flatness and crest are in dB.</p><p>Select a detected hit to inspect and audition the audio up to the next attack. Use the audio player to hear the whole file in context. Slice numbers start at 1 in the demo.</p>"""
script="""
<script>
let ctx,source;
function stop(){if(source){source.stop();source=null}}
for(const card of document.querySelectorAll('article')){
 const record=JSON.parse(card.querySelector('script').textContent),d=record.audio_file_analysis,
 sel=card.querySelector('select'),audio=card.querySelector('audio'),duration=d.families.timing.duration_seconds;
 let buffer;
 card.querySelector('.overview').textContent=d.slices.length+' detected hits across '+duration.toFixed(3)+' s';
 const est=record.musical_estimate;
 card.querySelector('.estimate').textContent=est?'Experimental whole-file key · '+(est.likely_musical_key||'Unknown')+' · '+(est.reason||est.input||est.estimator):'Whole-file key estimate pending';
 sel.add(new Option('Whole file',''));for(const s of d.slices)sel.add(new Option('Hit '+(s.index+1)+' · '+s.start_seconds.toFixed(3)+' s',s.index));
 function draw(){
 const s=sel.value===''?null:d.slices[+sel.value];card.querySelector('.bounds').textContent=s?'Source '+s.start_seconds.toFixed(4)+' – '+s.end_seconds.toFixed(4)+' s':'Whole-file averages';
 const section=card.querySelector('section');section.replaceChildren();
 for(const [family,fields] of Object.entries(s?s.families:d.families)){
 const group=document.createElement('div'),h=document.createElement('h3'),t=document.createElement('table');h.textContent=family;group.append(h,t);section.append(group);
 for(const [field,v] of Object.entries(fields)){
 if(field==='onset_seconds')continue;
 const row=t.insertRow(),name=document.createElement('th');name.textContent=field.replaceAll('_',' ');row.append(name);const val=row.insertCell();
 if(Array.isArray(v)){
 const bars=document.createElement('div');bars.className='bars';const max=Math.max(...v.map(Math.abs),1e-12);v.forEach((x,i)=>{const b=document.createElement('i');b.style.height=(100*Math.abs(x)/max)+'%';b.title=(field==='chroma'?['A','A♯','B','C','C♯','D','D♯','E','F','F♯','G','G♯'][i]:i)+' · '+x;bars.append(b)});const det=document.createElement('details'),sum=document.createElement('summary');sum.textContent=v.length+' values';det.append(sum,document.createTextNode(v.map(x=>Number(x.toPrecision(4))).join(', ')));val.append(bars,det)
 }else val.textContent=v==null?'Insufficient evidence':(typeof v==='number'?Number(v.toPrecision(5)):v);
 }}}
 sel.onchange=()=>{stop();draw()};draw();
 card.querySelector('button').onclick=async()=>{ctx??=new AudioContext();await ctx.resume();for(const a of document.querySelectorAll('audio'))a.pause();if(!buffer){const bytes=Uint8Array.from(atob(audio.src.split(',')[1]),c=>c.charCodeAt(0));buffer=await ctx.decodeAudioData(bytes.buffer)}stop();const s=sel.value===''?null:d.slices[+sel.value];source=ctx.createBufferSource();source.buffer=buffer;source.connect(ctx.destination);source.start(0,s?s.start_seconds:0,s?s.end_seconds-s.start_seconds:buffer.duration)};
 audio.onplay=stop;
}
</script></html>"""
Path(output).write_text(template+''.join(cards)+'<aside><details><summary>Supported and reserved analysis capabilities</summary><pre>'+html.escape(json.dumps(read('get-library-analysis-capabilities'),indent=2))+'</pre></details></aside>'+script)
