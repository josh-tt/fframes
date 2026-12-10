import {test,expect} from '@playwright/test';
import {resolve,join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {mkdirSync} from 'node:fs';

test('processing controls remain legible and usable across editor states',async({page})=>{
 const folder=process.env.FFRAMES_REVIEW_IMAGES;if(folder)mkdirSync(folder,{recursive:true});
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const ctrl=(kind,label,index=0)=>({kind,label,index,key:kind+index});
 const base={tab:'editor',source:'Deep Dive Synth Bass 03.caf',input:{region:'r'}};
 const state=async s=>page.evaluate(data=>window.libraryUpdate(data),{...base,...s});
 const save=async name=>{if(folder)await page.screenshot({path:join(folder,name+'.png')})};
 for(const [width,height] of [[288,207],[214,318],[288,560]]){
 await page.setViewportSize({width,height});await state({bind:true,controls:[]});
 const add=page.getByRole('button',{name:'Add plug-in'});await add.hover();
 const colors=await add.evaluate(el=>{const s=getComputedStyle(el);return [s.color,s.backgroundColor].map(c=>{const rgb=c.match(/[\d.]+/g).slice(0,3).map(v=>{const x=+v/255;return x<=.04045?x/12.92:((x+.055)/1.055)**2.4});return .2126*rgb[0]+.7152*rgb[1]+.0722*rgb[2]})});
 expect((Math.max(...colors)+.05)/(Math.min(...colors)+.05)).toBeGreaterThan(4.5);await save('start-hover-'+height);
 const params=['Delay time','Feedback','Wet mix'].map((name,i)=>({...ctrl('plugin_param',name,i),param:{key:name,raw:.38,descriptor:{name,min:0,max:100,unit:'%'}}}));
 const controls=[...params,...['plugins','input','listen','play','stop','place','plugin_render','plugin_add_effect','plugin_automation'].map(k=>ctrl(k,k)),ctrl('lane','Smooth')];
 for(const status of ['ready','dirty','running','failed','picker']){
 const pending=status==='running', failed=status==='failed', picker=status==='picker';
 await state({chain:['PatchChatBucketDelay.vst3'],status:pending?'running':failed?'failed':'ready',job:'j',progress:52,jobError:failed?'Plug-in could not render this input.':null,dirty:status==='dirty',lanes:[{stage:0,name:'Feedback',mode:'smooth'}],controls:picker?[ctrl('plugin_close','Back'),ctrl('plugin_pick','vst3-3/PatchChatBucketDelay.vst3')]:pending?[ctrl('cancel','Cancel render')]:failed?[ctrl('plugin_render','Render preview')]:controls});
 if(!picker&&!pending&&!failed){const take=page.getByRole('button',{name:'Take',exact:true});await take.hover();await expect(take).toBeInViewport();await take.click();await page.getByRole('button',{name:'Play audition'}).click();await expect(page.getByRole('button',{name:'Apply take…'})).toBeInViewport();}
 await save(status+'-'+height);
 if(status==='ready'){await page.getByRole('button',{name:'Apply take…'}).click();await save('apply-'+height);await page.getByRole('button',{name:'place',exact:true}).click();}

 }
 await state({bind:true,controls:[]});await page.getByRole('button',{name:'Sample tools'}).click();
 await state({controls:[ctrl('hpss','Separate harmonic / percussive'),ctrl('other','Choose second sound'),ctrl('custom','Custom processing request…')]});
 await save('tools-'+height);await page.getByRole('button',{name:'Separate harmonic / percussive'}).click();
 await state({field:['plugin_tail','Release tail','1.0'],controls:[]});await save('exact-entry-'+height); }
});

test('wide rack exposes controls, keeps audition separate from selection and preserves hidden parameters',async({page})=>{
 await page.setViewportSize({width:1190,height:208});
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const action=(kind,label,index=0)=>({kind,label,index,key:kind+index});
 const state={tab:'editor',input:{region:'test'},source:'Deep Dive Synth Bass 03.caf',chain:['PatchChatBucketDelay.vst3'],status:'ready',job:'test',lanes:[{stage:0,name:'feedback',mode:'smooth'}],controls:[
 ...[['delay_time_ms','Delay time',480,1000,'ms'],['feedback','Feedback',62,100,'%'],['wet_dry_mix','Wet mix',38,100,'%'],['tone','Tone',43,100,'%']].map(([key,name,val,max,unit],i)=>({...action('plugin_param',name,i),param:{key,raw:val/max,descriptor:{name,min:0,max,unit}}})),...['listen','play','stop','place','plugin_render','plugin_add_effect','plugins','plugin_automation'].map(k=>action(k,k)),action('lane','Smooth')]};
 await page.evaluate(s=>window.libraryUpdate(s),state);
 await expect(page.getByRole('slider')).toHaveCount(3);
 await expect(page.getByRole('slider',{name:'Wet mix'}).locator('xpath=ancestor::div[contains(@class, "dial-hit")]')).toBeInViewport();
 await page.getByRole('button',{name:'All parameters (4)'}).click();
 await page.getByRole('button',{name:'Next parameters'}).click();
 await expect(page.getByRole('slider',{name:'Tone'})).toBeVisible();
 await page.getByRole('button',{name:'Quick controls'}).click();
 await page.getByRole('button',{name:'Source',exact:true}).click();
 expect(await page.evaluate(()=>window.events.filter(e=>e.op==='editor'))).toHaveLength(0);
 await page.getByRole('button',{name:'Play audition'}).click();
 expect(await page.evaluate(()=>window.events.at(-1).label)).toBe('listen');
 await page.evaluate(s=>window.libraryUpdate({...s,auditionActive:true}),state);
 await page.getByRole('button',{name:'Stop audition'}).click();
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'sample-automation',action:'stop',input:state.input});
 await page.evaluate(s=>window.libraryUpdate(s),state);await page.getByRole('button',{name:'Take',exact:true}).click();
 if(process.env.FFRAMES_REVIEW_IMAGES){mkdirSync(process.env.FFRAMES_REVIEW_IMAGES,{recursive:true});await page.screenshot({path:join(process.env.FFRAMES_REVIEW_IMAGES,'effects-rack.png')});}
});

