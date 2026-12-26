function monitoringView(st) {
 const phase=st.stopping?'stopping':st.monitorPhase || (st.running?(st.active?'tracking':'watching'):'off');
 const prediction=st.predictionPhase || (st.active?(st.activeDryRun?'simulation':'awaiting_result'):'none');
 const twitch=st.twitchPhase || (st.connected?'connected':'disconnected');
 if(st.stopping)return {phase,prediction,twitch,title:t('toast.stopping'),detail:t('overview.detail.stopping')};
 let detail=t('overview.detail.'+phase);
 if(!st.running&&st.active)detail=t('overview.detail.pausedPrediction');
 else if(st.pendingOutcome)detail=t('overview.detail.settlementPending',{outcome:t('manual.'+st.pendingOutcome)});
 else if(prediction==='window_estimate'){
   const minutes=Math.max(1,Math.ceil((st.predictionWindowSecondsLeft||0)/60));
   detail=t('overview.detail.window',{min:minutes});
 }
 return {phase,prediction,twitch,title:t('overview.state.'+phase),detail};
}
function renderUpdates(st){
 const box=$('updates-status');if(!box)return;
 const u=st?.updates||{enabled:!state.config?.disableUpdateChecks,phase:'idle'};
 const enabled=!!u.enabled,busy=!!state.busy||!!state.saving;
 const phase=u.phase||'idle',working=phase==='checking'||phase==='downloading'||phase==='installing';
 $('updates-enabled').checked=state.updatePreferenceDesired??enabled;$('updates-enabled').disabled=busy||phase==='installing';
 box.textContent=t('updates.phase.'+phase,{version:u.version||''});
 if(enabled&&u.version&&!u.downloadable&&phase==='available')box.textContent+=' '+t('updates.externalOnly');
 const when=n=>new Date(n).toLocaleString(lang==='ru'?'ru-RU':'en-US',{dateStyle:'short',timeStyle:'short'});
 $('updates-checked').textContent=u.checkedAt?t('updates.checked',{time:when(u.checkedAt)}):t('updates.never');
 $('updates-retry').textContent=enabled&&phase==='error'&&u.nextCheckAt?t('updates.retry',{time:when(u.nextCheckAt)}):'';
 $('updates-progress').hidden=phase!=='downloading';$('updates-progress').value=u.total?Math.min(100,Math.round(100*u.received/u.total)):0;
 $('updates-check').disabled=!enabled||busy||working||phase==='ready'||Number(u.checkAfterAt)>Date.now();
 $('updates-download').hidden=!enabled||!u.version||!u.downloadable||phase==='ready'||phase==='installing';
 $('updates-download').disabled=busy||working;
 $('updates-install').hidden=!enabled||phase!=='ready';
 renderInstallGuard(st);
 $('updates-release').hidden=!enabled||!u.url;
 $('updates-error-details').hidden=!enabled||!u.error;$('updates-error').textContent=u.error||'';
 $('update-notice').hidden=!enabled||!u.version;
 $('update-notice-title').textContent=t('update.available',{version:u.version||''});
}
function hasSettingsDraft(){
 return !!state.hasUnsaved || (typeof obsDirty!=='undefined'&&obsDirty) ||
   (typeof obsImageLoading!=='undefined'&&obsImageLoading);
}
function warnBeforeLeave(event){
 if(state.closing||(!hasSettingsDraft()&&!state.wideSaving))return;
 event.preventDefault();
 event.returnValue=true;
}
function syncBrowserCloseGuard(){
 // Desktop handles title-bar and tray close separately. A browser supplies
 // its own confirmation text and only shows it after a user interaction.
 if(window.runtime?.Quit)return;
 if(!state.closing&&(hasSettingsDraft()||state.wideSaving)){
   window.addEventListener('beforeunload',warnBeforeLeave);
 }else{
   window.removeEventListener('beforeunload',warnBeforeLeave);
 }
}
function renderInstallGuard(st){
 const message=state.connectionLost?'connection.lost':hasSettingsDraft()?'updates.saveFirst':
   st?.running||st?.stopping||st?.active||st?.creationUnconfirmed?'updates.finishMonitoring':
   st?.authPending?'updates.finishLogin':state.busy||state.saving||state.wideSaving||
   state.languageSaving||st?.updateStartupPending?'settings.wait':'';
 const install=$('updates-install'),hint=$('updates-install-hint');
 install.disabled=!!message;
 hint.hidden=install.hidden||!message;
 const text=hint.hidden?'':t(message);
 if(hint.textContent!==text)hint.textContent=text;
}
async function setUpdateChecks(){
 const checkbox=$('updates-enabled'),enabled=checkbox.checked;
 if(state.busy||state.saving||state.languageSaving){checkbox.checked=!state.config?.disableUpdateChecks;toast(t('settings.wait'),true);return}
 state.saving=true;
 state.updatePreferenceDesired=enabled;renderUpdates(state.status);
 try{
  const x=await api('updates/preferences','POST',{enabled});
  if(state.closing)return;
  state.config=x.config;
  if(state.status)state.status.updates=x.updates;
  renderUpdates(state.status);toast(t('updates.preferenceSaved'));
  await loadStatus(true);
 }catch(e){if(!state.closing){checkbox.checked=!state.config?.disableUpdateChecks;toast(e.message,true)}}
 finally{state.saving=false;delete state.updatePreferenceDesired;if(!state.closing)renderUpdates(state.status)}
}

