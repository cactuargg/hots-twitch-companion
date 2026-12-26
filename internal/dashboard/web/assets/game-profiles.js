'use strict';
const gameProfileText={
 en:{title:'Game profiles',active:'Active account',select:'Editing profile',name:'Profile name',add:'Add account',remove:'Delete profile',account:'Account',help:'Twitch, predictions, OBS links and themes are shared. Match history and scores follow the selected player. Save changes to activate the selected profile.',blocked:'Stop monitoring and finish the current Prediction before switching accounts. Save other drafts first.',added:'New profile: choose yourself from a replay of this account, then save changes.',needName:'Enter a unique profile name.',deleted:'Profile removed from the draft. History is preserved; save changes to apply.',saved:'Game profile switched',none:'No game profile yet'},
 ru:{title:'Игровые профили',active:'Активный аккаунт',select:'Редактируемый профиль',name:'Название профиля',add:'Добавить аккаунт',remove:'Удалить профиль',account:'Аккаунт',help:'Twitch, прогнозы, ссылки OBS и темы общие. История и счёт относятся к выбранному игроку. Сохрани изменения, чтобы активировать выбранный профиль.',blocked:'Останови мониторинг и заверши текущий прогноз перед сменой аккаунта. Сначала сохрани остальные изменения.',added:'Новый профиль: выбери себя из реплея этого аккаунта и сохрани изменения.',needName:'Введи уникальное название профиля.',deleted:'Профиль удалён из черновика. История сохранена; сохрани изменения для применения.',saved:'Игровой профиль переключён',none:'Игровой профиль ещё не добавлен'}
};
Object.assign(gameProfileText.en,{
 player:'HotS player',offline:'Waiting for Companion to reconnect.',stop:'Stop monitoring to switch accounts.',
 settle:'Finish the current Prediction to switch accounts.',stopAndSettle:'Stop monitoring and finish the current Prediction to switch accounts.',
 reconcile:'Check the unconfirmed Prediction on Twitch before switching accounts.',authorizing:'Finish connecting Twitch to switch accounts.',
 saveDraft:'Save your changes to switch accounts.',working:'Wait for the current action to finish.'
});
Object.assign(gameProfileText.ru,{
 player:'Игрок HotS',offline:'Ждём восстановления связи с Companion.',stop:'Для смены аккаунта останови мониторинг.',
 settle:'Для смены аккаунта заверши текущий прогноз.',stopAndSettle:'Для смены аккаунта останови мониторинг и заверши текущий прогноз.',
 reconcile:'Перед сменой аккаунта проверь неподтверждённый прогноз на Twitch.',authorizing:'Для смены аккаунта заверши подключение Twitch.',
 saveDraft:'Для смены аккаунта сохрани изменения.',working:'Дождись завершения текущего действия.'
});
for(const language of ['en','ru'])for(const [key,value]of Object.entries(gameProfileText[language]))I18N[language]['profiles.'+key]=value;
const gpt=key=>t('profiles.'+key);
let gameProfilesDraft=[],gameProfileID='',gameProfileBusy=false;
function profileBlockReason(){
 const s=state.status||{};
 if(state.connectionLost)return 'offline';
 if(s.creationUnconfirmed)return 'reconcile';
 if((s.running||s.stopping)&&s.active)return 'stopAndSettle';
 if(s.active)return 'settle';
 if(s.running||s.stopping)return 'stop';
 if(s.authPending)return 'authorizing';
 return state.saving||state.languageSaving||state.busy||state.wideSaving||gameProfileBusy?'working':'';
}
function profileBlocked(){return !!profileBlockReason()}
function switchBlockReason(){
 return profileBlockReason()||(state.hasUnsaved||(typeof obsDirty!=='undefined'&&obsDirty)?'saveDraft':'');
}
function profileDirty(){state.hasUnsaved=true;renderSettingsDraft();if(typeof wideUpdateDraft==='function')wideUpdateDraft();renderGameProfiles()}
function stashGameProfile(){
 const p=gameProfilesDraft.find(p=>p.id===gameProfileID);if(!p)return;
 if($('game-profile-name'))p.name=$('game-profile-name').value.trim();
 p.playerName=$('playerName').value.trim();p.playerToonHandle=$('toonHandle').value.trim();p.replayRoot=$('replayRoot').value.trim();
}
function gameProfileInputs(){stashGameProfile();return {gameProfiles:gameProfilesDraft.map(p=>({...p})),activeGameProfile:gameProfileID}}
function validateGameProfileDraft(){
 stashGameProfile();
 const field=$('game-profile-name');
 field.setCustomValidity('');
 const current=gameProfilesDraft.find(p=>p.id===gameProfileID);
 const profiles=current?[current,...gameProfilesDraft.filter(p=>p!==current)]:gameProfilesDraft;
 for(const p of profiles){
   const name=p.name.trim(),normalized=name.toLowerCase();
   const invalid=!name||profiles.some(other=>other!==p&&other.name.trim().toLowerCase()===normalized);
   if(invalid||new TextEncoder().encode(name).length>160){
     if(p.id!==gameProfileID)chooseGameProfile(p.id);
     field.setCustomValidity(t(invalid?'profiles.needName':'settings.profileNameLength'));
     field.focus();field.reportValidity();
     return false;
   }
 }
 return true;
}
function mergeWizardPlayer(previous,saved){
 // Preserve edits to another profile or identity while updating untouched draft fields.
 stashGameProfile();
 const unchanged=p=>p.playerName===(previous.playerName||'')&&p.playerToonHandle===(previous.playerToonHandle||'');
 const identity={playerName:saved.playerName||'',playerToonHandle:saved.playerToonHandle||''};
 if(gameProfileID===(previous.activeGameProfile||'')&&unchanged({playerName:$('playerName').value.trim(),playerToonHandle:$('toonHandle').value.trim()})){
   $('playerName').value=identity.playerName;
   $('toonHandle').value=identity.playerToonHandle;
 }
 const profile=gameProfilesDraft.find(p=>p.id===saved.activeGameProfile);
 if(profile&&unchanged(profile))Object.assign(profile,identity);
 if(!previous.activeGameProfile&&saved.activeGameProfile&&!profile){
   const initial=saved.gameProfiles.find(p=>p.id===saved.activeGameProfile);
   gameProfilesDraft.unshift({...initial});
   if(!gameProfileID){gameProfileID=initial.id;$('game-profile-name').value=initial.name;}
 }
 gameProfileOptions();
}
function savedGameProfiles(c){
 if(c.gameProfiles?.length)return c.gameProfiles;
 if(!c.playerName&&!c.playerToonHandle)return [];
 return [{id:'default',name:c.playerName||'HotS',playerName:c.playerName||'',playerToonHandle:c.playerToonHandle||'',replayRoot:c.replayRoot||''}];
}
function loadGameProfiles(c){
 gameProfilesDraft=savedGameProfiles(c).map(p=>({...p}));
 gameProfileID=c.activeGameProfile||gameProfilesDraft[0]?.id||'';
 if(!$('game-profile-select'))return;
 gameProfileOptions();$('game-profile-name').value=gameProfilesDraft.find(p=>p.id===gameProfileID)?.name||'';renderGameProfiles();
}
function gameProfileOptions(){
 const select=$('game-profile-select');select.replaceChildren();
 for(const p of gameProfilesDraft)select.append(new Option(p.name,p.id));
 if(!gameProfilesDraft.length)select.append(new Option(gpt('none'),''));select.value=gameProfileID;
}
function chooseGameProfile(id){
 stashGameProfile();const p=gameProfilesDraft.find(p=>p.id===id);if(!p)return;
 gameProfileID=id;$('game-profile-name').value=p.name;
 $('playerName').value=p.playerName||'';$('toonHandle').value=p.playerToonHandle||'';$('replayRoot').value=p.replayRoot||'';
 gameProfileOptions();renderPlayerPickers();profileDirty();
}
function renderGameProfiles(){
 if(!$('game-profile-select'))return;
 const blocked=profileBlocked();
 $('game-profile-select').disabled=blocked;
 $('game-profile-add').disabled=blocked||gameProfilesDraft.length>=8;
 $('game-profile-delete').disabled=blocked||gameProfilesDraft.length<2;
 $('game-profile-name').disabled=!!(state.saving||state.languageSaving||state.wideSaving||gameProfileBusy)||!gameProfilesDraft.length;
 const select=$('game-profile-active'),c=state.config||{};
 const profiles=savedGameProfiles(c);
 const key=JSON.stringify([profiles.map(p=>[p.id,p.name,p.playerName]),lang]);
 if(select.dataset.key!==key){
   select.replaceChildren();
   for(const p of profiles){
     const distinct=p.playerName&&p.name.toLocaleLowerCase()!==p.playerName.toLocaleLowerCase();
     select.append(new Option(distinct?p.name+' · '+p.playerName:p.name,p.id));
   }
   select.dataset.key=key;
 }
 select.value=c.activeGameProfile||profiles[0]?.id||'';
 const single=profiles.length===1,reason=switchBlockReason();
 $('game-profile-home').hidden=!profiles.length;
 $('game-profile-switch').hidden=profiles.length<2;
 $('game-profile-identity').hidden=!single;
 if(single)$('game-profile-player').textContent=profiles[0].playerName||profiles[0].playerToonHandle||profiles[0].name;
 select.disabled=!!reason||profiles.length<2;
 const help=$('game-profile-active-help');
 help.textContent=reason?gpt(reason):'';
 help.hidden=!reason||profiles.length<2;
}
async function switchGameProfile(id){
 const reason=switchBlockReason();
 if(reason){renderGameProfiles();toast(gpt(reason),true);return}
 const c=state.config,p=c?.gameProfiles?.find(p=>p.id===id);if(!p)return;
 gameProfileBusy=true;state.saving=true;renderGameProfiles();
 try{
  const x=await api('config','POST',{...c,activeGameProfile:id,playerName:p.playerName||'',playerToonHandle:p.playerToonHandle||'',replayRoot:p.replayRoot||'',confirmedRealMode:true});
  state.config=x.config;setInputs(x.config);await loadStatus(true);await reloadReplays();if(typeof loadObs==='function')await loadObs();toast(gpt('saved'));
 }catch(e){toast(e.message,true)}finally{gameProfileBusy=false;state.saving=false;renderGameProfiles()}
}
function buildGameProfiles(){
 const panel=document.createElement('section');panel.className='game-profiles';panel.innerHTML=`<h3 data-i18n="profiles.title">${gpt('title')}</h3><label for="game-profile-select" data-i18n="profiles.select">${gpt('select')}</label><select id="game-profile-select"></select><label for="game-profile-name" data-i18n="profiles.name">${gpt('name')}</label><input id="game-profile-name" maxlength="80" autocomplete="off"><div class="obs-toolbar"><button type="button" class="btn btn-outline" id="game-profile-add" data-i18n="profiles.add">${gpt('add')}</button><button type="button" class="btn btn-outline" id="game-profile-delete" data-i18n="profiles.remove">${gpt('remove')}</button></div><p class="field-hint" data-i18n="profiles.help">${gpt('help')}</p>`;
 $('playerName').closest('.settings-card').querySelector('h2').after(panel);
 const active=document.createElement('div');active.id='game-profile-home';active.className='game-profile-home';active.hidden=true;
 active.innerHTML=`<div id="game-profile-identity" hidden><span data-i18n="profiles.player">${gpt('player')}</span> <strong id="game-profile-player"></strong></div>
 <div id="game-profile-switch" hidden><label for="game-profile-active" data-i18n="profiles.active">${gpt('active')}</label><select id="game-profile-active" aria-describedby="game-profile-active-help"></select></div>
 <small id="game-profile-active-help" class="field-hint" hidden></small>`;
 const heading=$('view-dashboard').querySelector('.view-heading');
 heading.classList.add('with-profile');heading.append(active);
 $('game-profile-select').addEventListener('change',e=>{if(profileBlocked()){gameProfileOptions();return}chooseGameProfile(e.target.value)});
 $('game-profile-active').addEventListener('change',e=>switchGameProfile(e.target.value));
 $('game-profile-name').addEventListener('input',()=>{$('game-profile-name').setCustomValidity('');stashGameProfile();gameProfileOptions();profileDirty()});
 $('game-profile-add').addEventListener('click',()=>{
  if(profileBlocked()||gameProfilesDraft.length>=8)return;stashGameProfile();
  let n=gameProfilesDraft.length+1;while(gameProfilesDraft.some(p=>p.name===gpt('account')+' '+n))n++;
  const id=crypto.randomUUID();gameProfilesDraft.push({id,name:gpt('account')+' '+n,playerName:'',playerToonHandle:'',replayRoot:''});chooseGameProfile(id);toast(gpt('added'));
 });
 $('game-profile-delete').addEventListener('click',()=>{
  if(profileBlocked()||gameProfilesDraft.length<2)return;
  gameProfilesDraft=gameProfilesDraft.filter(p=>p.id!==gameProfileID);chooseGameProfile(gameProfilesDraft[0].id);toast(gpt('deleted'));
 });
 for(const id of ['playerName','toonHandle','replayRoot'])$(id).addEventListener('input',renderGameProfiles);
 if(state.config)loadGameProfiles(state.config);else renderGameProfiles();
}
window.addEventListener('DOMContentLoaded',buildGameProfiles);
