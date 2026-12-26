'use strict';
const localStatsText={
 en:{title:'Local replay statistics',help:'Observed results from local replays across all game profiles. These are not global win rates or predictions. Import old replays once; recent completed replays are collected while Companion is running, even with the session counter off.',heroes:'Heroes',players:'Players',mode:'Game mode',all:'All modes',ranked:'Storm League',quick:'Quick Match',aram:'ARAM',unranked:'Unranked Draft',unknown:'Unknown / custom',search:'Find a hero, player or ID',games:'Games',wins:'Wins',losses:'Losses',rate:'Win rate',name:'Hero / player',empty:'No observations yet. Import replays or wait for completed matches.',noRows:'No observations for these filters.',coverage:'Replays: {n} · counted player results: {p} · skipped entries: {s}',small:'Small sample',back:'Back to players',clearFilters:'Clear filters',stop:'Stop import',stopping:'Saving the replays already read…',stopped:'Import stopped.',failed:'Import could not finish.',selectProfile:'Select a player in Settings to import personal match history.',finding:'Looking for replays…',importProgress:'Reading files {done} / {total}',importResult:'Files checked: {files} · New replays: {matches}',importPersonal:'Added to {name}’s history: {n}',importErrors:'Skipped files: {n}',noFiles:'No replays found in the selected folder.',player:'Heroes played by {name}',prev:'Previous',next:'Next',page:'Page {n} of {total}',import:'Import replays',refresh:'Refresh',loading:'Loading statistics…',note:'Humans with a stable player ID and a known win/loss are counted. A hero appearing twice in one match contributes two player results. Copies of a replay count once. Session score edits and exclusions do not change this separate replay database.'},
 ru:{title:'Локальная статистика реплеев',help:'Результаты из локальных реплеев по всем игровым профилям. Это не глобальный винрейт и не прогноз. Старые реплеи импортируются кнопкой; новые завершённые матчи собираются, пока Companion работает, даже при выключенном счётчике сессии.',heroes:'Герои',players:'Игроки',mode:'Режим игры',all:'Все режимы',ranked:'Storm League',quick:'Быстрая игра',aram:'ARAM',unranked:'Без рейтинга',unknown:'Не определён / своя игра',search:'Найти героя, игрока или ID',games:'Игр',wins:'Побед',losses:'Поражений',rate:'Винрейт',name:'Герой / игрок',empty:'Наблюдений пока нет. Импортируй реплеи или дождись завершения матчей.',noRows:'Нет наблюдений для этих фильтров.',coverage:'Реплеев: {n} · учтено результатов игроков: {p} · пропущено записей: {s}',small:'Малая выборка',back:'Назад к игрокам',clearFilters:'Сбросить фильтры',stop:'Остановить импорт',stopping:'Сохраняю прочитанные реплеи…',stopped:'Импорт остановлен.',failed:'Импорт прерван из-за ошибки.',selectProfile:'Выбери игрока в настройках для импорта личной истории.',finding:'Ищу реплеи…',importProgress:'Прочитано файлов {done} / {total}',importResult:'Проверено файлов: {files} · Новых реплеев: {matches}',importPersonal:'В историю {name} добавлено: {n}',importErrors:'Пропущено файлов: {n}',noFiles:'В выбранной папке нет реплеев.',player:'Герои игрока {name}',prev:'Назад',next:'Далее',page:'Страница {n} из {total}',import:'Импортировать реплеи',refresh:'Обновить',loading:'Загрузка статистики…',note:'Учитываются люди с постоянным ID и известной победой/поражением. Два одинаковых героя в одном матче дают два результата игроков. Копии реплея учитываются один раз. Правки счёта и исключения в истории сессий не меняют отдельную базу реплеев.'}
};
for(const language of ['ru','en'])for(const[key,value]of Object.entries(localStatsText[language]))I18N[language]['localStats.'+key]=value;
const lst=(key,vars)=>t('localStats.'+key,vars);
const localStats = {
 page: 1, player: '', playerName: '', previousList: null, request: 0,
 timer: null, searchTimer: null, loading: false, lastView: '', lastQuery: '', wasImporting: false,
 revision: null, observedRevision: null, lastJournalPoll: 0, renderedLanguage: '', failed: false
};

function localStatsLabel(key) {
 return '<span data-i18n="localStats.' + key + '">' + lst(key) + '</span>';
}

