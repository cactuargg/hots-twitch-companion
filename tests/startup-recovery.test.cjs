'use strict';
const test=require('node:test'), assert=require('node:assert/strict');
const vm=require('node:vm'), fs=require('node:fs');
const source=fs.readFileSync('internal/dashboard/web/assets/app.js','utf8');
const startup=source.slice(source.indexOf('async function acknowledgeStartup('),source.indexOf("window.addEventListener('DOMContentLoaded'"));
const recent=source.slice(source.indexOf('async function reloadReplays('),source.indexOf('function stopPolling('));

function fixture(){
 const fields=new Map(), calls=[];
 const $=id=>{
  if(!fields.has(id))fields.set(id,{textContent:'',focus(){},hidden:false});
  return fields.get(id);
 };
 const context=vm.createContext({
  state:{}, document:{}, $, t:k=>k, setInputs(){calls.push('inputs')}, render(){calls.push('status')},
  showReplays(){calls.push('replays')}, reloadReplays(){calls.push('scan')}, openWizard(){calls.push('wizard')},
  renderHistory(){},renderPlayerPickers(){},toast(){}
 });
 vm.runInContext(startup,context);
 return {context,calls,$};
}
test('bootstrap recovers without a page reload and exposes the profile while the archive is scanned',async()=>{
 const {context:c,calls,$}=fixture();
 let attempts=0;
 c.api=async route=>{
  assert.equal(route,'bootstrap?includeReplays=0');
  if(!attempts++)throw Error('offline');
  return {config:{wizardDone:false},status:{running:false}};
 };
 await c.loadProfile();
 assert.equal($('app-main').hidden,true);assert.equal($('startup-retry').hidden,false);
 assert.equal(c.state.bootstrapped,undefined);
 await c.loadProfile();await c.loadProfile();
 assert.equal(attempts,2);assert.equal(c.state.bootstrapped,true);
 assert.equal($('app-main').hidden,false);assert.equal($('startup-status').hidden,true);
 assert.deepEqual(calls,['inputs','status','replays','wizard','scan']);
});
test('an updater acknowledgement failure can retry without resetting a live profile or reopening the wizard',async()=>{
 const {context:c,calls}=fixture();
 let acks=0;
 c.api=async route=>{
  if(route.startsWith('bootstrap'))return {config:{wizardDone:false},status:{running:true,updateStartupPending:true},replays:[]};
  if(!acks++)throw Error('temporary failure');
  return {};
 };
 await c.loadProfile();
 assert.equal(c.state.bootstrapped,true);assert.equal(c.state.startupAcknowledged,undefined);
 await c.acknowledgeStartup();await c.acknowledgeStartup();
 assert.equal(acks,2);assert.deepEqual(calls,['inputs','status','replays']);
});
test('late replay polling cannot overwrite a forced refresh',async()=>{
 const {context:c}=fixture(), pending=[], renders=[];
 vm.runInContext(recent,c);
 c.api=route=>new Promise(resolve=>pending.push({route,resolve}));
 c.showReplays=items=>renders.push(items[0]);
 const old=c.reloadReplays(), extra=c.reloadReplays(), manual=c.reloadReplays(true);
 assert.deepEqual(pending.map(p=>p.route),['replays','replays?refresh=1']);
 pending[1].resolve({replays:['new']});await manual;
 pending[0].resolve({replays:['old']});await old;await extra;
 assert.deepEqual(renders,['new']);
});

test('saving a complete configuration offline does not submit stale values',async()=>{
 const source=fs.readFileSync('internal/dashboard/web/assets/core.js','utf8');
 const c=vm.createContext({state:{connectionLost:true},t:k=>k,fetch(){assert.fail('unexpected request')}});
 vm.runInContext(source.slice(source.indexOf('async function api('),source.indexOf('function getInputs(')),c);
 await assert.rejects(c.api('config','POST',{lang:'ru'}),/connection.lost/);
});
