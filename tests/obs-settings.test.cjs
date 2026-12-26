'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const script = fs.readFileSync(path.join(__dirname, '../internal/dashboard/web/assets/obs-settings.js'), 'utf8');

function environment() {
 const nodes = new Map();
 function field(id) {
  if (!nodes.has(id)) {
   nodes.set(id, {
    value: '', message: '', files: [],
    get valueAsNumber() { return this.value === '' ? NaN : Number(this.value); },
    closest() { return null; },
    focus() { this.focused = true; },
    select() { this.selected = true; },
    reportValidity() { this.reported = true; },
    setCustomValidity(message) { this.message = message; },
   });
  }
  return nodes.get(id);
 }
 const context = vm.createContext({
  $: field, I18N: {ru: {}, en: {}}, window: {addEventListener() {}},
  navigator: {}, state: {}, renders: 0, notifications: [], TextEncoder,
  t(key) { return key; }, toast(message) { context.notifications.push(message); },
 });
 const run = code => vm.runInContext(code, context);
 run(script);
 run('renderObs = () => { renders++ }; obsPreview = () => {}');
 return {context, run, field};
}

test('session polling keeps the unchanged journal and preferences while replacing current status and links', async () => {
 const {context, run} = environment();
 const matches = [{id: 'm'}], sessions = [{id: 's'}], preferences = {enabled: true};
 const snapshots = [
  {journalRevision: 0, matches, sessions, preferences, scoreURL: 'old', overlayError: 'old error', wins: 1},
  {journalRevision: 0, wins: 2},
  {journalRevision: 1, wins: 0, matches: null, sessions: [], preferences: {enabled: false}},
 ];
 const routes = [];
 context.api = async route => { routes.push(route); return snapshots.shift(); };
 await run('loadObs()');
 await run('loadObs()');
 const refreshed = run('obsState');
 assert.equal(refreshed.matches, matches);
 assert.equal(refreshed.sessions, sessions);
 assert.equal(refreshed.preferences, preferences);
 assert.equal(refreshed.wins, 2);
 assert.equal(refreshed.scoreURL, undefined);
 assert.equal(refreshed.overlayError, undefined);
 await run('loadObs()');
 assert.equal(run('obsState.matches'), null);
 assert.equal(run('obsState.preferences.enabled'), false);
 assert.deepEqual(routes, ['sessions', 'sessions?journalRevision=0', 'sessions?journalRevision=0']);
});

test('legacy session responses replace the full snapshot on every poll', async () => {
 const {context, run} = environment();
 const routes = [];
 context.api = async route => { routes.push(route); return {matches: [{id: routes.length}]}; };
 await run('loadObs()');
 await run('loadObs()');
 assert.deepEqual(routes, ['sessions', 'sessions']);
 assert.equal(run('obsState.matches[0].id'), 2);
});

test('the archive cursor preserves rows across preferences and import writes, and replaces them on history edits', async () => {
 const {context, run} = environment();
 const sessions = [{id: 'one'}], matches = [{id: 'm'}], more = [...sessions, {id: 'two'}];
 const snapshots = [
  {journalRevision: 1, archiveRevision: 'a', preferences: {maskMode: 'auto'}, sessions, matches},
  {journalRevision: 2, archiveRevision: 'a', preferences: {maskMode: 'show'}},
  {journalRevision: 2, archiveRevision: 'a', import: {running: true}},
  {journalRevision: 3, archiveRevision: 'b', preferences: {maskMode: 'show'}, sessions: more, matches: []},
  {journalRevision: 3, archiveRevision: 'another-store', preferences: {maskMode: 'hide'}, sessions: null, matches: null},
 ];
 const routes = [];
 context.api = async (route, method) => {routes.push([route, method]); return snapshots.shift();};
 await run('loadObs()');
 await run('obsRequest("sessions/preferences", "POST", {controls:{maskMode:"show"}}).then(x=>obsState=x)');
 assert.equal(run('obsState.matches'), matches);
 assert.equal(run('obsState.sessions'), sessions);
 assert.equal(run('obsState.preferences.maskMode'), 'show');
 await run('obsRequest("sessions/import", "POST", {}).then(x=>obsState=x)');
 assert.equal(run('obsState.import.running'), true);
 assert.equal(run('obsState.preferences.maskMode'), 'show');
 await run('obsRequest("sessions/new", "POST", {}).then(x=>obsState=x)');
 assert.equal(run('obsState.sessions'), more);
 assert.equal(run('obsState.matches.length'), 0);
 await run('loadObs()');
 assert.equal(run('obsState.sessions'), null);
 assert.equal(run('obsState.matches'), null);
 assert.equal(run('obsState.preferences.maskMode'), 'hide');
 assert.deepEqual(routes, [
  ['sessions', 'GET'],
  ['sessions/preferences?journalRevision=1&archiveRevision=a', 'POST'],
  ['sessions/import?journalRevision=2&archiveRevision=a', 'POST'],
  ['sessions/new?journalRevision=2&archiveRevision=a', 'POST'],
  ['sessions?journalRevision=3&archiveRevision=b', 'GET'],
 ]);
});

test('a slow background read cannot undo a mask change or interrupt a save', async () => {
 const {context, run} = environment();
 let resolve;
 context.api = () => new Promise(done => { resolve = done; });
 run('obsState = {journalRevision: 1}');
 const first = run('loadObs()');
 run('obsState = {journalRevision: 2, preferences: {maskMode: "show"}}');
 resolve({journalRevision: 1, preferences: {maskMode: 'hide'}});
 await first;
 assert.equal(run('obsState.preferences.maskMode'), 'show');
 const second = run('loadObs()');
 context.state.wideSaving = true;
 resolve({journalRevision: 1});
 await second;
 assert.equal(run('obsState.journalRevision'), 2);
 assert.equal(context.renders, 0);
});

