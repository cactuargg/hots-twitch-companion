'use strict';
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

async function maskCornerAlpha(page, compositor) {
 // Capture the rendered frame directly while the page's load event is still pending.
 const screenshot = await compositor.send('Page.captureScreenshot', {format: 'png'});
 return page.evaluate(async encoded => {
  const png = Uint8Array.from(atob(encoded), char => char.charCodeAt(0));
  const image = await createImageBitmap(new Blob([png], {type: 'image/png'}));
  const canvas = new OffscreenCanvas(image.width, image.height);
  const context = canvas.getContext('2d');
  context.drawImage(image, 0, 0);
  image.close();
  return [[0, 0], [canvas.width - 1, 0], [0, canvas.height - 1], [canvas.width - 1, canvas.height - 1]]
   .map(([x, y]) => context.getImageData(x, y, 1, 1).data[3]);
 }, screenshot.data);
}

async function checkMaskWithoutStylesheet(context, root, origin) {
 const page = await context.newPage();
 let releaseAssets;
 const assetsPending = new Promise(resolve => { releaseAssets = resolve; });
 try {
  await page.setViewportSize({width: 320, height: 180});
  const compositor = await context.newCDPSession(page);
  await compositor.send('Emulation.setDefaultBackgroundColorOverride', {color: {r: 0, g: 0, b: 0, a: 0}});
  let scriptAvailable = false, maskVisible;
  await page.route(origin + 'overlay.css', async route => {
   await assetsPending;
   await route.fulfill({status: 503, body: ''});
  });
  await page.route(origin + 'overlay.js', async route => {
   await assetsPending;
   if (!scriptAvailable) return route.fulfill({status: 503, body: ''});
   return route.fulfill({contentType: 'text/javascript', body: fs.readFileSync(path.join(root, 'assets/overlay.js'))});
  });
  await page.route(origin + 'state?source=mask', route => maskVisible === undefined
   ? route.fulfill({status: 503, body: ''}) : route.fulfill({json: {maskVisible}}));
  // OBS gives each browser source a transparent canvas and removes the body margin.
  const setOBSBackground = () => page.evaluate(() => {
   document.body.style.backgroundColor = 'transparent';
   document.body.style.margin = '0';
   document.body.style.overflow = 'hidden';
  });
  const opaque = [255, 255, 255, 255];
  await Promise.all([
   page.waitForRequest(origin + 'overlay.js'),
   page.goto(origin + 'mask', {waitUntil: 'commit'}),
  ]);
  await page.locator('#mask').waitFor({state: 'attached'});
  await setOBSBackground();
  await page.waitForFunction(() => performance.getEntriesByName('first-contentful-paint').length > 0, null, {polling: 50, timeout: 5000});
  assert.deepEqual(await maskCornerAlpha(page, compositor), opaque, 'the first paint must cover all corners while external requests are pending');
  releaseAssets();
  await page.waitForLoadState('load');
  assert.deepEqual(await maskCornerAlpha(page, compositor), opaque, 'the mask must keep every corner covered when all external assets fail');

  scriptAvailable = true;
  const failedState = page.waitForResponse(r => r.url().endsWith('state?source=mask') && r.status() === 503);
  await page.reload();
  await failedState;
  await setOBSBackground();
  assert.deepEqual(await maskCornerAlpha(page, compositor), opaque, 'an offline poll must keep the entire mask visible');
  maskVisible = false;
  await page.locator('#mask').waitFor({state: 'hidden'});
  assert.deepEqual(await maskCornerAlpha(page, compositor), [0, 0, 0, 0], 'a confirmed hide must restore transparency without the stylesheet');
 } finally {
  releaseAssets();
  await page.close();
 }
}

