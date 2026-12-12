#!/usr/bin/env node
// Scripted provider for the isolated native integration test. Uses the ordinary
// Codex process protocol and the loopback MCP endpoint handed to that process.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));

async function main() {
  if (process.argv.includes("--version")) {
    console.log("codex-cli 0.0.1");
    return;
  }
  const root = process.env.FFRAMES_CATALOG_TEST;
  const input = JSON.parse(fs.readFileSync(0, "utf8"));
  const mode = input.mode.startsWith("plan") ? "plan" : "edit";
  const prefix = "mcp_servers.fframes.url=";
  const url = JSON.parse(process.argv.find(x => x.startsWith(prefix)).slice(prefix.length));
  let id = 0;
  async function rpc(method, params = {}) {
    const response = await fetch(url, {method:"POST", headers:{"Content-Type":"application/json"},
      body:JSON.stringify({jsonrpc:"2.0", id:++id, method, params})});
    const body = await response.json();
    assert(!body.error, JSON.stringify(body.error));
    return body.result;
  }
  const tools = (await rpc("tools/list")).tools;
  const channels=tools.find(t=>t.name==="inspect_library_sample_detail").inputSchema.properties.request.properties.channel.enum;
  for(const name of ["pitch","confidence","envelope"]) assert(channels.includes(name));
  fs.writeFileSync(path.join(root, mode+".json"), JSON.stringify(tools));
  const call = (name, args) => rpc("tools/call", {name, arguments:args});
  const args = JSON.parse(fs.readFileSync(path.join(root, "mute.json"), "utf8"));
  const expected = JSON.parse(fs.readFileSync(path.join(root, "expected.json"), "utf8"));
  const get = async (name, args = {}) => {
    const r = await call(name, args);
    assert(!r.isError, name + ": " + r.content[0].text);
    return JSON.parse(r.content[0].text);
  };
  const observed = async (name, args) => {
    const r = await get(name, args);
    assert(r.captured_at_unix_ms > 0);
    return r.value;
  };
  {
  const pack=expected.library;
  const source={library:pack,path:"Private/private.wav"};
  const approved={library:pack,path:"Approved"};
  const say=text=>console.log(JSON.stringify({type:"item.completed",item:{type:"agent_message",text}}));
  const jobFile=path.join(root,"job-ids.json");
  async function finished(name,id,status) {
    for(let i=0;i<500;i++){const v=await get(name,{id});if(v.status===status)return v;
      assert(["running","cancelling"].includes(v.status),JSON.stringify(v));await wait(30);}
    throw Error("Job timed out");
  }
  if (input.request === "Check Arrange panel controls") {
    const before = await observed("get_session_state");
    assert.equal(before.track_headers_open, true);
    assert.equal(before.inspector, false);
    assert.equal(before.snap_playhead, false);
    for (const [name, enabled, key] of [
      ["set_track_headers", false, "track_headers_open"],
      ["set_inspector", true, "inspector"],
      ["set_snap_playhead", true, "snap_playhead"],
    ]) {
      assert.equal(tools.some(tool => tool.name === name), mode === "edit");
      if (mode === "plan") {
        const result = await call(name, {enabled});
        assert(result.isError);
        assert.equal((await observed("get_session_state"))[key], before[key]);
      } else {
        assert.equal((await get(name, {enabled}))[key], enabled);
        assert.equal((await observed("get_session_state"))[key], enabled);
      }
    }
    assert.equal(tools.some(t=>t.name==="set_library_width"),mode==="edit");
    if(mode==="edit"){
      assert.equal((await get("set_library_width",{width:300})).library_width,300);
      assert.equal((await observed("get_session_state")).layout.library_width,300);
      await get("set_library_width",{width:before.layout.library_width ?? before.layout.visible_library_width ?? 408});
    }
    say("Checked Arrange panel controls.");
    return;
  }
  if(input.request==="Refresh the registered pack") {
    assert.equal(mode,"edit");
    const pool=await get("get_library_pool",{track_id:"dest"});
    assert.equal(pool.empty,true);assert.equal(pool.inherited,true);
    const start=await get("refresh_library",{library_id:pack});
    assert.equal(start.library_id,pack);
    for(let i=0;i<150;i++){
      const scan=(await get("list_libraries",{})).scans[pack];
      if(scan?.state==="ready"){say("Refreshed the pack.");return;}
      assert.notEqual(scan?.state,"failed");await wait(50);
    }
    throw Error("Refresh did not finish");
  }
  if(input.request==="Delete the selected regions") {
    assert.equal(mode,"edit");
    assert.deepEqual((await get("delete_selected_regions",{})).removed_region_ids,["hit","untouched"]);
    say("Removed both placements.");return;
  }
  if(input.request==="Preview offline plug-ins") {
    const {effect,instrument}=JSON.parse(fs.readFileSync(path.join(root,"plugins.json")));
    const render=async request=>{
      const {id}=await get("render_audio_plugin",{request});
      const {result}=await finished("get_audio_processing",id,"ready");
      for(const args of [{id,output:0},{id}]) {
        const v=await call("audition_audio_processing",args);
        if(v.isError && process.platform==="win32" && /Audio unavailable/.test(v.content[0].text))break;
        assert(!v.isError,v.content[0].text);
      }
      return {id,result};
    };
    const p=await get("inspect_audio_plugin",{plugin:effect});
    assert.equal(p.plugin_key,effect);
    const key=("high" in p.parameters)?"high":Object.keys(p.parameters)[0];
    await render({plugin:effect,kind:"effect",input:{asset:"asset"},parameters:{[key]:0.8},automation:[{parameter:key,beat:0.05,value:0.1}],tail_seconds:0.4});
    const notes=[50,57,60].map((pitch,i)=>({id:"note-"+i,pitch,start:i,duration:0.7,channel:1,velocity:90}));
    const a=await render({plugin:instrument,kind:"instrument",notes,tempo:120,tail_seconds:1});
    notes[2]={...notes[2],pitch:72};
    const b=await render({from_job:a.id,notes});
    assert.deepEqual(b.result.recipe.notes,notes);assert.equal(a.result.recipe.clip_id,b.result.recipe.clip_id);
    fs.writeFileSync(path.join(root,"take.json"),JSON.stringify({...b,earlier:a.id}));say("Preview ready.");return;
  }
  if(input.request==="Apply revised synth"){
    const b=JSON.parse(fs.readFileSync(path.join(root,"take.json")));
    const place={action:"place",track:"dest",start:0};
    assert.equal((await get("get_audio_processing",{id:b.earlier})).result.recipe.notes[2].pitch,60);
    assert((await call("apply_audio_processing",{id:"not-a-job",request:place})).isError);
    assert((await call("apply_audio_processing",{id:b.earlier,request:{...place,output:99}})).isError);
    for (const [id,start,pitch] of [[b.earlier,0,60],[b.id,1,72]]) {
      const applied=await get("apply_audio_processing",{id,request:{...place,start}});
      const clip=await get("get_plugin_clip",{asset:applied.asset});
      assert.equal(clip.recipe.notes[2].pitch,pitch);
      assert.equal(clip.job_id,id);
    }

    say("Applied.");return;
  }
  if(input.request==="Exercise sample and corpus workers") {
    const audio=request=>get("run_audio_processing",{request});
    const corpus=request=>get("run_corpus_operation",{request});
    const q={operation:"fit",name:"Kick test",scopes:[pack+"/Approved"],features:["duration_seconds"]};
    const slow=await audio({method:"nmf",iterations:100,input:{asset:"long"}});
    await get("cancel_audio_processing",{id:slow.id});await finished("get_audio_processing",slow.id,"cancelled");
    const invalid=await audio({method:"audio_transport",input:{asset:"long",end:1},other:{asset:"asset"}});
    assert.match((await finished("get_audio_processing",invalid.id,"failed")).error,/second sound/);
    const a=await audio({method:"transients",input:{asset:"asset"}});
    assert.deepEqual((await finished("get_audio_processing",a.id,"ready")).result.outputs,["attack","body"]);
    const aborted=await corpus(q);
    await get("cancel_corpus_job",{id:aborted.id});fs.writeFileSync(path.join(root,"unlock-corpus"),"");
    await finished("get_corpus_job",aborted.id,"cancelled");
    const bad=await corpus({...q,features:["unknown_feature"]});await finished("get_corpus_job",bad.id,"failed");
    const fit=await corpus(q);const f=(await finished("get_corpus_job",fit.id,"complete")).result;
    assert.equal(f.rows,2);
    const rows=await corpus({operation:"rows",dataset:f.dataset});
    assert.equal((await finished("get_corpus_job",rows.id,"complete")).result.rows.length,2);
    fs.writeFileSync(jobFile,JSON.stringify({audio:a.id,corpus:rows.id}));say("Ready to audition.");return;
  }
  if(input.request==="Inspect the finished jobs" || input.request==="Check foreign job IDs") {
    const jobs=JSON.parse(fs.readFileSync(jobFile));const foreign=input.request.includes("foreign");
    for(const [name,id] of [["get_audio_processing",jobs.audio],["get_corpus_job",jobs.corpus]]) {
      if(foreign)assert((await call(name,{id})).isError);else assert((await get(name,{id})).result);
    }
    assert(!tools.some(t=>t.name==="apply_audio_processing"));say("Checked.");return;
  }
  if(input.request==="Preview attack and body") {
    const {audio:id}=JSON.parse(fs.readFileSync(jobFile));
    for(const output of [0,1,null]) {
      const r=await call("audition_audio_processing",output===null?{id}:{id,output});
      if(r.isError && process.platform==="win32" && /Audio unavailable/.test(r.content[0].text))break;
      assert(!r.isError,r.content[0].text);assert.equal(JSON.parse(r.content[0].text).last_audition_output,output);
    }say("Previewed.");return;
  }
  if(input.request==="Apply the body to the kick") {
    const {audio:id}=JSON.parse(fs.readFileSync(jobFile));const r=await get("apply_audio_processing",{id,request:{action:"replace",output:1,region:"hit"}});
    assert.deepEqual(r.regions,["hit"]);say("Applied body.");return;
  }
  if(input.request==="Assign the pack to the song"){
    await get("set_library_pool",{folders:[{library:pack,path:""}]});
    assert.equal((await get("get_library_pool",{track_id:"dest"})).mode,"song");say("Assigned.");return;
  }
  if(input.request==="Assign both tracks to Approved"){
    const track_ids=["track","dest"];
    await get("set_track_roll_state",{track_ids,change:{action:"only",folder:approved}});
    for(const track_id of track_ids){
      const pool=await get("get_library_pool",{track_id});
      assert.equal(pool.mode,"track");
      assert.equal((await get("get_track_roll_source",{track_id})).roll_source,"assigned-pool");
    }
    say("Shared folder assigned.");return;
  }
  if(input.request==="Skip blocked tracks"){
    const result=await get("roll_tracks",{track_ids:["dest","track"],skip_affected:true});
    assert.equal(result.tracks.length,1);
    assert.equal(result.tracks[0].track_id,"track");
    assert.equal(result.skipped.length,1);
    assert.equal(result.skipped[0].track_id,"dest");
    assert(result.skipped[0].reason);
    say("Skipped Destination.");return;
  }
  if(input.request==="Roll both tracks"){
    const result=await get("roll_tracks",{track_ids:["track","dest"]});
    assert.equal(result.tracks.length,2);
    assert(result.changes.length>=2);
    say("Rolled both.");return;
  }
  if(input.request==="Find two matches"){
    assert((await call("roll_tracks",{track_ids:["track","dest"]})).isError);
    assert((await call("set_track_roll_state",{track_ids:["track","dest"],change:{action:"only",folder:approved}})).isError);
    assert((await call("set_track_roll_state",{track_ids:["dest"],change:{action:"source",source:"assigned-pool"}})).isError);
    assert.equal((await get("get_track_roll_source",{track_id:"dest"})).character,false);
    assert((await call("set_track_roll_state",{track_ids:["dest"],change:{action:"filter",filter:"character",enabled:true}})).isError);
    const q={source:pack+"/"+source.path,preset:"similar",criteria:[{field:"duration_seconds",direction:"match"}],k:2};
    const job=await get("find_library_matches",q);
    assert((await call("get_library_matches",{id:"not-my-job"})).isError);
    async function poll(name,args,status){
      for(let i=0;i<150;i++){
        const v=await get(name,args);
        if(v.status===status)return v;
        assert(["queued","running"].includes(v.status),JSON.stringify(v));await wait(30);
      }throw Error("worker timed out");
    }
    const matched=await poll("get_library_matches",{id:job.id},"complete");
    assert.equal(matched.results.length,2);
    const second=matched.results[1].interval.source;
    fs.writeFileSync(path.join(root,"second.json"),JSON.stringify(second));
    await poll("inspect_library_sample_detail",{source:second,request:{waveform_only:true}},"ready");
    let pitch;
    for(const channel of ["pitch","confidence","envelope"]){
      const r=await poll("inspect_library_sample_detail",{source:second,request:{channel,start:0,end:0.1}},"ready");
      assert.equal(r.channel,channel);assert(r.values.length>0);
      if(channel==="pitch"){pitch=r;assert.equal(r.unit,"Hz");}
      else {assert.equal(r.first_frame_seconds,pitch.first_frame_seconds);assert.equal(r.hop_seconds,pitch.hop_seconds);assert.equal(r.values.length,pitch.values.length);}
    }
    await get("cancel_library_matches",{id:(await get("find_library_matches",q)).id});
    say(matched.results.map((r,i)=>(i+1)+". "+r.citation).join("\n"));return;
  }
  if(input.request==="Use the second one"){
    const previous=input.conversation.at(-1);
    const token=Array.from(previous.assistant.matchAll(/\{\{ref:([^}]+)\}\}/g))[1][1];
    const selected=previous.citations[token].source;
    const imported=await get("import_library_sample",{source:selected});
    for (const [time, wrong] of [[0.2,{asset_id:"Bass F# Ose MNRK.wav"}],[0.4,{track_id:"desx"}]]) {
      const hit={track_id:"dest",asset_id:imported.asset_id,start_seconds:[time]};
      const rejected=await call("place_sample_regions",{...hit,...wrong});
      assert(rejected.isError && rejected.content[0].text.includes(Object.keys(wrong)[0]));
      await get("place_sample_regions",hit);
    }
    say("Placed two hits.");return;
  }
  if(input.request==="Exclude Private on the destination and roll the repeated hits"){
    assert.equal((await get("get_library_pool",{track_id:"dest"})).mode,"song");
    assert.equal((await get("set_pool_folder_included",{track_id:"dest",folder:approved,included:true})).changed,false);
    assert.equal((await get("get_library_pool",{track_id:"dest"})).mode,"song");
    await get("set_pool_folder_included",{track_id:"dest",folder:{library:pack,path:"Private"},included:false});
    const pool=await get("get_library_pool",{track_id:"dest"});assert.equal(pool.mode,"track");assert.equal(pool.exclusions[0].path,"Private");
    assert.deepEqual((await get("get_library_pool")).exclusions,[]);
    const eligible=await get("search_library_samples",{track_id:"dest"});assert.equal(eligible.total,2);
    const rows=await get("list_regions",{track:"dest"});
    const ids=rows.filter(r=>r.region.start<1).map(r=>r.region.id);assert.equal(ids.length,2);
    for(const filter of ["filename","tags","character"]) await get("set_track_roll_state",{track_ids:["dest"],change:{action:"filter",filter,enabled:true}});
    assert.deepEqual((await get("get_track_roll_source",{track_id:"dest"})).filters,{filename:true,tags:true,character:true,rhythm:false,semantic:false,family:false,"folder-name":false,"track-name":false});
    await get("set_track_roll_state",{track_ids:["dest"],change:{action:"filter",filter:"rhythm",enabled:true}});
    assert.equal((await get("get_track_roll_source",{track_id:"dest"})).filters.rhythm,true);
    await get("set_track_roll_state",{track_ids:["dest"],change:{action:"filter",filter:"rhythm",enabled:false}});
    assert.equal((await get("get_track_roll_source",{track_id:"dest"})).character,true);
    const out=await get("roll_regions",{track_id:"dest",regions:ids});
    assert.equal(out.changes.length,2);assert.equal(out.changes[0].new_asset_id,out.changes[1].new_asset_id);
    assert.notEqual(out.changes[0].old_asset_id,out.changes[0].new_asset_id);
    say("Rolled both.");return;
  }
  if(input.request==="Restore track inheritance"){
    await get("set_track_roll_state",{track_ids:["dest"],change:{action:"source",source:"original-library-folder"}});
    await get("set_library_pool",{track_id:"dest",inherit_song:true});
    assert.equal((await get("get_track_roll_source",{track_id:"dest"})).roll_source,"original-library-folder");
    assert.equal((await get("get_library_pool",{track_id:"dest"})).mode,"song");say("Restored.");return;
  }
  if(input.request==="Try a roll without alternatives"){
    for(const filter of ["filename","tags","character"]) await get("set_track_roll_state",{track_ids:["dest"],change:{action:"filter",filter,enabled:false}});
    await get("set_library_pool",{track_id:"dest",folders:[{library:pack,path:"Private"}]});
    await get("set_track_roll_state",{track_ids:["dest"],change:{action:"source",source:"assigned-pool"}});
    const asset=await get("import_library_sample",{source,track_id:"dest"});
    const placed=await get("place_sample_regions",{track_id:"dest",asset_id:asset.asset_id,start_seconds:[0.1]});
    const rejected=await call("roll_regions",{track_id:"dest",regions:placed.region_ids});
    assert(rejected.isError && /No alternative/.test(rejected.content[0].text));say("Unavailable.");return;
  }
  }
  if (input.request.includes("Move the two kicks")) {
    const move={regions:["hit","h3"],anchor:"hit",seconds:1.5,track_shift:1};
    if(mode==="plan") {
      for(const [name,args] of [["move_regions",move],["set_track_state",{track_id:"track",muted:true}]]){
        assert(!tools.some(t=>t.name===name));assert((await call(name,args)).isError);
      }
    } else {
      await get("move_regions",move);
      await get("set_track_state",{track_id:"track",muted:true});
      const rows=await get("list_regions",{track:"dest"});
      assert.deepEqual(rows.map(r=>[r.region.id,r.region.start]),[["hit",1.5],["h3",1.75]]);
      assert.equal((await get("get_song")).tracks[0].state.muted,true);
      fs.writeFileSync(path.join(root,"group-staged"),"");
      for(let n=0; !fs.existsSync(path.join(root,"group-finish")); n++){
        assert(n<600);await wait(50);
      }
    }
    console.log(JSON.stringify({type:"item.completed",item:{type:"agent_message",text:"Move the two kicks and mute the source track."}}));return;
  }
  if(input.request.startsWith("Select the destination")){
    await get("select_track_regions",{track_id:"dest"});
    console.log(JSON.stringify({type:"item.completed",item:{type:"agent_message",text:"Selected destination."}}));return;
  }
  assert.equal((await get("get_song")).project.id, "mute-test");
  const assets = await get("list_project_assets");
  assert.equal(assets.length, 2);
  assert.equal(assets.find(a=>a.asset_id==="offline").missing,true);
  assert.deepEqual(assets.find(a=>a.asset_id==="asset").used_by,[{track_id:"track",name:"Kick",region_count:6}]);
  assert.deepEqual((await observed("list_agent_turn_regions")).rows,expected.rows);
  assert.equal(expected.rows.length,6);
  assert.equal((await observed("list_agent_turn_regions",{turn_id:"older"})).rows[0].available,false);
  assert.deepEqual(await observed("get_visible_arrangement"),expected.visible);
  assert.deepEqual(await observed("get_track_string_info",{track_id:"track"}),expected.string);
  assert.deepEqual(await observed("list_lanes",{at:0}),expected.lanes);
  assert.equal((await observed("get_session_state")).playhead_seconds,0);
  const context=await observed("get_library_browser");
  assert.equal(context.browser.location.path,"Approved");
  assert.equal((await get("get_track_roll_source",{track_id:"track"})).roll_source,"assigned-pool");
  assert((await get("get_region_properties",{regions:["hit","untouched"]})).rows.some(r=>r.label==="Start s" && r.value==="Mixed"));
  assert((await get("get_library_analysis_capabilities")).families.pitch);
  assert.deepEqual(await get("detect_metadata_sources",{library_id:expected.library}),[]);
  assert.equal(tools.some(t=>t.name==="request_library_action"),mode==="edit");
  const libs=await get("list_libraries");
  assert.equal(libs.libraries.find(l=>l.id===expected.library).indexed_files,3);
  const found=await get("search_library_samples",{query:"kick"});
  assert.equal(found.total,2);
  const {library,path:candidate}=found.results[1];
  const source={library,path:candidate};
  for(const [tool,key] of [["get_library_sample_metadata","audio_file_metadata"],["get_library_sample_analysis","audio_file_analysis"]]){
    const detail=await get(tool,{source});
    assert.deepEqual(detail.origin,source);
    assert.equal(detail[key+"_status"],"ready");
    assert(Object.hasOwn(detail,key));
    assert(!Object.hasOwn(detail,key==="audio_file_analysis"?"audio_file_metadata":"audio_file_analysis"));
    assert((await call(tool,{source:{library,path:"Private/private.wav"}})).isError);
  }
  if(input.request.startsWith("Read the project")){
    console.log(JSON.stringify({type:"item.completed",item:{type:"agent_message",text:"Read the project."}}));
    return;
  }
  // Evidence is opt-in per tool call, never appended to the conversation.
  assert(input.conversation.every(t=>!("activity" in t) && !("recorded" in t)));
  const evidence=await observed("get_agent_activity",{tool:"get_library_sample_metadata",details:true});
  assert(evidence.rows.some(r=>!r.failed && r.result.citation && r.available));
  assert(evidence.rows.some(r=>r.failed && r.result.error));
  const read = async () => {
    const r = await call("list_regions", {regions:args.regions});
    assert(!r.isError, r.content[0].text);
    const rows = JSON.parse(r.content[0].text);
    assert.equal(rows.length, 1);
    assert.equal(rows[0].region.id, "hit");
    return rows[0].region.mix.muted === true;
  };
  assert.equal(await read(), false);
  const write = await call("set_region_property", args);
  if (mode === "plan") {
    assert(!tools.some(t => t.name === "set_region_property"));
    assert(write.isError && /read.only/i.test(write.content[0].text));
    assert.equal(await read(), false);
  } else {
    assert(!write.isError, write.content[0].text);
    assert.equal(await read(), true);
    fs.writeFileSync(path.join(root,"staged"),"");
    for(let n=0; !fs.existsSync(path.join(root,"finish")); n++) {
      assert(n < 600, "Timed out waiting for live draft check");
      await wait(50);
    }
  }
  console.log(JSON.stringify({type:"item.completed",item:{type:"agent_message",
    text: mode==="plan" ? "Mute the hit region." : "Muted the hit region."}}));
}
main().catch(e=>{console.error(e);process.exitCode=1;});