function renderSettingsDraft(){
  const status=$('settings-save-status');
  if(status){
    status.textContent=t(state.hasUnsaved?'minimal.settings.unsaved':'minimal.settings.saved');
    status.classList.toggle('dirty',state.hasUnsaved);
  }
}

function renderPredictionActions(st, busy){
  const identified=!!(st?.active&&st.activePredictionId&&st.activePredictionStartedAt);
  let focusSync=false;
  for(const button of document.querySelectorAll('#prediction-manual [data-action]')){
    const action=button.dataset.action;
    const conflicts=st?.pendingOutcome&&action!=='manual-sync'&&action!=='manual-'+st.pendingOutcome;
    if(conflicts&&button===document.activeElement)focusSync=true;
    button.disabled=!!(busy||state.connectionLost||!identified||conflicts);
    if(action==='manual-sync'){
      button.classList.toggle('btn-primary',!!st?.pendingOutcome);
      button.classList.toggle('btn-outline',!st?.pendingOutcome);
    }else{
      button.hidden=!!conflicts;
      if(action.startsWith('manual-')){
        const label=st?.pendingOutcome&&!conflicts?'manual.retry':'manual.'+action.slice(7);
        if(button.dataset.i18n!==label){button.dataset.i18n=label;button.textContent=t(label)}
      }
    }
  }
  if(focusSync&&!busy&&!state.connectionLost&&identified&&!st.activeDryRun)$('prediction-sync').focus({preventScroll:true});
}

function setActionBusy(name, busy){
  if(typeof document==='undefined'||!document.querySelectorAll)return;
  for(const button of document.querySelectorAll('[data-action]')){
    if(button.dataset.action==='quit')continue;
    button.disabled=!!busy;
    // Mark just the activated control as pending; other disabled controls are not loading.
    if(!busy)button.removeAttribute('aria-busy');
    else if(button.dataset.action===name&&button.classList?.contains('btn'))
      button.setAttribute('aria-busy','true');
  }
  if(!busy&&typeof renderUpdates==='function')renderUpdates(state.status);
  if(typeof renderAutomationSwitch==='function')renderAutomationSwitch();
  if(!busy&&typeof renderPredictionActions==='function'){
    renderPredictionActions(state.status,false);
    const main=document.querySelector('.overview-toggle');
    if(main)main.disabled=!state.status||!!state.connectionLost||!!state.status.stopping;
  }
}

function renderLastSettlement(st){
  const box=$('overview-last-settlement');
  const at=Number(st.lastSettlementAt),date=new Date(at);
  box.hidden=!!st.active||!!st.creationUnconfirmed||!(at>0)||!Number.isFinite(date.getTime());
  if(box.hidden)return;
  // Completed records store "outcome (source)". A legacy or external result
  // still has a completion time but cannot reliably identify a winning side.
  const match=/^(win|loss|cancel) \([\s\S]+\)$/.exec(st.lastResult||'');
  const outcome=match?.[1]||'',key=[at,outcome,lang].join('|');
  if(box.dataset.settlement===key)return;
  const time=date.toLocaleString(lang==='ru'?'ru-RU':'en-US',{dateStyle:'short',timeStyle:'short'});
  const result=outcome==='cancel'?t('manual.canceled'):outcome?t('badge.'+outcome):'';
  box.textContent=result?t('manual.lastResult',{result,time}):t('manual.lastCompleted',{time});
  box.dataset.settlement=key;
}

