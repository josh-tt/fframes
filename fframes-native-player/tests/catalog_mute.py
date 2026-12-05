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
        wav.writeframes((b"\x00\x20"*10+b"\x00\xe0"*10)*50)
    project = song/"Project.json"
    project.write_text(json.dumps({
        "version":1,"id":"mute-test","title":"Mute catalog test","duration_seconds":2,"master_gain_db":0,
        "assets":[{"id":"asset","name":"Kick.wav","path":"Samples/kick.wav"},
                  {"id":"offline","name":"Missing.wav","path":"Samples/missing.wav"}],
        "arrangement":{"tracks":[{"id":"track","name":"Kick","regions":[
            {"id":rid,"start":start,"duration":0.125,"sample":"asset"} for rid,start in [("hit",0),("untouched",1),("h3",0.25),("h4",0.5),("h5",0.75),("h6",1.25)]
        ]},{"id":"dest","name":"Destination","regions":[]}]}
    }), encoding="utf-8")
    pack = root/"Pack"
    (pack/"Approved").mkdir(parents=True)
    (pack/"Private").mkdir()
    for i,relative in enumerate(["Approved/kick-a.wav","Approved/kick-b.wav","Private/private.wav"]):
        with wave.open(str(pack/relative),"wb") as wav:
            wav.setparams((1,2,8000,0,"NONE","not compressed"))
            v=(2500+i*2000).to_bytes(2,"little",signed=True)
            neg=(-2500-i*2000).to_bytes(2,"little",signed=True)
            wav.writeframes((v*10+neg*10)*50)
    # An existing six-hit edit as it is stored in a reopened project's chat.
    ids = ["hit","untouched","h3","h4","h5","h6"]
    turn = {"id":"kick-edit","provider":"codex","model":"","text":"Edit six kicks","answer":"Done",
            "plan":False,"status":"complete","refs":{"selected":[],"tracks":{},"cycle":None},
            "affected":ids,"activity":[],"region_changes":dict(zip(ids,["Added"]*3+["Muted"]*3))}
    (song/"AgentChat.json").write_text(json.dumps({"turns":[dict(turn,id="older",affected=["gone"]),turn],"paused":False}))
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
        call("register-library",str(pack))
        def indexed():
            libs = call("list-libraries")["libraries"]
            return next((l for l in libs if l["name"]=="Pack" and all(l[k]["ready"]==3 for k in ("audio_file_analysis_progress","audio_file_metadata_progress"))),None)
        lib = until(indexed)
        call("set-media-tab","libraries")
        call("navigate-library-folder",lib["id"]+"/Approved")
        expected = {"rows":call("list-agent-turn-regions","kick-edit")["rows"],
                    "visible":call("get-visible-arrangement"),"string":call("get-track-string-info","track"),
                    "lanes":call("list-lanes","--at","0"),"library":lib["id"]}
        (root/"expected.json").write_text(json.dumps(expected))
        def view():
            s = call("get-session-state")
            return {k:s.get(k) for k in ["playing","playhead_seconds","cycle","selected_region_ids","can_undo","can_redo","view","inspector","media_pane"]}
        initial_view = view()
        baseline = project.read_bytes()
        before = states()
        assert before == {"hit":False,"untouched":False}
        call("send-agent-message","Read the project @library:Pack/Approved")
        readonly = until(completed)
        assert not readonly["affected"] and view()==initial_view and project.read_bytes()==baseline
        call("send-agent-message","--plan","Mute the hit region. @library:Pack/Approved")
        plan = until(completed)
        assert not call("get-session-state")["can_undo"]
        validate_advertised(catalog,"plan",json.loads((root/"plan.json").read_text()))
        assert view()==initial_view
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
        assert {r["id"]:r["mix"].get("muted",False) for r in saved} == (dict.fromkeys(ids,False) | {"hit":True})
        call("undo-agent-turn",edit["id"])
        # Project undo may reload the preview. Rebind to this fixture before inspecting it.
        session_id = None
        def restored_session():
            info = call("get-project")
            assert project.samefile(info["project"]["path"]), info["project"]
            call("get-region-properties")
            return info["session_id"]
        session_id = until(restored_session)
        call("select-regions","hit","untouched")
        assert states()==before and call("get-agent-chat")["undo"] is None
        history=call("get-session-state")
        assert not history["can_undo"] and history["can_redo"]
        restored=json.loads(project.read_bytes())["arrangement"]["tracks"][0]["regions"]
        assert {r["id"]:r.get("mix",{}).get("muted",False) for r in restored} == dict.fromkeys(ids,False)
        print("Plan and Edit read the same six-hit edit, UI state, and scoped library records. Read-only turns left the song untouched. Edit muted one kick and one undo restored all six.")

        # A second pass on a copy of the restored arrangement. Make the deliberately
        # offline fixture asset available so the ordinary export command can render.
        shutil.copy(song/"Samples/kick.wav", song/"Samples/missing.wav")
        initial=json.loads(project.read_bytes())["arrangement"]
        def pcm(label):
            import subprocess as sp
            out=root/(label+".wav")
            sp.run([exe,"export",str(project),"audio","render","-o",str(out)],check=True,env=env,stdout=sp.DEVNULL)
            # The renderer can write float or extensible WAV. Decode consistently.
            return sp.check_output(["ffmpeg","-v","error","-i",str(out),"-ac","1","-ar","8000","-f","s16le","-"])
        def peak(data, seconds):
            import struct
            i=int(seconds*8000)*2
            return max(abs(v[0]) for v in struct.iter_unpack("<h",data[i:i+320]))
        def playback(audible,silent):
            if os.environ.get("FFRAMES_TEST_AUDIO_DEVICE")!="1":
                return
            call("set-mix-visualizer","true","--style","strings")
            call("seek","0")
            call("set-playing","true")
            peak_seen=0
            for _ in range(40):
                levels=call("get-session-state")["mix_visualizer"]["track_peaks"]
                peak_seen=max(peak_seen,levels.get(audible,0))
                assert levels.get(silent,0)==0,levels
                if peak_seen>.01: break
                time.sleep(.04)
            call("set-playing","false")
            assert peak_seen>.01,(audible,peak_seen)
        playback("track","dest")
        original=pcm("before")
        assert peak(original,.52)>100 and peak(original,1.52)<10
        call("send-agent-message","--plan","Move the two kicks and mute the source track.")
        group_plan=until(completed)
        call("implement-agent-plan",group_plan["id"])
        def group_staged():
            if (root/"group-staged").exists(): return True
            completed()
        until(group_staged)
        assert json.loads(project.read_bytes())["arrangement"]==initial
        assert not call("get-session-state")["can_undo"]
        (root/"group-finish").touch()
        grouped=until(completed)
        assert grouped["region_changes"]=={"hit":"Moved","h3":"Moved"}
        assert call("get-agent-chat")["undo"]==grouped["id"]
        positions=call("list-regions","--track-id","dest")["regions"]
        assert {r["id"]:r["start"] for r in positions}=={"hit":1.5,"h3":1.75}
        assert call("get-session-state")["tracks"][0]["state"]["muted"]
        playback("dest","track")
        moved=pcm("moved")
        assert peak(moved,.52)<10 and peak(moved,1.52)>100 and peak(moved,1.77)>100
        call("send-agent-message","Select the destination track")
        until(completed)
        st=call("get-session-state")
        assert st["active_track_id"]=="dest" and set(st["selected_region_ids"])=={"hit","h3"}
        assert call("get-agent-chat")["undo"]==grouped["id"]
        call("undo-agent-turn",grouped["id"])
        session_id=None
        session_id=until(restored_session)
        assert json.loads(project.read_bytes())["arrangement"]==initial
        playback("track","dest")
        assert not call("get-session-state")["can_undo"] and pcm("undo")==original
        call("redo")
        session_id=None
        session_id=until(restored_session)
        assert pcm("redo")==moved
        print("Group move and track mute remained private until commit. One undo restored the arrangement and identical PCM. Redo reproduced the edited mix.")

        def turn(message,plan=False):
            nonlocal session_id
            call("send-agent-message",*(["--plan"] if plan else []),message)
            session_id=None  # Structural commits can restart the bound preview.
            result=until(completed)
            session_id=until(restored_session)
            return result
        def doc():
            return json.loads(project.read_bytes())
        turn("Assign the pack to the song")
        snapshot=doc()
        matched=turn("Find two matches",True)
        assert len(matched["citations"])==2 and doc()==snapshot
        second=json.loads((root/"second.json").read_text())
        turn("Use the second one")
        before_roll=doc()
        def picks(d):
            return [r for r in d["arrangement"]["tracks"][1]["regions"] if r["start"]<1]
        hits=picks(before_roll)
        assert len(hits)==2 and len({r["sample"] for r in hits})==1
        asset=next(a for a in before_roll["assets"] if a["id"]==hits[0]["sample"])
        assert asset["origin"]==second
        before_audio=pcm("second")
        rolled=turn("Exclude Private on the destination and roll the repeated hits")
        after_roll=doc()
        repl=picks(after_roll)
        assert [r["id"] for r in repl]==[r["id"] for r in hits]
        assert len({r["sample"] for r in repl})==1 and repl[0]["sample"]!=hits[0]["sample"]
        after_audio=pcm("rolled")
        assert after_audio!=before_audio
        call("undo-agent-turn",rolled["id"])
        session_id=None
        session_id=until(restored_session)
        assert doc()==before_roll and pcm("unrolled")==before_audio
        call("redo")
        session_id=None
        session_id=until(restored_session)
        assert doc()==after_roll and pcm("rerolled")==after_audio
        turn("Restore track inheritance")
        before_failure=doc()
        call("send-agent-message","Try a roll without alternatives")
        def failed():
            t=call("get-agent-chat")["history"]["turns"][-1]
            return t["status"]=="failed"
        until(failed)
        assert any("No alternative" in a for a in call("get-agent-chat")["history"]["turns"][-1]["activity"])
        assert doc()==before_failure
        print("Ranked follow-up used the exact second cited source. A track exclusion and repeated-hit Roll shared one undo. Redo restored identical IDs and PCM.")
    finally:
        if os.name=="nt" and player.poll() is None:
            subprocess.run(["taskkill","/PID",str(player.pid),"/T","/F"],check=False)
        else:
            player.terminate()
        player.wait(timeout=10)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(str(Path(sys.argv[1]).resolve()), Path(temp))