test('left chain selects a plug-in and the right panel keeps its sliders horizontal', async ({page})=>{
 const folder=process.env.FFRAMES_REVIEW_IMAGES;
 if(folder)mkdirSync(folder,{recursive:true});
 const action=(kind,label)=>({kind,label,key:kind,index:0});
 const makeParam=(kind,key,name)=>({...action(kind,name),key,param:{key,raw:.5,descriptor:{name,min:0,max:100,unit:'%'}}});
 const snapshot={tab:'editor',topToolbar:true,showDetails:true,source:'Ethereal Call.aif',input:{asset:'sample'},chain:['Bucket Delay.vst3','Reverb'],controls:[
  action('plugins','Change plug-in'),action('plugin_add_effect','Add effect'),action('plugin_fx_open','Reverb'),
  makeParam('plugin_param','delay_time_ms','Delay time'),makeParam('plugin_param','feedback','Feedback'),
  makeParam('plugin_fx_param','wet_level','Wet level'),action('plugin_render','Render preview')]};
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const show=overrides=>page.evaluate(data=>window.libraryUpdate(data),{...snapshot,...overrides});
 await page.setViewportSize({width:214,height:318});
 await show({panel:'chain',selectedFx:0});
 await expect(page.getByRole('button',{name:/02\s*Reverb/})).toHaveAttribute('aria-pressed','true');
 await expect(page.getByRole('slider')).toHaveCount(0);
 if(folder)await page.screenshot({path:join(folder,'plugin-chain.png'),animations:'disabled'});
 await page.getByRole('button',{name:/01\s*Bucket Delay/}).click();
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'select-primary-plugin',input:{asset:'sample'}});
 await page.setViewportSize({width:980,height:200});
 await show({panel:'controls',selectedFx:null});
 await expect(page.getByRole('button',{name:'Add effect…'})).toHaveCount(0);
 for(const name of ['Delay time','Feedback'])
  await expect(page.getByRole('slider',{name})).toHaveAttribute('aria-orientation','horizontal');
 const rows=await page.locator('.rack-faders .plug-param').evaluateAll(items=>items.map(item=>item.getBoundingClientRect().top));
 expect(rows).toHaveLength(2);
 expect(rows[0]).toBe(rows[1]);
 for (const track of await page.locator(".rack-faders .dial-hit").all()) await expect(track).toBeInViewport({ratio:1});
 if(folder)await page.screenshot({path:join(folder,'horizontal-controls.png'),animations:'disabled'});
 await show({panel:'controls',selectedFx:0});
 await expect(page.getByRole('slider',{name:'Wet level'}).locator('xpath=ancestor::div[contains(@class, "dial-hit")]')).toBeInViewport();
 await expect(page.getByRole('slider',{name:'Feedback'})).toHaveCount(0);
});

