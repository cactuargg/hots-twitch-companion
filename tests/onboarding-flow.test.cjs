'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const vm=require('node:vm');

const root=path.join(__dirname,'..');
const html=fs.readFileSync(path.join(root,'internal/dashboard/web/index.html'),'utf8');
const source=fs.readFileSync(path.join(root,'internal/dashboard/web/assets/onboarding.js'),'utf8');
const start=source.indexOf('const wiz={step:0,max:2,busy:false};');
assert.ok(start>=0);

function setup(){
  const elements=new Map(), calls=[];
  const make=()=>({
    value:'',textContent:'',hidden:false,disabled:false,open:false,dataset:{},className:'',
    children:[],attrs:{},isConnected:true,
    setAttribute(name,value){this.attrs[name]=value;},removeAttribute(name){delete this.attrs[name];},
    getClientRects(){return this.hidden?[]:[{}]},
    classList:{toggle(){}},
    focus(){this.focused=true;},
    append(child){this.children.push(child);},
    replaceChildren(){this.children=[]}
  });
  const $=id=>{if(!elements.has(id))elements.set(id,make());return elements.get(id)};
  const sections=[0,1,2].map(step=>Object.assign(make(),{dataset:{step:String(step)}}));
  const back=make(),shell=make(),trigger=make();
  const doc={
    activeElement:trigger,body:make(),
    querySelectorAll:sel=>sel==='.wizard-body section'?sections:[],
    querySelector:sel=>sel==='[data-wiz="back"]'?back:sel==='.shell'?shell:null,
    createElement:()=>make()
  };
  $('wizard').hidden=true;
  $('playerName').value='Old player';
  $('clientId').value='';
  $('realMode').checked=false;
  const state={
    config:{playerName:'Old player',playerToonHandle:'',clientId:'',realMode:false,wizardDone:false},
    status:{running:false,realMode:false,connected:false,twitchPhase:'disconnected'},
    hasUnsaved:false
  };
  const ctx={
    $,document:doc,state,
    t:(key,vars)=>vars?key+':'+JSON.stringify(vars):key,
    confirm:()=>true,
    renderPlayerPickers(){},renderPredictionPreviews(){},renderSettingsDraft(){},render(){},gameProfileOptions(){},
    toast(msg,err){ctx.lastToast={msg,err}},
    go(page){ctx.page=page},
    setInputs(config){
      $('playerName').value=config.playerName||'';
      $('toonHandle').value=config.playerToonHandle||'';
      $('clientId').value=config.clientId||'';
    },
    async api(route,method,data){
      calls.push({type:'api',route,data});
      if(route==='config'){state.config={...data};return {config:state.config};}
      if(route==='automation/start'){state.status.running=true;return {};}
      if(route==='auth')return {code:'AUTHCODE',verificationUri:'https://www.twitch.tv/activate'};
      return {};
    },
    async loadStatus(){},async reloadReplays(){},
    code:{authUrl:''},openExternalLink(url){calls.push({type:'open',url})},window:{open(){}},
    async copyTwitchCode(){},getInputs:()=>({...state.config})
  };
  vm.createContext(ctx);
  const profiles=fs.readFileSync(path.join(root,'internal/dashboard/web/assets/game-profiles.js'),'utf8');
  vm.runInContext("let gameProfileID='',gameProfilesDraft=[];\n"+profiles.slice(profiles.indexOf('function stashGameProfile('),profiles.indexOf('function loadGameProfiles(')),ctx);
  const app=fs.readFileSync(path.join(root,'internal/dashboard/web/assets/app.js'),'utf8');
  vm.runInContext(app.slice(app.indexOf('async function startAutomation('),app.indexOf('async function manualPrediction(')),ctx);
  vm.runInContext(source.slice(start),ctx);
  return {ctx,$,calls,state,sections,back,shell,trigger};
}

test('Wizard has three focused steps and a single explicit live launch CTA',()=>{
 const wizard=html.slice(html.indexOf('<div class="wizard-backdrop"'));
 assert.deepEqual([...wizard.matchAll(/<section data-step="(\d+)"/g)].map(m=>m[1]),['0','1','2']);
 assert.equal((wizard.match(/data-wiz="next"/g)||[]).length,1);
 assert.equal((wizard.match(/data-wiz="start"/g)||[]).length,0,'No duplicate Start button');
 assert.ok(wizard.includes('id="wz-twitch-details"'));
 assert.ok(wizard.includes('id="wz-safe-note"'));
 assert.ok(wizard.includes('id="wizard-player-picker"'));
 assert.ok(wizard.includes('id="wz-preview-title"'));
 const labels=[...wizard.matchAll(/\bid="([^"]+)"/g)].map(m=>m[1]);
 assert.equal(labels.length,new Set(labels).size,'Duplicate wizard IDs');
});