function render(s){
 if(state.closing)return;
 if(s?.version)$('app-version').textContent='v'+s.version;
  if(s)state.status=s;
  const st=state.status||{connected:false,running:false,active:false,realMode:false,logs:[]};
  renderLastSettlement(st);
  if(typeof renderUpdates==='function')renderUpdates(st);
 if(typeof renderGameProfiles==='function')renderGameProfiles();
  // The footer links to release notes; the Updates section manages installation.
  const upd=$('update-badge');
  if(upd){
   const label=st.updateVersion&&st.updateURL?t('update.available',{version:st.updateVersion}):'';
   upd.hidden=!label;
   if(label&&upd.textContent!==label)upd.textContent=label;
  }
  const view=monitoringView(st);
  const running=!!st.running,connected=view.twitch==='connected';
  const name=st.channel||'';
  const needsSetup=!!state.config && !(state.config.playerName||state.config.playerToonHandle);
  const configure=needsSetup&&!running&&!st.stopping&&!st.active;
  const connect=!!state.config&&!configure&&!running&&!st.stopping&&!st.active&&!connected&&!st.creationUnconfirmed;
  const offline=!!state.connectionLost;
  const title=offline?t('overview.offline'):configure?t('minimal.setup.title'):connect?t('overview.connect.title'):view.title;
  const description=offline?t('overview.lastState',{state:view.title}):configure?t('minimal.setup.detail'):connect?t('overview.connect.detail'):view.detail;
  // Avoid repeating live-region announcements on every 2.5-second status poll.
  if($('overview-state-title').textContent!==title)$('overview-state-title').textContent=title;
  if($('overview-state-detail').textContent!==description)$('overview-state-detail').textContent=description;
  $('overview-beacon').classList.toggle('on',running&&!offline);
  $('overview-beacon').classList.toggle('tracking',view.phase==='tracking'&&!offline);
  $('top-connection').classList.toggle('connected',connected&&!offline);
  $('top-connection').classList.toggle('connecting',!offline&&(view.twitch==='authorizing'||view.twitch==='unverified'));
  const twitchLabel=t('overview.twitch.'+view.twitch);
  const account=connected&&name?'@'+name:'';
  const header=offline?t('top.unknown'):account?'Twitch · '+account:connected?t('top.connected'):twitchLabel;
  $('top-connected-text').textContent=header;
  $('top-connected-text').title=header;
  $('overview-twitch-dot').classList.toggle('good',connected&&!offline);
  $('overview-twitch').textContent=offline?t('top.unknown'):account||twitchLabel;
  $('overview-prediction').textContent=t('overview.pred.'+view.prediction);
  // Manual controls remain available even when monitoring is stopped.
  const manual=$('prediction-manual');
  const restoreFocus=!st.active&&!manual.hidden&&manual.contains(document.activeElement);
  manual.hidden=!st.active;
  $('prediction-sync').hidden=!st.active||!!st.activeDryRun;
  const phaseText=offline?t('overview.offline'):st.pendingOutcome?t('manual.awaitingConfirmation'):t('overview.pred.'+view.prediction);
  if($('prediction-phase').textContent!==phaseText)$('prediction-phase').textContent=phaseText;
  const started=$('prediction-started');
  started.hidden=!st.activePredictionStartedAt;
  if(!started.hidden)started.textContent=predictionStartLabel(st.activePredictionStartedAt);
  const manualDetail=offline?t('connection.lost'):st.pendingOutcome?t('manual.pending',{outcome:t('manual.'+st.pendingOutcome)}):
    t(st.activeDryRun?'manual.description.sim':'manual.description.real');
  if($('prediction-manual-description').textContent!==manualDetail)$('prediction-manual-description').textContent=manualDetail;
  renderPredictionActions(st,state.busy);
  const scan=st.replayScan||{};
  const stale=!!st.running&&!!st.active&&Number(scan.checkedAt)>0&&
    Date.now()-Number(scan.checkedAt)>20000;
  const blocked=String(scan.code||'').startsWith('correlation_')||['settle_error','create_error','state_save_error'].includes(scan.code);
  const reason=st.creationUnconfirmed?'creation_unconfirmed':blocked?scan.code:st.running?(stale?'stalled':(scan.code||'checking')):'paused';
  const reasonKey='replay.scan.'+reason;
  const scanText=reason==='state_save_error'?t(reasonKey)+' '+t(running?'replay.scan.retrySave':'replay.scan.resumeSave'):t(reasonKey);
  if($('prediction-scan-message').textContent!==scanText)$('prediction-scan-message').textContent=scanText;
  const raw=[scan.file,scan.detail].filter(Boolean).join('\n');
  const disclosure=$('prediction-scan-details'),identity=(st.activePredictionId||'')+'|'+(st.activePredictionStartedAt||'');
  if(disclosure.dataset.prediction!==identity){disclosure.open=false;disclosure.dataset.prediction=identity}
  disclosure.hidden=!raw;
  if($('prediction-scan-raw').textContent!==raw)$('prediction-scan-raw').textContent=raw;
  const replay=state.replays[0];
  $('overview-last-map').textContent=replay?(replay.map||replay.file||'—'):t('minimal.noMatch');
  const outcome=$('overview-last-outcome');
  outcome.hidden=!replay;
  if(replay){
    const result=replay.result||'unknown';
    outcome.className='outcome-pill '+(result==='win'?'win':result==='loss'?'loss':'unknown');
    outcome.textContent=t(result==='win'?'badge.win':result==='loss'?'badge.loss':'badge.unknown');
  }
  const events=Array.isArray(st.logs)?st.logs:[];
  const event=events.length?events[events.length-1]:null;
  $('overview-latest-event').textContent=event?t('minimal.lastEvent',{message:String(event.message||'').slice(0,145)}):t('minimal.noEvents');
  const real=!st.activeDryRun;
  const safety=$('overview-safety');
  safety.classList.toggle('is-real',real);
  $('automation-mode').textContent=t('prediction.label');
  $('automation-mode-detail').textContent=t(real?'minimal.realDetail':'overview.pred.simulation');
  const warning=$('overview-alert');
  const authIssue=real&&running&&!connected;
  const creationBlocked=running&&!st.active&&scan.code==='create_error';
  // Persisted uncertain POSTs take priority over generic live notices.
  const alertText=state.connectionLost?t('connection.lost'):st.creationUnconfirmed?t('minimal.creationUnconfirmed'):
    authIssue?t('minimal.twitchWarning'):creationBlocked?[t('replay.scan.create_error'),String(scan.detail||'').slice(0,170)].filter(Boolean).join(' '):'';
  const shouldWarn=!!alertText;
  if(shouldWarn&&warning.textContent!==alertText)warning.textContent=alertText;
  warning.hidden=!shouldWarn;
  $('overview-open-log').hidden=offline||!!st.creationUnconfirmed||!(authIssue||creationBlocked);
  $('prediction-open-log').hidden=!st.active||!blocked||authIssue;
  $('reconcile-creation').hidden=!st.creationUnconfirmed;
  $('start-label').textContent=t(st.stopping?'toast.stopping':configure?'minimal.configure':connect?'twitch.connect':running?'start.stop':'start.start');
  const mainButton=document.querySelector('.overview-toggle');
  mainButton.dataset.action=configure?'wizard':connect?'twitch-settings':'toggle';
  mainButton.hidden=!!st.creationUnconfirmed&&!running;
  mainButton.disabled=!state.status||!!state.busy||!!state.connectionLost||!!st.stopping;
  mainButton.classList.toggle('is-stop',running);
  if(restoreFocus&&!mainButton.disabled&&!mainButton.hidden)mainButton.focus({preventScroll:true});
  $('twitch-info').textContent=offline?t('top.unknown'):connected?t('twitch.info.on',{name}):view.twitch==='disconnected'?t('twitch.info.off'):twitchLabel;
  $('settings-connect-label').textContent=t(connected?'minimal.settings.reconnect':'twitch.connect');
  const clientHintKey=st.hasTwitchApp?'minimal.settings.clientOverride':'onboarding.twitch.steps';
  $('twitch-client-hint').dataset.i18n=clientHintKey;
  $('twitch-client-hint').textContent=t(clientHintKey);
  renderSettingsDraft();
  if(st.authCode&&!offline){
    $('auth-progress').hidden=false;
    $('auth-code').textContent=st.authCode;
    $('auth-info').textContent=st.authStatus||t('auth.info.default');
  }else{
    $('auth-progress').hidden=true;
    $('auth-code').textContent='';
  }
  showLogs(st.logs);
  if(!$('wizard').hidden)renderWizard();
}
async function loadStatus(afterAction=false){
 if(state.closing)return;
 if(state.statusPending){
   if(!afterAction)return;
   // A poll started before a write can still report the previous Prediction.
   await state.statusPending;
   if(state.closing)return;
   if(state.statusPending)return state.statusPending;
 }
 state.statusPending=(async()=>{
   try{
    const status=await api('status');
    if(state.closing)return;
    state.connectionLost=false;
    render(status);
    if(status.updateStartupPending&&state.bootstrapped)await acknowledgeStartup();
   }
   catch(e){if(state.closing)return;state.connectionLost=true;render(state.status)}
 })();
 try{await state.statusPending}finally{state.statusPending=false}
}
async function reloadReplays(force=false){
 if(state.closing)return false;
 const selection=c=>JSON.stringify([c?.activeGameProfile,c?.replayRoot,c?.playerToonHandle,c?.playerName,c?.lang]);
 const config=selection(state.config);
 const pending=state.replayRequest;
 if(!force&&pending&&pending.config===config)return pending.promise;
 const request={config};
 state.replayRequest=request;
 request.promise=(async()=>{
  try{
   const x=await api(force?'replays?refresh=1':'replays');
   if(state.closing||state.replayRequest!==request)return false;
   if(config!==selection(state.config))return reloadReplays();
   state.replaysLoading=false;
   state.replayLoadError=false;
   showReplays(x.replays||[]);
   return true;
  }catch(e){
   if(!state.closing&&state.replayRequest===request){
    state.replaysLoading=false;
    state.replayLoadError=true;
    renderHistory();
    renderPlayerPickers();
    toast(e.message,true);
   }
   return false;
  }finally{
   if(state.replayRequest===request)delete state.replayRequest;
  }
 })();
 return request.promise;
}
function stopPolling(){
 state.closing=true;
 clearInterval(state.statusTimer);clearInterval(state.replaysTimer);
 for(const controller of state.requestControllers||[])controller.abort();
}
async function save(over={}){
 if(state.saving||state.languageSaving)throw Error(t('settings.wait'));
 const draft=JSON.stringify(getInputs());
 const data={...getInputs(),...over};
 data.realMode=true;
 state.saving=true;
 try{
  const x=await api('config','POST',{...data,confirmedRealMode:data.realMode});
  const changed=JSON.stringify(getInputs())!==draft;
  state.config=x.config;state.hasUnsaved=changed;lang=x.config.lang||lang;
 if(!changed&&typeof loadGameProfiles==='function')loadGameProfiles(x.config);
  applyI18n();renderSettingsDraft();
  // The combined save still has to write OBS preferences.
  if(changed||!state.wideSaving)toast(t(changed?'settings.draftRemaining':'toast.saved'));
  await loadStatus(true);return x;
 }finally{state.saving=false;if(typeof renderGameProfiles==='function')renderGameProfiles()}
}
async function startAutomation({useSavedConfig=false}={}){
  if(state.status?.stopping){toast(t('toast.stopping'),true);return false}
 if(state.connectionLost){toast(t('connection.lost'),true);return false}
 if(state.hasUnsaved&&!useSavedConfig){toast(t('settings.draftRemaining'),true);return false}
 if(state.status?.creationUnconfirmed){toast(t('minimal.creationUnconfirmed'),true);return false}
 if(!state.status?.connected){go('settings');toast(t('onboarding.simple.needTwitch'),true);return false}
 if(!confirm(t('confirm.real')))return false;
 await api('automation/start','POST',{confirmedRealMode:true});
 return true;
}
async function manualPrediction(outcome){
 if(state.connectionLost)throw Error(t('connection.lost'));
 const st=state.status||{};
 if(!st.active||!st.activePredictionId||!st.activePredictionStartedAt)
   throw Error(t('manual.stale'));
 if(st.pendingOutcome&&outcome!=='sync'&&outcome!==st.pendingOutcome)
   throw Error(t('manual.pending',{outcome:t('manual.'+st.pendingOutcome)}));
 const isReal=!st.activeDryRun;
 if(outcome!=='sync'&&isReal){
   const prompt=predictionStartLabel(st.activePredictionStartedAt)+'\n\n'+t('manual.confirm.'+outcome);
   if(!confirm(prompt))return false;
 }
 try{
   await api('prediction/manual','POST',{
     outcome,id:st.activePredictionId,startedAt:st.activePredictionStartedAt
   });
 }finally{await loadStatus(true)}
 toast(t(outcome==='sync'?'manual.success.sync':'manual.success.updated'));
 return true;
}
function predictionStartLabel(startedAt){
 const time=new Date(startedAt).toLocaleString(lang==='ru'?'ru-RU':'en-US',{dateStyle:'short',timeStyle:'short'});
 return t('manual.started',{time});
}
async function runActionButton(button){
 const focusedManual=button===document.activeElement&&button.closest('#prediction-manual');
 await action(button.dataset.action);
 if(!focusedManual||state.closing||document.activeElement!==document.body||!focusedManual.closest('.view.active'))return;
 const target=focusedManual.hidden?document.querySelector('.overview-toggle'):button.disabled?$('prediction-sync'):button;
 if(target&&!target.hidden&&!target.disabled)target.focus({preventScroll:true});
}
async function action(name){if(state.connectionLost&&name!=='quit'){toast(t('connection.lost'),true);return}if(state.busy&&name!=='quit')return;
 if(name==='quit'&&(state.wideSaving||state.saving||state.languageSaving)){toast(t('settings.wait'),true);return}
 if(name==='wizard'){openWizard();return}
 state.busy=true;setActionBusy(name,true);try{switch(name){
 case 'twitch-settings':
   go('settings');
   if(typeof obsSection==='function')obsSection('basic');
   requestAnimationFrame(()=>document.querySelector('[data-action="auth"]').focus());
   break;
 case 'update-settings':go('settings');if(typeof obsSection==='function')obsSection('application',false);scrollToSection($('updates-title'));break;
 case 'updates-check':await api('updates/check','POST',{});await loadStatus(true);break;
 case 'updates-download':await api('updates/download','POST',{});await loadStatus(true);break;
 case 'updates-install':
   if(hasSettingsDraft()){toast(t('updates.saveFirst'),true);break;}
   if(!confirm(t('updates.confirm')))break;
   await api('updates/install','POST',{confirmed:true});
   stopPolling();document.body.replaceChildren(line(t('updates.restarting'),'empty-mini'));break;
 case 'reset-profile':
   if(!confirm(t('reset.confirm')))break;
   await api('profile/reset','POST',{confirmed:true});
   stopPolling();
   try{localStorage.clear()}catch(e){}
   document.body.replaceChildren(line(t('reset.done'),'empty-mini'));
   break;
 case 'save':await save();break;
 case 'auth':{
   if(!$('clientId').value.trim()&&!state.status?.hasTwitchApp){
     go('settings');
     if(typeof obsSection==='function')obsSection('basic');
     $('settings-advanced').open=true;
     $('clientId').focus();
     toast(t('minimal.settings.clientRequired'),true);
     break;
   }
   // OAuth uses the saved app registration. Never commit an unrelated player
   // or Prediction draft just because the user wants to connect a channel.
   if(state.hasUnsaved&&$('clientId').value.trim()!==(state.config?.clientId||'')){
     $('settings-advanced').open=true;
     $('clientId').focus();
     toast(t('settings.saveClientFirst'),true);
     break;
   }
   const x=await api('auth','POST',{});
   if(x.code){
     go('settings');
     if(typeof obsSection==='function')obsSection('basic');
     $('auth-progress').hidden=false;
     $('auth-code').textContent=x.code;
     code.authUrl=x.verificationUri||'https://www.twitch.tv/activate';
     toast(t('toast.auth_code'));
   }
   break;
 }
 case 'activate':openExternalLink(code.authUrl);break;
  case 'copy-code':await copyTwitchCode(false);break;
 case 'developer':openExternalLink('https://dev.twitch.tv/console/apps');break;
 case 'replay':{
    const result=await api('replay/check','POST',{});
    if(result.selected)toast(t('toast.replay_ok'));
    else toast(t('toast.replay_no_player',{err:result.playerError||t('replay.no_selected')}),true);
    if(await reloadReplays())revealCheckedReplay(result);
    break;
  }
 case 'start':
 case 'stop':
 case 'toggle':{
   if(state.status?.stopping){toast(t('toast.stopping'),true);break}
   const stop=name==='stop'||(name==='toggle'&&state.status?.running);
   if(!stop&&state.hasUnsaved){
     go('settings',{focus:true});
     toast(t('settings.saveBeforeStart'),true);
     break;
   }
   try{
     if(stop){await api('automation/stop','POST',{});toast(t('toast.stopping'))}
     else if(await startAutomation())toast(t('toast.started'));
   }finally{await loadStatus(true)}
   break;
 }
 case 'recheck-result':{
   const st=state.status||{};
   if(!st.active||!st.activePredictionId||!st.activePredictionStartedAt)
     throw Error(t('manual.stale'));
   if(st.pendingOutcome)
     throw Error(t('manual.pending',{outcome:t('manual.'+st.pendingOutcome)}));
   if(!st.activeDryRun&&!confirm(t('replay.scan.confirmReal')))break;
   try{
     await api('prediction/recheck','POST',{
       id:st.activePredictionId,startedAt:st.activePredictionStartedAt
     });
   }finally{await loadStatus(true)}
   toast(t('replay.scan.rechecked'));
   break;
 }
 case 'reconcile-creation':
   if(!state.status?.creationUnconfirmed)break;
   if(!confirm(t('minimal.creationConfirm')))break;
   await api('prediction/acknowledge-unconfirmed','POST',{confirmed:true});
   toast(t('minimal.creationResolved'));
   await loadStatus(true);
   break;
 case 'manual-win':await manualPrediction('win');break;
 case 'manual-loss':await manualPrediction('loss');break;
 case 'manual-cancel':await manualPrediction('cancel');break;
 case 'manual-sync':await manualPrediction('sync');break;
 case 'refresh-replays':if(await reloadReplays(true))toast(t('toast.refreshed'));break;
 case 'check-root':await checkReplayRoot();break;
  case 'reset-root':
    $('replayRoot').value='';state.hasUnsaved=true;renderSettingsDraft();
    await checkReplayRoot();
    break;
  case 'update':if(state.status?.updateURL)openExternalLink(state.status.updateURL);break;
  case 'quit':{
    const warning=hasSettingsDraft()?'\n\n'+t('confirm.discardSettings'):'';
    if(!confirm(t('confirm.quit')+warning))break;
    await api('quit','POST',{});
    stopPolling();
    window.close();
    document.body.replaceChildren(line(t('quit.message'),'empty-mini'));
    break;
  }
 }}catch(e){toast(e.message||t('toast.request_error'),true)}finally{state.busy=false;setActionBusy(name,false)}}

