"""Development only. PYTHONPATH must point to Frieve-A/jit-mpe at
08bbd5acbb223962895f847a86c2d47a36179896. Use torch 2.8 legacy ONNX export.
"""
from pathlib import Path
import torch
from jit_mpe import load

system = load("S", 1)
assert system.heads["full"] == 8
model = system.model
initial = model.init_state()
states = initial["conv"] + [initial["h"]]
sizes = [s.numel() for s in states]


class Stream(torch.nn.Module):
    def __init__(self):
        super().__init__()
        self.model = model
        self.register_buffer("bias", system.bias.float())

    def forward(self, features, memory):
        *conv, h = [part.view_as(s) for part, s in zip(memory.split(sizes), states)]
        z, conv = self.model.encoder(features, conv)
        z, h = self.model.gru(z, h)
        logits = self.model.presence(z.transpose(0, 1)) + self.model.presence_bias + self.bias
        return logits[:, :, [0, 4]], torch.cat([x.flatten() for x in conv + [h]])


with torch.no_grad():
    torch.onnx.export(Stream().eval(), (torch.zeros(1,32,2,300), torch.zeros(sum(sizes))),
                      Path(__file__).with_name("s1.onnx"), input_names=["features","memory"],
                      output_names=["logits","next"], opset_version=17, dynamo=False)
    print("memory", sum(sizes))