function buildLocalStatistics() {
 const panel = document.createElement('details');
 panel.id = 'local-statistics';
 panel.className = 'secondary-details local-statistics';
 panel.innerHTML = `<summary>${localStatsLabel('title')}</summary>
  <div class="secondary-details-body">
   <p data-i18n="localStats.help">${lst('help')}</p>
   <div class="local-stats-controls">
    <label>${localStatsLabel('name')}<select id="local-stats-kind">
     <option value="heroes" data-i18n="localStats.heroes">${lst('heroes')}</option>
     <option value="players" data-i18n="localStats.players">${lst('players')}</option>
    </select></label>
    <label>${localStatsLabel('mode')}<select id="local-stats-mode">
     ${[['all','all'],['50091','ranked'],['50001','quick'],['50101','aram'],['50051','unranked'],['0','unknown']].map(([id,key])=>`<option value="${id}" data-i18n="localStats.${key}">${lst(key)}</option>`).join('')}
    </select></label>
    <label>${localStatsLabel('search')}<input id="local-stats-search" type="search" maxlength="160"></label>
   </div>
   <div class="obs-toolbar">
    <button id="local-stats-import" class="btn btn-outline" type="button">${localStatsLabel('import')}</button>
    <button id="local-stats-refresh" class="btn btn-outline" type="button">${localStatsLabel('refresh')}</button>
    <button id="local-stats-back" class="text-action" type="button" hidden>${localStatsLabel('back')}</button>
   </div>
   <div id="local-stats-progress" hidden><label><span id="local-stats-progress-text"></span> <progress id="local-stats-progress-bar"></progress></label></div>
   <p id="local-stats-import-result" class="field-hint" role="status" hidden></p>
   <p id="local-stats-scope"></p><p id="local-stats-coverage" class="field-hint"></p>
   <p id="local-stats-error" role="status"></p><div id="local-stats-table" class="local-stats-table"></div>
   <div id="local-stats-pages" class="obs-toolbar" hidden>
    <button id="local-stats-prev" class="btn btn-outline" type="button">${localStatsLabel('prev')}</button>
    <span id="local-stats-page" class="field-hint" role="status"></span>
    <button id="local-stats-next" class="btn btn-outline" type="button">${localStatsLabel('next')}</button>
   </div>
   <p class="field-hint" data-i18n="localStats.note">${lst('note')}</p>
  </div>`;
 const home = $('view-dashboard');
 (home.querySelector('.wide-workspace') || home.querySelector('.overview-summary')).after(panel);
 for (const start of [$('local-stats-import'), $('wide-import'), $('settings-import')]) {
  if (!start) continue;
  const stop = document.createElement('button');
  stop.type = 'button';
  stop.className = 'btn btn-outline';
  stop.dataset.i18n = 'localStats.stop';
  stop.textContent = lst('stop');
  stop.hidden = true;
  stop.id = start.id + '-stop';
  stop.addEventListener('click', () => stopReplayImport(Number(stop.dataset.importId)));
  start.after(stop);
 }
 panel.addEventListener('toggle', () => {
  if (panel.open) loadLocalStatistics();
 });
 for (const id of ['local-stats-kind', 'local-stats-mode']) {
  $(id).addEventListener('change', () => {
   localStats.page = 1;
   if (id === 'local-stats-kind') {
    localStats.player = '';
    localStats.playerName = '';
    localStats.previousList = null;
   }
   loadLocalStatistics();
  });
 }
 $('local-stats-search').addEventListener('input', () => {
  clearTimeout(localStats.searchTimer);
  localStats.searchTimer = setTimeout(() => {
   localStats.page = 1;
   loadLocalStatistics();
  }, 250);
 });
 $('local-stats-refresh').addEventListener('click', () => loadLocalStatistics());
 $('local-stats-import').addEventListener('click', async () => {
  const button = $('local-stats-import');
  button.disabled = true;
  try {
   await wideImport('statistics');
   await loadLocalStatistics();
  } finally {
   button.disabled = !!obsState?.import?.running;
  }
 });
 $('local-stats-back').addEventListener('click', returnToStatsPlayers);
 for (const [key, step] of [['prev', -1], ['next', 1]]) {
  $('local-stats-' + key).addEventListener('click', () => {
   localStats.page += step;
   loadLocalStatistics();
  });
 }
 renderLocalStatsImport(obsState?.import, obsState?.statisticsRevision);
 localStats.timer = setInterval(refreshLocalStatsIfNeeded, 15000);
}

function refreshLocalStatsIfNeeded() {
 if (!$('local-statistics')?.open || document.hidden || localStats.loading || !$('view-dashboard').classList.contains('active')) return;
 // A healthy journal poll carries the archive revision. Retain periodic recovery
 // for older servers and for a failed or interrupted connection.
 if (!localStats.failed && localStats.revision !== null && localStats.revision === localStats.observedRevision &&
     localStats.renderedLanguage === lang && Date.now() - localStats.lastJournalPoll < 30000) return;
 return loadLocalStatistics({quiet: true});
}

