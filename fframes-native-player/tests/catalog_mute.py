"""Exercise the live Agent MCP catalog, draft transaction, and undo on a disposable song."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import wave

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from command_catalog import load, validate_advertised


def run(exe, root):
    catalog = load()
    mute = next(r for r in catalog["command"] if r["name"] == "set-region-mute")
    (root/"mute.json").write_text(json.dumps(mute["edit"]["args"]), encoding="utf-8")
    song = root / "Song"
    (song/"Samples").mkdir(parents=True)
    with wave.open(str(song/"Samples/kick.wav"),"wb") as wav:
        wav.setparams((1,2,8000,0,"NONE","not compressed"))
        wav.writeframes(b"\x10\x00"*1000)
    project = song/"Project.json"
    project.write_text(json.dumps({
        "version":1,"id":"mute-test","title":"Mute catalog test","duration_seconds":2,"master_gain_db":0,
        "assets":[{"id":"asset","name":"Kick.wav","path":"Samples/kick.wav"}],
        "arrangement":{"tracks":[{"id":"track","name":"Kick","regions":[
            {"id":rid,"start":start,"duration":0.125,"sample":"asset"} for rid,start in [("hit",0),("untouched",1)]
        ]}]}
    }), encoding="utf-8")
    bindir = root/"bin"
    bindir.mkdir()
    fixture = Path(__file__).with_name("catalog_provider.cjs")
    if os.name == "nt":
        # Use the provider launcher's existing Node distribution lookup.
        shim = bindir/"node_modules/@openai/codex/bin/codex.js"
        shim.parent.mkdir(parents=True)
    else:
        shim = bindir/"codex"
    shutil.copy(fixture,shim)
    shim.chmod(0o755)
    env = dict(os.environ, FFRAMES_PROJECT_HOME=str(root/"Prefs"), FFRAMES_CATALOG_TEST=str(root),
               PATH=str(bindir)+os.pathsep+os.environ["PATH"])
    player = subprocess.Popen([exe,str(song)],env=env)
    session_id = None

    def call(*args):
        target = ["--session-id",session_id] if session_id else ["--pid",str(player.pid)]
        return json.loads(subprocess.check_output([exe,"session",*target,*args],env=env,stderr=subprocess.PIPE,timeout=12))

    def until(fn):
        deadline = time.monotonic()+60
        while time.monotonic()<deadline and player.poll() is None:
            try:
                if result := fn():
                    return result
            except subprocess.CalledProcessError:
                if session_id:
                    raise
            time.sleep(.1)
        raise RuntimeError(f"Timed out waiting for {fn.__name__}")

    def completed():
        turn = call("get-agent-chat")["history"]["turns"][-1]
        if turn["status"] in ("failed","stopped"):
            raise RuntimeError(str(turn))
        return turn if turn["status"]=="complete" else None

    def states():
        return {r["id"]:r["mix"].get("muted",False) for r in call("get-region-properties")["regions"]}

    try:
        session_id = until(lambda:call("get-project"))["session_id"]
        call("select-regions","hit","untouched")
        baseline = project.read_bytes()
        before = states()
        assert before == {"hit":False,"untouched":False}
        call("send-agent-message","--plan","Mute the hit region.")
        plan = until(completed)
        assert not call("get-session-state")["can_undo"]
        validate_advertised(catalog,"plan",json.loads((root/"plan.json").read_text()))
        assert not plan["affected"] and states()==before and project.read_bytes()==baseline
        call("implement-agent-plan",plan["id"])

        def staged():
            if (root/"staged").exists():
                return True
            completed()  # surface provider errors while waiting
        until(staged)
        validate_advertised(catalog,"edit",json.loads((root/"edit.json").read_text()))
        assert states()==before and project.read_bytes()==baseline
        (root/"finish").touch()
        edit = until(completed)
        assert edit["affected"]==["hit"] and call("get-agent-chat")["undo"]==edit["id"]
        assert states()=={"hit":True,"untouched":False}
        saved=json.loads(project.read_bytes())["arrangement"]["tracks"][0]["regions"]
        assert {r["id"]:r["mix"].get("muted",False) for r in saved}==states()
        call("undo-agent-turn",edit["id"])
        # Project undo may reload the preview. Rebind to this fixture before inspecting it.
        session_id = None
        def restored_session():
            info = call("get-project")
            assert Path(info["project"]["path"]).resolve() == project.resolve()
            call("get-region-properties")
            return info["session_id"]
        session_id = until(restored_session)
        call("select-regions","hit","untouched")
        assert states()==before and call("get-agent-chat")["undo"] is None
        history=call("get-session-state")
        assert not history["can_undo"] and history["can_redo"]
        restored=json.loads(project.read_bytes())["arrangement"]["tracks"][0]["regions"]
        assert {r["id"]:r.get("mix",{}).get("muted",False) for r in restored}==before
        print("Plan and Edit mappings validated. Plan refused mute, Edit staged and committed it, and one undo restored both regions.")
    finally:
        if os.name=="nt" and player.poll() is None:
            subprocess.run(["taskkill","/PID",str(player.pid),"/T","/F"],check=False)
        else:
            player.terminate()
        player.wait(timeout=10)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(str(Path(sys.argv[1]).resolve()), Path(temp))