async function checkReplayRoot(){
  const box=$('root-check-result');box.hidden=false;box.replaceChildren(line(t('root.checking'),'empty-mini'));
  try{
    const x=await api('replayroot/check','POST',{path:$('replayRoot').value.trim()});
    box.replaceChildren();
    for(const en of (x.entries||[])){
      const row=document.createElement('button');row.type='button';
      row.className='root-entry'+(en.exists?' ok':' bad');
      const mark=Object.assign(document.createElement('b'),{textContent:en.exists?'✓':'✗'});
      const info=Object.assign(document.createElement('span'),{className:'root-path',textContent:en.path});
      const cnt=Object.assign(document.createElement('small'),{textContent:en.exists?t('root.found',{n:en.replays}):t('root.none')});
      row.title=t('root.use');
      row.append(mark,info,cnt);
      row.addEventListener('click',()=>{$('replayRoot').value=en.path;state.hasUnsaved=true;renderSettingsDraft();});
      box.append(row);
    }
  }catch(e){box.replaceChildren(line(e.message,'empty-mini'));}
}

async function acknowledgeStartup(){
 if(state.acknowledgingStartup||state.startupAcknowledged)return;
 state.acknowledgingStartup=true;
 try{
  await api('updates/startup-ready','POST',{});
  state.startupAcknowledged=true;
 }catch{
  // A subsequent successful status poll retries the portable updater handshake.
 }finally{state.acknowledgingStartup=false}
}

