'use strict';
const test=require('node:test'),assert=require('node:assert/strict');
const fs=require('node:fs'),vm=require('node:vm'),{execFileSync}=require('node:child_process');
const source=fs.readFileSync('internal/dashboard/web/assets/app.js','utf8');
const region=(start,end)=>source.slice(source.indexOf(start),source.indexOf(end,source.indexOf(start)+start.length));

test('real Go status feeds the actual JS prediction view with compatible phase keys',()=>{
 const status=JSON.parse(execFileSync('go',['run','./internal/dashboard/testdata/statusfixture'],{encoding:'utf8',timeout:30000}));
 assert.equal(status.monitorPhase,'off');
 assert.equal(status.predictionPhase,'window_estimate');
 assert.equal(status.lastResult,'cancel (manual)');
 assert.equal(status.lastSettlementAt,1700000000000);
 assert.ok(status.predictionWindowSecondsLeft>85&&status.predictionWindowSecondsLeft<=90);
 const ctx=vm.createContext({t:key=>key});
 vm.runInContext(region('function monitoringView(', 'function renderSettingsDraft('),ctx);
 assert.equal(ctx.monitoringView(status).prediction,'window_estimate');
 assert.equal(ctx.monitoringView(status).detail,'overview.detail.pausedPrediction');
});

function savingContext(){
 let finish,title='Original';
 const pending=new Promise(resolve=>finish=resolve);
 const ctx=vm.createContext({state:{hasUnsaved:true,status:{connected:true}},getInputs:()=>({predictionTitle:title}),api:()=>pending,applyI18n(){},renderSettingsDraft(){},toast(){},t:x=>x,loadStatus:async()=>{},lang:'en'});
 vm.runInContext(region('async function save(', 'async function manualPrediction('),ctx);
 return {ctx,edit:value=>{title=value;ctx.state.hasUnsaved=true},finish:()=>finish({config:{predictionTitle:'Original',lang:'en'}})};
}
test('edits made during save remain dirty and cannot start with the old settings',async()=>{
 const {ctx,edit,finish}=savingContext();
 const pending=ctx.save();edit('New draft');finish();await pending;
 assert.equal(ctx.state.config.predictionTitle,'Original');
 assert.equal(ctx.state.hasUnsaved,true);
 assert.equal(await ctx.startAutomation(),false);
 assert.equal(ctx.state.saving,false);
});
test('unchanged save clears dirty state; overlapping config writes are refused',async()=>{
 const {ctx,finish}=savingContext();
 const pending=ctx.save();
 await assert.rejects(ctx.save(),/settings.wait/);
 finish();await pending;
 assert.equal(ctx.state.hasUnsaved,false);
});
test('status polling exposes lost connection and automatically clears it after recovery',async()=>{
 const states=[];let fail=true;
 const ctx=vm.createContext({state:{status:{running:true}},api:async()=>{if(fail)throw Error('offline');return {running:false}},render:()=>states.push(ctx.state.connectionLost)});
 vm.runInContext(region('async function loadStatus(', 'async function reloadReplays('),ctx);
 await ctx.loadStatus();assert.equal(ctx.state.connectionLost,true);
 fail=false;await ctx.loadStatus();assert.equal(ctx.state.connectionLost,false);
 assert.deepEqual(states,[true,false]);
});
test('offline actions cannot use a stale active prediction',async()=>{
 let calls=0;
 const ctx=vm.createContext({state:{connectionLost:true},toast(){},t:x=>x,api:()=>calls++});
 vm.runInContext(region('async function action(name)', 'async function checkReplayRoot('),ctx);
 await ctx.action('manual-win');assert.equal(calls,0);
});
test('a draft must be saved deliberately before start but never blocks an emergency stop',async()=>{
 const calls=[];
 const ctx=vm.createContext({state:{hasUnsaved:true,status:{running:false}},t:x=>x,toast(){},setActionBusy(){},
   go:page=>calls.push(page),api:async route=>calls.push(route),loadStatus:async fresh=>calls.push(fresh),
   save:async()=>calls.push('save'),startAutomation:async()=>calls.push('start')});
 vm.runInContext(region('async function action(name)', 'async function checkReplayRoot('),ctx);
 await ctx.action('toggle');
 assert.deepEqual(calls,['settings']);
 ctx.state.status.running=true;
 await ctx.action('toggle');
 assert.deepEqual(calls,['settings','automation/stop',true]);
 ctx.state.status.running=false;
 ctx.state.hasUnsaved=false;
 await ctx.action('toggle');
 assert.deepEqual(calls,['settings','automation/stop',true,'start',true]);
});
test('a pending stop takes precedence over a stale phase and blocks repeated commands',async()=>{
 const calls=[];
 const ctx=vm.createContext({state:{status:{running:false,active:true,stopping:true,monitorPhase:'off'}},
   t:x=>x,toast:message=>calls.push(message),setActionBusy(){},api:()=>calls.push('api')});
 vm.runInContext(region('function monitoringView(', 'function renderUpdates('),ctx);
 vm.runInContext(region('async function startAutomation(', 'async function manualPrediction('),ctx);
 vm.runInContext(region('async function action(name)', 'async function checkReplayRoot('),ctx);
 const view=ctx.monitoringView(ctx.state.status);
 assert.equal(view.phase,'stopping');
 assert.equal(view.title,'toast.stopping');
 assert.equal(view.detail,'overview.detail.stopping');
 assert.equal(view.prediction,'awaiting_result');
 await ctx.action('toggle');
 ctx.state.status.running=true;
 await ctx.action('stop');
 assert.equal(await ctx.startAutomation(),false);
 assert.deepEqual(calls,['toast.stopping','toast.stopping','toast.stopping']);
});
test('language change cannot overwrite a settings save in flight',async()=>{
 let calls=0;const field={value:'ru'};
 const ctx=vm.createContext({state:{saving:true},lang:'en',$:()=>field,toast(){},t:x=>x,api:()=>calls++});
 const translations=fs.readFileSync('internal/dashboard/web/assets/i18n.js','utf8');
 vm.runInContext(translations.slice(translations.indexOf('async function setLang(')),ctx);
 await ctx.setLang('ru');assert.equal(calls,0);assert.equal(field.value,'en');
});
test('failed save leaves the draft dirty and releases the save guard',async()=>{
 const {ctx}=savingContext();ctx.api=async()=>{throw Error('disk full')};
 await assert.rejects(ctx.save(),/disk full/);
 assert.equal(ctx.state.hasUnsaved,true);assert.equal(ctx.state.saving,false);
});
test('slow status request does not queue overlapping polls',async()=>{
 let calls=0,finish;
 const ctx=vm.createContext({state:{},render(){},api:()=>{calls++;return new Promise(resolve=>finish=resolve)}});
 vm.runInContext(region('async function loadStatus(', 'async function reloadReplays('),ctx);
 const first=ctx.loadStatus();await ctx.loadStatus();assert.equal(calls,1);
 finish({});await first;assert.equal(ctx.state.statusPending,false);
});

