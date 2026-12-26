// A replay can contain two participants with the same display name.
// Prefer the stable ToonHandle selected by the backend over name matching.
function isSelectedReplayPlayer(replay, player){
  if(!replay.selected)return false;
  if(replay.selectedToonHandle)return replay.selectedToonHandle===player.toonHandle;
  return replay.selected===(player.name||'');
}
function playerRow(p, selected){
  const row=document.createElement('div');row.className='player-row'+(selected?' you':'');
  const name=document.createElement('span');name.className='player-name';name.textContent=p.name||'—';
  if(selected){const tag=Object.assign(document.createElement('em'),{textContent:t('match.you')});name.append(tag);}
  const hero=document.createElement('span');hero.className='player-hero';hero.textContent=' — '+(p.hero||t('match.hero.unknown'));name.append(hero);
  const toon=document.createElement('small');toon.textContent=p.toonHandle||'';
  row.append(name,toon,resultBadge(p.result));
  return row;
}
function matchDetail(r){
  const box=document.createElement('div');box.className='match-detail';
  if(r.error){
    box.append(line(t('match.error')+': '+r.error,'empty-mini'));
    box.append(line(t('history.parseError'),'match-diagnostic'));
    return box;
  }
  if(r.selectionError){
    const warning=document.createElement('div');warning.className='match-diagnostic';
    warning.append(line(t('history.playerUnknown')));
    warning.append(line(r.selectionError,'match-diagnostic-detail'));
    const settings=document.createElement('button');settings.type='button';settings.className='text-action';
    settings.textContent=t('history.openSettings');
    settings.addEventListener('click',()=>go('settings'));
    warning.append(settings);box.append(warning);
  }
  const head=Object.assign(document.createElement('div'),{className:'match-detail-head'});
  head.append(Object.assign(document.createElement('b'),{textContent:r.map||r.file}));
  head.append(Object.assign(document.createElement('small'),{textContent:(r.file||'')+' · '+(r.modified?new Date(r.modified).toLocaleString(lang==='ru'?'ru-RU':'en-US'):'')}));
  box.append(head);
  const list=document.createElement('div');list.className='player-list';
  (r.players&&r.players.length?r.players:[]).forEach(p=>list.append(playerRow(p,isSelectedReplayPlayer(r,p))));
  if(!list.childNodes.length)list.append(line(t('match.error'),'empty-mini'));
  box.append(list);
  return box;
}

function selectReplays(items,query,outcome){
  const needle=String(query||'').trim().toLocaleLowerCase();
  return (Array.isArray(items)?items:[]).filter(r=>{
    if(outcome&&outcome!=='all'&&r.result!==outcome)return false;
    if(!needle)return true;
    return [r.map,r.file,r.selected,...(r.players||[]).map(p=>p.name)].join(' ').toLocaleLowerCase().includes(needle);
  });
}
function replayRowKey(r){
  if(r.key)return r.key;
  // Legacy summaries lack path-based keys. Two folders can have the same
  // filename and modification time, so keep both rows in that response.
  let occurrence=0;
  for(const previous of state.replays){
    if(previous===r)break;
    if(!previous.key&&previous.file===r.file&&previous.modified===r.modified)occurrence++;
  }
  return 'legacy:'+JSON.stringify([r.file||'',r.modified||'',occurrence]);
}
const recentReplayRows=new Map();
let nextReplayDetailID=0;

function setReplayRowOpen(row,open){
  if(open&&!row.detailReady){
    row.detail.replaceChildren(...matchDetail(row.replay).childNodes);
    row.detailReady=true;
  }
  if(row.open===open)return;
  row.open=open;
  row.item.classList.toggle('open',open);
  row.detail.hidden=!open;
  row.head.setAttribute('aria-expanded',String(open));
}