async function loadProfile(){
 if(state.closing||state.bootstrapped||state.loadingProfile)return;
 state.loadingProfile=true;
 const retry=$('startup-retry');
 const restoreFocus=document.activeElement===retry;
 retry.disabled=true;
 try{
  const b=await api('bootstrap?includeReplays=0');
  if(state.closing)return;
  state.config=b.config;
  setInputs(b.config);
  if(b.config.lang){
   lang=b.config.lang;
   try{localStorage.setItem('hots-lang',lang)}catch{}
   applyI18n();
  }
  state.replaysLoading=!Array.isArray(b.replays);
  state.connectionLost=false;
  render(b.status);
  showReplays(b.replays||[]);
  $('nav').hidden=false;
  $('app-main').hidden=false;
  $('startup-status').hidden=true;
  if(!b.config.wizardDone&&!b.status.running)openWizard();
  else if(restoreFocus)$('tab-dashboard').focus();
  state.bootstrapped=true;
  if(state.replaysLoading)void reloadReplays();
  if(b.status.updateStartupPending)await acknowledgeStartup();
 }catch{
  if(state.closing)return;
  state.connectionLost=true;
  $('startup-status').hidden=false;
  $('nav').hidden=true;
  $('app-main').hidden=true;
  const message=$('startup-message'), failure=t('startup.failed');
  if(message.textContent!==failure)message.textContent=failure;
  retry.hidden=false;
 }finally{
  state.loadingProfile=false;
  retry.disabled=false;
 }
}

