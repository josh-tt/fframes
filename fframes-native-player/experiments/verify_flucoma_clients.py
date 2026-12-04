"""Compare a v4 session JSON against official FluCoMa CLI means, file and every slice.
Usage: verify_flucoma_clients.py CLI_BIN_DIR COOH_STEREO_44100_WAV SESSION_JSON
"""
import json
import math
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

cli, source, session = map(Path, sys.argv[1:])
record = json.loads(session.read_text())
assert record['analysis_version'] == 4 and record['audio_file_analysis_status'] == 'ready'
data = record['audio_file_analysis']
shapes = ['mean_centroid_hz','mean_spread_hz','mean_skewness','mean_kurtosis','mean_rolloff95_hz','mean_flatness_db','mean_crest_db']
worst = dict.fromkeys(['mfcc','chroma','spectralshape'], 0.)
checks = 0

def feature_frames(path, width):
    buf = path.read_bytes()
    assert buf[:4] == b'RIFF' and buf[8:12] == b'WAVE'
    pos = 12
    while pos+8 <= len(buf):
        tag, length = struct.unpack_from('<4sI',buf,pos)
        pos += 8
        if tag == b'fmt ':
            fmt, chans, _, _, _, bits = struct.unpack_from('<HHIIHH',buf,pos)
            assert chans == width and bits == 32 and (fmt == 3 or (fmt == 65534 and struct.unpack_from('<H',buf,pos+24)[0] == 3))
        if tag == b'data':
            return list(struct.iter_unpack('<'+'f'*width,buf[pos:pos+length]))
        pos += length + length%2
    raise ValueError('No descriptor data')

with tempfile.TemporaryDirectory() as tmp:
    tmp=Path(tmp)
    mono=tmp/'reference.wav'
    subprocess.run(['ffmpeg','-nostdin','-v','error','-i',source,'-af','pan=mono|c0=0.5*c0+0.5*c1','-ar','44100','-c:a','pcm_f32le',mono],check=True)
    ranges = [(0,round(data['families']['timing']['duration_seconds']*44100),data['families'])]
    ranges += [(round(s['start_seconds']*44100),round(s['end_seconds']*44100),s['families']) for s in data['slices']]
    for idx,(start,end,f) in enumerate(ranges):
        for name,expected,opts in [
            ('mfcc',f['timbre']['mean_mfcc'],[]),('chroma',f['pitch']['chroma'],['-normalize','1']),
            ('spectralshape',[f['timbre'][k] for k in shapes],[])]:
            out=tmp/'features.wav'
            out.unlink(missing_ok=True)
            cmd=[cli/('fluid-'+name),'-source',mono,'-startframe',str(start),'-numframes',str(end-start),'-features',out,'-padding','1','-fftsettings','1024','256','1024','1024',*opts]
            res=subprocess.run(cmd,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,check=True)
            if not out.exists(): raise RuntimeError(res.stdout.decode())
            frames=feature_frames(out,len(expected))
            assert len(frames)==1+(end-start)//256,(name,idx,len(frames))
            for col,(x,y) in enumerate(zip(expected,(math.fsum(ch)/len(frames) for ch in zip(*frames)))):
                delta=abs(x-y);worst[name]=max(worst[name],delta)
                if not math.isclose(x,y,rel_tol=2e-5,abs_tol=2e-5):
                    raise AssertionError((name,idx,col,x,y,delta))
                checks+=1
print(json.dumps({'source':source.name,'slices':len(ranges)-1,'scalar_means_checked':checks,'maximum_absolute_difference':worst},indent=2))
