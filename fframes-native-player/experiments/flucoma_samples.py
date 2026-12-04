"""Offline evaluation only. Requires NumPy, FFmpeg and the FluCoMa CLI 1.0.10.

Usage: python3 flucoma_samples.py FLUCOMA_BIN COOH_ROOT RDAM_ROOT NEW_OUTPUT_DIR
No catalog, source sample, or song edits. Generated audio stays in the output directory.
"""
import json
import subprocess as sp
import sys
import tempfile
import wave
from pathlib import Path

import numpy as np

tools, cooh, rdam, output = map(Path, sys.argv[1:])
output.mkdir(parents=True, exist_ok=False)
work = tempfile.TemporaryDirectory()
tmp = Path(work.name)


def run(*args):
    return sp.check_output(list(map(str, args)), stderr=sp.PIPE)


def pcm(path, sr=None, mono=True):
    args = ['-ac', '1'] if mono else []
    if sr:
        args += ['-ar', str(sr)]
    return np.frombuffer(run('ffmpeg', '-v', 'error', '-i', path, *args,
                             '-f', 'f32le', '-'), dtype='<f4')


def wav(path, x, sr):
    with wave.open(str(path), 'wb') as f:
        f.setparams((1, 2, sr, 0, 'NONE', 'not compressed'))
        f.writeframes((np.clip(x, -1, 1) * 32767).astype('<i2').tobytes())


def analyze(path, threshold=.5):
    info = json.loads(run('ffprobe', '-v', 'quiet', '-show_streams', '-of', 'json', path))
    sr = int(info['streams'][0]['sample_rate'])
    decoded = tmp / 'decoded.wav'
    run('ffmpeg','-y','-v','error','-i',path,'-map','0:a:0','-map_metadata','-1',
        '-c:a','pcm_f32le',decoded)
    cuts = tmp / 'indices.wav'
    features = tmp / 'features.wav'
    cuts.unlink(missing_ok=True)
    features.unlink(missing_ok=True)
    run(tools / 'fluid-onsetslice', '-source', decoded, '-threshold',threshold, '-indices', cuts)
    # CLI buffers store float sample offsets. Keep all returned markers, including a detected attack at zero.
    # Read floats directly: audio resampling or normalization would corrupt these data.
    def floats(p):
        import struct
        b = p.read_bytes()
        pos = 12
        while pos + 8 <= len(b):
            tag, size = struct.unpack_from('<4sI', b, pos)
            if tag == b'data':
                return np.frombuffer(b[pos+8:pos+8+size], dtype='<f4')
            pos += 8 + size + size % 2
        raise ValueError(p)
    edges = floats(cuts)
    run(tools / 'fluid-spectralshape', '-source', decoded, '-numchans', 1, '-features', features)
    frames = floats(features).reshape(-1, 7)
    assert np.isfinite(frames).all() and np.isfinite(edges).all()
    # 1.0.10 emits a single -1 for silence (no events).
    return (edges[edges >= 0].astype(float)/sr).tolist(), np.median(frames, axis=0).tolist()


def reference(x):
    # Night Carrier's 172 BPM top-12 energetic sixteenth cells, refined at 8 kHz.
    step = 60/172/4
    cells = []
    for k in range(int(len(x)/8000/step)):
        i = int(k*step*8000)
        y = x[i:i+int(step*8000)]
        j = next(iter(np.flatnonzero(abs(y) >= max(.00001, .16*max(abs(y))))), 0)
        cells.append((sum(float(v)**2 for v in y), max(0, (i+int(j)-7)/8000)))
    return [cut for _, cut in sorted(cells, reverse=True)[:12]]


def snippets(x, cuts):
    clips = []
    for t in cuts:
        y = x[round(44100*t):round(44100*t)+5292].copy()
        if len(y):
            n = min(100,len(y))
            y[-n:] *= np.linspace(1,0,n)
        clips.extend([y, np.zeros(4410)])
    return np.concatenate(clips)


