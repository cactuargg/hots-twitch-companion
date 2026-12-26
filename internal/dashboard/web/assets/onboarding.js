/* ── helpers ─────────────────────────────────────────────────────────── */

function replayPlayerRosters(replays){
 const rosters=[];
 for(const match of Array.isArray(replays)?replays:[]){
   if(match?.error||!Array.isArray(match?.players))continue;
   const seen=new Set(),players=[];
   for(const p of match.players){
     const name=String(p?.name||'').trim(),handle=String(p?.toonHandle||'').trim();
     // HotS supplies synthetic non-Hero handles for computer-controlled slots.
     if(!name||(handle&&!handle.includes('-Hero-')))continue;
     const key=handle||name.toLowerCase();
     if(seen.has(key))continue;
     seen.add(key);
     players.push({name,toonHandle:handle,hero:p.hero||''});
   }
   if(!players.length)continue;
   const map=match.map||match.file||'',modified=match.modified||'',file=match.file||'';
   rosters.push({key:JSON.stringify([file,modified,map]),map,modified,file,players});
 }
 return rosters;
}

function pickerReplay(select,rosters){
 const options=JSON.stringify([lang,rosters.map(r=>r.key)]);
 if(select.dataset.options!==options){
   const wanted=select.value;
   select.dataset.options=options;
   select.replaceChildren();
   for(const [i,replay] of rosters.entries()){
     const timestamp=Date.parse(replay.modified);
     const when=Number.isFinite(timestamp)?new Date(timestamp).toLocaleString(lang,{dateStyle:'short',timeStyle:'short'}):replay.file;
     const label=[i===0?t('onboarding.players.latest'):'',replay.map,when!==replay.map?when:''].filter(Boolean).join(' · ');
     select.append(new Option(label,i===0?'':replay.key));
   }
   select.value=rosters.slice(1).some(r=>r.key===wanted)?wanted:'';
 }
 select.parentElement.hidden=rosters.length<2;
 return rosters.find(r=>r.key===select.value)||rosters[0];
}
function renderPlayerPickers(){
 const rosters=state.replayLoadError?[]:replayPlayerRosters(state.replays);
 for(const [id,wizard] of [['settings-player-picker',false],['wizard-player-picker',true]]){
   const box=$(id);
   if(!box)continue;
   const match=pickerReplay($(wizard?'wz-roster':'settings-roster'),rosters);
   const roster=JSON.stringify([lang,!!state.replaysLoading,!!state.replayLoadError,match]);
   if(box.dataset.roster!==roster){
     box.dataset.roster=roster;
     box.replaceChildren();
     if(!match){
       const key=state.replaysLoading?'loading':state.replayLoadError?'error':'none';
       box.append(line(t('onboarding.players.'+key),'picker-empty'));
       if(key==='error'){
         const retry=document.createElement('button');
         retry.type='button';
         retry.className='text-action';
         retry.textContent=t('onboarding.players.retry');
         retry.addEventListener('click',async()=>{
           retry.disabled=true;
           try{await reloadReplays(true)}
           finally{
             retry.disabled=false;
             if(!retry.isConnected&&document.activeElement===document.body){
               (box.querySelector('.player-choice')||$(wizard?'wz-player':'playerName')).focus();
             }
           }
         });
         box.append(retry);
       }
       continue;
     }
     box.append(line(t('onboarding.players.from',{map:match.map,n:match.players.length}),'picker-caption'));
     const list=document.createElement('div');list.className='player-picker-grid';
     for(const player of match.players){
       const button=document.createElement('button');button.type='button';button.className='player-choice';
       const name=document.createElement('strong');name.textContent=player.name;
       const handle=document.createElement('small');handle.textContent=player.toonHandle||'—';
       button.append(name,handle);
       button.title=[player.name,player.hero,player.toonHandle].filter(Boolean).join(' · ');
       button.addEventListener('click',()=>{
         if(wizard){
           if(wiz.busy)return;
           $('wz-player').value=player.name;
           wiz.boundName=player.name;
           wiz.playerHandle=player.toonHandle||'';
           clearWizardPlayerError();
           $('wz-test-result').hidden=true;
         }else{
           $('playerName').value=player.name;
           $('toonHandle').value=player.toonHandle||'';
           state.hasUnsaved=true;renderSettingsDraft();
         }
         renderPlayerPickers();
         toast(t('onboarding.players.selected',{name:player.name}));
       });
       list.append(button);
     }
     box.append(list);
   }
   const currentName=(wizard?$('wz-player'):$('playerName')).value.trim();
   const currentHandle=wizard?wizardPlayer().playerToonHandle:$('toonHandle').value.trim();
   for(const [i,button] of box.querySelectorAll('.player-choice').entries()){
     const player=match.players[i];
     const selected=currentName===player.name&&currentHandle===(player.toonHandle||'');
     button.classList.toggle('selected',selected);
     button.setAttribute('aria-pressed',String(selected));
   }
 }
}
function renderPredictionPreviews(){
 const draft={predictionTitle:$('predTitle').value.trim(),predictionWin:$('predWin').value.trim(),
   predictionLoss:$('predLoss').value.trim(),predictionWindowMin:Number.parseInt($('predictionWindow').value,10)};
 for(const prefix of ['preview-','wz-preview-']){
   const config=prefix==='wz-preview-'&&state.config?state.config:draft;
   $(prefix+'title').textContent=config.predictionTitle||t('prediction.title');
   $(prefix+'win').textContent=config.predictionWin||t('prediction.win');
   $(prefix+'loss').textContent=config.predictionLoss||t('prediction.loss');
   $(prefix+'duration').textContent=t('onboarding.preview.duration',{min:config.predictionWindowMin||2});
 }
}
async function copyTwitchCode(wizard){
 const value=(wizard?$('wz-auth-code'):$('auth-code')).textContent.trim();
 if(!value||value==='-'||value==='—')return;
 try{await navigator.clipboard.writeText(value);toast(t('onboarding.copy.ok'));}
 catch(e){toast(t('onboarding.copy.fail'),true);}
}