async function stopReplayImport(id) {
 if (!id) return;
 await obsRun(async () => {
  obsState = await obsRequest('sessions/import/stop', 'POST', {id});
  renderObs();
 });
}

function renderLocalStatsImport(imp, revision) {
 const result = $('local-stats-import-result');
 if (!result) return;
 const changed = Number.isSafeInteger(revision) && revision !== localStats.observedRevision;
 if (Number.isSafeInteger(revision)) {
  localStats.observedRevision = revision;
  localStats.lastJournalPoll = Date.now();
 }
 if (changed) refreshLocalStatsIfNeeded();
 if (!imp) return;
 const stopping = imp.status === 'stopping';
 for (const id of ['local-stats-import','wide-import','settings-import']) {
  const start = $(id), stop = $(id + '-stop');
  if (!start || !stop) continue;
  start.disabled = !!imp.running || (id !== 'local-stats-import' && !obsState?.player);
  stop.hidden = !imp.running;
  stop.disabled = stopping;
  stop.dataset.importId = String(imp.id || '');
 }
 $('local-stats-progress').hidden = !imp.running;
 let progress = '';
 if (imp.running) {
  const bar = $('local-stats-progress-bar');
  if (imp.total) {
   bar.max = imp.total;
   bar.value = imp.processed || 0;
  } else {
   bar.removeAttribute('value');
  }
  progress = stopping ? lst('stopping') : imp.total
   ? lst('importProgress', {done: imp.processed || 0, total: imp.total}) : lst('finding');
  $('local-stats-progress-text').textContent = progress;
 }
 let message = '';
 if (!imp.running && (imp.id || imp.processed || imp.error)) {
  if (imp.processed) {
   message = lst('importResult', {files: imp.processed, matches: imp.indexed || 0});
   if (imp.player) message += ' · ' + lst('importPersonal', {name: imp.player, n: imp.added || 0});
   if (imp.errors) message += ' · ' + lst('importErrors', {n: imp.errors});
  } else if (!imp.error && imp.status === 'complete') {
   message = lst('noFiles');
  }
  if (imp.status === 'stopped' || imp.status === 'failed') {
   message = [lst(imp.status), message].filter(Boolean).join(' ');
  }
  if (imp.error) message += (message ? ' · ' : '') + imp.error;
 }
 result.hidden = !message;
 if (result.textContent !== message) result.textContent = message;
 for (const id of ['wide-import-status','settings-import-status']) {
  const status = $(id);
  const text = progress || message || (!obsState?.player ? lst('selectProfile') : '');
  if (status && status.textContent !== text) status.textContent = text;
 }
 const completed = localStats.wasImporting && !imp.running;
 localStats.wasImporting = !!imp.running;
 if (completed) refreshLocalStatsIfNeeded();
}

async function openStatsPlayer(row) {
 clearTimeout(localStats.searchTimer);
 localStats.previousList = {page: localStats.page, mode: $('local-stats-mode').value, search: $('local-stats-search').value};
 localStats.player = row.key;
 localStats.playerName = row.name;
 localStats.page = 1;
 $('local-stats-kind').value = 'heroes';
 $('local-stats-search').value = '';
 $('local-stats-back').hidden = false;
 $('local-stats-back').focus();
 await loadLocalStatistics();
}

async function returnToStatsPlayers() {
 const previous = localStats.previousList;
 if (!previous) return;
 clearTimeout(localStats.searchTimer);
 const player = localStats.player;
 localStats.player = '';
 localStats.playerName = '';
 localStats.previousList = null;
 localStats.page = previous.page;
 $('local-stats-kind').value = 'players';
 $('local-stats-mode').value = previous.mode;
 $('local-stats-search').value = previous.search;
 // Move focus before hiding the Back button. Once the original page arrives,
 // restore the row only if the user has not moved to another control.
 const search = $('local-stats-search');
 search.focus();
 if (await loadLocalStatistics() && document.activeElement === search) {
  const row = Array.from($('local-stats-table').querySelectorAll('button[data-player]')).find(button => button.dataset.player === player);
  row?.focus();
 }
}