test('Sample Editor menus share the top row and leave the slider rack clear', async ({page})=>{
 const command=(kind,label,index=0)=>({kind,label,index,key:kind+index});
 const param=(key,name,i)=>({...command('plugin_param',name,i),param:{key,raw:.5,descriptor:{name,min:0,max:100}}});
 const state={tab:'editor',tempo:120,songTempo:128,topToolbar:true,input:{region:'test'},source:'Ethereal Call.aif',chain:['Bucket Delay'],controls:[
  command('plugins','Choose offline plug-in'),command('plugin_add_effect','Add effect'),
  command('input','Choose source'),command('plugin_automation','Edit automation points'),
  command('plugin_tempo','Tempo · 120 BPM'),command('hpss','Separate harmonic / percussive'),
  command('listen','Audition source'),command('stop','Stop audition'),
  command('play','Listen · A'),command('play','Listen · B',1),
  command('import','Import B',1),command('plugin_render','Render preview'),
  param('delay_time_ms','Delay time',0),param('feedback','Feedback',1),param('wet_mix','Wet mix',2),param('tone','Tone',3)]};
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const show=overrides=>page.evaluate(data=>window.libraryUpdate(data),{...state,...overrides});
 await page.setViewportSize({width:1100,height:34});
 await show({panel:'toolbar'});
 for(const name of ['Samples','Plug-ins','Automation','Takes'])
  await expect(page.getByRole('combobox',{name,exact:true})).toBeInViewport();
 const grid=page.getByRole('combobox',{name:'Grid · 120 BPM',exact:true});
 await grid.selectOption({label:'Edit tempo · 120 BPM…'});
 const bpm=page.getByRole('spinbutton',{name:'Processing tempo in BPM'});
 await expect(bpm).toBeFocused();
 await bpm.fill('132.25');
 if(process.env.FFRAMES_REVIEW_IMAGES){
  mkdirSync(process.env.FFRAMES_REVIEW_IMAGES,{recursive:true});
  await page.screenshot({path:join(process.env.FFRAMES_REVIEW_IMAGES,'tempo-inline.png')});
 }
 await bpm.press('Enter');
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'sample-automation',action:'tempo',value:'132.25'});
 await grid.selectOption({label:'Use song tempo · 128 BPM'});
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({action:'song-tempo'});
 await page.getByRole('combobox',{name:'Plug-ins',exact:true}).selectOption({label:'Show all parameters'});
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'sample-display-options',allParameters:true});
 await page.getByRole('combobox',{name:'Takes',exact:true}).selectOption({label:'B'});
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'sample-display-options',output:1});
 if(process.env.FFRAMES_REVIEW_IMAGES){
  mkdirSync(process.env.FFRAMES_REVIEW_IMAGES,{recursive:true});
  await page.screenshot({path:join(process.env.FFRAMES_REVIEW_IMAGES,'sample-toolbar.png'),animations:'disabled'});
 }
 await page.getByRole('combobox',{name:'Samples',exact:true}).selectOption({label:'Open from Project Media…'});
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'open-project-sample'});
 await page.getByRole('combobox',{name:'Samples',exact:true}).selectOption({label:'Import audio file…'});
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'import-project-sample'});
 await page.getByRole('button',{name:'Expand',exact:true}).click();
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'editor-window',action:'expand'});
 await page.setViewportSize({width:330,height:34});
 await expect(page.getByRole('combobox',{name:'Editor menu',exact:true})).toBeInViewport();
 await page.getByRole('combobox',{name:'Editor menu',exact:true}).selectOption({label:'Edit tempo · 120 BPM…'});
 await expect(bpm).toBeFocused();
 await bpm.press('Escape');
 await expect(page.getByRole('combobox',{name:'Editor menu',exact:true})).toBeVisible();
 await page.setViewportSize({width:900,height:200});
 await show({panel:'controls',allParameters:true,parameterFilter:'Tone',previewOutput:1});
 await expect(page.getByRole('combobox')).toHaveCount(0);
 await page.getByRole('button',{name:'Source',exact:true}).click();
 await expect(page.getByRole('button',{name:'Play audition'})).toBeVisible();
 await page.getByRole('button',{name:'Play audition'}).click();
 expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'editor',label:'Audition source'});
 await expect(page.getByRole('slider',{name:'Tone'}).locator('xpath=ancestor::div[contains(@class, "dial-hit")]')).toBeInViewport();
 await expect(page.getByRole('slider')).toHaveCount(1);
 await page.getByRole('button',{name:'Apply take…'}).click();
 await expect(page.getByRole('button',{name:'Import B'})).toBeVisible();
});