// Exercise the embedded pages and their first paint without a running OBS instance.
module.exports = async function checkOBSSources(browser) {
 const root = path.resolve(__dirname, '../internal/dashboard/web');
 const origin = 'http://127.0.0.1:18765/example/';
 const context = await browser.newContext();
 const csp = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'";
 const maskHTML = fs.readFileSync(path.join(root, 'mask.html'), 'utf8');
 const criticalStyle = maskHTML.match(/<style>([\s\S]*?)<\/style>/)?.[1];
 const maskCSP = criticalStyle ? csp.replace("style-src 'self'", "style-src 'self' 'sha256-" +
  createHash('sha256').update(criticalStyle.replace(/\r\n?/g, '\n')).digest('base64') + "'") : csp;
 const files = {
  mask: ['mask.html', 'text/html'], score: ['overlay.html', 'text/html'],
  'overlay.js': ['assets/overlay.js', 'text/javascript'], 'overlay.css': ['assets/overlay.css', 'text/css'],
  lobby: ['assets/lobby-widget.html', 'text/html'], 'lobby-widget.html': ['assets/lobby-widget.html', 'text/html'],
  'lobby-widget.js': ['assets/lobby-widget.js', 'text/javascript'], 'lobby-widget.css': ['assets/lobby-widget.css', 'text/css'],
 };
 let maskVisible = true, online = true, badImage = true, badCSS = true, unblockScript;
 const scriptGate = new Promise(resolve => { unblockScript = resolve; });
 const prefs = {enabled: true, style: 'minimal', scale: 100, labels: true, winColor: '#ffffff', lossColor: '#ffffff'};
 const calls = [], errors = [];
 let lobbyHero = 'Jaina';
 await context.route(origin + '**', async route => {
  const request = route.request(), url = new URL(request.url()), resource = url.pathname.split('/').pop();
  const page = request.frame().url().split('/').pop();
  calls.push({page, resource});
  if (resource === 'overlay.js') await scriptGate;
  if (resource in files) {
   const [filename, contentType] = files[resource];
   let policy = csp;
   if (resource === 'mask') policy = maskCSP;
   if (resource === 'lobby-widget.html') policy = csp.replace("frame-ancestors 'none'", "frame-ancestors 'self'");
   return route.fulfill({contentType, headers: {'Content-Security-Policy': policy}, body: fs.readFileSync(path.join(root, filename))});
  }
  if (resource === 'preview-host') return route.fulfill({contentType: 'text/html', body: '<iframe src="assets/lobby-widget.html?preview=1" width="600" height="400"></iframe>'});
  if (resource === 'lobby-state' || resource === 'lobby-widget') return route.fulfill({json: {
   enabled: true, phase: 'live', language: 'en', mode: 50091,
   streamer: {name: 'Streamer', hero: lobbyHero, overall: {games: 40, winRate: 50}},
   familiar: [{name: 'Known player', overall: {games: 2, winRate: 50}}],
  }});
  if (resource === 'state') {
   if (!online) return route.fulfill({status: 503, body: ''});
   const source = url.searchParams.get('source');
   assert.ok(source === 'mask' || source === 'score');
   const state = source === 'mask'
    ? {maskVisible, maskImageURL: 'image?rev=one'}
    : {preferences: prefs, wins: 7, losses: 3, cssRevision: 'one', chance: {label: 'Win estimate', percent: 55, visibleForMS: 5000}};
   return route.fulfill({json: state});
  }
  if (resource === 'custom.css') {
   if (badCSS) return route.fulfill({status: 503, body: ''});
   return route.fulfill({contentType: 'text/css', body: '#wins{color:rgb(1,2,3)!important}'});
  }
  if (resource === 'image') {
   if (badImage) return route.fulfill({status: 503, body: ''});
   const pixel = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aAb8AAAAASUVORK5CYII=', 'base64');
   return route.fulfill({contentType: 'image/png', body: pixel});
  }
  return route.fulfill({status: 404, body: ''});
 });
 try {
  await checkMaskWithoutStylesheet(context, root, origin);
  const mask = await context.newPage(), score = await context.newPage();
  for (const page of [mask, score]) page.on('pageerror', error => errors.push(error.message));
  await mask.goto(origin + 'mask', {waitUntil: 'commit'});
  await mask.locator('#mask-panel').waitFor({state: 'visible'});
  assert.equal(await mask.locator('#mask').evaluate(el => getComputedStyle(el).backgroundColor), 'rgb(18, 16, 31)');
  const failedArt = mask.waitForResponse(r => r.url().includes('/image?rev=') && r.status() === 503);
  unblockScript();
  await failedArt;
  assert.ok(await mask.locator('#mask-panel').isVisible());
  badImage = false;
  const failedCSS = score.waitForResponse(r => r.url().includes('/custom.css?rev=') && r.status() === 503);
  await score.goto(origin + 'score');
  await failedCSS;
  badCSS = false;
  await score.waitForFunction(() => document.getElementById('wins').textContent === '7' && getComputedStyle(document.getElementById('wins')).color === 'rgb(1, 2, 3)');
  assert.ok(await score.locator('#win-chance').isVisible());
  await mask.locator('#mask-image').waitFor({state: 'visible', timeout: 20000});
  assert.ok(await mask.locator('#mask-panel').isHidden());
  maskVisible = false;
  await mask.locator('#mask').waitFor({state: 'hidden'});
  online = false;
  await mask.locator('#mask').waitFor({state: 'visible'});
  await score.locator('#win-chance').waitFor({state: 'hidden'});
  assert.equal(await score.locator('#wins').textContent(), '7');
  assert.equal(calls.filter(c => c.page === 'score' && c.resource === 'image').length, 0);
  assert.equal(calls.filter(c => c.page === 'mask' && c.resource === 'custom.css').length, 0);
  assert.equal(calls.filter(c => c.page === 'score' && c.resource === 'custom.css').length, 2);
  online = true;
  await mask.locator('#mask').waitFor({state: 'hidden'});
  const lobby = await context.newPage(), host = await context.newPage();
  await lobby.goto(origin + 'lobby');
  await host.goto(origin + 'preview-host');
  await host.bringToFront();
  const frame = host.frames().find(f => f.url().includes('preview=1'));
  await frame.locator('.familiar-row').waitFor({state: 'visible'});
  const row = await frame.locator('.familiar-row').elementHandle();
  await host.waitForResponse(r => r.url().endsWith('/api/lobby-widget'));
  assert.ok(await row.evaluate(el => el.isConnected), 'unchanged response should preserve rendered player rows');
  await host.locator('iframe').evaluate(el => { el.hidden = true; });
  await frame.waitForFunction(() => document.getElementById('widget-live').hidden);
  const before = calls.filter(c => c.resource === 'lobby-widget').length;
  lobbyHero = 'Valla';
  // Two full display polls also cover a complete dashboard preview polling interval.
  await lobby.waitForResponse(r => r.url().endsWith('/lobby-state'));
  await lobby.waitForResponse(r => r.url().endsWith('/lobby-state'));
  assert.equal(calls.filter(c => c.resource === 'lobby-widget').length, before);
  assert.equal(await lobby.locator('#widget-hero').textContent(), 'Valla');
  await host.locator('iframe').evaluate(el => { el.hidden = false; });
  await frame.waitForFunction(() => document.getElementById('widget-hero').textContent === 'Valla');
  assert.deepEqual(errors, []);
 } finally {
  unblockScript();
  await context.close();
 }
};