async function loadLocalStatistics({quiet = false} = {}) {
 if (!$('local-statistics')?.open || state.closing) return false;
 const request = ++localStats.request;
 localStats.loading = true;
 const query = new URLSearchParams({
  mode: $('local-stats-mode').value, kind: $('local-stats-kind').value, search: $('local-stats-search').value.trim(),
  player: localStats.player, page: String(localStats.page)
 });
 const status = $('local-stats-error');
 const box = $('local-stats-table');
 const filtered = $('local-stats-mode').value !== 'all' || !!query.get('search');
 if (!quiet) box.setAttribute('aria-busy', 'true');
 if (!quiet) status.textContent = lst('loading');
 try {
  const data = await api('statistics?' + query);
  if (request !== localStats.request || state.closing || !$('local-statistics').open) return false;
  localStats.page = data.page;
  localStats.revision = Number.isSafeInteger(data.revision) ? data.revision : null;
  localStats.renderedLanguage = lang;
  localStats.failed = false;
  localStats.lastQuery = query.toString();
  status.textContent = '';
  $('local-stats-back').hidden = !localStats.player;
  $('local-stats-scope').textContent = localStats.player ? lst('player', {name: localStats.playerName}) : '';
  $('local-stats-coverage').textContent = lst('coverage', {n: data.matches, p: data.observations, s: data.skipped});
  const view = JSON.stringify([lang, data.kind, data.rows, !!data.matches, filtered, !!localStats.player]);
  if (localStats.lastView !== view) {
   localStats.lastView = view;
   renderLocalStatsRows(data, filtered);
  }
  const pages = $('local-stats-pages'), prev = $('local-stats-prev'), next = $('local-stats-next');
  const focused = document.activeElement;
  pages.hidden = data.pages <= 1;
  const pageLabel = lst('page', {n: data.page, total: data.pages});
  if ($('local-stats-page').textContent !== pageLabel) $('local-stats-page').textContent = pageLabel;
  prev.disabled = data.page <= 1;
  next.disabled = data.page >= data.pages;
  if (focused === prev && prev.disabled || focused === next && next.disabled) {
   (pages.hidden ? $('local-stats-search') : prev.disabled ? next : prev).focus();
  }
  return true;
 } catch (e) {
  if (request === localStats.request && !state.closing) {
   localStats.failed = true;
   status.textContent = e.message;
   if (localStats.lastQuery !== query.toString()) {
    // The previous response described a different player or search.
    // Keep their controls usable without displaying figures from the old query.
    box.replaceChildren();
    localStats.lastView = '';
    $('local-stats-pages').hidden = true;
    $('local-stats-back').hidden = !localStats.player;
    $('local-stats-scope').textContent = '';
    $('local-stats-coverage').textContent = '';
   }
  }
  return false;
 } finally {
  if (request === localStats.request) {
   localStats.loading = false;
   box.removeAttribute('aria-busy');
  }
 }
}

function renderLocalStatsRows(data, filtered) {
 const box = $('local-stats-table');
 const focused = box.contains(document.activeElement) ? document.activeElement.dataset.player : '';
 if (!data.rows.length) {
  box.replaceChildren(line(lst(data.matches || filtered || localStats.player ? 'noRows' : 'empty'), 'field-hint'));
  if (filtered) {
   const clear = document.createElement('button');
   clear.type = 'button';
   clear.className = 'text-action';
   clear.textContent = lst('clearFilters');
   clear.addEventListener('click', () => {
    clearTimeout(localStats.searchTimer);
    localStats.page = 1;
    $('local-stats-mode').value = 'all';
    $('local-stats-search').value = '';
    $('local-stats-search').focus();
    loadLocalStatistics();
   });
   box.append(clear);
  }
  if (focused) $('local-stats-search').focus();
  return;
 }
 const table = document.createElement('table');
 const header = table.createTHead().insertRow();
 for (const key of ['name','games','wins','losses','rate']) {
  const th = document.createElement('th');
  th.scope = 'col';
  th.textContent = lst(key);
  header.append(th);
 }
 const body = table.createTBody();
 let restore;
 for (const row of data.rows) {
  const tr = body.insertRow();
  const name = tr.insertCell();
  if (data.kind === 'players') {
   const button = document.createElement('button');
   button.type = 'button';
   button.className = 'text-action';
   button.textContent = row.name;
   button.dataset.player = row.key;
   button.addEventListener('click', () => openStatsPlayer(row));
   name.append(button, line(row.key, 'field-hint'));
   if (row.key === focused) restore = button;
  } else {
   name.textContent = row.name;
  }
  if (row.games < 20) name.append(line(lst('small'), 'field-hint'));
  for (const value of [row.games, row.wins, row.losses, row.winRate.toFixed(1) + '%']) {
   tr.insertCell().textContent = value;
  }
 }
 box.replaceChildren(table);
 if (focused) (restore || $('local-stats-search')).focus();
}

window.addEventListener('DOMContentLoaded', buildLocalStatistics);
window.addEventListener('pagehide', () => {
 clearInterval(localStats.timer);
 clearTimeout(localStats.searchTimer);
});