test('compact waveform leaves only audition and render in the controls surface', async ({page})=>{
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const state={tab:'editor',panel:'controls',topToolbar:true,showDetails:false,source:'Ethereal Call.aif',status:'ready',job:'j',controls:[
  {kind:'plugin_param',label:'Feedback',key:'feedback',param:{key:'feedback',raw:.5,descriptor:{name:'Feedback',min:0,max:100}}},
  ...[['listen','Listen to source'],['play','Listen · take'],['stop','Stop audition'],['plugin_render','Render preview'],['import','Add to Project Media']].map(([kind,label])=>({kind,label,key:kind,index:0}))
 ]};
 await page.setViewportSize({width:850,height:53});
 await page.evaluate(s=>window.libraryUpdate(s),state);
 await expect(page.getByRole('slider')).toHaveCount(0);
 await expect(page.getByRole('button',{name:'Source',exact:true})).toBeInViewport();
 await expect(page.getByRole('button',{name:'Take',exact:true})).toBeInViewport();
 await expect(page.getByRole('button',{name:'Render preview'})).toBeInViewport();
 await page.evaluate(s=>window.libraryUpdate({...s,auditionActive:true}),state);
 await expect(page.getByRole('button',{name:'Stop audition'})).toBeInViewport();
 await page.setViewportSize({width:850,height:154});
 await page.evaluate(s=>window.libraryUpdate({...s,showDetails:true}),state);
 await expect(page.getByRole('slider',{name:'Feedback'}).locator('xpath=ancestor::div[contains(@class, "dial-hit")]')).toBeInViewport();
});

test('empty footer offers a plug-in and keeps Render in place',async({page})=>{
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.setViewportSize({width:760,height:53});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const state={tab:'editor',panel:'controls',topToolbar:true,showDetails:false,bind:true,source:'Bass.caf',controls:[]};
 await page.evaluate(s=>window.libraryUpdate(s),state);
 const add=page.getByRole('button',{name:'Add plug-in…'}), render=page.getByRole('button',{name:'Render preview'});
 await expect(render).toBeDisabled(); await expect(render).toBeInViewport({ratio:1});
 await add.hover();await expect(page.getByRole('button',{name:'Take',exact:true})).toBeDisabled();
 if(process.env.FFRAMES_REVIEW_IMAGES)await page.screenshot({path:join(process.env.FFRAMES_REVIEW_IMAGES,'empty-footer.png')});
 await add.click();expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'bind',next:'plugins'});
 await page.getByRole('button',{name:'Play audition'}).click();expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'bind',next:'listen'});
 await page.evaluate(s=>window.libraryUpdate({...s,panel:'chain',bind:false,chain:['Bucket Delay'],controls:[{kind:'plugin_remove',index:0,key:'remove0',label:'Remove Bucket Delay'}]}),state);
 await page.getByRole('button',{name:'Remove Bucket Delay'}).click();expect(await page.evaluate(()=>window.events.at(-1))).toMatchObject({op:'editor',key:'remove0'});
});

test('exact values add, change and delete points while preserving other lanes',async({page})=>{
 await page.setViewportSize({width:880,height:220});
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const original=[{parameter:'mix',beat:0,value:.3,interpolation:'step'}];
 const state={tab:'editor',panel:'controls',source:'Test',input:{asset:'a'},durationBeats:8,chain:['Delay'],focus:[0,'feedback'],field:['plugin_automation','',JSON.stringify(original)],controls:['mix','feedback'].map(key=>({kind:'plugin_param',key,param:{key,raw:.25,descriptor:{name:key}}}))};
 await page.evaluate(s=>window.libraryUpdate(s),state);
 await expect(page.getByLabel('Automation curve')).toHaveCount(0);
 await page.getByRole('button',{name:'Add point'}).click();
 await page.getByLabel('Point value percent').fill('20');
 await page.getByRole('button',{name:'Add point'}).click();
 await page.getByLabel('Curve to next point').selectOption('smooth');
 await page.getByLabel('Point beat').fill('0');await page.getByRole('button',{name:'Save automation'}).click();await expect(page.getByRole('alert')).toBeVisible();
 await page.getByLabel('Point beat').fill('6');await page.getByLabel('Point value percent').fill('82');
 await page.getByRole('button',{name:'Add point'}).click();await page.getByRole('button',{name:'Delete point'}).click();
 await page.getByLabel('Select point').selectOption({label:'Point 2 · beat 6'});
 if(process.env.FFRAMES_REVIEW_IMAGES)await page.screenshot({path:join(process.env.FFRAMES_REVIEW_IMAGES,'automation-editor.png')});
 await page.getByRole('button',{name:'Save automation'}).click();
 expect(JSON.parse(await page.evaluate(()=>window.events.at(-1).value))).toEqual([...original,{parameter:'feedback',beat:0,value:.2,interpolation:'linear'},{parameter:'feedback',beat:6,value:.82,interpolation:'smooth'}]);
 await page.getByRole('button',{name:'Cancel'}).click();
 expect(await page.evaluate(()=>window.events.at(-1))).toEqual({op:'field',kind:'plugin_automation',id:''});
});

