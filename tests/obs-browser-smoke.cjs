const {chromium}=require('playwright');
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),assert=require('node:assert/strict');
const root=path.resolve('internal/dashboard/web');
fs.mkdirSync('.research',{recursive:true});
const prefs={enabled:true,rankedOnly:false,style:'nexus',scale:100,backdrop:true,winColor:'#72dcff',lossColor:'#ff91b2',labels:true,maskEnabled:true,maskMode:'auto',maskRankedOnly:true};
let journal={preferences:prefs,current:{id:'s1',player:'p',startedAt:Date.now()-3600000},sessions:[],matches:[],player:'p',wins:7,losses:3,phase:'unknown',lobbyURL:'http://127.0.0.1:18765/demo/lobby',scoreURL:'http://127.0.0.1:18765/demo/score',maskURL:'http://127.0.0.1:18765/demo/mask'};
journal.sessions=[journal.current];
journal.matches=[{id:'a',player:'p',sessionId:'s1',map:'Hanamura',hero:'Jaina',mode:50091,result:'win',startedAt:Date.now()-1800000},{id:'b',player:'p',map:'Towers of Doom',hero:'Valla',mode:50091,result:'loss',needsAssignment:true,recordedAt:Date.now()-100000}];
let gameReplays=[];
let manualSubmission,replayArrivingDuringCheck;
let bootstrapOffline=true,startupAcknowledgments=0;
const status={running:false,connected:false,active:false,logs:[],updateStartupPending:true,updates:{enabled:false,phase:'idle'}};
const config={playerName:'Streamer',playerToonHandle:'p',wizardDone:false,lang:'ru',disableUpdateChecks:true,predictionWindowMin:2};
function localStatisticsFixture(query){
 const mode=query.get('mode')||'all',kind=query.get('kind')||'heroes',player=query.get('player')||'',search=(query.get('search')||'').toLowerCase();
 let rows=kind==='players'?[{key:'2-hero-1-1',name:'Local Player',games:2,wins:1,losses:1,winRate:50}]:[{key:'jaina',name:'Jaina',games:10,wins:6,losses:4,winRate:60},{key:'valla',name:'Valla',games:8,wins:3,losses:5,winRate:37.5}];
 if(player)rows=[{key:'jaina',name:'Jaina',games:2,wins:1,losses:1,winRate:50}];
 if(mode==='50101')rows=[];rows=rows.filter(r=>r.name.toLowerCase().includes(search)||r.key.includes(search));
 return {mode,kind,player,matches:mode==='50101'?0:2,observations:20,skipped:0,page:1,pages:1,total:rows.length,rows};
}
let lobbyWidgetPhase='live',lobbyWidgetOffline=false;
function lobbyWidgetFixture(){return {enabled:!!journal.preferences.lobbyWidgetEnabled,phase:lobbyWidgetPhase,language:config.lang||'ru',mode:50091,heroPending:false,estimate:{percent:62,matches:40,coverage:8},streamer:{name:config.playerName,hero:'Джайна',overall:{games:70,wins:39,losses:31,winRate:55.7},onHero:{games:40,wins:24,losses:16,winRate:60}},familiar:[{name:'Known <img src=x onerror=alert(1)>',hero:'Валла',meetings:7,overall:{games:20,wins:11,losses:9,winRate:55},onHero:{games:8,wins:5,losses:3,winRate:62.5}}]}}
function fixtureAPI(name,data,query){
 switch(name){
  case 'api/lobby-widget':return lobbyWidgetFixture();
  case 'api/statistics':return localStatisticsFixture(query);
  case 'api/bootstrap':return query.get('includeReplays')==='0'?{status,config}:{status,config,replays:gameReplays};
  case 'api/updates/startup-ready':startupAcknowledgments++;status.updateStartupPending=false;return {};
  case 'api/config':Object.assign(config,data);return {config};
  case 'api/status':return status;
  case 'api/prediction/manual':
   manualSubmission=data;
   // A requested Win can finish as a refund if one option received zero points.
   Object.assign(status,{active:false,activePredictionId:'',activePredictionStartedAt:0,pendingOutcome:'',predictionPhase:'none',replayScan:{},
    lastResult:'cancel (manual)',lastSettlementAt:Date.now()});
   return {ok:true};
  case 'api/replays':return {replays:gameReplays};
  case 'api/replay/check':{
   const replay=gameReplays[0],selected=replay.players.find(p=>p.toonHandle===config.playerToonHandle);
   if(replayArrivingDuringCheck){gameReplays=[replayArrivingDuringCheck,...gameReplays];replayArrivingDuringCheck=null}
   return {key:replay.key,file:replay.file,map:replay.map,players:replay.players,selected};
  }
  case 'api/sessions':return journal;
  case 'api/sessions/import':
   assert.equal(data.source,'statistics');
   journal.import={id:7,status:'running',running:true,total:18,processed:5,indexed:3,added:2,player:'Local Player'};
   return journal;
  case 'api/sessions/import/stop':
   assert.equal(data.id,journal.import.id);
   journal.import={...journal.import,status:'stopped',running:false};
   return journal;
  case 'api/sessions/preferences':{
   if(data.controls)Object.assign(journal.preferences,data.controls);
   else{
    const {enabled,maskEnabled,maskMode}=journal.preferences;
    journal.preferences={...data.preferences,...(data.preserveControls?{enabled,maskEnabled,maskMode}:{})};
   }
   journal.maskVisible=journal.preferences.maskEnabled&&journal.preferences.maskMode!=='hide';
   return journal;
  }
  case 'api/sessions/new':
   journal.current={id:'s2',player:'p',startedAt:Date.now()};journal.sessions.push(journal.current);
   journal.wins=0;journal.losses=0;return journal;
  case 'api/sessions/match':{
   const match=journal.matches.find(m=>m.id===data.matchId);
   Object.assign(match,data);if(data.sessionId)match.needsAssignment=false;return journal;
  }
  default:return {};
 }
}
function fixtureResponse(urlText,body){
 const url=new URL(urlText,'http://127.0.0.1:18766'),name=url.pathname.slice('/demo/'.length);
 if(name==='api/bootstrap'&&bootstrapOffline)return {status:503,contentType:'application/json',body:'{"error":"Starting"}'};
 if(name.startsWith('api/')){
  return {contentType:'application/json',body:JSON.stringify(fixtureAPI(name,body?JSON.parse(body):{},url.searchParams))};
 }
 if(name==='lobby-state')return {status:lobbyWidgetOffline?503:200,contentType:'application/json',body:JSON.stringify(lobbyWidgetFixture())};
 const widgetAsset=name==='lobby'?'assets/lobby-widget.html':['lobby-widget.js','lobby-widget.css'].includes(name)?'assets/'+name:name;
 const file=path.join(root,widgetAsset||'index.html');
 if(!file.startsWith(root+path.sep)||!fs.existsSync(file))return {status:404,body:''};
 const csp=name==='assets/lobby-widget.html'?
   "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'self'":
   "default-src 'self'; img-src 'self' data:; script-src 'self'; style-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";
 const contentType={'.js':'text/javascript','.css':'text/css','.svg':'image/svg+xml','.html':'text/html'}[path.extname(file)];
 return {headers:{'Content-Security-Policy':csp},contentType,body:fs.readFileSync(file)};
}
async function serveHTTP(req,res){
 const parts=[];for await(const part of req)parts.push(part);
 const response=fixtureResponse(req.url,Buffer.concat(parts).toString());
 res.writeHead(response.status||200,{'Content-Type':response.contentType||'text/plain',...response.headers});
 res.end(response.body);
}
let server;
(async()=>{const browser=await chromium.launch({executablePath:process.env.COMPANION_TEST_BROWSER||'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',headless:true});try{
 const context=await browser.newContext({viewport:{width:1000,height:850}});
 if(process.env.COMPANION_TEST_TRANSPORT==='route'){
  await context.route('http://127.0.0.1:18766/demo/**',route=>route.fulfill(fixtureResponse(route.request().url(),route.request().postData())));
 }else{
  server=http.createServer(serveHTTP);
  await new Promise((resolve,reject)=>server.once('error',reject).listen(18766,'127.0.0.1',resolve));
 }
 const page=await context.newPage();const errors=[];page.on('pageerror',e=>{errors.push(e.message);console.error('PAGE ERROR',e.stack)});await page.goto('http://127.0.0.1:18766/demo/');
 await page.locator('#startup-retry').waitFor();
 assert.equal(await page.locator('#app-main').isHidden(),true);
 assert.equal(startupAcknowledgments,0);
 bootstrapOffline=false;
 await page.locator('#startup-retry').click();
 await page.locator('#wizard').waitFor();
 assert.equal(await page.locator('#wz-player').inputValue(),'Streamer');
 const unavailable=route=>route.fulfill({status:503,json:{error:'No replay access'}});
 await page.route('**/api/replays*',unavailable);
 await page.evaluate(()=>reloadReplays(true));
 const retryPlayers=page.locator('#wizard-player-picker .text-action');
 assert.equal(await retryPlayers.textContent(),'Загрузить игроков заново');
 await page.unroute('**/api/replays*',unavailable);
 await retryPlayers.click();
 await retryPlayers.waitFor({state:'hidden'});
 assert.equal(await page.locator('#wz-player').inputValue(),'Streamer');
 assert.equal(await page.locator('.shell').evaluate(shell=>shell.inert),true);
 await page.locator('#wiz-skip').click();
 await page.waitForFunction(()=>document.querySelector('#wizard').hidden&&!document.querySelector('.shell').inert);
 assert.equal(config.wizardDone,true);
 assert.equal(startupAcknowledgments,1);
 await page.waitForSelector('#session-score');await page.waitForFunction(()=>document.querySelector('#session-score').textContent==='7–3');
 // A keyboard jump into the session archive follows the system motion setting.
 await page.emulateMedia({reducedMotion:'reduce'});
 await page.locator('#session-history-link').focus();
 await page.keyboard.press('Enter');
 assert.deepEqual(await page.locator('.wide-archive').evaluate(archive=>[
   archive.open,document.activeElement===archive.querySelector('summary'),
   Math.abs(archive.getBoundingClientRect().top)<innerHeight
 ]),[true,true,true]);
 await page.keyboard.press('Enter');
 await page.emulateMedia({reducedMotion:'no-preference'});
 // The overview should lead an unconnected player directly to the Twitch control.
 await page.locator('.overview-toggle[data-action="twitch-settings"]').click();
 await page.waitForFunction(()=>document.activeElement?.dataset.action==='auth');
 await page.locator('[data-view=dashboard]').click();
 Object.assign(status,{running:true,connected:true,channel:'companion_streamer',active:true,activePredictionId:'test',activePredictionStartedAt:Date.now()-90000,
   pendingOutcome:'win',predictionPhase:'awaiting_result',replayScan:{code:'settle_error',checkedAt:Date.now(),file:'match.StormReplay',detail:'Test error '+'.'.repeat(200)+' (final message)'},
   logs:[{time:'12:34:56',level:'error',code:'prediction_settle',message:'Test settlement needs confirmation'}]});
 await page.evaluate(()=>loadStatus(true));
 assert.equal(await page.locator('#prediction-phase').textContent(),'Ждём подтверждения Twitch');
 assert.equal(await page.locator('#game-profile-active').isHidden(),true);
 assert.equal(await page.locator('#game-profile-player').textContent(),'Streamer');
 assert.ok((await page.locator('#game-profile-home').boundingBox()).height<40);
 await page.locator('#prediction-scan-details>summary').click();
 assert.ok((await page.locator('#prediction-scan-raw').textContent()).endsWith('(final message)'));
 await page.evaluate(()=>loadStatus(true));
 assert.equal(await page.locator('#prediction-scan-details').evaluate(details=>details.open),true);
 await page.locator('#prediction-scan-details>summary').click();
 assert.equal(await page.locator('[data-action=manual-win]').isEnabled(),true);
 for(const action of ['manual-loss','manual-cancel','recheck-result'])assert.equal(await page.locator('[data-action='+action+']').isDisabled(),true);
 assert.equal(await page.locator('#prediction-sync').isEnabled(),true);
 const beforeRoster=await page.locator('#prediction-manual').evaluate(card=>card.getBoundingClientRect().bottom<=document.querySelector('.current-match-panel').getBoundingClientRect().top);
 assert.equal(beforeRoster,true);
 await page.screenshot({path:'.research/overview-active-prediction.png'});
 assert.equal(await page.locator('#full-log .log-row').count(),0,'hidden diagnostics should not allocate log rows');
 await page.locator('#prediction-open-log').click();
 await page.waitForFunction(()=>document.activeElement===document.querySelector('#diagnostics-details>summary'));
 const logRow=await page.locator('#full-log .log-row').elementHandle();
 await page.evaluate(()=>loadStatus(true));
 assert.ok(await logRow.evaluate(row=>row===document.querySelector('#full-log .log-row')),'unchanged logs keep the same DOM');
 await page.locator('#log-search').fill('missing test entry');
 assert.equal(await page.locator('#full-log .log-row').count(),0);
 await page.locator('#log-search').fill('');
 assert.equal(await page.locator('#full-log .log-row').count(),1);
 await page.locator('#diagnostics-details>summary').click();
 await page.locator('#tab-dashboard').click();
 await page.setViewportSize({width:360,height:800});
 await page.waitForFunction(()=>document.querySelector('#prediction-manual').getBoundingClientRect().bottom<=document.querySelector('.wide-livebar').getBoundingClientRect().top);
 assert.equal(await page.locator('#top-connected-text').isVisible(),true);
 assert.equal(await page.locator('#top-connected-text').textContent(),'Twitch · @companion_streamer');
 assert.equal(await page.locator('#prediction-manual').evaluate(card=>card.scrollWidth<=card.clientWidth),true);
 const blankSpace=await page.locator('.prediction-scan-copy').evaluate(copy=>
   copy.getBoundingClientRect().bottom-copy.querySelector('details').getBoundingClientRect().bottom);
 assert.ok(blankSpace<5,'a short diagnostic should not reserve a blank column');
 await page.locator('#tab-settings').click();
 await page.locator('[data-proxy=lang] input[value=en]').check();
 await page.waitForFunction(()=>document.documentElement.lang==='en'&&!state.languageSaving);
 assert.equal(await page.locator('#wide-search').getAttribute('aria-label'),'Hero or map');
 assert.equal(await page.locator('#current-match-frame').getAttribute('title'),'Current match');
 await page.locator('.wide-jumps button').filter({hasText:'OBS overlays'}).click();
 assert.equal(await page.evaluate(()=>document.activeElement.textContent),'OBS overlays');
 await page.locator('#obs-scale').evaluate(slider=>{slider.closest('details').open=true});
 assert.equal(await page.getByRole('slider',{name:'Scale (%)',exact:true}).getAttribute('id'),'obs-scale');
 await page.locator('#tab-dashboard').click();
 assert.equal(await page.locator('#prediction-phase').textContent(),'Waiting for Twitch confirmation');
 assert.equal(await page.locator('[data-action=manual-win]').textContent(),'Retry submitted outcome');
 const originalStart=status.activePredictionStartedAt;
 let confirmationText='';
 page.once('dialog',dialog=>{confirmationText=dialog.message();return dialog.accept()});
 await page.locator('[data-action=manual-win]').focus();
 await page.keyboard.press('Enter');
 await page.waitForFunction(()=>document.activeElement===document.querySelector('.overview-toggle'));
 assert.match(confirmationText,/Opened .+\n\nConfirm a win[\s\S]+zero points[\s\S]+refund/);
 assert.deepEqual(manualSubmission,{outcome:'win',id:'test',startedAt:originalStart});
 assert.ok((await page.locator('#overview-last-settlement').textContent()).includes('Canceled'));
 assert.equal(await page.locator('#prediction-manual').isHidden(),true);
 Object.assign(status,{running:false,connected:false,stopping:true});
 await page.evaluate(()=>loadStatus(true));
 assert.equal(await page.locator('#overview-state-title').textContent(),'Monitoring is stopping');
 assert.equal(await page.locator('.overview-toggle').isDisabled(),true);
 assert.equal(await page.locator('#wide-auto-predictions').isDisabled(),true);
 status.stopping=false;
 await page.evaluate(()=>loadStatus(true));
 assert.equal(await page.locator('.overview-toggle').isDisabled(),false);
 assert.equal(await page.locator('#wide-auto-predictions').isDisabled(),false);
 await page.setViewportSize({width:1000,height:850});
 await page.locator('[data-view=settings]').click();assert.equal(await page.locator('.settings-nav').count(),0);
 await page.locator('[data-proxy=lang] input[value=ru]').check();
 await page.waitForFunction(()=>document.documentElement.lang==='ru'&&!state.languageSaving);
 assert.equal(await page.getByRole('slider',{name:'Масштаб (%)',exact:true}).getAttribute('id'),'obs-scale');
 await page.locator('.wide-predictioncopy #predictionWindow').selectOption('5');
 await page.locator('[data-proxy=obs-style] input[value=minimal]').check();await page.locator('#predTitle').fill('Победим?');await page.locator('#predWin').fill('Да');await page.locator('#predLoss').fill('Нет');await page.locator('[data-wide-save]').click();
 await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled&&document.querySelector('#settings-save-status').textContent==='Все изменения сохранены');assert.equal(journal.preferences.style,'minimal');assert.equal(config.predictionTitle,'Победим?');assert.equal(config.predictionWindowMin,5);assert.equal(config.predictionWin,'Да');assert.equal(config.predictionLoss,'Нет');
 await page.locator('#obs-custom-css').evaluate(el=>el.closest('details').open=true);
 await page.locator('#obs-custom-css').fill('body { background: rgb(12, 13, 14); } #wins { color: rgb(221, 170, 255) !important; }');
 await page.waitForFunction(()=>{const d=document.querySelector('#obs-css-preview').contentDocument;return d?.getElementById('wins')&&getComputedStyle(d.getElementById('wins')).color==='rgb(221, 170, 255)'});
 assert.notEqual(await page.locator('body').evaluate(el=>getComputedStyle(el).backgroundColor),'rgb(12, 13, 14)','custom body CSS must remain isolated');
 await page.locator('[data-wide-save]').click();
 await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled&&document.querySelector('#settings-save-status').textContent==='Все изменения сохранены');
 assert.ok(journal.preferences.customCSS.includes('#wins'));
 await page.reload();await page.waitForSelector('#session-score');await page.locator('[data-view=settings]').click();
 await page.waitForFunction(()=>document.querySelector('#obs-custom-css').value.includes('#wins'));
 await page.locator('#obs-custom-css').evaluate(el=>el.closest('details').open=true);
 await page.locator('#obs-custom-css').fill('');await page.locator('[data-wide-save]').click();
 await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled&&document.querySelector('#obs-css-preview').hidden);
 assert.equal(journal.preferences.customCSS,'');
 await page.locator('#obs-theme').selectOption('builtin:neon');
 await page.waitForFunction(()=>{const d=document.querySelector('#obs-css-preview').contentDocument;return d?.getElementById('wins')&&getComputedStyle(d.getElementById('wins')).color==='rgb(88, 255, 220)'});
 await page.locator('#obs-theme-name').fill('Моя тема');await page.locator('#obs-theme-save').click();
 assert.equal(journal.preferences.scoreThemes?.length||0,0,'library must remain a draft until Save changes');
 await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(journal.preferences.scoreThemes[0].name,'Моя тема');
 await page.reload();await page.waitForSelector('#session-score');await page.locator('[data-view=settings]').click();
 await page.waitForFunction(()=>document.querySelector('#obs-theme').value==='saved:0');
 await page.locator('#obs-custom-css').evaluate(el=>el.closest('details').open=true);
 await page.locator('#obs-custom-css').fill('#wins { color: gold !important; }');
 await page.locator('#obs-theme-update').click();
 await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(journal.preferences.scoreThemes[0].css,'#wins { color: gold !important; }');
 await page.locator('#obs-theme').selectOption('builtin:ice');await page.locator('#obs-theme').selectOption('saved:0');
 assert.equal(await page.locator('#obs-custom-css').inputValue(),'#wins { color: gold !important; }');
 await page.locator('#obs-theme-delete').click();
 assert.equal(await page.locator('#obs-custom-css').inputValue(),'#wins { color: gold !important; }','deleting a library entry must preserve the active appearance');
 await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(journal.preferences.scoreThemes.length,0);
 await page.locator('#obs-theme').selectOption('builtin:default');
 await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(journal.preferences.customCSS,'');
 await page.screenshot({path:'.research/obs-settings.png',fullPage:true});
 await page.locator('[data-view=dashboard]').click();await page.locator('[data-proxy=session-mask-mode] input[value=hide]').check();await page.waitForFunction(()=>document.querySelector('#session-mask-mode').value==='hide');assert.equal(journal.preferences.maskMode,'hide');
 assert.equal(await page.locator('#wide-matches .wide-match').count(),2);await page.locator('.wide-match summary').first().click();await page.locator('.wide-match[open] .wide-matchbody .session-match select').first().selectOption('s1');await page.waitForFunction(()=>document.querySelectorAll('#wide-matches .wide-match').length===2);assert.equal(journal.matches[1].needsAssignment,false);
 await page.screenshot({path:'.research/obs-history.png',fullPage:true});
 await page.waitForFunction(()=>!obsBusy&&!obsPending);
 const detailMode=page.locator('.wide-match[open] .session-match .field-hint').first();
 assert.match(await detailMode.textContent(),/Рейтинговые/);
 assert.doesNotMatch(await detailMode.textContent(),/50091/);
 const originalMatches=journal.matches;
 journal.matches=originalMatches.concat(Array.from({length:21},(_,i)=>({
  id:'imported-'+i,player:'p',historical:true,hero:'Jaina',map:'Hanamura',mode:50001,
  result:'win',recordedAt:Date.now()-4000000-i*60000
 })));
 const refreshHistory=async()=>{
  await page.waitForFunction(()=>!obsPending&&!obsBusy);
  await page.evaluate(()=>loadObs());
 };
 await refreshHistory();
 const nextPage=page.locator('#wide-pagination [data-page-key=next]');
 const focusedPage=page.locator('#wide-pagination [aria-current=page]:focus');
 await nextPage.focus();
 await page.keyboard.press('Enter');
 assert.equal(await focusedPage.textContent(),'2');
 await nextPage.focus();
 journal.matches.push({...journal.matches.at(-1),id:'another-import'});
 await refreshHistory();
 assert.equal(await nextPage.evaluate(button=>document.activeElement===button),true);
 await page.keyboard.press('Enter');
 assert.equal(await focusedPage.textContent(),'3');
 journal.matches=originalMatches;
 await refreshHistory();
 assert.equal(await focusedPage.textContent(),'1');
 assert.equal(await nextPage.isDisabled(),true);
 await page.locator('#wide-statistics button').first().focus();
 await page.keyboard.press('Enter');
 assert.equal(await page.locator('#wide-chips [data-filter-key=hero]:focus').count(),1);
 await page.keyboard.press('Enter');
 assert.equal(await page.evaluate(()=>document.activeElement.id),'wide-search');
 assert.equal(await page.locator('#wide-matches .wide-match').count(),2);
 for(const width of [1100,736,480]){await page.setViewportSize({width,height:800});await page.locator('[data-view=settings]').click();assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false,'settings overflow '+width);await page.locator('[data-view=dashboard]').click();assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false,'overview overflow '+width)}await page.screenshot({path:'.research/obs-mobile.png',fullPage:true});
 await page.setViewportSize({width:1100,height:900});
 await page.locator('[data-view=dashboard]').click();await page.locator('.wide-archive>summary').click();await page.locator('.wide-archive').screenshot({path:'.research/panels-sessions.png'});
 await page.locator('[data-view=settings]').click();await page.evaluate(()=>document.querySelectorAll('#view-settings details').forEach(d=>d.open=true));await page.screenshot({path:'.research/panels-expanded.png',fullPage:true});
 await page.evaluate(()=>document.querySelectorAll('.toast').forEach(el=>el.hidden=true));
 const segmentHeights=await page.locator('[data-proxy=obs-ranked] label').evaluateAll(labels=>labels.map(el=>el.getBoundingClientRect().height));assert.ok(segmentHeights.every(h=>h<=44),'expanded mode segments must remain compact');
 await page.locator('.wide-settinggroup').filter({has:page.locator('#obs-enabled')}).screenshot({path:'.research/obs-expanded-detail.png'});
 for(const width of [736,480]){await page.setViewportSize({width,height:900});assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false,'expanded settings overflow '+width)}
 await page.screenshot({path:'.research/panels-expanded-mobile.png',fullPage:true});

 // Game profiles: migrate current identity, select a new player from a replay,
 // keep shared preferences, survive reload and guard unsafe switches.
 await page.setViewportSize({width:1100,height:900});
 await page.locator('[data-view=settings]').click();
 assert.equal(await page.locator('#game-profile-select option').count(),1);
 const sharedPreferences=JSON.stringify(journal.preferences),oldHistory=JSON.stringify(journal.matches);
 await page.locator('#game-profile-add').click();
 await page.locator('#game-profile-name').fill('Второй аккаунт');
 gameReplays=[{key:'checked-file',file:'alt.StormReplay',map:'Alt map',selected:'Alt',selectedToonHandle:'2-Hero-1-900',result:'win',players:[{name:'Alt',toonHandle:'2-Hero-1-900',hero:'Jaina',result:'win'}]}];
 await page.evaluate(()=>reloadReplays());
 await page.locator('#settings-player-choose').evaluate(el=>el.open=true);
 await page.locator('#settings-player-picker .player-choice').click();
 await page.locator('#replayRoot').evaluate(el=>{el.value='E:/AltReplays';el.dispatchEvent(new Event('input',{bubbles:true}))});
 await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(config.gameProfiles.length,2);assert.equal(config.playerToonHandle,'2-Hero-1-900');
 const altID=config.activeGameProfile;
 assert.equal(config.gameProfiles[0].playerToonHandle,'p');
 assert.equal(config.gameProfiles.find(p=>p.id===altID).replayRoot,'E:/AltReplays');
 assert.equal(JSON.stringify(journal.preferences),sharedPreferences);
 assert.equal(JSON.stringify(journal.matches),oldHistory);
 await page.reload();await page.waitForSelector('#session-score');
 await page.waitForFunction(id=>document.querySelector('#game-profile-active').value===id,altID);
 await page.locator('#game-profile-active').selectOption('default');
 await page.waitForFunction(()=>document.querySelector('#game-profile-active').value==='default'&&!document.querySelector('#game-profile-active').disabled);
 assert.equal(config.playerToonHandle,'p');assert.equal(config.replayRoot,'');
 await page.locator('#game-profile-active').selectOption(altID);
 await page.waitForFunction(id=>document.querySelector('#game-profile-active').value===id&&!document.querySelector('#game-profile-active').disabled,altID);
 assert.equal(config.playerToonHandle,'2-Hero-1-900');assert.equal(config.replayRoot,'E:/AltReplays');
 const recent=page.locator('.wide-recent');
 await recent.locator('summary').first().click();
 await recent.locator('#history-search').fill('missing map');
 await recent.locator('#history-filter').selectOption('loss');
 replayArrivingDuringCheck={...gameReplays[0],key:'another-folder',map:'New arrival'};
 await recent.locator('[data-action=replay]').click();
 await page.waitForFunction(()=>document.activeElement?.classList.contains('match-head'));
 assert.equal(await page.locator('.match-head:focus .match-title').textContent(),'Alt map');
 assert.equal(await page.locator('.match-head:focus').getAttribute('aria-expanded'),'true');
 assert.equal(await page.locator('.match-item.open .player-row.you').count(),1);
 const chosen=page.locator('#full-replays [data-replay-key="checked-file"].match-head');
 const arrival=page.locator('#full-replays [data-replay-key="another-folder"].match-head');
 const closedPanel=page.locator('#'+await arrival.getAttribute('aria-controls'));
 assert.equal(await closedPanel.isHidden(),true);
 assert.equal(await closedPanel.locator('.player-row').count(),0,'closed replay allocates no roster');
 const keepsFocus=await chosen.evaluate(async head=>{
   const player=head.parentElement.querySelector('.player-row');
   await reloadReplays();
   return head===document.activeElement&&head.isConnected&&player===head.parentElement.querySelector('.player-row');
 });
 assert.ok(keepsFocus,'an unchanged poll should preserve the selected replay and its roster');
 const beforeRemoval=gameReplays;
 gameReplays=[{...gameReplays[0],selectionError:'Test player mismatch'},gameReplays[1]];
 await page.evaluate(()=>reloadReplays());await arrival.click();
 const detailButton=closedPanel.locator('button');
 await detailButton.focus();
 const keepsButton=await detailButton.evaluate(async button=>{await reloadReplays();return button===document.activeElement&&button.isConnected});
 assert.ok(keepsButton,'focus inside an open replay must survive a poll');
 gameReplays=[...gameReplays].reverse();await page.evaluate(()=>reloadReplays());
 assert.ok(await detailButton.evaluate(button=>button===document.activeElement),'focus survives a reordered list');
 gameReplays=[...gameReplays].reverse();await page.evaluate(()=>reloadReplays());
 await page.evaluate(()=>setLang('en'));
 assert.ok(await detailButton.evaluate(button=>button===document.activeElement));
 await page.evaluate(()=>setLang('ru'));
 gameReplays=[gameReplays[1]];await page.evaluate(()=>reloadReplays());
 assert.ok(await chosen.evaluate(head=>head===document.activeElement),'a removed replay transfers focus to its neighbour');
 gameReplays=[];await page.evaluate(()=>reloadReplays());
 assert.equal(await page.evaluate(()=>document.activeElement.id),'history-search');
 gameReplays=beforeRemoval.map(replay=>({...replay,key:'',modified:'2026-01-01T00:00:00Z'}));
 await page.evaluate(()=>reloadReplays());
 const legacyTargets=await recent.locator('.match-head').evaluateAll(buttons=>buttons.map(button=>button.getAttribute('aria-controls')));
 assert.equal(new Set(legacyTargets).size,2,'legacy summaries with the same name/time keep separate disclosure targets');
 gameReplays=beforeRemoval;await page.evaluate(()=>reloadReplays());
 const profileBlocks={running:'останови мониторинг',active:'заверши текущий прогноз',creationUnconfirmed:'неподтверждённый прогноз',authPending:'заверши подключение Twitch'};
 for(const [flag,reason] of Object.entries(profileBlocks)){
  status[flag]=true;await page.evaluate(()=>loadStatus());assert.equal(await page.locator('#game-profile-active').isDisabled(),true);
  assert.ok((await page.locator('#game-profile-active-help').textContent()).includes(reason));
  await page.locator('[data-view=settings]').click();assert.equal(await page.locator('#game-profile-select').isDisabled(),true);
  status[flag]=false;await page.evaluate(()=>loadStatus());await page.locator('[data-view=dashboard]').click();
 }
 await page.locator('[data-view=settings]').click();await page.locator('#game-profile-name').fill('Переименованный');
 await page.locator('[data-view=dashboard]').click();assert.equal(await page.locator('#game-profile-active').isDisabled(),true,'unsaved settings must block quick switch');
 await page.locator('[data-view=settings]').click();await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(config.gameProfiles.find(p=>p.id===altID).name,'Переименованный');
 await page.locator('#game-profile-delete').click();await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(config.gameProfiles.length,1);assert.equal(config.playerToonHandle,'p');assert.equal(JSON.stringify(journal.matches),oldHistory);
 await page.locator('.game-profiles').filter({has:page.locator('#game-profile-select')}).screenshot({path:'.research/game-profiles-settings.png'});
 for(const width of [1100,736,480]){await page.setViewportSize({width,height:900});assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false,'profiles overflow '+width)}

 await page.locator('[data-view=dashboard]').click();await page.locator('#local-statistics>summary').click();
 await page.waitForSelector('#local-stats-table tbody tr');
 assert.equal(await page.locator('#local-stats-table tbody tr').count(),2);
 assert.ok((await page.locator('#local-stats-table').textContent()).includes('60.0%'));
 await page.locator('#local-stats-kind').selectOption('players');await page.waitForSelector('#local-stats-table button');
 await page.locator('#local-stats-search').fill('local');
 await page.waitForFunction(()=>!localStats.loading&&localStats.page===1);
 await page.locator('#local-stats-table button').click();await page.waitForFunction(()=>document.querySelector('#local-stats-scope').textContent.includes('Local Player'));
 assert.ok((await page.locator('#local-stats-table').textContent()).includes('50.0%'));
 assert.equal(await page.evaluate(()=>document.activeElement.id),'local-stats-back');
 await page.locator('#local-stats-back').click();await page.waitForFunction(()=>document.querySelector('#local-stats-back').hidden);
 await page.waitForFunction(()=>document.activeElement.dataset.player==='2-hero-1-1');
 assert.equal(await page.locator('#local-stats-kind').inputValue(),'players');
 assert.equal(await page.locator('#local-stats-search').inputValue(),'local');
 const keptRow=await page.evaluate(async()=>{
  const focused=document.activeElement;
  await loadLocalStatistics({quiet:true});
  return document.activeElement===focused && focused.isConnected;
 });
 assert.ok(keptRow,'background refresh replaced the focused player');
 await page.locator('#local-stats-import').click();
 await page.locator('#local-stats-import-stop').waitFor({state:'visible'});
 assert.equal(await page.locator('#local-stats-import').isDisabled(),true);
 assert.equal(await page.locator('#local-stats-progress-bar').getAttribute('value'),'5');
 await page.locator('#local-stats-import-stop').click();
 await page.locator('#local-stats-import-stop').waitFor({state:'hidden'});
 const importResult=await page.locator('#local-stats-import-result').textContent();
 assert.ok(importResult.includes('Импорт остановлен.') && importResult.includes('Local Player') && importResult.includes('3'));
 assert.equal(await page.locator('#local-stats-import').isEnabled(),true);
 await page.locator('#local-stats-search').fill('');
 await page.locator('#local-stats-kind').selectOption('heroes');
 await page.locator('#local-stats-mode').selectOption('50101');await page.waitForFunction(()=>!document.querySelector('#local-stats-table table'));
 await page.locator('#local-stats-mode').selectOption('50091');await page.waitForSelector('#local-stats-table tbody tr');
 await page.locator('#local-stats-search').fill('valla');await page.waitForFunction(()=>document.querySelectorAll('#local-stats-table tbody tr').length===1);
 assert.ok((await page.locator('#local-stats-table').textContent()).includes('37.5%'));
 await page.locator('#local-stats-search').fill('');await page.waitForFunction(()=>document.querySelectorAll('#local-stats-table tbody tr').length===2);
 for(const width of [1100,736,480]){await page.setViewportSize({width,height:900});assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false,'local statistics overflow '+width)}
 await page.setViewportSize({width:1100,height:900});await page.locator('#local-statistics').screenshot({path:'.research/local-replay-statistics.png'});

 await page.locator('[data-view=settings]').click();
 await page.locator('#obs-chance-enabled').check();await page.locator('[data-wide-save]').click();await page.waitForFunction(()=>!document.querySelector('[data-wide-save]').disabled);
 assert.equal(journal.preferences.chanceEnabled,true);assert.equal(journal.preferences.chanceInitialSeconds,15);assert.equal(journal.preferences.chanceIntervalSeconds,120);assert.equal(journal.preferences.chanceDurationSeconds,10);
 assert.equal(await page.locator('#view-settings #current-match-frame').count(),0);
 await page.locator('#tab-dashboard').click();
 await page.locator('#current-match-frame').scrollIntoViewIfNeeded();
 const preview=page.frameLocator('#current-match-frame');await preview.locator('#widget-hero').waitFor();
 await page.waitForFunction(()=>document.querySelector('#current-match-frame').contentDocument?.querySelector('#widget-rate')?.textContent==='60.0%');
 assert.equal(await preview.locator('#widget-hero').textContent(),'Джайна');
 assert.ok((await preview.locator('#widget-estimate').textContent()).includes('62%'));
 await page.locator('.current-match-panel').screenshot({path:'.research/current-match-panel.png'});
 journal.preferences.lobbyWidgetEnabled=true;
 const widget=await context.newPage();await widget.setViewportSize({width:560,height:820});widget.on('pageerror',e=>errors.push(e.message));
 await widget.goto('http://127.0.0.1:18766/demo/lobby');await widget.waitForFunction(()=>document.querySelector('#widget-rate').textContent==='60.0%');
 assert.equal(await widget.locator('#widget-familiar img').count(),0,'untrusted names must be text');
 assert.ok((await widget.locator('#widget-familiar').textContent()).includes('62.5%'));
 assert.ok((await widget.locator('#widget-familiar').textContent()).includes('7'));
 await widget.screenshot({path:'.research/lobby-widget-live.png'});
 const nine=lobbyWidgetFixture();nine.familiar=Array.from({length:9},(_,i)=>({...nine.familiar[0],name:'Known player '+(i+1)}));
 await widget.evaluate(data=>drawLobby(data),nine);assert.ok(await widget.locator('.lobby-card').evaluate(el=>el.getBoundingClientRect().height<=820),'nine known players must fit recommended OBS height');

 lobbyWidgetPhase='waiting';await widget.waitForFunction(()=>document.querySelector('#widget-live').hidden);
 await page.waitForFunction(()=>{
   const frame=document.querySelector('#current-match-frame');
   const card=frame.contentDocument.querySelector('#lobby-widget');
   return frame.offsetHeight>0&&frame.offsetHeight<240&&Math.abs(frame.offsetHeight-card.offsetHeight)<=1;
 });
 assert.equal(await widget.locator('#widget-hero').textContent(),'');assert.equal(await widget.locator('#widget-familiar').textContent(),'');
 lobbyWidgetPhase='live';await widget.waitForFunction(()=>!document.querySelector('#widget-live').hidden);
 lobbyWidgetOffline=true;await widget.waitForFunction(()=>document.querySelector('#widget-status').textContent.includes('Нет связи'));
 assert.equal(await widget.locator('#widget-rate').textContent(),'');assert.equal(await widget.locator('#widget-familiar').textContent(),'');
 lobbyWidgetOffline=false;journal.preferences.lobbyWidgetEnabled=false;await widget.waitForFunction(()=>document.querySelector('#lobby-widget').hidden);
 await widget.close();
 await page.locator('#tab-settings').click();
 await page.setViewportSize({width:320,height:650});
 await page.locator('#predWin').fill('Same');
 await page.locator('#predLoss').fill('same');
 const saveBar=page.locator('.settings-savebar');
 await page.evaluate(()=>scrollTo(0,0));
 const dirtyBar=await saveBar.boundingBox();
 assert.ok(dirtyBar.y>=0&&dirtyBar.y+dirtyBar.height<=651,'compact Save changes must stay on screen');
 await page.keyboard.press('Control+s');
 assert.equal(await page.locator('#predLoss').evaluate(e=>e===document.activeElement&&!e.checkValidity()),true);
 const invalidLoss=await page.locator('#predLoss').boundingBox();
 assert.ok(invalidLoss.y>=0&&invalidLoss.y+invalidLoss.height<dirtyBar.y,'Save must leave invalid field visible');
 await page.locator('#predLoss').fill('Defeat');
 const beforeOffline=config.predictionLoss;
 const offlineStatus=route=>route.fulfill({status:503,json:{error:'Offline'}});
 await page.route('**/api/status',offlineStatus);
 await page.evaluate(()=>loadStatus(true));
 assert.equal(await page.locator('[data-wide-save]').isDisabled(),true);
 assert.equal(await page.locator('#wide-auto-predictions').isDisabled(),true);
 assert.equal(await page.locator('#twitch-info').textContent(),'Статус Twitch неизвестен');
 assert.match(await page.locator('#settings-save-status').textContent(),/Нет связи/);
 await page.keyboard.press('Control+s');
 assert.equal(config.predictionLoss,beforeOffline);
 assert.equal(await page.evaluate(()=>state.hasUnsaved),true);
 await page.unroute('**/api/status',offlineStatus);
 await page.evaluate(()=>loadStatus(true));
 assert.equal(await page.locator('[data-wide-save]').isEnabled(),true);
 await page.keyboard.press('Control+s');
 await page.waitForFunction(()=>!state.hasUnsaved&&!state.wideSaving);
 assert.equal(config.predictionLoss,'Defeat');
 assert.equal(await saveBar.evaluate(e=>getComputedStyle(e).position),'static');
 assert.equal(await page.locator('#predLoss').evaluate(e=>e===document.activeElement),true);
 const wizardButton=page.locator('#view-settings [data-action=wizard]');
 await wizardButton.click();
 await page.locator('#wz-heading-0').waitFor();
 assert.equal(await page.locator('.shell').evaluate(e=>e.inert),true);
 assert.equal(await page.locator('#wz-heading-0').evaluate(e=>e===document.activeElement),true);
 await page.locator('#wz-player').fill('Unsaved selection');
 await page.keyboard.press('Escape');
 await page.locator('#wizard').waitFor({state:'hidden'});
 assert.equal(await wizardButton.evaluate(e=>e===document.activeElement),true);
 assert.equal(await page.locator('#playerName').inputValue(),config.playerName);
 // A mixed config/OBS save can commit the first request while the second fails.
 // A background poll must not erase the explanation or reset the remaining draft.
 const writes=[];
 const countWrites=request=>{
   const route=new URL(request.url()).pathname.split('/api/')[1];
   if(request.method()==='POST'&&['config','sessions/preferences','quit'].includes(route))writes.push(route);
 };
 page.on('request',countWrites);
 const rejectObs=route=>route.fulfill({status:503,json:{error:'Test write failure'}});
 await page.route('**/api/sessions/preferences*',rejectObs);
 assert.match(await page.locator('#obs-score-live').textContent(),/сразу/);
 assert.match(await page.locator('#obs-mask-live').textContent(),/сразу/);
 assert.equal(await page.locator('#obs-mask-enabled').getAttribute('aria-describedby'),'obs-mask-live');
 assert.equal(await page.locator('[data-mask-settings]').getAttribute('aria-describedby'),'obs-mask-live');
 const beforeRanked=journal.preferences.maskRankedOnly;
 await page.locator('#obs-mask-ranked').click();
 await page.locator('#predTitle').fill('Изменения прогноза');
 assert.deepEqual(writes,[],'the mask filter is not a live control');
 await page.keyboard.press('Control+s');
 await page.waitForFunction(()=>state.obsSaveError&&!state.wideSaving);
 assert.deepEqual(writes,['config','sessions/preferences']);
 assert.equal(config.predictionTitle,'Изменения прогноза');
 assert.equal(journal.preferences.maskRankedOnly,beforeRanked);
 assert.deepEqual(await page.evaluate(()=>[state.hasUnsaved,obsDirty]),[false,true]);
 await page.evaluate(async()=>{await loadStatus(true);await loadObs()});
 assert.match(await page.locator('#settings-save-status').textContent(),/Основные настройки сохранены/);
 assert.match(await page.locator('#obs-save-error').textContent(),/Test write failure/);
 assert.equal(await page.locator('#obs-mask-ranked').isChecked(),!beforeRanked);
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
 const cancelDialog=()=>page.waitForEvent('dialog').then(async dialog=>{
   const info={type:dialog.type(),message:dialog.message()};
   await dialog.dismiss();
   return info;
 });
 const [quitDialog]=await Promise.all([cancelDialog(),page.locator('[data-action=quit]').click()]);
 assert.equal(quitDialog.type,'confirm');
 assert.match(quitDialog.message,/Несохранённые изменения/);
 assert.deepEqual(writes,['config','sessions/preferences']);
 // page.close() tears down Playwright's routing even when Chromium cancels
 // the unload. A real reload exercises the same browser prompt and keeps the fixture.
 const [unload]=await Promise.all([cancelDialog(),page.evaluate(()=>location.reload())]);
 assert.equal(unload.type,'beforeunload');
 assert.equal(page.isClosed(),false);
 assert.equal(await page.locator('#obs-mask-ranked').isChecked(),!beforeRanked);
 await page.unroute('**/api/sessions/preferences*',rejectObs);
 await page.keyboard.press('Control+s');
 await page.waitForFunction(()=>!state.wideSaving&&!obsDirty);
 assert.deepEqual(writes,['config','sessions/preferences','sessions/preferences']);
 assert.equal(journal.preferences.maskRankedOnly,!beforeRanked);
 assert.equal(await page.locator('#obs-save-error').isHidden(),true);
 assert.equal(await page.locator('#settings-save-status').textContent(),'Все изменения сохранены');
 page.off('request',countWrites);
 await page.reload();
 await page.locator('#tab-settings').click();
 assert.equal(await page.locator('#predTitle').inputValue(),'Изменения прогноза');
 await require('./obs-source-scenarios.cjs')(browser);
 assert.deepEqual(errors,[]);console.log('PASS: UI settings, persistence requests, manual mask, session assignment, 480px layout; screenshots in .research')
}finally{await browser.close();server?.close()}})().catch(e=>{console.error(e);process.exitCode=1});