/* ── Minimal first-run setup ─────────────────────────────────────────── */
const wiz={step:0,max:2,busy:false};

function openWizard(){
  if(!$('wizard').hidden)return;
  wiz.step=0;
  wiz.returnFocus=document.activeElement;
  wiz.focusStep=null;
  wiz.lastCode='';
  wiz.codeStatus=null;
  wiz.boundName=state.config?.playerName||'';
  wiz.playerHandle=state.config?.playerToonHandle||'';
  $('wz-player').value=wiz.boundName;
  $('wz-client').value=state.config?.clientId||'';
  clearWizardPlayerError();
  $('wz-test-result').hidden=true;
  $('wz-twitch-details').open=false;
  $('wizard').hidden=false;
  document.querySelector('.shell').inert=true;
  renderPlayerPickers();
  renderWizard();
}

function closeWizard(){
  $('wizard').hidden=true;
  document.querySelector('.shell').inert=false;
  const trigger=wiz.returnFocus;
  if(trigger&&trigger!==document.body&&trigger.isConnected&&trigger.getClientRects().length)trigger.focus();
  else document.querySelector('.tab[aria-selected="true"]')?.focus();
}

function handleWizardKey(event){
  if(event.defaultPrevented||event.isComposing)return;
  if(event.key==='Escape'){
    event.preventDefault();
    if(!wiz.busy)closeWizard();
    return;
  }
  if(event.key==='Enter'&&(event.target===$('wz-player')||event.target===$('wz-client'))){
    event.preventDefault();
    if(!wiz.busy&&!event.repeat)wizNext();
    return;
  }
  if(event.key!=='Tab')return;
  const controls=Array.from($('wizard').querySelectorAll('button:enabled,input:enabled,select:enabled,summary'))
    .filter(el=>el.getClientRects().length);
  const first=controls[0],last=controls[controls.length-1];
  if(!first)return;
  if(event.shiftKey&&event.target===first){
    event.preventDefault();last.focus();
  }else if(!event.shiftKey&&event.target===last){
    event.preventDefault();first.focus();
  }
}

function clearWizardPlayerError(){
  $('wz-player').removeAttribute('aria-invalid');
  $('wz-player').removeAttribute('aria-describedby');
  $('wz-player-error').hidden=true;
}

function requireWizardPlayer(){
  if($('wz-player').value.trim())return true;
  $('wz-player-error').hidden=false;
  $('wz-player').setAttribute('aria-invalid','true');
  $('wz-player').setAttribute('aria-describedby','wz-player-error');
  $('wz-player').focus();
  return false;
}

function wizardAuthCode(st){
  return st.authCode||(wiz.codeStatus===st?wiz.lastCode:'');
}

function wizardPlayer(){
  const playerName=$('wz-player').value.trim();
  return {playerName,playerToonHandle:playerName===wiz.boundName?wiz.playerHandle:''};
}