test('a completed write waits for a fresh status even while an older poll is pending',async()=>{
 const responses=[],seen=[];
 const ctx=vm.createContext({state:{},api:()=>new Promise(resolve=>responses.push(resolve)),render:value=>seen.push(value)});
 vm.runInContext(region('async function loadStatus(', 'async function reloadReplays('),ctx);
 const poll=ctx.loadStatus(),after=ctx.loadStatus(true),alsoAfter=ctx.loadStatus(true);
 assert.equal(responses.length,1);
 responses[0]('open');await poll;
 assert.equal(responses.length,2);
 responses[1]('settled');await Promise.all([after,alsoAfter]);
 assert.deepEqual(seen,['open','settled']);
 assert.equal(ctx.state.statusPending,false);
});

for(const route of ['status','replays'])for(const fails of [false,true]){
 test(`shutdown ignores late ${route} ${fails?'errors':'responses'} and stops new polls`,async()=>{
  let finish,calls=0;
  const pending=new Promise((resolve,reject)=>{finish=()=>fails?reject(Error('closed')):resolve({replays:[]})});
  const ctx=vm.createContext({state:{},api:()=>{calls++;return pending},render(){throw Error('rendered closed page')},showReplays(){throw Error('rendered closed replays')},toast(){throw Error('toast on closed page')}});
  vm.runInContext(region('async function loadStatus(', 'async function save('),ctx);
  const poll=route==='status'?ctx.loadStatus:ctx.reloadReplays;
  const active=poll();ctx.state.closing=true;finish();await active;await poll();assert.equal(calls,1);
 });
}
for(const name of ['quit','reset-profile'])for(const fails of [false,true]){
 test(`${name} stops timers and requests only after successful API response (${fails?'failure':'success'})`,async()=>{
  const cleared=[];let aborted=0,replaced=0;
  const body={replaceChildren(){replaced++},set innerHTML(x){replaced++}};
  const ctx=vm.createContext({state:{statusTimer:11,replaysTimer:22,requestControllers:new Set([{abort(){aborted++}}])},clearInterval:id=>cleared.push(id),api:async()=>{if(fails)throw Error('refused');return {}},confirm:()=>true,t:x=>x,toast(){},setActionBusy(){},localStorage:{clear(){}},document:{body},window:{close(){}},line:()=>({}),safe:x=>x});
  vm.runInContext(region('function hasSettingsDraft(', 'function renderInstallGuard('),ctx);
  vm.runInContext(region('function stopPolling(', 'async function save('),ctx);
  vm.runInContext(region('async function action(name)', 'async function checkReplayRoot('),ctx);
  await ctx.action(name);
  assert.deepEqual(cleared,fails?[]:[11,22]);assert.equal(aborted,fails?0:1);assert.equal(replaced,fails?0:1);assert.equal(!!ctx.state.closing,!fails);
 });
}
test('browser close guards follow config, overlay, image and in-flight drafts and stop after confirmed shutdown',()=>{
 const listeners=new Set();
 const ctx=vm.createContext({state:{},window:{
   addEventListener(name,fn){assert.equal(name,'beforeunload');listeners.add(fn)},
   removeEventListener(name,fn){assert.equal(name,'beforeunload');listeners.delete(fn)}
 }});
 vm.runInContext(region('function hasSettingsDraft(', 'function renderInstallGuard('),ctx);
 ctx.syncBrowserCloseGuard();
 assert.equal(listeners.size,0);
 for(const [object,key] of [[ctx.state,'hasUnsaved'],[ctx,'obsDirty'],[ctx,'obsImageLoading'],[ctx.state,'wideSaving']]){
   object[key]=true;
   ctx.syncBrowserCloseGuard();ctx.syncBrowserCloseGuard();
   assert.equal(listeners.size,1);
   let prevented=0;
   const event={preventDefault(){prevented++}};
   for(const listener of listeners)listener(event);
   assert.equal(prevented,1);
   assert.equal(event.returnValue,true);
   ctx.state.closing=true;
   for(const listener of listeners)listener(event);
   assert.equal(prevented,1,'confirmed shutdown must not prompt twice');
   ctx.state.closing=false;
   object[key]=false;
   ctx.syncBrowserCloseGuard();
   assert.equal(listeners.size,0);
 }
 ctx.state.hasUnsaved=true;
 ctx.window.runtime={Quit(){}};
 ctx.syncBrowserCloseGuard();
 assert.equal(listeners.size,0,'native runtime owns its own close confirmation');
});
test('explicit Quit warns about an OBS-only draft, allows cancel and waits for pending saves',async()=>{
 const prompts=[],calls=[];
 const ctx=vm.createContext({state:{},obsDirty:true,api:async route=>calls.push(route),
   window:{close(){calls.push('close')}},document:{body:{replaceChildren(){}}},
   confirm:message=>{prompts.push(message);return false},t:k=>k,toast(){},setActionBusy(){},line(){},
   stopPolling(){calls.push('stop')}});
 vm.runInContext(region('function hasSettingsDraft(', 'function renderInstallGuard('),ctx);
 vm.runInContext(region('async function action(name)', 'async function checkReplayRoot('),ctx);
 await ctx.action('quit');
 assert.deepEqual(prompts,['confirm.quit\n\nconfirm.discardSettings']);
 assert.deepEqual(calls,[]);
 assert.equal(ctx.obsDirty,true);
 ctx.state.wideSaving=true;
 await ctx.action('quit');
 assert.equal(prompts.length,1);
 ctx.state.wideSaving=false;
 ctx.confirm=()=>true;
 await ctx.action('quit');
 assert.deepEqual(calls,['quit','stop','close']);
});