test('a selected breakpoint edits its own value and Live has one play/stop control',async({page})=>{
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 const param={kind:'plugin_param',label:'Feedback',index:0,key:'p',param:{key:'feedback',raw:.2,plugin:'Bucket Delay',descriptor:{name:'Feedback',min:0,max:100}}};
 const state={tab:'editor',panel:'controls',topToolbar:true,canLive:true,showDetails:true,focus:[0,'feedback'],point:{beat:2,value:.65},sampleAutomation:{live:null},source:'Hit.wav',input:{asset:'a'},chain:['Bucket Delay'],controls:[param,...['plugin_render','listen','stop'].map(kind=>({kind,label:kind,index:0,key:kind}))]};
 const update=s=>page.evaluate(d=>window.libraryUpdate(d),s);
 await update(state);
 const field=page.getByRole('spinbutton',{name:'Feedback value'});await expect(field).toHaveValue('65');
 await field.fill('75');await field.press('Enter');
 expect(await page.evaluate(()=>window.events.some(m=>m.pointBeat===2&&m.raw===.75))).toBeTruthy();
 await page.getByRole('button',{name:'Live',exact:true}).click();await page.getByRole('button',{name:'Play audition'}).click();
 expect(await page.evaluate(()=>window.events.at(-1).action)).toBe('live');
 await update({...state,sampleAutomation:{live:'playing'}});await page.getByRole('button',{name:'Stop audition'}).click();
 expect(await page.evaluate(()=>window.events.at(-1).action)).toBe('stop');
});

test('parameter pages fit the rack without moving the footer or changing sound',async({page})=>{
 const controls=Array.from({length:97},(_,i)=>({kind:'plugin_param',index:i,key:'p'+i,label:'Parameter '+i,param:{key:'p'+i,raw:.4,descriptor:{name:'Envelope modulation '+i}}}));
 const data={tab:'editor',panel:'controls',topToolbar:true,allParameters:true,chain:['Envelope Wah'],status:'ready',controls:[...controls,{kind:'plugin_render',key:'render',label:'Render preview'}]};
 await page.addInitScript(()=>{window.events=[];window.ipc={postMessage:m=>window.events.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve('libraries.html')).href);
 await page.setViewportSize({width:1268,height:145});await page.evaluate(s=>window.libraryUpdate(s),data);
 const footer=page.locator('footer'),next=page.getByRole('button',{name:'Next parameters'}),prev=page.getByRole('button',{name:'Previous parameters'});
 await expect(page.getByRole('slider')).toHaveCount(4);await expect(prev).toBeDisabled();
 const y=(await footer.boundingBox()).y;
 await next.click();await expect(page.getByRole('slider',{name:'Envelope modulation 4',exact:true})).toBeVisible();
 expect((await footer.boundingBox()).y).toBe(y);
 if(process.env.FFRAMES_REVIEW_IMAGES) await page.screenshot({path:join(process.env.FFRAMES_REVIEW_IMAGES,'parameter-pages.png')});
 await page.setViewportSize({width:560,height:145});await expect(page.getByRole('slider')).toHaveCount(2);
 await page.setViewportSize({width:340,height:145});await expect(page.getByRole('slider')).toHaveCount(1);
 await expect(page.getByRole('slider',{name:'Envelope modulation 4',exact:true})).toBeVisible();
 await page.evaluate(s=>window.libraryUpdate({...s,parameterFilter:'modulation 96'}),data);
 await expect(page.getByRole('slider',{name:'Envelope modulation 96',exact:true})).toBeVisible();
 await expect(next).toHaveCount(0);expect(await page.evaluate(()=>window.events.filter(e=>e.op==='editor'))).toHaveLength(0);
});