test('mask status distinguishes automatic visibility, disabled and unavailable states', () => {
 const {run, field} = environment();
 const label = field('session-phase');
 run('renderMaskStatus({preferences: {maskEnabled: true}, maskVisible: true, phase: "between_games"})');
 assert.equal(label.textContent, 'obs.maskShown · obs.phase_between_games');
 run('renderMaskStatus({preferences: {maskEnabled: true}, maskVisible: false, phase: "loading_or_game"})');
 assert.equal(label.textContent, 'obs.maskHidden · obs.phase_loading_or_game');
 run('renderMaskStatus({preferences: {maskEnabled: false}, maskVisible: false})');
 assert.equal(label.textContent, 'obs.maskOff');
 run('renderMaskStatus({preferences: {maskEnabled: true}, overlayError: "port unavailable"})');
 assert.equal(label.textContent, 'obs.maskUnknown');
 run('renderMaskStatus(null)');
 assert.equal(label.textContent, 'obs.maskUnknown');
});

test('a pending quick action locks its controls, handles a second attempt and restores keyboard focus', async () => {
 const {context, run} = environment();
 const body = {}, button = {isConnected: true, focus() {context.document.activeElement = this;}};
 const group = {contains: el => el === button, classList: {add() {}, remove() {}}};
 context.document = {body, activeElement: button, querySelectorAll: () => [group]};
 let finish, writes = 0;
 context.save = () => { writes++; return new Promise(done => {finish = done;}); };
 const first = run('obsRun(save)');
 assert.equal(group.inert, true);
 context.document.activeElement = body;
 await run('obsRun(save)');
 assert.equal(writes, 1);
 assert.equal(context.notifications.pop(), 'settings.wait');
 finish();
 await first;
 assert.equal(group.inert, false);
 assert.equal(context.document.activeElement, button);
});

test('live mask toggles send only the changed field even with a 2 MiB mask in preferences', async () => {
 const {context, run} = environment();
 context.document = {querySelectorAll: () => []};
 context.largeMask = 'data:image/png;base64,' + Buffer.alloc(2 * 1024 * 1024).toString('base64');
 run('obsState = {preferences: {maskImage: largeMask, maskMode: "auto"}}');
 let request;
 context.api = async (route, method, data) => {
  request = {route, method, body: JSON.stringify(data)};
  return {preferences: {maskMode: 'show'}};
 };
 await run('obsQuick({maskMode:"show"})');
 assert.deepEqual(request, {route: 'sessions/preferences', method: 'POST', body: '{"controls":{"maskMode":"show"}}'});
 assert.equal(Buffer.byteLength(request.body), 32);
});

test('copy uses the source URL and selects the actual field when the clipboard is unavailable', async () => {
 const {context, run, field} = environment();
 const url = field('obs-score-url');
 url.value = 'http://127.0.0.1:18765/example/score';
 let copied;
 context.navigator.clipboard = {async writeText(value) { copied = value; }};
 await run('copyObsSource("score")');
 assert.equal(copied, url.value);
 assert.equal(context.notifications.pop(), 'obs.copied');
 delete context.navigator.clipboard;
 await run('copyObsSource("score")');
 assert.ok(url.selected && url.focused);
 assert.equal(context.notifications.pop(), 'obs.copySelected');
});

test('chance interval, duration and CSS limits are checked in the form before saving', () => {
 const {run, field} = environment();
 const initial = field('obs-chance-initial'), interval = field('obs-chance-interval'), duration = field('obs-chance-duration');
 Object.assign(initial, {value: '', min: '1', max: '60'});
 Object.assign(interval, {value: '30', min: '30', max: '1800'});
 Object.assign(duration, {value: '10', min: '1', max: '60'});
 run('obsDirty = true');
 assert.equal(run('obsValidateDraft()'), false);
 assert.ok(initial.focused && initial.reported);
 initial.value = '30';
 assert.equal(run('obsValidateDraft()'), false);
 assert.equal(interval.message, 'obs.longerInterval');
 interval.value = '120';
 duration.value = '1.5';
 assert.equal(run('obsValidateDraft()'), false);
 assert.ok(duration.reported);
 duration.value = '10';
 const css = field('obs-custom-css');
 css.value = 'я'.repeat(32769);
 assert.equal(run('obsValidateDraft()'), false);
 assert.equal(css.message, 'obs.cssLimit');
 css.value = '';
 assert.equal(run('obsValidateDraft()'), true);
});

test('late image reads cannot restore a cleared mask or replace a more recent choice', async () => {
 const {context, run, field} = environment();
 const input = field('obs-mask-file'), readers = [];
 context.FileReader = class {
  readAsDataURL() { readers.push(this); }
  finish(result) { this.result = result; this.onload(); }
 };
 input.files = [{name: 'a.png', type: 'image/png', size: 5}];
 const first = run('readObsImage($("obs-mask-file"))');
 assert.equal(run('obsValidateDraft()'), false);
 assert.equal(input.message, 'obs.imageLoading');
 run('clearObsImage()');
 readers[0].finish('old');
 await first;
 assert.equal(run('obsImage'), '');
 const second = run('readObsImage($("obs-mask-file"))');
 input.files = [{name: 'b.jpg', type: 'image/jpeg', size: 6}];
 const third = run('readObsImage($("obs-mask-file"))');
 readers[2].finish('last');
 await third;
 readers[1].finish('previous');
 await second;
 assert.equal(run('obsImage'), 'last');
 assert.equal(run('obsImageLoading'), false);
});