window.addEventListener('DOMContentLoaded',async()=>{
 initDesktopShell();
 document.querySelectorAll('[data-view]').forEach(el=>el.addEventListener('click',()=>go(el.dataset.view)));
 $('nav').addEventListener('keydown',handleTabKeyDown);
 document.querySelectorAll('[data-goto]').forEach(el=>el.addEventListener('click',()=>go(el.dataset.goto)));
 document.querySelectorAll('[data-action]').forEach(el=>el.addEventListener('click',()=>runActionButton(el)));
 document.querySelectorAll('[data-wiz]').forEach(el=>{
   if(!['next','back','skip'].includes(el.dataset.wiz))
     el.addEventListener('click',()=>wizardAction(el.dataset.wiz));
 });
 document.querySelectorAll('[data-wiz-lang]').forEach(el=>el.addEventListener('click',()=>setLang(el.dataset.wizLang)));
 document.querySelector('[data-wiz="next"]').addEventListener('click',wizNext);
 document.querySelector('[data-wiz="back"]').addEventListener('click',()=>{if(!wiz.busy&&wiz.step>0){wiz.step--;renderWizard();}});
 document.querySelector('[data-wiz="skip"]').addEventListener('click',wizardSkip);
 $('wizard').addEventListener('keydown',handleWizardKey);
 for (const id of ['clientId','playerName','toonHandle','replayRoot','predictionWindow','predTitle','predWin','predLoss']){
    $(id).addEventListener('input',()=>{
      state.hasUnsaved=true;renderSettingsDraft();
      if(['predictionWindow','predTitle','predWin','predLoss'].includes(id))renderPredictionPreviews();
    });
    $(id).addEventListener('change',()=>{
      state.hasUnsaved=true;renderSettingsDraft();
      if(['predictionWindow','predTitle','predWin','predLoss'].includes(id))renderPredictionPreviews();
    });
  }
 $('lang').addEventListener('change',()=>setLang($('lang').value));
 $('updates-enabled').addEventListener('change',setUpdateChecks);
 for(const id of ['history-search','history-filter'])$(id).addEventListener(id==='history-search'?'input':'change',renderHistory);
 for(const id of ['log-search','log-filter'])$(id).addEventListener(id==='log-search'?'input':'change',()=>showLogs(state.logs));
 $('diagnostics-details').addEventListener('toggle',()=>showLogs(state.logs));
 document.querySelectorAll('[data-open-log]').forEach(button=>button.addEventListener('click',openEventLog));
  $('wz-player').addEventListener('input',()=>{
    wiz.playerHandle='';
    clearWizardPlayerError();
    $('wz-test-result').hidden=true;
    renderPlayerPickers();
  });
  $('playerName').addEventListener('input',()=>{
    $('toonHandle').value='';
    renderPlayerPickers();
  });
  $('toonHandle').addEventListener('input',renderPlayerPickers);
  for(const id of ['wz-roster','settings-roster'])$(id).addEventListener('change',renderPlayerPickers);
 applyI18n();
 render(null);
 $('startup-retry').addEventListener('click',loadProfile);
 await loadProfile();
 if(!state.closing){
  state.statusTimer=setInterval(()=>state.bootstrapped?loadStatus():loadProfile(),2500);
  state.replaysTimer=setInterval(()=>{if(state.bootstrapped)void reloadReplays()},30000);
 }
});
window.addEventListener('pagehide',stopPolling);