function createReplayRow(key){
  const item=document.createElement('div');item.className='match-item';item.dataset.replayKey=key;
  const head=document.createElement('button');head.type='button';head.className='match-head';head.dataset.replayKey=key;
  const title=document.createElement('span');title.className='match-title';
  const subtitle=document.createElement('small'),badge=document.createElement('span');
  const chevron=document.createElement('span');chevron.className='chev';
  chevron.innerHTML='<svg aria-hidden="true"><use href="#i-chev"/></svg>';
  head.append(title,subtitle,badge,chevron);
  const detail=document.createElement('div');detail.className='match-detail';detail.hidden=true;
  detail.id='replay-detail-'+(++nextReplayDetailID);head.setAttribute('aria-controls',detail.id);
  item.append(head,detail);
  const row={item,head,title,subtitle,badge,detail,detailReady:false};
  head.addEventListener('click',()=>{
    const open=!state.expandedReplays.has(key);
    if(open)state.expandedReplays.add(key);else state.expandedReplays.delete(key);
    setReplayRowOpen(row,open);
  });
  return row;
}

function renderHistory(){
  const full=$('full-replays'),items=selectReplays(state.replays,$('history-search').value,$('history-filter').value);
  const focus=document.activeElement;
  const focusedItem=full.contains(focus)?focus.closest('.match-item'):null;
  const oldIndex=focusedItem?Array.from(full.children).indexOf(focusedItem):-1;
  const keys=new Set(items.map(replayRowKey));
  for(const [key,row] of recentReplayRows){
    if(!keys.has(key)){row.item.remove();recentReplayRows.delete(key)}
  }
  const count=t('history.count',{shown:items.length,total:state.replays.length});
  if($('history-summary').textContent!==count)$('history-summary').textContent=count;
  const empty=full.querySelector(':scope > .empty-mini');
  if(!items.length){
    const key=state.replays.length?'history.filtered.empty':state.replaysLoading?'history.loading':
      state.replayLoadError?'history.unavailable':'replays.empty.full';
    const message=t(key);
    if(!empty)full.append(line(message,'empty-mini'));
    else if(empty.textContent!==message)empty.textContent=message;
    if(focusedItem)$('history-search').focus({preventScroll:true});
    return;
  }
  empty?.remove();
  items.forEach((r,i)=>{
    const key=replayRowKey(r);let row=recentReplayRows.get(key);
    if(!row){row=createReplayRow(key);recentReplayRows.set(key,row)}
    const fingerprint=JSON.stringify([lang,r]);
    if(row.fingerprint!==fingerprint){
      row.fingerprint=fingerprint;row.replay=r;
      row.title.textContent=r.map||r.file;
      const badge=resultBadge(r.result);row.badge.replaceWith(badge);row.badge=badge;
      if(row.detailReady)row.detail.replaceChildren();
      row.detailReady=false;
    }
    const subtitle=(r.file||'')+' · '+relative(r.modified);
    if(row.subtitle.textContent!==subtitle)row.subtitle.textContent=subtitle;
    setReplayRowOpen(row,state.expandedReplays.has(key));
    if(full.children[i]!==row.item)full.insertBefore(row.item,full.children[i]||null);
  });
  if(focusedItem&&document.activeElement!==focus){
    const same=recentReplayRows.get(focusedItem.dataset.replayKey);
    const next=recentReplayRows.get(replayRowKey(items[Math.min(oldIndex,items.length-1)]));
    const target=focus.isConnected?focus:same?.detail.querySelector('button')||same?.head||next.head;
    target.focus({preventScroll:true});
  }
}
function showReplays(items){
  state.replays=Array.isArray(items)?items:[];
  const keys=new Set(state.replays.map(replayRowKey));
  for(const key of state.expandedReplays)if(!keys.has(key))state.expandedReplays.delete(key);
  renderHistory();
  renderPlayerPickers();
  // A new replay can arrive between status polls. Update the compact summary immediately.
  if(state.status)render(state.status);
}

function revealCheckedReplay(result){
 const matches=state.replays.filter(r=>result.key?r.key===result.key:r.file===result.file);
 if(matches.length!==1)return;
 const key=replayRowKey(matches[0]);
 $('history-search').value='';$('history-filter').value='all';
 state.expandedReplays.add(key);
 go('replays');
 const recent=document.querySelector('.wide-recent');
 if(recent)recent.open=true;
 renderHistory();
 const button=Array.from(document.querySelectorAll('#full-replays .match-head')).find(el=>el.dataset.replayKey===key);
 button?.focus();
}