async function saveWizardFields(fields){
  if(state.saving||state.languageSaving||!state.config)throw Error(t('settings.wait'));
  const previous=state.config;
  if(Object.entries(fields).every(([key,value])=>previous[key]===value))return;
  state.saving=true;
  try{
    const x=await api('config','POST',{...previous,...fields,realMode:true,confirmedRealMode:true});
    state.config=x.config;
    if(!state.hasUnsaved){
      setInputs(x.config);
    }else{
      if($('clientId').value.trim()===(previous.clientId||''))$('clientId').value=x.config.clientId||'';
      if('playerName' in fields)mergeWizardPlayer(previous,x.config);
      renderSettingsDraft();
      renderPlayerPickers();
    }
    await loadStatus(true);
  }finally{state.saving=false;}
}

function renderWizard(){
  const steps=document.querySelectorAll('.wizard-body section');
  steps.forEach(sec=>sec.hidden=Number(sec.dataset.step)!==wiz.step);
  if(wiz.focusStep!==wiz.step){
    const dots=$('wiz-dots');dots.replaceChildren();
    for(let i=0;i<=wiz.max;i++){
      const dot=document.createElement('span');
      dot.className='dot'+(i===wiz.step?' on':'')+(i<wiz.step?' done':'');
      dots.append(dot);
    }
  }
  const progress=t('onboarding.simple.progress',{step:wiz.step+1,total:wiz.max+1});
  if($('wiz-progress').textContent!==progress)$('wiz-progress').textContent=progress;
  document.querySelector('[data-wiz="back"]').disabled=wiz.step===0||wiz.busy;
  $('wiz-skip').textContent=t(wiz.step===wiz.max?'onboarding.simple.finishLater':'onboarding.simple.later');
  $('wiz-skip').disabled=wiz.busy;
  $('wz-player').readOnly=wiz.busy;
  $('wz-client').readOnly=wiz.busy;
  $('wz-roster').disabled=wiz.busy;
  const st=state.status||{};
  const authCode=wizardAuthCode(st);
  const needsAuth=wiz.step===1&&(!st.connected||st.authPending||authCode);
  const nextKey=needsAuth?(authCode?'auth.activate':st.authPending?'wiz.t.pending':'twitch.connect'):
    wiz.step===wiz.max?'onboarding.simple.start':'wiz.next';
  $('wiz-next').textContent=t(nextKey);
  $('wiz-next').disabled=wiz.busy||!!(needsAuth&&st.authPending&&!authCode);
  $('wz-ch-player').textContent=$('wz-player').value.trim()||t('wiz.pending');
  $('wz-ch-twitch').textContent=st.connected?
    (st.channel?'@'+st.channel:t('overview.twitch.connected')):
    t('onboarding.simple.twitchOptional');
  $('wz-ch-monitor').textContent=t('minimal.realDetail');
  $('wz-ch-result').textContent=t(wizardPlayer().playerToonHandle?.includes('-Hero-')?'onboarding.simple.verifiedResults':'onboarding.simple.manualResults');
  // Client ID stays a developer-only fallback when the EXE has its own OAuth app.
  $('wz-twitch-details').hidden=!!st.hasTwitchApp&&!$('wz-client').value.trim();
  if(wiz.step===1&&wiz.focusStep!==1&&st.hasTwitchApp===false&&!st.connected){
    $('wz-twitch-details').open=true;
  }
  const twitch=st.twitchPhase||'disconnected';
  const authPhase=authCode?'authorizing':!st.authPending&&twitch==='disconnected'&&wiz.lastCode?'retry':twitch;
  const statusText=t('onboarding.twitch.'+authPhase,{name:st.channel||''});
  if($('wz-twitch-status').textContent!==statusText)$('wz-twitch-status').textContent=statusText;
  $('wz-twitch-status').classList.toggle('verified',twitch==='connected');
  $('wz-auth-box').hidden=!authCode;
  $('wz-auth-code').textContent=authCode||'';
  if(authCode){
    wiz.lastCode=authCode;
    $('wz-auth-info').textContent=st.authStatus||t('wiz.t.pending');
  }
  const note=$('wz-safe-note');
  if(note){
    const liveRunning=!!st.running&&!!st.realMode;
    note.textContent=t(liveRunning?'onboarding.simple.liveRunning':'onboarding.simple.safe');
    note.classList.toggle('warning',liveRunning);
  }
  if(wiz.focusStep!==wiz.step){
    wiz.focusStep=wiz.step;
    if(wiz.step===wiz.max)renderPredictionPreviews();
    $('wz-heading-'+wiz.step).focus();
  }
}

