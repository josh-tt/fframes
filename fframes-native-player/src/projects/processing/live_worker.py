# Executed after pedalboard_worker definitions inside the isolated helper.
def live_loop(req):
    import threading, sys, os, sounddevice as sd
    from bisect import bisect_right
    with AudioFile("input.wav") as src:
        audio = src.read(src.frames)
    if audio.shape[0] == 1:
        audio = np.repeat(audio, 2, axis=0)
    recipe = req["recipe"]
    stages = [recipe] + recipe.get("effects", [])
    engines = [open_plugin(path) for path in req["paths"]]
    if any(info["instrument"] for _, info, _ in engines):
        raise ValueError("Live audition requires an audio effect chain")
    if Path("initial.bin").exists():
        previous = req.get("previous_effects") or []
        if previous:
            with zipfile.ZipFile("initial.bin") as patches:
                old = {s["id"]: s["plugin"] for s in previous}
                states = [patches.read("source")] + [patches.read("fx/"+s["id"]) if old.get(s["id"]) == s["plugin"] else None for s in stages[1:]]
        else:
            states = [Path("initial.bin").read_bytes()]
        for (plugin, _, _), state, path in zip(engines, states, req["paths"]):
            if state and not path.startswith("builtin/"):
                plugin.raw_state = state
    handles = [getattr(p,"parameters",{}) for p,_,_ in engines]
    applied = [{} for _ in engines]
    defaults = [({k: p.parameters[k].raw_value for k in keys} if not path.startswith("builtin/") else keys) for (p,_,keys),path in zip(engines,req["paths"])]
    latest = [recipe]
    def receive():
        try:
            for line in sys.stdin:
                latest[0] = json.loads(line)
        finally:
            latest[0] = None
    threading.Thread(target=receive, daemon=True).start()
    prior = None
    written = underflows = changes = 0
    diagnostics = bool(os.environ.get("FFRAMES_LIVE_DIAGNOSTICS"))
    peak = 0.0
    at = 0
    block = 256
    with sd.OutputStream(samplerate=RATE, channels=2, dtype="float32", blocksize=block, latency="low") as stream:
        Path("ready").touch()
        while latest[0] is not None:
            current = latest[0]
            if current is None: break
            if current is not prior:
                changes += 1
                prior = current
                compiled = []
                for stage, base in zip([current]+current.get("effects", []), defaults):
                    lanes = {}
                    for pt in stage.get("automation", []):
                        lanes.setdefault(pt["parameter"], []).append((pt["beat"],pt["value"],pt.get("interpolation","step"),pt.get("bend",0)))
                    for pts in lanes.values(): pts.sort()
                    compiled.append((dict(base, **stage.get("parameters",{})), {k:([a[0] for a in pts],pts) for k,pts in lanes.items()}))
            n = min(block, audio.shape[1]-at)
            wave = audio[:,at:at+n]
            beat = at * current.get("tempo",120) / (60*RATE)
            for index, ((p, info, keys), (base, lanes), path) in enumerate(zip(engines, compiled,req["paths"])):
                values = dict(base)
                for k,(times,pts) in lanes.items():
                    i = bisect_right(times, beat)-1
                    if i < 0: continue
                    t,v,mode,bend = pts[i]
                    if i+1<len(pts):
                        end,w,_,_ = pts[i+1]
                        v += (w-v)*curve_weight((beat-t)/(end-t),mode,bend)
                    values[k] = v
                for k,v in values.items():
                    if abs(applied[index].get(k, -2)-v)>1e-6:
                        if path.startswith("builtin/"): setattr(p,k,v)
                        else: handles[index][k].raw_value = v
                        applied[index][k] = v
                wave = p(wave,RATE,reset=False)
                if wave.shape[1]<n: wave=np.pad(wave,((0,0),(n-wave.shape[1],0)))
            if not np.isfinite(wave).all(): raise ValueError("Nonfinite plug-in output")
            underflows += int(stream.write(np.ascontiguousarray(np.clip(wave.T,-1,1),dtype=np.float32)))
            if diagnostics: peak=max(peak,float(np.abs(wave).max()))
            written+=n
            if diagnostics and written//24000 != (written-n)//24000:
                Path("meter.tmp").write_text(json.dumps(dict(frames=written,peak=peak,underflows=underflows,settings_received=changes)))
                Path("meter.tmp").replace("meter.json");peak=0.
            at = (at+n)%audio.shape[1]
