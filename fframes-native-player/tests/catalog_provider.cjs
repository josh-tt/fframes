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
