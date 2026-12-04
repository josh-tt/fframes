"""Generate labeled fixtures for a disposable library. Usage: tonal_fixtures.py NEW_FOLDER. Requires numpy and soundfile for fixture generation only."""
import tempfile, numpy as np, soundfile as sf
from pathlib import Path
import sys,json
folder=Path(sys.argv[1]);folder.mkdir(parents=True,exist_ok=False);sr=44100;labels=[]
def save(name,x,label,partition):
 sf.write(folder/(name+'.wav'),x,sr,subtype='PCM_16');labels.append((name,label,partition))
names='C Db D Eb E F F# G Ab A Bb B'.split()
for root in range(12):
 part='development' if root%2==0 else 'held-out'
 for mode in ['major','minor']:
  third=4 if mode=='major' else 3;six=9 if mode=='major' else 8
  # Two different registers, rhythms, contours and harmonic spectra for development and validation.
  contour=[0,4,7,12,7,4,2,7,0,5,9,5,7,11,2,0] if root%2==0 else [0,7,4,0,5,9,12,7,2,11,7,4,2,7,0,0]
  chunks=[]
  for k,n in enumerate(contour):
   n={4:third,9:six,11:10 if mode=='minor' else 11}.get(n,n)
   N=int((.22 if root%2==0 else [.14,.19,.27,.35][k%4])*sr);t=np.arange(N)/sr;ph=2*np.pi*440*2**((48+root+n+(12 if root%2 else 0)-69)/12)*t
   envelope=np.minimum(np.minimum(t/.008,(N/sr-t)/.02),1)
   chunks.append(.36*envelope*(np.sin(ph)+(.15 if root%2 else .26)*np.sin(2*ph)+.09*np.sin(3*ph)))
  save(str(root)+mode,np.concatenate(chunks),names[root]+' '+mode,part)
t=np.arange(3*sr)/sr;save('single',.35*np.sin(2*np.pi*220*t),None,'held-out');save('silence',t*0,None,'held-out')
rn=np.random.default_rng(12);save('drums',rn.normal(0,.15,t.size)*np.exp(-22*(t%.31)),None,'held-out')
save('ambiguous',np.concatenate([.26*np.sin(2*np.pi*220*2**(n/12)*np.arange(sr//5)/sr) for n in range(12)]*2),None,'held-out')
(folder/"labels.json").write_text(json.dumps(labels,indent=2))