loops = ['Chipbeat','Berta','Dna','In_sect','Forms','Sprunz','Grichs','Tremos']
hits = ['AnalogueMesh Snare','StormShadow Perc 16','Analogue FM Hit 1','FMSashHat',
        'Cwejman Clap','StormShadow Perc 8','ElectroTom','Small Snitch']
files = [next(cooh.rglob('*_Drums_'+n+'.wav')) for n in loops]
files += [next(rdam.rglob('TT01_'+n+'.wav')) for n in hits]
rows = []
for i, p in enumerate(files):
    cuts, shape = analyze(p)
    row = dict(file=p.name, onset_seconds=cuts, median_spectral_shape=shape)
    if i < len(loops):
        ref = reference(pcm(p,8000))
        nearest = [min(cuts, key=lambda v: abs(t-v)) for t in ref]
        row.update(reference_seconds=ref, distances_ms=[round(abs(t-v)*1000,2) for t,v in zip(ref,nearest)])
        if i == 0:
            audio = pcm(p,44100)
            wav(output/'Chipbeat cuts.wav',np.concatenate([snippets(audio,ref[:8]),np.zeros(22050),
                                                          snippets(audio,nearest[:8])]),44100)
    rows.append(row)

# Source-time check with known off-grid attacks, a quiet hit and a 29 ms flam.
positions = [.133,.384,.679,.708,1.043,1.336]
sr = 44100
x = np.zeros(2*sr)
rng = np.random.default_rng(172)
for t, gain in zip(positions,[.8,.14,.7,.5,.8,.8]):
    x[round(t*sr):round(t*sr)+700] = gain*rng.uniform(-1,1,700)*np.exp(-np.arange(700)/120)
wav(tmp/'control.wav',x,sr)
copies=[]
for name,tags in [('plain',[]),('tagged',['-metadata','BPM=172'])]:
    p=tmp/(name+'.flac')
    run('ffmpeg','-v','error','-i',tmp/'control.wav','-map_metadata','-1',*tags,p)
    copies.append(analyze(p))
    tag=json.loads(run('ffprobe','-v','quiet','-show_format','-of','json',p))['format']['tags']
    assert ('BPM' in tag) == (name=='tagged')
assert copies[0]==copies[1]
# A spectral-only nearest neighbour shortlist of the eight RDAM sounds.
v=np.array([r['median_spectral_shape'] for r in rows[len(loops):]])[:,[0,1,4,5]]
v=(v-v.mean(axis=0))/np.maximum(v.std(axis=0),1e-9)
neighbors=np.argsort(np.linalg.norm(v-v[0],axis=1))[1:4]
order=[len(loops)]+[len(loops)+int(i) for i in neighbors]
audition=[]
for i in order:
    clip=pcm(files[i],44100)[:44100]
    audition.extend([clip/max(.001,max(abs(clip)))*.75,np.zeros(11025)])
wav(output/'RDAM matches.wav',np.concatenate(audition),44100)
sensitive=analyze(tmp/'control.wav',.15)[0]
assert len(sensitive)==len(positions) and max(abs(a-b) for a,b in zip(sensitive,positions))<.012
wav(tmp/'silence.wav',np.zeros(sr),sr)
assert analyze(tmp/'silence.wav')[0] == []
report=dict(silence_onsets=[],control_at_threshold_015=sensitive,files=rows, control_expected=positions,control_detected=copies[0][0],
            tagged_control_matches_untagged=True, match_audition=[files[i].name for i in order])
(output/'results.json').write_text(json.dumps(report,indent=2,allow_nan=False))
print('Returned marker counts:', [len(r['onset_seconds']) for r in rows])
dist=np.concatenate([r['distances_ms'] for r in rows[:8]])
print('Baseline cuts within 20 ms:',sum(dist<=20),'/',len(dist),'median ms:',np.median(dist))
print('Control:',copies[0][0],'Matches:',report['match_audition'])
