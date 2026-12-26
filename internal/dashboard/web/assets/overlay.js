'use strict';
const maskSource=location.pathname.endsWith('/mask');
const byID=id=>document.getElementById(id);
let inFlight=false,lastImage='',imageRetryAt=0,lastCSS=null,cssRetryAt=0,chanceTimer;

function clearChance(){
 clearTimeout(chanceTimer);
 const label=byID('win-chance');
 label.hidden=true;
 label.textContent='';
}

function drawMask(s){
 // Reveal the game only when the server explicitly confirms the mask is off.
 byID('mask').hidden=s.maskVisible===false;
 const url=s.maskImageURL||'';
 if(url===lastImage&&(!imageRetryAt||Date.now()<imageRetryAt))return;
 lastImage=url;
 imageRetryAt=0;
 const image=byID('mask-image'),panel=byID('mask-panel');
 image.hidden=true;
 panel.hidden=false;
 if(!url){image.removeAttribute('src');return}
 image.onload=()=>{
  if(lastImage!==url||!image.naturalWidth)return;
  image.hidden=false;
  panel.hidden=true;
 };
 image.onerror=()=>{
  if(lastImage!==url)return;
  image.hidden=true;
  panel.hidden=false;
  imageRetryAt=Date.now()+10000;
 };
 image.src=url;
}

function drawScore(s){
 const p=s.preferences,score=byID('score');
 const css=s.cssRevision??p.customCSS??'';
 const retryCSS=cssRetryAt>0&&Date.now()>=cssRetryAt;
 if(css!==lastCSS||retryCSS){
  lastCSS=css;
  cssRetryAt=0;
  const link=byID('custom-css');
  if(css){
   link.onerror=()=>{if(lastCSS===css)cssRetryAt=Date.now()+10000};
   const revision=encodeURIComponent(s.cssRevision??Date.now());
   link.href='custom.css?rev='+revision+(retryCSS?'&retry='+Date.now():'');
  }else link.removeAttribute('href');
 }
 clearTimeout(chanceTimer);
 const chance=s.chance;
 if(p.enabled&&chance&&Number.isFinite(chance.percent)&&chance.visibleForMS>0){
  const label=byID('win-chance');
  label.textContent=chance.label+' '+Math.round(chance.percent)+'%';
  label.hidden=false;
  chanceTimer=setTimeout(clearChance,Math.min(5000,chance.visibleForMS));
 }else clearChance();
 score.hidden=!p.enabled;
 score.className=p.style+(p.backdrop?' backdrop':'');
 score.style.transform=`scale(${p.scale/100})`;
 for(const [id,value,color] of [['wins',s.wins,p.winColor],['losses',s.losses,p.lossColor]]){
  const number=byID(id);
  number.textContent=value;
  number.style.color=color;
 }
 byID('win-label').hidden=!p.labels;
 byID('loss-label').hidden=!p.labels;
}

function draw(s){if(maskSource)drawMask(s);else drawScore(s)}

async function poll(){
 if(inFlight)return;
 inFlight=true;
 try{
  const response=await fetch(maskSource?'state?source=mask':'state?source=score',{cache:'no-store',signal:AbortSignal.timeout(4000)});
  if(!response.ok)throw Error();
  draw(await response.json());
 }catch{
  if(maskSource)byID('mask').hidden=false;
  else clearChance();
 }finally{inFlight=false}
}

if(maskSource)byID('mask').hidden=false;
poll();setInterval(poll,1500);