test('Cancelling launch or missing Twitch never starts Predictions or finishes setup',async()=>{
 for(const connected of [false,true]){
  const {ctx,$,calls,state}=setup();ctx.openWizard();$('wz-player').value='Streamer';
  vm.runInContext('wiz.step=2',ctx);state.status.connected=connected;ctx.confirm=()=>false;
  assert.equal(await ctx.wizNext(),false);
  assert.equal(calls.some(c=>c.route==='automation/start'),false);
  assert.equal(state.config.wizardDone,false);
  assert.equal($('wizard').hidden,false);
 }
});

test('Player selection is required for next, but replay parsing is optional',async()=>{
 const {ctx,$,calls}=setup();
 ctx.openWizard();
 $('wz-player').value='';
 assert.equal($('wizard').hidden,false);
 assert.equal(await ctx.wizNext(),false);
 assert.equal($('wz-player').focused,true);
 assert.equal($('wz-player').attrs['aria-invalid'],'true');
 assert.equal($('wz-player-error').hidden,false);
 assert.equal(calls.length,0);
 $('wz-player').value='HotSStreamer';
 assert.equal(await ctx.wizNext(),true);
 assert.equal($('playerName').value,'HotSStreamer');
 assert.equal(calls[0].route,'config');
 assert.equal(vm.runInContext('wiz.step',ctx),1);
});

test('Twitch connection is required before proceeding to live launch',async()=>{
 const {ctx,$,calls,state}=setup();
 ctx.openWizard();
 $('wz-player').value='HotSStreamer';
 await ctx.wizNext();
 assert.equal(await ctx.wizNext(),false);
 assert.equal(vm.runInContext('wiz.step',ctx),1);
 state.status.connected=true;
 assert.equal(await ctx.wizNext(),true);
 assert.equal(vm.runInContext('wiz.step',ctx),2);
 assert.equal(calls.filter(c=>c.route==='auth').length,0);
 assert.equal($('wiz-next').textContent,'onboarding.simple.start');
 assert.equal($('wiz-skip').textContent,'onboarding.simple.finishLater');
});

test('Twitch connect with no Client ID reveals the exact field, not an API request',async()=>{
 const {ctx,$,calls}=setup();
 ctx.openWizard();
 vm.runInContext('wiz.step=1',ctx);
 assert.equal(await ctx.wizardAction('auth'),false);
 assert.equal($('wz-twitch-details').open,true);
 assert.equal($('wz-client').focused,true);
 assert.equal(calls.length,0);
});

test('Twitch step follows device authorization, drops an expired code and allows retry',async()=>{
 const {ctx,$,state,calls}=setup();
 state.status.hasTwitchApp=true;
 ctx.openWizard();
 await ctx.wizNext();
 assert.equal($('wiz-next').textContent,'twitch.connect');
 assert.equal(await ctx.wizNext(),true);
 assert.equal($('wz-auth-code').textContent,'AUTHCODE');
 assert.equal($('wz-auth-box').hidden,false);
 assert.equal($('wiz-next').textContent,'auth.activate');
 await ctx.wizNext();
 assert.equal(calls.at(-1).type,'open');
 assert.equal(calls.filter(c=>c.route==='auth').length,1);
 state.status={...state.status,authPending:true,authCode:'AUTHCODE',twitchPhase:'authorizing'};
 ctx.renderWizard();
 state.status={...state.status,authPending:false,authCode:'',twitchPhase:'disconnected'};
 ctx.renderWizard();
 assert.equal($('wz-auth-box').hidden,true);
 assert.equal($('wz-auth-code').textContent,'');
 assert.equal($('wiz-next').textContent,'twitch.connect');
 assert.match($('wz-twitch-status').textContent,/retry/);
 state.status={...state.status,connected:true,twitchPhase:'connected'};
 ctx.renderWizard();
 assert.equal($('wiz-next').textContent,'wiz.next');
 assert.equal(await ctx.wizNext(),true);
 assert.equal(vm.runInContext('wiz.step',ctx),2);
});

test('wizard owns keyboard focus and Escape returns to its opener without writing config',()=>{
 const {ctx,$,shell,trigger,calls}=setup();
 ctx.openWizard();
 assert.equal(shell.inert,true);
 assert.equal($('wz-heading-0').focused,true);
 const first=$('lang-en'),last=$('wiz-next');
 $('wizard').querySelectorAll=()=>[first,last];
 ctx.handleWizardKey({key:'Tab',target:last,preventDefault(){}});
 assert.equal(first.focused,true);
 ctx.handleWizardKey({key:'Tab',shiftKey:true,target:first,preventDefault(){}});
 assert.equal(last.focused,true);
 ctx.handleWizardKey({key:'Escape',preventDefault(){}});
 assert.equal($('wizard').hidden,true);
 assert.equal(shell.inert,false);
 assert.equal(trigger.focused,true);
 assert.deepEqual(calls,[]);
});

