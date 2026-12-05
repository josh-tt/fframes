#!/usr/bin/env node
// Scripted provider for the isolated native integration test. Uses the ordinary
// Codex process protocol and the loopback MCP endpoint handed to that process.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));

async function main() {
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
    assert((await call(tool,{source:{library,path:"private.wav"}})).isError);
  }
  if(input.request.startsWith("Read the project")){
    console.log(JSON.stringify({type:"item.completed",item:{type:"agent_message",text:"Read the project."}}));
    return;
  }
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