function finishWizardRequest(trigger){
  wiz.busy=false;
  if($('wizard').hidden)return;
  renderWizard();
  // Disabling a focused submit button during a request sends focus to the body.
  if(document.activeElement===document.body&&trigger?.isConnected&&!trigger.disabled&&trigger.getClientRects().length){
    trigger.focus();
  }
}

async function wizardSkip(){
  if(wiz.busy)return false;
  const trigger=document.activeElement;
  wiz.busy=true;renderWizard();
  try{
    await saveWizardFields({wizardDone:true});
    closeWizard();
    render(state.status);
    return true;
  }catch(e){
    toast(e.message||t('toast.request_error'),true);
    return false;
  }finally{finishWizardRequest(trigger);}
}

async function wizNext(){
  if(wiz.busy)return false;
  if(wiz.step===1){
    const st=state.status||{},authCode=wizardAuthCode(st);
    if(authCode)return wizardAction('activate');
    if(st.authPending)return false;
    if(!st.connected)return wizardAction('auth');
  }
  if(wiz.step===wiz.max)return wizardAction('start');
  const trigger=document.activeElement;
  wiz.busy=true;renderWizard();
  try{
    if(wiz.step===0){
      if(!requireWizardPlayer())return false;
      await saveWizardFields(wizardPlayer());
    }else if(wiz.step===1){
      await saveWizardFields({clientId:$('wz-client').value.trim()});
      if(!state.status?.connected)return false;
    }
    wiz.step++;
    renderWizard();
    return true;
  }catch(e){toast(e.message||t('toast.request_error'),true);return false;}
  finally{finishWizardRequest(trigger);}
}

async function wizardAction(kind){
  if(wiz.busy)return false;
  const trigger=document.activeElement;
  wiz.busy=true;renderWizard();
  try{
    if(kind==='test'){
      if(!requireWizardPlayer())return false;
      const res=$('wz-test-result');res.hidden=false;res.className='wiz-result';res.textContent=t('root.checking');
      await saveWizardFields(wizardPlayer());
      const x=await api('replay/check','POST',{});
      if(!x.selected)throw Error(x.playerError||t('replay.no_selected'));
      res.className='wiz-result ok';
      res.textContent=t('wiz.p.ok',{res:x.selected.name+' → '+t('badge.'+x.selected.result),map:x.map});
      await reloadReplays();
    }else if(kind==='console'){
      openExternalLink('https://dev.twitch.tv/console/apps');
    }else if(kind==='auth'){
      const id=$('wz-client').value.trim();
      if(!id&&!state.status?.hasTwitchApp){
        $('wz-twitch-details').open=true;
        $('wz-client').focus();
        toast(t('minimal.settings.clientRequired'),true);
        return false;
      }
      await saveWizardFields({clientId:id});
      const x=await api('auth','POST',{});
      if(x.code){
        wiz.lastCode=x.code;
        wiz.codeStatus=state.status;
        code.authUrl=x.verificationUri||'https://www.twitch.tv/activate';
        renderWizard();
        $('wz-copy-code').focus();
      }
    }else if(kind==='activate'){
      openExternalLink(code.authUrl);
    }else if(kind==='copy-code'){
      await copyTwitchCode(true);
    }else if(kind==='start'){
      const name=$('wz-player').value.trim();
      if(!name){
        wiz.step=0;
        renderWizard();
        requireWizardPlayer();
        return false;
      }
      if(state.status?.stopping){toast(t('toast.stopping'),true);return false}
      if(state.status?.running){
        toast(t('onboarding.simple.liveRunning'),true);
        return false;
      }
      if(!state.status?.connected){wiz.step=1;renderWizard();toast(t('onboarding.simple.needTwitch'),true);return false}
      await saveWizardFields(wizardPlayer());
      if(!await startAutomation({useSavedConfig:true}))return false;
      closeWizard();
      go('dashboard',{focus:true});
      try{
        await saveWizardFields({wizardDone:true});
        toast(t('toast.started'));
      }catch(e){
        toast(t('onboarding.simple.startedUnsaved',{err:e.message}),true);
      }
      await loadStatus(true);
    }
    return true;
  }catch(e){
    if(kind==='test'){
      const res=$('wz-test-result');
      res.hidden=false;res.className='wiz-result err';
      res.textContent=t('wiz.p.fail',{err:e.message});
    }else toast(e.message||t('toast.request_error'),true);
    return false;
  }finally{finishWizardRequest(trigger);}
}