test('Start confirms real Predictions, starts automation and marks setup complete',async()=>{
 const {ctx,$,calls,state}=setup();
 ctx.openWizard();
 $('wz-player').value='HotSStreamer';
 vm.runInContext('wiz.step=2',ctx);
 state.status.connected=true;
 state.config.realMode=true;
 $('realMode').checked=true;
 assert.equal(await ctx.wizNext(),true);
 assert.equal(calls[0].route,'config');
 assert.equal(calls[0].data.realMode,true);
 assert.equal(calls[1].route,'automation/start');
 assert.equal(calls[1].data.confirmedRealMode,true);
 assert.equal(calls[2].route,'config');
 assert.equal(calls[2].data.wizardDone,true);
 assert.equal(calls[2].data.realMode,true);
 assert.equal($('wizard').hidden,true);
 assert.equal(ctx.page,'dashboard');
});

test('A running monitor cannot be started again from wizard',async()=>{
 const {ctx,$,calls,state}=setup();
 ctx.openWizard();
 $('wz-player').value='HotSStreamer';
 vm.runInContext('wiz.step=2',ctx);
 state.status.running=true;
 state.status.realMode=true;
 const ok=await ctx.wizNext();
 assert.equal(ok,false);
 assert.equal(calls.length,0);
 assert.equal($('wizard').hidden,false);
});

test('Dismiss stores wizardDone without saving unrelated advanced Settings drafts',async()=>{
 const {ctx,$,calls,state}=setup();
 ctx.openWizard();
 $('clientId').value='UNSAVED-CLIENT-ID';
 state.hasUnsaved=true;
 assert.equal(await ctx.wizardSkip(),true);
 assert.equal(calls.length,1);
 assert.equal(calls[0].route,'config');
 assert.equal(calls[0].data.clientId,'');
 assert.equal(calls[0].data.wizardDone,true);
 assert.equal($('wizard').hidden,true);
});

test('Failure to start leaves wizard open and never marks setup completed',async()=>{
 const {ctx,$,calls,state}=setup();
 ctx.openWizard();
 $('wz-player').value='HotSStreamer';
 state.status.connected=true;
 vm.runInContext('wiz.step=2',ctx);
 ctx.api=async(route,method,data)=>{
   calls.push({type:'api',route,data});
   if(route==='automation/start')throw new Error('Start failed');
   return {config:data};
 };
 assert.equal(await ctx.wizNext(),false);
 assert.equal($('wizard').hidden,false);
 assert.equal(state.config.wizardDone,false);
 assert.equal(calls.some(c=>c.route==='config'&&c.data.wizardDone),false);
});

test('manual nickname in wizard clears the prior account handle and preserves unrelated settings drafts',async()=>{
 const {ctx,$,calls,state}=setup();
 state.config.playerToonHandle='2-Hero-1-11';
 state.config.predictionTitle='Saved prediction';
 const profile={id:'main',name:'Main',playerName:'Old player',playerToonHandle:'2-Hero-1-11',replayRoot:''};
 state.config.gameProfiles=[profile];
 state.config.activeGameProfile='main';
 vm.runInContext('gameProfileID="main";gameProfilesDraft=state.config.gameProfiles.map(p=>({...p}))',ctx);
 $('toonHandle').value='2-Hero-1-11';
 $('game-profile-name').value='Draft profile name';
 $('predTitle').value='Draft prediction';
 state.hasUnsaved=true;
 ctx.openWizard();
 $('wz-player').value='Another account';
 assert.equal(await ctx.wizNext(),true);
 assert.equal(calls[0].data.playerToonHandle,'');
 assert.equal(calls[0].data.predictionTitle,'Saved prediction');
 assert.equal(calls[0].data.gameProfiles[0].name,'Main');
 assert.equal(state.hasUnsaved,true);
 assert.equal($('toonHandle').value,'');
 assert.equal($('playerName').value,'Another account');
 assert.equal($('predTitle').value,'Draft prediction');
 assert.equal(vm.runInContext('gameProfilesDraft[0].name',ctx),'Draft profile name');
 assert.equal(vm.runInContext('gameProfilesDraft[0].playerToonHandle',ctx),'');
 state.status.connected=true;
 await ctx.wizNext();
 assert.equal($('wz-ch-result').textContent,'onboarding.simple.manualResults');
 assert.equal(await ctx.wizNext(),true);
 assert.equal(state.hasUnsaved,true);
 assert.equal(state.config.predictionTitle,'Saved prediction');
});

test('failure to record setup completion after a successful launch opens the running dashboard',async()=>{
 const {ctx,$,calls,state}=setup();
 ctx.openWizard();
 state.status.connected=true;
 vm.runInContext('wiz.step=2',ctx);
 const api=ctx.api;
 ctx.api=async(route,method,data)=>{
   if(route==='config'&&data.wizardDone)throw Error('Disk full');
   return api(route,method,data);
 };
 assert.equal(await ctx.wizNext(),true);
 assert.equal(state.status.running,true);
 assert.equal(calls.filter(c=>c.route==='automation/start').length,1);
 assert.equal($('wizard').hidden,true);
 assert.equal(ctx.page,'dashboard');
 assert.match(ctx.lastToast.msg,/startedUnsaved.*Disk full/);
});
