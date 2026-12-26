'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const vm=require('node:vm');

const dir=path.join(__dirname,'..','internal','dashboard','web');
const html=fs.readFileSync(path.join(dir,'index.html'),'utf8');
const names=['core.js','i18n.js','replays.js','diagnostics.js','onboarding.js','app.js'];
const js=names.map(name=>fs.readFileSync(path.join(dir,'assets',name),'utf8')).join('\n');
const ids=new Set([...html.matchAll(/\bid="([^"]+)"/g)].map(match=>match[1]));

test('all static UI ID dependencies remain after deleting old dashboard',()=>{
 const selectors=[...js.matchAll(/\$\(['"]([\w-]+)['"]\)/g)].map(match=>match[1]);
 for(const id of selectors)assert.ok(ids.has(id),'Missing live UI element: '+id);
 for(const old of ['recent-list','log-preview','dashboard-grid','watch-tag','dash-channel','footer-mode'])
   assert.ok(!ids.has(old),'Unused game dashboard element: '+old);
 assert.equal((html.match(/role="tab"\s/g)||[]).length,3);
 assert.ok(html.includes('id="diagnostics-details"'));
 assert.ok(html.includes('id="overview-alert"'));
 assert.ok(html.includes('id="overview-last-map"'));
 assert.ok(!html.includes('topbar-art'));
});

function harness(){
 const elements=new Map();
 const get=id=>{
  if(!elements.has(id))elements.set(id,{
   id, textContent:'',hidden:false,dataset:{},attrs:{},value:'',
   classList:{classes:new Set(),toggle(key,on){ if(on)this.classes.add(key);else this.classes.delete(key); }},
   setAttribute(key,value){this.attrs[key]=value;},contains(){return false}
  });
  return elements.get(id);
 };
 const btn=get('main-button');
 const actions=['manual-win','manual-loss','manual-cancel','manual-sync','recheck-result'].map(action=>{
  const button=get(action);button.dataset.action=action;return button;
 });
 const t=(key,vars)=>key==='minimal.lastEvent'?'Latest: '+vars.message:key==='manual.lastResult'?vars.result+' '+vars.time:key;
 const context={
  $:get,document:{querySelector:(sel)=>sel==='.overview-toggle'?btn:null,querySelectorAll:()=>actions},
  state:{config:{playerName:'Demo'},status:null,replays:[]},
  lang:'en',t,predictionStartLabel:at=>'Opened '+at,showLogs:()=>{},renderWizard:()=>{}
 };
 vm.createContext(context);
 const source=fs.readFileSync(path.join(dir,'assets','app.js'),'utf8');
 const from=source.indexOf('function monitoringView(');
 const end=source.indexOf('async function loadStatus(',from);
 assert.ok(from>=0&&end>from);
 vm.runInContext(source.slice(from,end),context);
 return {context,get,btn};
}
test('Home shows real viewer points with the latest match and one action',()=>{
 const {context,get,btn}=harness();
 context.state.replays=[{map:'Dragon Shire',result:'win'}];
 context.render({version:'0.9.0',running:true,active:false,realMode:false,connected:true,
   twitchPhase:'connected',channel:'demo',predictionPhase:'none',monitorPhase:'watching',
   logs:[{time:'15:00:00',message:'Watching for lobby'}]});
 assert.equal(get('overview-state-title').textContent,'overview.state.watching');
 assert.equal(get('app-version').textContent,'v0.9.0');
 assert.equal(get('overview-twitch').textContent,'@demo');
 assert.equal(get('top-connected-text').textContent,'Twitch · @demo');
 assert.equal(get('overview-last-map').textContent,'Dragon Shire');
 assert.equal(get('overview-last-outcome').textContent,'badge.win');
 assert.equal(get('overview-alert').hidden,true);
 assert.equal(get('automation-mode-detail').textContent,'minimal.realDetail');
 assert.equal(btn.dataset.action,'toggle');
 assert.equal(get('start-label').textContent,'start.stop');
});

test('the last recorded Prediction is independent of the selected channel and requested outcome',()=>{
 const {context,get}=harness(),box=get('overview-last-settlement');
 const st={lastSettlementAt:1700000000000,channel:'other',connected:true,pendingOutcome:'win'};
 for(const [raw,label] of [['cancel (manual)','manual.canceled'],['win (Twitch)','badge.win'],['loss (match.StormReplay)','badge.loss']]){
  context.render({...st,lastResult:raw});
  assert.equal(box.hidden,false);assert.ok(box.textContent.startsWith(label+' '));
  assert.ok(!box.textContent.includes('other'));
 }
 for(const raw of ['external (Twitch)','legacy win','','win (']) {
  context.render({...st,lastResult:raw});assert.equal(box.textContent,'manual.lastCompleted');
 }
 for(const override of [{active:true},{creationUnconfirmed:true},{lastSettlementAt:0},{lastSettlementAt:'invalid'}]){
  context.render({...st,...override});assert.equal(box.hidden,true);
 }
});
test('uncertain Twitch creation stays visible after restart',()=>{
 const {context,get}=harness();
 context.render({running:false,active:false,realMode:true,connected:true,
  twitchPhase:'connected',monitorPhase:'off',creationUnconfirmed:true,logs:[]});
 assert.equal(get('overview-alert').hidden,false);
 assert.equal(get('overview-alert').textContent,'minimal.creationUnconfirmed');
 assert.equal(get('prediction-scan-message').textContent,'replay.scan.creation_unconfirmed');
});

test('failed creation preflight is visible on Home without claiming an uncertain remote creation',()=>{
 const {context,get}=harness();
 context.render({running:true,active:false,connected:true,monitorPhase:'watching',
  replayScan:{code:'create_error',detail:'An unfinished Prediction exists'},logs:[]});
 assert.equal(get('overview-alert').hidden,false);
 assert.match(get('overview-alert').textContent,/replay.scan.create_error.*unfinished Prediction/);
 assert.equal(get('reconcile-creation').hidden,true);
});
test('unconfirmed wager requires explicit reconciliation before starting',async()=>{
 const {context,get,btn}=harness();
 context.render({running:false,active:false,realMode:true,connected:true,
  twitchPhase:'connected',monitorPhase:'off',creationUnconfirmed:true,logs:[]});
 assert.equal(get('reconcile-creation').hidden,false);
 assert.equal(btn.hidden,true);
 context.render({running:false,active:false,realMode:true,connected:true,
  twitchPhase:'connected',monitorPhase:'off',creationUnconfirmed:false,logs:[]});
 assert.equal(get('reconcile-creation').hidden,true);
 assert.equal(btn.hidden,false);
});

test('a configured player who is disconnected gets a direct Twitch connection action',()=>{
 const {context,get,btn}=harness();
 context.render({running:false,active:false,connected:false,logs:[]});
 assert.equal(btn.dataset.action,'twitch-settings');
 assert.equal(get('start-label').textContent,'twitch.connect');
 assert.equal(get('overview-state-title').textContent,'overview.connect.title');
});

test('pending settlement keeps the matching retry and read-only sync available',()=>{
 const {context,get}=harness();
 const st={active:true,activePredictionId:'a',activePredictionStartedAt:1000,pendingOutcome:'loss'};
 context.render(st);
 assert.equal(get('prediction-phase').textContent,'manual.awaitingConfirmation');
 assert.equal(get('prediction-started').textContent,'Opened 1000');
 for(const action of ['manual-win','manual-cancel','recheck-result'])assert.equal(get(action).disabled,true);
 for(const action of ['manual-win','manual-cancel','recheck-result'])assert.equal(get(action).hidden,true);
 assert.equal(get('manual-loss').textContent,'manual.retry');
 for(const action of ['manual-loss','manual-sync'])assert.equal(get(action).disabled,false);
 context.state.connectionLost=true;context.render(st);
 assert.equal(get('overview-state-title').textContent,'overview.offline');
 assert.equal(get('top-connected-text').textContent,'top.unknown');
 assert.equal(get('top-connection').classList.classes.has('connected'),false);
 for(const action of ['manual-loss','manual-sync'])assert.equal(get(action).disabled,true);
 context.state.connectionLost=false;context.render({...st,pendingOutcome:''});
 for(const action of ['manual-win','manual-loss','manual-cancel','recheck-result','manual-sync'])assert.equal(get(action).disabled,false);
 for(const action of ['manual-win','manual-cancel','recheck-result'])assert.equal(get(action).hidden,false);
});

test('a local state write failure remains actionable after monitoring is paused',()=>{
 const {context,get}=harness();
 const st={active:true,activePredictionId:'p',activePredictionStartedAt:1000,
  replayScan:{code:'state_save_error',detail:'Disk full',checkedAt:Date.now()}};
 context.render({...st,running:true});
 assert.match(get('prediction-scan-message').textContent,/state_save_error.*retrySave/);
 assert.equal(get('prediction-scan-raw').textContent,'Disk full');
 assert.equal(get('prediction-scan-details').hidden,false);
 context.render({...st,running:false});
 assert.match(get('prediction-scan-message').textContent,/state_save_error.*resumeSave/);
});
test('real viewer-point mode remains visibly warned; missing player opens setup',()=>{
 const {context,get,btn}=harness();
 context.render({running:true,active:true,realMode:true,connected:false,
   twitchPhase:'unverified',predictionPhase:'window_estimate',monitorPhase:'tracking',
   predictionWindowSecondsLeft:45,logs:[]});
 assert.equal(get('overview-alert').hidden,false);
 assert.equal(get('overview-alert').textContent,'minimal.twitchWarning');
 assert.equal(get('automation-mode').textContent,'prediction.label');
 context.state.config={playerName:'',playerToonHandle:''};
 context.render({running:false,active:false,realMode:false,connected:false,
   twitchPhase:'disconnected',monitorPhase:'off',predictionPhase:'none',logs:[]});
 assert.equal(get('overview-state-title').textContent,'minimal.setup.title');
 assert.equal(btn.dataset.action,'wizard');
 assert.equal(get('start-label').textContent,'minimal.configure');
});
test('removed game-themed layout does not leak into base CSS',()=>{
 const css=fs.readFileSync(path.join(dir,'assets','style.css'),'utf8');
 assert.ok(!css.includes('clip-path'));
 assert.ok(!css.includes('url(\'./hero.webp\')'));
 assert.ok(!css.includes('grid-template-rows:132px'));
 assert.match(css,/--accent:\s*#9a9bf8/);
});

test('correlation failure stays visible after a paused recheck and keeps manual decisions available',()=>{
 for(const code of ['correlation_unavailable','correlation_ambiguous','correlation_incomplete','correlation_mismatch','settle_error','create_error']){
  const {context,get}=harness();
  context.render({running:false,active:true,activeDryRun:false,realMode:true,connected:true,
   twitchPhase:'connected',predictionPhase:'pending',monitorPhase:'off',logs:[],
   replayScan:{code,checkedAt:Date.now()}});
  assert.equal(get('prediction-scan-message').textContent,'replay.scan.'+code);
  assert.equal(get('prediction-manual').hidden,false);
 }
});
