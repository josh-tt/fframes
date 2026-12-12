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
        # A shared authored genre for the Agent's combined Tags, Filename and Character roll.
        wav_path = pack / relative
        data = bytearray(wav_path.read_bytes())
        info = b"INFOIGNR" + (4).to_bytes(4, "little") + b"Dub\0"
        data.extend(b"LIST" + len(info).to_bytes(4, "little") + info)
        data[4:8] = (len(data) - 8).to_bytes(4, "little")
        wav_path.write_bytes(data)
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
    # Exercise the complete provider catalog with a model that accepts audio.
    codex_home = root / "codex"
    codex_home.mkdir()
    (codex_home / "models_cache.json").write_text(json.dumps({
        "client_version": "0.0.1", "models": [{
            "slug": "fixture-audio", "visibility": "list", "input_modalities": ["text", "audio"]
        }]
    }), encoding="utf-8")
    env = dict(os.environ, CODEX_HOME=str(codex_home), FFRAMES_PROJECT_HOME=str(root/"Prefs"), FFRAMES_CATALOG_TEST=str(root),
               PATH=str(bindir)+os.pathsep+os.environ["PATH"])
    player_log = root / "player-stderr.log"
    with player_log.open("wb") as log:
        player = subprocess.Popen([exe,str(song)],env=env,stderr=log)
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
        call("set-playing","false")
        call("seek","0")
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
        call("set-track-headers", "true")
        call("set-inspector", "false")
        for mode in ["plan", "edit"]:
            switches = ["--plan"] if mode == "plan" else []
            call("send-agent-message", *switches, "Check Arrange panel controls")
            panels_turn = until(completed)
            assert panels_turn["answer"] == "Checked Arrange panel controls."
            assert not panels_turn["affected"] and project.read_bytes() == baseline
            panels = call("get-session-state")
            assert panels["track_headers_open"] == (mode == "plan")
            assert panels["inspector"] == (mode == "edit")
            assert panels["snap_playhead"] == (mode == "edit")
            assert not panels["can_undo"]
        # The pointer preference leaves explicit time navigation exact.
        call("seek", "0.137")
        assert abs(call("get-session-state")["playhead_seconds"] - 0.137) < 1e-8
        call("seek", "0")
        assert not call("set-snap-playhead", "false")["snap_playhead"]
        call("set-track-headers", "true")
        call("set-inspector", str(initial_view["inspector"]).lower())
        assert view() == initial_view
        print("Plan read both Arrange panels and rejected visibility edits. Edit toggled both without changing the song or undo history.", flush=True)
        # Panel toggles rebuild the inspector. Compare against its restored
        # layout, after the initial placeholder has been replaced.
        def inspector_ready():
            visible=call("get-visible-arrangement")
            return visible if any(r.get("label")=="Track" for r in visible["inspector"]["rows"]) else None
        expected["visible"]=until(inspector_ready)
        (root/"expected.json").write_text(json.dumps(expected))
        call("send-agent-message","Read the project @library:Pack/Approved")
        readonly = until(completed)
        assert not readonly["affected"] and view()==initial_view and project.read_bytes()==baseline
        call("send-agent-message","--model","fixture-audio","--plan","Mute the hit region. @library:Pack/Approved")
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
        log = call("get-agent-activity","--turn-id",edit["id"],"--tool","set_region_property","--details")
        assert log["tools_ms"] >= 0 and log["after_last_ms"] >= 0
        assert 0 <= log["rows"][0]["gap_ms"] <= log["rows"][0]["start_ms"]
        assert log["outcome"]=="committed" and log["rows"][0]["args"]==mute["edit"]["args"]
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
        assert call("get-agent-activity","--turn-id",edit["id"])["outcome"]=="undone"
        assert states()==before and call("get-agent-chat")["undo"] is None
        history=call("get-session-state")
        assert not history["can_undo"] and history["can_redo"]
        restored=json.loads(project.read_bytes())["arrangement"]["tracks"][0]["regions"]
        assert {r["id"]:r.get("mix",{}).get("muted",False) for r in restored} == dict.fromkeys(ids,False)
        print("Plan and Edit read the same six-hit edit, UI state, and scoped library records. Read-only turns left the song untouched. Edit muted one kick and one undo restored all six.")

        # Remove two placements through the advertised Edit tool and undo the whole turn.
        before_delete = json.loads(project.read_bytes())
        sample_bytes = (song/"Samples/kick.wav").read_bytes()
        call("send-agent-message","Delete the selected regions")
        session_id = None
        deleted = until(completed)
        session_id = until(restored_session)
        after_delete = json.loads(project.read_bytes())
        assert deleted["affected"] == ["hit","untouched"]
        assert [r["id"] for r in after_delete["arrangement"]["tracks"][0]["regions"]] == ids[2:]
        assert after_delete["assets"] == before_delete["assets"]
        assert (song/"Samples/kick.wav").read_bytes() == sample_bytes
        call("undo-agent-turn",deleted["id"])
        session_id = None
        session_id = until(restored_session)
        assert json.loads(project.read_bytes())["arrangement"] == before_delete["arrangement"]
        call("select-regions","hit","untouched")
        print("Agent deletion preserved project media and one Undo restored both placements.")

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
        before_refresh = project.read_bytes()
        turn("Refresh the registered pack")
        assert project.read_bytes() == before_refresh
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
        failure=call("get-agent-activity","--details")
        assert failure["outcome"]=="discarded" and any(row["failed"] for row in failure["rows"])
        assert doc()==before_failure
        print("Ranked follow-up used the exact second cited source. A track exclusion and repeated-hit Roll shared one undo. Redo restored identical IDs and PCM.")

        group_before=doc()
        turn("Assign both tracks to Approved")
        grouped_pool=doc()
        assert grouped_pool["arrangement"]==group_before["arrangement"]
        assert grouped_pool!=group_before
        for track in ("track","dest"):
            assert call("get-library-pool","--track",track)["mode"]=="track"
            assert call("get-track-roll-source",track)["roll_source"]=="assigned-pool"
        call("undo")
        session_id=None
        session_id=until(restored_session)
        assert doc()==group_before
        change=json.dumps({"action":"only","folder":{"library":lib["id"],"path":"Approved"}})
        call("set-track-roll-state","--track","track","--track","dest",change)
        for track in ("track","dest"):
            assert call("get-library-pool","--track",track)["mode"]=="track"
        assert not call("set-track-roll-state","--track","track","--track","dest",change)["changed"]
        # Destination now mixes imported tagged sounds with untagged project hits.
        # Its strict tag filter must prevent even the first track from changing.
        before_rejection=doc()
        try:
            call("roll-tracks","track","dest")
            raise AssertionError("Rolled a track without matching tags")
        except subprocess.CalledProcessError as e:
            assert b"tag" in e.stderr.lower() or b"alternative" in e.stderr.lower(),e.stderr
        assert doc()==before_rejection
        partial=call("roll-tracks","dest","track","--skip-affected")
        assert [row["track_id"] for row in partial["tracks"]]==["track"],partial
        assert [row["track_id"] for row in partial["skipped"]]==["dest"],partial
        assert partial["skipped"][0]["reason"]
        assert all(t==u for t,u in zip(before_rejection["arrangement"]["tracks"],doc()["arrangement"]["tracks"]) if t["id"]=="dest")
        call("undo")
        session_id=None
        session_id=until(restored_session)
        assert doc()==before_rejection
        turn("Skip blocked tracks")
        assert doc()!=before_rejection
        call("undo")
        session_id=None
        session_id=until(restored_session)
        assert doc()==before_rejection
        for key in ("tags","character","filename"):
            call("set-track-roll-state","--track","track","--track","dest",json.dumps({"action":"filter","filter":key,"enabled":False}))
        for agent in [False,True]:
            before_roll=doc()
            if agent:
                turn("Roll both tracks")
            else:
                assert len(call("roll-tracks","track","dest")["tracks"])==2
            for old,new in zip(before_roll["arrangement"]["tracks"],doc()["arrangement"]["tracks"]):
                if old["id"] in ("track","dest"):
                    assert old["regions"]!=new["regions"]
            call("undo")
            session_id=None
            session_id=until(restored_session)
            assert doc()==before_roll
        for _ in range(3):
            call("undo")
            session_id=None
            session_id=until(restored_session)
        assert doc()==before_rejection
        call("undo")
        session_id=None
        session_id=until(restored_session)
        assert doc()==group_before
        print("Group Roll settings verified through Agent and live session, including one-step undo.")

        # Work on a separate, reopened copy. Delay the corpus worker with a SQLite
        # lock so the cancellation is deterministic even on very fast machines.
        import sqlite3
        original_project=project
        original_bytes=project.read_bytes()
        copied=root/"Processing copy"
        shutil.copytree(song,copied)
        project=copied/"Project.json"
        copied_doc=doc()
        copied_doc["id"]="processing-copy"
        copied_doc["assets"].append({"id":"long","name":"Long.wav","path":"Samples/long.wav"})
        with wave.open(str(copied/"Samples/long.wav"),"wb") as wav:
            wav.setparams((1,2,8000,0,"NONE","not compressed"))
            wav.writeframes((b"\x00\x20"*10+b"\x00\xe0"*10)*4000)
        project.write_text(json.dumps(copied_doc))
        call("open-project",str(project))
        session_id=None
        session_id=until(restored_session)
        before=doc()
        before_media=set((copied/"Samples").iterdir())
        history=view()
        db=sqlite3.connect(root/"Prefs/flucoma-corpus-v1.sqlite")
        try:
            db.execute("BEGIN EXCLUSIVE")
            call("send-agent-message","Exercise sample and corpus workers")
            def ready_to_unlock():
                if (root/"unlock-corpus").exists(): return True
                completed()
            until(ready_to_unlock)
        finally:
            db.rollback()
            db.close()
        previews=until(completed)["audio_previews"]
        turn("Inspect the finished jobs",True)
        call("show-audio-processing-result",previews[-1])
        editor=call("get-project")["library_browser"]
        assert editor["processing_state"]["result"]["outputs"]==["attack","body"]
        assert editor["processing_input"]==editor["processing_state"]["input"]
        turn("Preview attack and body")
        assert view()["playhead_seconds"]==history["playhead_seconds"]
        assert not view()["can_undo"] and doc()==before and set((copied/"Samples").iterdir())==before_media
        applied=turn("Apply the body to the kick")
        after=doc()
        assert applied["affected"]==["hit"] and len(after["assets"])==len(before["assets"])+1
        output=after["assets"][-1]
        assert output["processing"]["output"]==1
        rendered=(copied/output["path"]).read_bytes()
        assert len(rendered)>44
        call("undo-agent-turn",applied["id"])
        session_id=None
        session_id=until(restored_session)
        assert doc()==before and not view()["can_undo"]
        call("redo")
        session_id=None
        session_id=until(restored_session)
        assert doc()==after and (copied/output["path"]).read_bytes()==rendered
        call("open-project",str(project))
        session_id=None
        session_id=until(restored_session)
        assert doc()==after and (copied/output["path"]).read_bytes()==rendered
        if os.environ.get("FFRAMES_TEST_PLUGINS"):
            eq, synth=os.environ["FFRAMES_TEST_PLUGINS"].split("|")
            def candidate(name):
                return next(k for k in call("list-audio-plugins",name) if k.endswith("/"+name))
            (root/"plugins.json").write_text(json.dumps(dict(effect=candidate(eq),instrument=candidate(synth))))
            assert not call("inspect-audio-plugin",candidate(eq))["instrument"]
            assert call("inspect-audio-plugin",candidate(synth))["instrument"]
            call("set-audio-processing-browser","true","--input",json.dumps({"asset":"asset"}))
            def editor():
                b=call("get-project")["library_browser"]
                return {k:b[k] for k in ("scroll","processing_open","processing_input","processing_state","plugin_candidates","plugin_draft","plugin_info")}
            before_editor=editor()
            call("set-cycle-range","0","1","--enabled","true")
            call("set-playing","true")
            previews=turn("Preview offline plug-ins")["audio_previews"]
            assert view()["playing"] and doc()==after and editor()==before_editor
            assert len(previews)==3 and len(set(previews))==3
            call("set-media-tab","project")
            earlier=call("show-audio-processing-result",previews[1])
            assert earlier["processing_state"]["id"]==previews[1]
            assert earlier["processing_state"]["result"]["recipe"]["notes"][-1]["pitch"]==60
            try:
                audition = call("audition-audio-processing", previews[1], "0")
            except subprocess.CalledProcessError as err:
                # This fixture has regions, so the mix and audition share the output stream.
                # Accept only the known no-endpoint case. Decoder and invalid-job errors fail.
                message = err.stderr.decode(errors="replace").strip()
                no_device = "audio disabled (no audio output device)" in player_log.read_text(errors="replace")
                if not (os.name == "nt" and no_device
                        and call("get-project")["audio_unfilled_frames"] is None
                        and message == 'Error: Custom { kind: Other, error: "Audio unavailable" }'):
                    raise RuntimeError(f"Preview audition failed: {message}") from err
                assert call("get-audio-processing", previews[1]).get("last_audition_output") is None
                print("Windows has no output device. Audition explicitly reported Audio unavailable.")
            else:
                assert audition["last_audition_output"] == 0
                assert call("audition-audio-processing", previews[1])["last_audition_output"] is None
                print("Preview audition started and stopped on the active audio output.")
            ready=call("show-audio-processing-result",previews[2])["processing_state"]
            assert view()["playing"] and doc()==after
            call("set-playing","false")
            assert [n["pitch"] for n in ready["result"]["recipe"]["notes"]]==[50,57,72]
            applied=turn("Apply revised synth")
            rendered_doc=doc()
            a=rendered_doc["assets"][-1]
            clip=call("get-plugin-clip",a["id"])
            audio=(copied/a["path"]).read_bytes()
            patch=(copied/clip["patch"]).read_bytes()
            earlier=rendered_doc["assets"][-2]
            assert earlier["processing"]["recipe"]["notes"][2]["pitch"]==60 and clip["recipe"]["notes"][2]["pitch"]==72
            # Decode both actual takes, including the earlier preview we tried to audition.
            for take in (earlier, a):
                pcm = subprocess.check_output([
                    "ffmpeg", "-v", "error", "-i", str(copied/take["path"]),
                    "-f", "s16le", "-acodec", "pcm_s16le", "-",
                ])
                assert len(pcm) >= 44100 and any(pcm), f"Silent or empty preview: {take['id']}"
            print("Both synth previews decoded to non-silent audio.")
            assert earlier["id"]!=a["id"] and len(rendered_doc["assets"])==len(after["assets"])+2
            assert len(audio)>100000 and len(patch)>0 and len(applied["affected"])==2
            call("undo-agent-turn",applied["id"])
            session_id=None
            session_id=until(restored_session)
            assert doc()==after
            call("redo")
            session_id=None
            session_id=until(restored_session)
            call("open-project",str(project))
            session_id=None
            session_id=until(restored_session)
            assert doc()==rendered_doc and call("get-plugin-clip",a["id"])==clip
            assert (copied/a["path"]).read_bytes()==audio and (copied/clip["patch"]).read_bytes()==patch
            fork=root/"Saved plug-in project"
            call("save-project-as",str(fork))
            project=fork/"Project.json"
            session_id=None
            session_id=until(restored_session)
            assert call("get-plugin-clip",a["id"])==clip and (fork/clip["patch"]).read_bytes()==patch
            assert (fork/a["path"]).read_bytes()==audio
            print("Offline effect and synth passed through Agent, Sample Editor, Apply, undo, redo and reopen.")
        project=original_project
        call("open-project",str(project))
        session_id=None
        session_id=until(restored_session)
        turn("Check foreign job IDs",True)
        assert project.read_bytes()==original_bytes
        print("Processing and corpus cancellation, failure and completion verified. Preview left the copy untouched. Apply, single undo, redo, reopen and foreign job checks passed.")
    finally:
        if os.name=="nt" and player.poll() is None:
            subprocess.run(["taskkill","/PID",str(player.pid),"/T","/F"],check=False)
        else:
            player.terminate()
        player.wait(timeout=10)
        if sys.exc_info()[0] is not None:
            print(player_log.read_text(errors="replace")[-10000:], file=sys.stderr)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(str(Path(sys.argv[1]).resolve()), Path(temp))
