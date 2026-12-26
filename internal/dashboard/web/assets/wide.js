'use strict';
const wideText={
 ru:{maskMode:'Режим маски',updateDetails:'Подробности обновления',obsHelp:'OBS → Источник «Браузер» → URL. Счёт: 560 × 140; маска: размер закрываемой области. Companion должен работать.',overview:'Обзор',sub:'Матчи, результаты и управление трансляцией',connection:'Игрок и трансляция',connectionSub:'Кого отслеживать и как создавать прогнозы Twitch',overlays:'Оверлеи OBS',overlaysSub:'Два независимых источника для трансляции',system:'Приложение и данные',systemSub:'Интерфейс, обновления и локальная история',settingsSub:'Подключения, прогнозы и оверлеи на одной странице',period:'Период',session:'Сессия',week:'7 дней',month:'30 дней',all:'Всё время',mode:'Режим игры',allModes:'Все',ranked:'Рейтинговые',quick:'Quick Match',aram:'ARAM',unranked:'Без рейтинга',custom:'Своя игра',unknown:'Не определено',search:'Герой или карта',history:'История матчей',statistics:'Винрейт',heroes:'Герои',maps:'Карты',games:'Матчей: {n}',summary:'{w} побед · {l} поражений · {rate}%',prev:'Назад',next:'Вперёд',page:'Страница {n}',range:'{from}–{to} из {total}',empty:'По этим фильтрам матчей нет',noHistory:'История пока пуста. Импортируй реплеи или включи счётчик для новых матчей.',noStats:'Нет завершённых матчей для расчёта',statNote:'Статистика по всей выборке, независимо от страницы. Исключённые матчи и неизвестные исходы не учитываются.',import:'Импортировать реплеи',importHint:'Из настроенной папки HotS. Счёт текущей сессии сохранится.',importing:'Импорт: {done} / {total}',imported:'Добавлено: {n} · ошибок: {errors}',coverage:'Данные: {from} — {to}',noDate:'Время неизвестно',otherHero:'Герой неизвестен',otherMap:'Карта неизвестна',remove:'Снять фильтр',archive:'Сессии и исправления',recent:'Последние реплеи и составы',save:'Сохранить изменения',unsaved:'Есть несохранённые изменения',saved:'Все изменения сохранены',predictionCopy:'Настройки прогноза',predictionHint:'Изменения применятся к следующему прогнозу. Пустые поля используют стандартный текст.',title:'Заголовок прогноза',win:'Вариант победы',loss:'Вариант поражения',auto:'Авто',show:'Показать',hide:'Скрыть',back:'← Вернуться к матчам',pending:'Нужно выбрать сессию',manual:'Исправлено вручную',excluded:'Исключён',historical:'Импортирован',details:'Состав игроков',countFilter:'Учитываемые матчи',allSupported:'Все режимы',rankedOnly:'Только Storm League',style:'Оформление',nexus:'Нексус',minimal:'Минимальное',language:'Язык интерфейса',archivedSession:'Архивная сессия',appearance:'Цвета, размер и подложка',image:'Изображение и поведение'},
 en:{maskMode:'Mask mode',updateDetails:'Update details',obsHelp:'OBS → Browser source → URL. Score: 560 × 140; mask: size of the covered area. Keep Companion running.',overview:'Overview',sub:'Matches, results and stream controls',connection:'Player and stream',connectionSub:'Player identification and Twitch Predictions',overlays:'OBS overlays',overlaysSub:'Two independent stream sources',system:'Application and data',systemSub:'Interface, updates and local history',settingsSub:'Connections, Predictions and overlays on one page',period:'Period',session:'Session',week:'7 days',month:'30 days',all:'All time',mode:'Game mode',allModes:'All',ranked:'Ranked',quick:'Quick Match',aram:'ARAM',unranked:'Unranked',custom:'Custom',unknown:'Unknown',search:'Hero or map',history:'Match history',statistics:'Win rate',heroes:'Heroes',maps:'Maps',games:'Matches: {n}',summary:'{w} wins · {l} losses · {rate}%',prev:'Previous',next:'Next',page:'Page {n}',range:'{from}–{to} of {total}',empty:'No matches for these filters',noHistory:'No history yet. Import replays or enable the counter for new matches.',noStats:'No completed matches to calculate',statNote:'Statistics cover all filtered matches, regardless of page. Excluded matches and unknown outcomes are not counted.',import:'Import replays',importHint:'From your configured HotS folder. The current session score is preserved.',importing:'Import: {done} / {total}',imported:'Added: {n} · errors: {errors}',coverage:'Data: {from} — {to}',noDate:'Time unknown',otherHero:'Unknown hero',otherMap:'Unknown map',remove:'Remove filter',archive:'Sessions and corrections',recent:'Recent replays and rosters',save:'Save changes',unsaved:'Unsaved changes',saved:'All changes saved',predictionCopy:'Prediction settings',predictionHint:'Changes apply to the next Prediction. Empty fields use default text.',title:'Prediction title',win:'Win option',loss:'Loss option',auto:'Auto',show:'Show',hide:'Hide',back:'← Back to matches',pending:'Choose a session',manual:'Edited manually',excluded:'Excluded',historical:'Imported',details:'Player roster',countFilter:'Counted matches',allSupported:'All modes',rankedOnly:'Storm League only',style:'Appearance',nexus:'Nexus',minimal:'Minimal',language:'Interface language',archivedSession:'Archived session',appearance:'Colours, size and background',image:'Image and behaviour'}
};
for(const language of ['ru','en'])for(const [key,value]of Object.entries(wideText[language]))I18N[language]['wide.'+key]=value;
const wt=(key,values)=>t('wide.'+key,values);
const wideState={period:'all',mode:'all',query:'',hero:'',map:'',stat:'heroes',page:1,size:10,session:'',ready:false,key:''};
function wideMatchTime(m){return m.startedAt||m.recordedAt||0}
function wideFilterMatches(items,filter,current,now=Date.now()){
 const q=String(filter.query||'').trim().toLocaleLowerCase();
 return items.filter(m=>{
  const at=wideMatchTime(m);
  if(filter.period==='session'&&(!current?.id||m.sessionId!==current.id||m.needsAssignment))return false;
  if(filter.period==='chosen'&&(m.sessionId!==filter.session||m.needsAssignment))return false;
  if(filter.period==='pending'&&!m.needsAssignment)return false;
  if(filter.period==='week'&&(!at||at<now-7*86400000))return false;
  if(filter.period==='month'&&(!at||at<now-30*86400000))return false;
  if(filter.mode!=='all'&&String(m.mode)!==String(filter.mode))return false;
  if(filter.hero&&(filter.hero==='@unknown'?!!m.hero:m.hero!==filter.hero)||filter.map&&(filter.map==='@unknown'?!!m.map:m.map!==filter.map))return false;
  return !q||[m.hero,m.map,m.file].join(' ').toLocaleLowerCase().includes(q);
 }).sort((a,b)=>wideMatchTime(b)-wideMatchTime(a)||String(a.id).localeCompare(String(b.id)));
}
function wideStatistics(items,key){
 const groups=new Map();let wins=0,losses=0;
 for(const m of items){if(m.excluded||!['win','loss'].includes(m.result))continue;if(m.result==='win')wins++;else losses++;const name=m[key]||'';if(!groups.has(name))groups.set(name,{name,wins:0,losses:0});groups.get(name)[m.result==='win'?'wins':'losses']++}
 return {wins,losses,rate:wins+losses?Math.round(100*wins/(wins+losses)):null,groups:[...groups.values()].sort((a,b)=>(b.wins+b.losses)-(a.wins+a.losses)||a.name.localeCompare(b.name))};
}
function widePaginate(items,page,size){const pages=Math.max(1,Math.ceil(items.length/size)),current=Math.max(1,Math.min(pages,Math.floor(Number(page))||1)),offset=(current-1)*size;return{pages,current,offset,items:items.slice(offset,offset+size)}}
function wideEl(tag,cls,text){const el=document.createElement(tag);if(cls)el.className=cls;if(text!=null)el.textContent=text;return el}
function wideButton(text,fn,cls='btn btn-outline'){const b=wideEl('button',cls,text);b.type='button';b.addEventListener('click',fn);return b}
function wideLabel(el,key){el.dataset.i18n='wide.'+key;el.textContent=wt(key)}
function wideGroup(key,subtitle){const group=wideEl('section','wide-settinggroup'),head=wideEl('header'),title=wideEl('h2'),sub=wideEl('p');wideLabel(title,key);wideLabel(sub,subtitle);head.append(title,sub);group.append(head);return group}
function wideChoice(name,key,options,value,change){
 const field=wideEl('fieldset','wide-choice');field.dataset.choice=name;const legend=wideEl('legend');wideLabel(legend,key);field.append(legend);const row=wideEl('div','wide-choices');
 for(const [id,label]of options){const wrapper=wideEl('label'),input=wideEl('input'),span=wideEl('span');input.type='radio';input.name='wide-'+name;input.value=id;input.checked=String(value)===String(id);span.dataset.i18n=label.startsWith('wide.')?label:'wide.'+label;span.textContent=t(span.dataset.i18n);input.addEventListener('change',()=>{if(input.checked)change(id)});wrapper.append(input,span);row.append(wrapper)}field.append(row);return field;
}
function wideProxySelect(id,key,options){const source=$(id);if(!source)return;source.hidden=true;const field=wideChoice(id,key,options,source.value,value=>{source.value=value;source.dispatchEvent(new Event('change',{bubbles:true}));source.dispatchEvent(new Event('input',{bubbles:true}))});source.after(field);if(source.parentElement.tagName==='LABEL'){const wrapper=source.parentElement,holder=wideEl('div','wide-proxy');holder.append(source,field);wrapper.replaceWith(holder)}field.dataset.proxy=id;source.addEventListener('change',()=>wideSyncControls())}
function wideSyncControls(){
 for(const field of document.querySelectorAll('[data-proxy]')){const source=$(field.dataset.proxy);if(source)for(const radio of field.querySelectorAll('input')){radio.checked=radio.value===source.value;radio.disabled=source.disabled}}
 if($('wide-scale-value'))$('wide-scale-value').textContent=$('obs-scale').value+'%';
}
function initWide(){
 const draftBeforeWide=renderSettingsDraft;renderSettingsDraft=function(){if(wideState.ready)wideUpdateDraft();else draftBeforeWide()};
 document.documentElement.classList.add('wide-ui');wideState.ready=true;
 const home=$('view-dashboard'),history=$('view-replays'),settings=$('view-settings');
 for(const el of [home.querySelector('h1'),$('tab-dashboard').querySelector('span')])wideLabel(el,'overview');wideLabel(home.querySelector('.view-heading p'),'sub');
 $('tab-replays').remove();history.hidden=true;
 const live=wideEl('div','wide-livebar');const strip=document.querySelector('.session-strip'),scoreBox=wideEl('section','wide-sessionbox session-strip'),maskBox=wideEl('section','wide-maskbox');
 scoreBox.append(strip.firstElementChild,$('session-new'),$('session-history-link'));
 const maskTitle=wideEl('h2');wideLabel(maskTitle,'overlays');const maskSelect=$('session-mask-mode');maskBox.append(maskTitle,maskSelect.closest('label'),$('session-mask-enabled').closest('label'),$('session-phase'));
 live.append(scoreBox,document.querySelector('.overview-command'),maskBox);home.querySelector('.view-heading').after(live);live.after($('session-feedback'));strip.remove();
 const matchPanel=wideEl('section','current-match-panel'),matchTitle=wideEl('h2');matchTitle.dataset.i18n='obs.lobbyTitle';matchTitle.textContent=ot('lobbyTitle');const matchFrame=wideEl('iframe','current-match-frame');matchFrame.id='current-match-frame';matchFrame.title=ot('lobbyTitle');matchFrame.setAttribute('sandbox','allow-scripts allow-same-origin');matchFrame.src=new URL('./assets/lobby-widget.html?preview=1',location.href).href;matchPanel.append(matchTitle,matchFrame);live.after(matchPanel);
 const narrow=window.matchMedia('(max-width:900px)');
 const positionPrediction=()=>{
   const card=$('prediction-manual'),focus=card.contains(document.activeElement)?document.activeElement:null;
   (narrow.matches?live:matchPanel).before(card);
   if(focus)focus.focus({preventScroll:true});
 };
 positionPrediction();narrow.addEventListener('change',positionPrediction);
 home.querySelector('.section-heading').hidden=true;document.querySelector('.overview-summary').hidden=true;document.querySelector('.overview-detail').hidden=true;
 const filters=wideEl('div','wide-filters');
 for(const [key,title,opts]of [['period','period',[['session','session'],['week','week'],['month','month'],['all','all']]],['mode','mode',[['all','allModes'],['50091','ranked'],['50001','quick'],['50101','aram'],['50051','unranked']]]])filters.append(wideChoice(key,title,opts,wideState[key],value=>{wideState[key]=value;wideState.page=1;renderWideHistory()}));
 const search=wideEl('label','wide-field wide-search'),searchText=wideEl('span'),input=wideEl('input');wideLabel(searchText,'search');input.type='search';input.id='wide-search';input.setAttribute('aria-label',wt('search'));input.addEventListener('input',()=>{wideState.query=input.value;wideState.page=1;renderWideHistory()});search.append(searchText,input);filters.append(search);
 const total=wideEl('div','wide-total');total.id='wide-total';total.setAttribute('role','status');filters.append(total);home.append(filters);
 const chips=wideEl('div','wide-chips');chips.id='wide-chips';home.append(chips);
 const workspace=wideEl('div','wide-workspace'),matches=wideEl('section','wide-matches'),stats=wideEl('aside','wide-stats'),listTitle=wideEl('h2');wideLabel(listTitle,'history');matches.append(listTitle);const list=wideEl('div');list.id='wide-matches';matches.append(list);const pager=wideEl('nav','wide-pagination');pager.id='wide-pagination';pager.setAttribute('aria-label',wt('history'));matches.append(pager);
 const importRow=wideEl('div','wide-import'),coverage=wideEl('div');coverage.id='wide-coverage';const importButton=wideButton(wt('import'),wideImport);wideLabel(importButton,'import');importButton.id='wide-import';importRow.append(coverage,importButton);matches.append(importRow);const importStatus=wideEl('p','field-hint');importStatus.id='wide-import-status';importStatus.setAttribute('role','status');matches.append(importStatus);
 const statsHead=wideEl('div','wide-statshead'),statsTitle=wideEl('h2');wideLabel(statsTitle,'statistics');statsHead.append(statsTitle,wideChoice('statistics','statistics',[['heroes','heroes'],['maps','maps']],wideState.stat,value=>{wideState.stat=value;renderWideHistory()}));stats.append(statsHead);const statList=wideEl('div');statList.id='wide-statistics';stats.append(statList);const note=wideEl('p','field-hint');wideLabel(note,'statNote');stats.append(note);workspace.append(matches,stats);home.append(workspace);
 const archive=wideEl('details','secondary-details wide-archive'),summary=wideEl('summary');wideLabel(summary,'archive');archive.append(summary,$('session-journal'));home.append(archive);
 const oldReplays=wideEl('details','secondary-details wide-recent'),oldSummary=wideEl('summary');wideLabel(oldSummary,'recent');oldReplays.append(oldSummary,history.querySelector('.head-actions'),history.querySelector('.content-panel'));home.append(oldReplays);
 const diagnostics=$('diagnostics-details');
 // Keep all settings on one page. Reuse existing inputs and handlers.
 settings.querySelector('.settings-nav').remove();const pages={};for(const p of settings.querySelectorAll('.settings-page'))pages[p.dataset.section]=p;
 const groups=wideEl('div','wide-settings'),connection=wideGroup('connection','connectionSub'),overlays=wideGroup('overlays','overlaysSub'),system=wideGroup('system','systemSub');
 const cards=[...pages.basic.querySelectorAll('.settings-card')],twitch=cards[0],player=cards[1],prediction=pages.predictions.querySelector('.settings-card');
 player.classList.add('wide-settingscol');prediction.classList.add('wide-settingscol');twitch.classList.add('wide-twitch-panel');
 const advanced=$('settings-advanced');advanced.remove();twitch.append(advanced);prediction.append(twitch);
 for(const extra of [...pages.basic.children])if(extra!==player&&extra!==twitch){player.append(extra)}
 const playerInput=$('playerName');playerInput.classList.add('wide-input');const playerLabel=player.querySelector('label[for=playerName]');const playerField=wideEl('div','wide-settingsmain');playerField.append(playerLabel,playerInput);player.querySelector('h2').after(playerField);
 const predField=wideEl('div','wide-settingsmain');predField.append(prediction.querySelector('label[for=predictionWindow]'),$('predictionWindow'));prediction.querySelector('h2').after(predField);prediction.querySelector('.field-hint')?.remove();const autoLabel=wideEl('label','wide-switch'),autoText=wideEl('span',null,lang==='ru'?'Автоматические прогнозы':'Automatic Predictions'),autoInput=wideEl('input');autoInput.type='checkbox';autoInput.id='wide-auto-predictions';autoInput.setAttribute('role','switch');wideLabel(autoText,'autoPredictions');autoLabel.append(autoText,autoInput);predField.after(autoLabel);autoInput.addEventListener('change',async()=>{await action('toggle');autoInput.checked=!!state.status?.running;renderWide()});
 const copy=wideEl('section','wide-predictioncopy'),copyTitle=wideEl('h2');wideLabel(copyTitle,'predictionCopy');copy.append(copyTitle);const copyLayout=wideEl('div','wide-copylayout'),copyFields=wideEl('div'),outcomes=wideEl('div','wide-outcomes');predField.className='wide-field wide-prediction-window';$('predictionWindow').classList.add('wide-input');copyFields.append(predField);
 for(const [id,key,max]of [['predTitle','title',45],['predWin','win',25],['predLoss','loss',25]]){const field=wideEl('label','wide-field'),text=wideEl('span');wideLabel(text,key);const source=$(id);source.maxLength=max;const counter=wideEl('small','wide-counter');counter.dataset.countFor=id;field.append(text,counter,source);if(id==='predTitle')copyFields.append(field);else outcomes.append(field)}copyFields.append(outcomes);const hint=wideEl('p','field-hint');wideLabel(hint,'predictionHint');copyFields.append(hint);const preview=prediction.querySelector('.prediction-preview');copyLayout.append(copyFields,preview);copy.append(copyLayout);connection.append(player,prediction,copy);
 for(const remaining of [...pages.predictions.children]){if(remaining!==prediction&&remaining.textContent.trim())remaining.remove()}
 const obsCards=[...pages.overlays.querySelectorAll('.obs-card')];for(const card of obsCards){card.classList.add('wide-settingscol');overlays.append(card)}
 const obsError=$('obs-error');overlays.append(obsError);const obsHelp=pages.overlays.querySelector('[data-i18n="obs.obsHelp"]');if(obsHelp){obsHelp.classList.add('wide-obs-help');wideLabel(obsHelp,'obsHelp');overlays.append(obsHelp)};
 const appCol=wideEl('section','wide-settingscol'),dataCol=wideEl('section','wide-settingscol');appCol.append(pages.application.querySelector('.settings-language'),pages.application.querySelector('.update-settings'));const dataImport=wideButton(wt('import'),wideImport);wideLabel(dataImport,'import');dataImport.id='settings-import';dataCol.append(dataImport);const dataStatus=wideEl('p','field-hint');dataStatus.id='settings-import-status';dataStatus.setAttribute('role','status');dataCol.append(dataStatus);const dataHint=wideEl('p','field-hint');wideLabel(dataHint,'importHint');dataCol.append(dataHint,diagnostics);for(const child of [...pages.application.children])dataCol.append(child);system.append(appCol,dataCol);
 groups.append(connection,overlays,system);settings.querySelector('.view-heading').after(groups);settings.querySelector('.settings-savebar').append($('obs-apply'));for(const p of Object.values(pages))p.remove();settings.querySelector('.settings-stack')?.remove();
 const jumps=wideEl('nav','wide-jumps');
 jumps.dataset.i18nAriaLabel='nav.settings';
 for(const [section,label] of [[connection,'connection'],[copy,'predictionCopy'],[overlays,'overlays'],[system,'system']]){
   const heading=section.querySelector('h2');
   heading.tabIndex=-1;
   const jump=wideButton(wt(label),()=>{
     heading.focus({preventScroll:true});
     scrollToSection(section);
   },'text-action');
   wideLabel(jump,label);
   jumps.append(jump);
 }
 groups.before(jumps);
 input.dataset.i18nAriaLabel='wide.search';
 pager.dataset.i18nAriaLabel='wide.history';
 matchFrame.dataset.i18nTitle='obs.lobbyTitle';
 wideLabel(settings.querySelector('.view-heading p'),'settingsSub');
 const saveButton=settings.querySelector('[data-action=save]');saveButton.removeAttribute('data-action');saveButton.dataset.wideSave='true';wideLabel(saveButton.querySelector('span'),'save');saveButton.addEventListener('click',wideSave);settings.querySelector('.settings-savebar').hidden=false;
 obsSection=(name,scroll=true)=>{const target=name==='overlays'?overlays:name==='application'?system:connection;if(scroll)scrollToSection(target)};
 $('obs-apply').hidden=true;
 wideProxySelect('session-mask-mode','maskMode',[['auto','auto'],['show','show'],['hide','hide']]);wideProxySelect('obs-ranked','countFilter',[['false','allSupported'],['true','rankedOnly']]);wideProxySelect('obs-style','style',[['nexus','nexus'],['minimal','minimal']]);wideProxySelect('lang','language',[['ru','wide.languageRu'],['en','wide.languageEn']]);
 const maskMode=wideChoice('settings-mask','maskMode',[['auto','auto'],['show','show'],['hide','hide']],'auto',value=>{ $('session-mask-mode').value=value;$('session-mask-mode').dispatchEvent(new Event('change'))});maskMode.dataset.maskSettings='true';$('obs-mask-ranked').closest('label').after(maskMode);
 for(const checkbox of settings.querySelectorAll('input[type=checkbox]')){checkbox.setAttribute('role','switch');checkbox.closest('label')?.classList.add('wide-switch')}
 $('session-mask-enabled').setAttribute('role','switch');$('session-mask-enabled').closest('label').classList.add('wide-switch');
 $('obs-scale').type='range';$('obs-scale').step='5';const scaleOutput=wideEl('span');scaleOutput.id='wide-scale-value';scaleOutput.setAttribute('aria-hidden','true');$('obs-scale').before(scaleOutput);

 for(const [card,ids,key]of [[obsCards[0],['obs-scale','obs-win-color','obs-loss-color','obs-backdrop','obs-labels'],'appearance'],[obsCards[1],['obs-mask-file','obs-clear-image'],'image']]){const details=wideEl('details','wide-more'),sum=wideEl('summary');wideLabel(sum,key);details.append(sum);for(const id of ids){const input=$(id);const container=id==='obs-clear-image'?input:input.closest('label');if(container)details.append(container)}card.append(details)}
 const saveError=wideEl('p','session-error');
 saveError.id='obs-save-error';
 saveError.setAttribute('role','alert');
 saveError.hidden=true;
 overlays.querySelector('header').append(saveError);
 for(const [card,kind]of [[obsCards[0],'score'],[obsCards[1],'mask']]){
   const heading=card.querySelector('h2'),main=wideEl('div','wide-obs-main'),extra=wideEl('div','wide-obs-extra');
   const actions=wideEl('div','wide-obs-actions'),more=card.querySelector('.wide-more');
   const hint=wideEl('p','field-hint');
   hint.id='obs-'+kind+'-live';
   hint.dataset.i18n=kind==='score'?'settings.scoreLive':'settings.maskLive';
   hint.textContent=t(hint.dataset.i18n);
   if(kind==='score'){
     $('obs-enabled').setAttribute('aria-describedby',hint.id);
     main.append($('obs-theme-controls'),$('obs-enabled').closest('label'),hint,document.querySelector('[data-proxy=obs-style]').parentElement);
     more.append(document.querySelector('[data-proxy=obs-ranked]').parentElement);
     more.append(card.querySelector('[for=obs-custom-css]'),$('obs-custom-css'),$('obs-custom-css-help'));
     extra.append(card.querySelector('.obs-preview'),$('obs-css-preview'));
   }else{
     $('obs-mask-enabled').setAttribute('aria-describedby',hint.id);
     maskMode.setAttribute('aria-describedby',hint.id);
     main.append($('obs-mask-enabled').closest('label'),maskMode,hint,$('obs-mask-ranked').closest('label'));
     extra.append($('obs-mask-preview'));
     more.append(card.querySelector('[data-i18n="obs.maskHelp"]'));
   }
   actions.append($('obs-copy-'+kind),$('obs-'+kind+'-url'));
   card.replaceChildren(heading,main,extra,actions,more);
 }
 const updates=appCol.querySelector('.update-settings'),updateDetails=wideEl('details','wide-more'),updateSummary=wideEl('summary',null,lang==='ru'?'Подробности обновления':'Update details');wideLabel(updateSummary,'updateDetails');updateDetails.append(updateSummary);for(const child of [...updates.children])if(child.id!=='updates-title'&&child.id!=='updates-status'&&!child.classList.contains('updates-preference'))updateDetails.append(child);updates.append(updateDetails);
 document.addEventListener('input',wideUpdateDraft);
 document.addEventListener('change',wideUpdateDraft);
 document.addEventListener('keydown',handleSettingsSaveKey);
 settings.addEventListener('focusin',revealSettingsFocus);
 renderWide();
}
function wideUpdateDraft(event){
 if(!wideState.ready||event?.target?.id==='game-profile-active')return;
 if(event?.target?.closest('#view-settings')&&event.target.getClientRects().length)wideState.lastSettingsField=event.target;
 if(event?.target?.id==='predWin'||event?.target?.id==='predLoss'){
   $('predWin').setCustomValidity('');
   $('predLoss').setCustomValidity('');
 }
 for(const id of ['predTitle','predWin','predLoss']){
   const el=document.querySelector('[data-count-for='+id+']');
   if(el)el.textContent=$(id).value.length+'/'+$(id).maxLength;
 }
 if(event?.target?.type!=='radio')wideSyncControls();
 syncBrowserCloseGuard();
 const failure=obsDirty&&state.obsSaveError;
 const errorBox=$('obs-save-error');
 errorBox.hidden=!failure;
 const explanation=failure?t(failure.key)+' '+failure.detail:'';
 if(errorBox.textContent!==explanation)errorBox.textContent=explanation;
 const status=$('settings-save-status');
 if(status){
   const dirty=hasSettingsDraft();
   const offline=dirty&&!!state.connectionLost;
   const message=offline?t('settings.offlineDraft'):state.wideSaving?t('settings.wait'):
     failure&&!state.hasUnsaved?t(failure.key):wt(dirty?'unsaved':'saved');
   if(status.textContent!==message)status.textContent=message;
   status.classList.toggle('dirty',dirty);
   status.closest('.settings-savebar').classList.toggle('has-draft',dirty||!!state.wideSaving);
   const save=document.querySelector('[data-wide-save]');
   if(save)save.disabled=!!state.wideSaving||!!state.connectionLost;
 }
 renderInstallGuard(state.status);
 renderAutomationSwitch();
 if(typeof renderGameProfiles==='function')renderGameProfiles();
}
function renderAutomationSwitch(){
 const field=$('wide-auto-predictions');
 if(!field)return;
 field.checked=!!state.status?.running;
 field.disabled=!state.status||!!state.status.stopping||!!state.connectionLost||!!state.busy||!!state.wideSaving||
   (!field.checked&&!!state.status.creationUnconfirmed);
}
function handleSettingsSaveKey(event){
 if(event.defaultPrevented||event.isComposing||event.shiftKey||event.altKey||!(event.ctrlKey||event.metaKey))return;
 if(event.code!=='KeyS'&&event.key.toLowerCase()!=='s')return;
 if(!$('view-settings').classList.contains('active')||$('app-main').hidden||!$('wizard').hidden)return;
 event.preventDefault();
 if(!event.repeat&&!state.wideSaving&&(state.hasUnsaved||obsDirty))void wideSave();
}
function revealSettingsFocus(event){
 const bar=document.querySelector('.settings-savebar.has-draft');
 if(!bar||bar.contains(event.target))return;
 const field=event.target.getBoundingClientRect(),actions=bar.getBoundingClientRect();
 if(field.bottom>actions.top-4&&field.top<actions.bottom){
   event.target.scrollIntoView({block:'center',inline:'nearest',behavior:'instant'});
 }
}
function validatePredictionDraft(){
 const win=$('predWin'),loss=$('predLoss');
 win.setCustomValidity('');
 loss.setCustomValidity('');
 const winLabel=win.value.trim()||t('prediction.win');
 const lossLabel=loss.value.trim()||t('prediction.loss');
 if(winLabel.toLowerCase()!==lossLabel.toLowerCase())return true;
 const field=loss.value.trim()?loss:win;
 field.setCustomValidity(t('settings.distinctOutcomes'));
 field.focus();
 field.reportValidity();
 return false;
}
async function wideSave(){
 const button=document.querySelector('[data-wide-save]');
 if(state.connectionLost){toast(t('settings.offlineDraft'),true);return}
 if(button.disabled||state.wideSaving)return;
 if(obsBusy||state.busy||state.saving||state.languageSaving){toast(t('settings.wait'),true);return}
 if(state.hasUnsaved&&(!validateGameProfileDraft()||!validatePredictionDraft()))return;
 if(!obsValidateDraft())return;
 const settings=$('view-settings');
 const active=document.activeElement;
 const resume=active===button?wideState.lastSettingsField:active;
 button.disabled=true;
 button.setAttribute('aria-busy','true');
 state.wideSaving=true;
 settings.inert=true;
 wideUpdateDraft();
 let mainSaved=false,writingObs=false;
 try{
  if(state.hasUnsaved){await save();mainSaved=true}
  if(obsDirty){
   writingObs=true;
   obsState=await obsRequest('sessions/preferences','POST',obsDraftRequest());
   writingObs=false;
   delete state.obsSaveError;
   obsDirty=false;
   renderObs();
  }
  if(!state.hasUnsaved)toast(wt('saved'));
 }catch(e){
  if(writingObs){
   const partial=mainSaved||state.obsSaveError?.key==='settings.partialSave';
   const key=partial?'settings.partialSave':'settings.obsSaveFailed';
   state.obsSaveError={key,detail:String(e.message||'')};
   toast(t(key),true);
  }else toast(e.message,true);
 }
 finally{
  state.wideSaving=false;
  button.disabled=false;
  button.removeAttribute('aria-busy');
  settings.inert=false;
  wideUpdateDraft();
  if(settings.classList.contains('active')&&$('wizard').hidden&&settings.contains(resume)&&
     (document.activeElement===document.body||document.activeElement===button)){
    resume.focus();
  }
 }
}
async function wideImport(source){
 if(state.hasUnsaved){toast(t('settings.draftRemaining'),true);return}
 const options=source==='statistics'?{source}:{};
 await obsRun(async()=>{obsState=await obsRequest('sessions/import','POST',options);renderObs()})
}
function renderWide(){if(!wideState.ready||!$('wide-matches'))return;wideSyncControls();wideUpdateDraft();
 if(obsState){const mask=document.querySelector('[data-mask-settings]');for(const input of mask.querySelectorAll('input')){input.checked=input.value===obsState.preferences.maskMode;input.disabled=!obsState.preferences.maskEnabled}}
 const key=JSON.stringify([obsState?.archiveRevision??obsState?.journalRevision??obsState?.matches,obsState?.current?.id,obsState?.player,lang]);if(key!==wideState.key){wideState.key=key;renderWideHistory()}
}
function renderWideHistory({pageChange=false}={}){
 if(!wideState.ready||!$('wide-matches'))return;const all=(obsState?.matches||[]).filter(m=>m.player===obsState?.player),rows=wideFilterMatches(all,wideState,obsState?.current),stats=wideStatistics(rows,wideState.stat==='heroes'?'hero':'map'),page=widePaginate(rows,wideState.page,wideState.size);wideState.page=page.current;
 for(const key of ['period','mode'])for(const input of document.querySelectorAll('[data-choice='+key+'] input'))input.checked=input.value===wideState[key];
 $('wide-total').textContent=wt('summary',{w:stats.wins,l:stats.losses,rate:stats.rate==null?'—':stats.rate});
 const focused=document.activeElement;
 const chips=$('wide-chips'),pager=$('wide-pagination'),target=$('wide-statistics');
 const pagerFocus=pager.contains(focused);
 const statsFocus=target.contains(focused);
 chips.replaceChildren();
 for(const key of ['hero','map']){
  if(!wideState[key])continue;
  const name=wideState[key]==='@unknown'?wt(key==='hero'?'otherHero':'otherMap'):wideState[key];
  const chip=wideButton(name+' ×',()=>{
   wideState[key]='';
   wideState.page=1;
   renderWideHistory();
   $('wide-search').focus();
  },'wide-chip');
  chip.dataset.filterKey=key;
  chip.setAttribute('aria-label',wt('remove')+' '+name);
  chips.append(chip);
  if(focused?.dataset.filterKey===key)chip.focus({preventScroll:true});
 }
 const list=$('wide-matches');
 const opened=new Set(Array.from(list.querySelectorAll('details[open]'),el=>el.dataset.matchId));
 const focusCard=list.contains(focused)?focused.closest('details'):null;
 const focusIndex=focusCard?Array.from(focusCard.querySelectorAll('summary,button,select')).indexOf(focused):-1;
 list.replaceChildren();
 if(!rows.length){
  list.append(line(wt(all.length?'empty':'noHistory'),'empty-mini'));
  if(all.length){
   list.append(wideButton(wt('clearFilters'),()=>{
    Object.assign(wideState,{period:'all',mode:'all',query:'',hero:'',map:'',session:'',page:1});
    $('wide-search').value='';
    renderWideHistory();
    $('wide-search').focus();
   },'text-action'));
  }
 }
 const playerSessions=(obsState?.sessions||[]).filter(s=>s.player===obsState.player);
 for(const m of page.items){const details=wideEl('details','wide-match'),summary=wideEl('summary'),avatar=wideEl('span','wide-avatar',m.hero?m.hero.slice(0,2):'?'),info=wideEl('span','wide-matchinfo'),title=wideEl('strong',null,m.hero||wt('otherHero')),map=wideEl('small',null,(m.map||wt('otherMap'))+' · '+wideModeName(m.mode)),end=wideEl('span','wide-matchend');info.append(title,map);end.append(resultBadge(m.result),wideEl('small',null,wideDate(wideMatchTime(m))));summary.append(avatar,info,end);details.dataset.result=m.result;details.append(summary);
  details.dataset.matchId=m.id;
  const fillDetails=()=>{
   if(!details.open||details.childElementCount>1)return;
   const body=wideEl('div','wide-matchbody');
   const marks=[m.historical?wt('historical'):'',m.needsAssignment?wt('pending'):'',m.manual?wt('manual'):'',m.excluded?wt('excluded'):''].filter(Boolean);
   if(marks.length)body.append(line(marks.join(' · '),'session-notice'));
   if(m.file)body.append(line(m.file,'field-hint'));
   if(m.players?.length){
    const roster=wideEl('div','player-list');
    for(const p of m.players)roster.append(playerRow(p,String(p.toonHandle||'').toLowerCase()===String(obsState.player).toLowerCase()));
    body.append(roster);
   }
   body.append(sessionMatch(m,playerSessions));
   details.append(body);
  };
  details.addEventListener('toggle',fillDetails);
  details.open=opened.has(m.id);
  fillDetails();
  list.append(details);
  if(focusCard?.dataset.matchId===m.id&&focusIndex>=0){
   const controls=details.querySelectorAll('summary,button,select');
   (controls[focusIndex]||summary).focus({preventScroll:true});
  }
 }
 const range=wideEl('span','field-hint',wt('range',{from:rows.length?page.offset+1:0,to:page.offset+page.items.length,total:rows.length}));
 range.setAttribute('role','status');
 const buttons=wideEl('div','wide-pages');
 let currentButton,previousFocus;
 const add=(key,n,disabled=false)=>{
  const numbered=key===String(n);
  const button=wideButton(numbered?key:wt(key),()=>{
   wideState.page=n;
   renderWideHistory({pageChange:true});
  },'wide-page');
  button.dataset.pageKey=key;
  button.disabled=disabled;
  if(numbered)button.setAttribute('aria-label',wt('page',{n}));
  if(numbered&&n===page.current){
   button.setAttribute('aria-current','page');
   currentButton=button;
  }
  if(pagerFocus&&!disabled&&focused.dataset.pageKey===key)previousFocus=button;
  buttons.append(button);
 };
 add('prev',page.current-1,page.current===1);
 for(let i=1;i<=page.pages;i++){
  if(i===1||i===page.pages||Math.abs(i-page.current)<=1)add(String(i),i);
  else if(Math.abs(i-page.current)===2)buttons.append(wideEl('span',null,'…'));
 }
 add('next',page.current+1,page.current===page.pages);
 pager.replaceChildren(range,buttons);
 // Navigation selects the new page. A background refresh preserves the
 // focused control unless the archive shrank and removed or disabled it.
 if(pagerFocus){
  if(pageChange)currentButton.focus();
  else (previousFocus||currentButton).focus({preventScroll:true});
 }
 target.replaceChildren();
 if(!stats.groups.length)target.append(line(wt('noStats'),'field-hint'));
 let matchingRow;
 for(const group of stats.groups){
  const n=group.wins+group.losses,rate=Math.round(group.wins/n*100);
  const row=wideButton('',()=>{
   const key=wideState.stat==='heroes'?'hero':'map';
   wideState[key]=group.name||'@unknown';
   wideState.page=1;
   renderWideHistory();
   chips.querySelector('[data-filter-key='+key+']').focus();
  },'wide-statrow');
  row.dataset.group=group.name;
  if(statsFocus&&focused.dataset.group===group.name)matchingRow=row;
  row.append(wideEl('span','wide-statname',group.name||wt(wideState.stat==='heroes'?'otherHero':'otherMap')),wideEl('strong',null,rate+'%'),wideEl('small',null,wt('games',{n})),wideEl('small',null,group.wins+'–'+group.losses));
  const bar=wideEl('span','wide-statbar'),fill=wideEl('span');
  fill.style.width=rate+'%';
  bar.append(fill);
  row.append(bar);
  target.append(row);
 }
 if(statsFocus)(matchingRow||target.querySelector('button')||$('wide-search')).focus({preventScroll:true});
 const times=all.map(wideMatchTime).filter(Boolean);$('wide-coverage').textContent=times.length?wt('coverage',{from:wideDate(times.reduce((a,b)=>Math.min(a,b))),to:wideDate(times.reduce((a,b)=>Math.max(a,b)))}):wt('importHint');
}
const wideDateFormats=new Map();
function wideDate(at){
 if(!at)return wt('noDate');
 if(!wideDateFormats.has(lang))wideDateFormats.set(lang,new Intl.DateTimeFormat(lang==='ru'?'ru-RU':'en-US',{dateStyle:'short',timeStyle:'short'}));
 return wideDateFormats.get(lang).format(at);
}
function wideModeName(mode){return wt(({50091:'ranked',50001:'quick',50101:'aram',50051:'unranked'})[mode]||'unknown')}
function renderWideSessions(){
 if(!obsState)return;const box=$('session-archive'),sessions=(obsState.sessions||[]).filter(s=>s.player===obsState.player),matches=(obsState.matches||[]).filter(m=>m.player===obsState.player);box.replaceChildren();
 const pending=matches.filter(m=>m.needsAssignment).length;if(pending)box.append(wideButton(wt('pending')+' · '+pending,()=>{wideState.period='pending';wideState.hero='';wideState.map='';wideState.query='';wideState.mode='all';$('wide-search').value='';wideState.page=1;renderWideHistory();$('wide-matches').scrollIntoView({block:'start'})}));
 const scores=new Map();
 for(const m of matches){
  if(!m.sessionId||m.needsAssignment||m.excluded||obsState.preferences.rankedOnly&&m.mode!==50091)continue;
  if(m.result!=='win'&&m.result!=='loss')continue;
  if(!scores.has(m.sessionId))scores.set(m.sessionId,{win:0,loss:0});
  scores.get(m.sessionId)[m.result]++;
 }
 for(const session of [...sessions].reverse()){
  const score=scores.get(session.id)||{win:0,loss:0};
  box.append(wideButton(wideDate(session.startedAt)+' · '+score.win+'–'+score.loss,()=>{
   wideState.period='chosen';wideState.session=session.id;wideState.hero='';wideState.map='';wideState.query='';wideState.mode='all';$('wide-search').value='';wideState.page=1;renderWideHistory();$('wide-matches').scrollIntoView({block:'start'});
  }));
 }
 if(!sessions.length)box.append(line(ot('empty'),'field-hint'));$('session-undo').disabled=sessions.length<2;
}
Object.assign(I18N.ru,{'wide.languageRu':'Русский','wide.languageEn':'English','wide.autoPredictions':'Автоматические прогнозы'});Object.assign(I18N.en,{'wide.languageRu':'Русский','wide.languageEn':'English','wide.autoPredictions':'Automatic Predictions'});
I18N.ru['wide.clearFilters']='Сбросить фильтры';
I18N.en['wide.clearFilters']='Clear filters';
const renderObsBeforeWide=renderObs;renderObs=function(){renderObsBeforeWide();renderWide()};
const setInputsBeforeWide=setInputs;setInputs=function(c){setInputsBeforeWide(c);if(wideState.ready){wideSyncControls();wideUpdateDraft();}};
window.addEventListener('DOMContentLoaded',initWide);
