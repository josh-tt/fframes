"""Create local-only reference outputs. Pass a scratch directory and optional audio paths."""
from pathlib import Path
import sys
import numpy as np
import torch
from jit_mpe import load
from jit_mpe.infer import estimate, read_audio

root = Path(sys.argv[1])
torch.set_num_threads(1)
s = load("S", 1)
def fixture(name, audio):
    x = np.array(audio, dtype='<f4')
    x.tofile(root / (name + '.pcm'))
    with torch.no_grad():
        _, f = estimate(x, s)
    cells = np.zeros((len(f), 88), dtype='i1')
    i, j = np.where(f > 0)
    m = 69 + 12*np.log2(f[i,j]/440)
    cells[i, np.rint(m).astype(int)-21] = 10 + np.rint((m-np.rint(m))*5).astype(int)
    cells.tofile(root / (name + '.ref'))
    print(name,len(f),len(i))

t = np.arange(44100)/44100
def chord(notes):
    return sum(.14*np.sin(t*2*np.pi*440*2**((m-69)/12))*np.exp(-t) for m in notes)
fixture('triads', np.concatenate([chord(a) for a in [[60,64,67],[57,60,64,67],[53,57,60,64],[55,59,62,65],[62,65,69],[69.2],[48],[48]]]))
fixture('silence', t*0)
for path in sys.argv[2:]:
    fixture(Path(path).stem,read_audio(path))
