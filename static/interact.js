"use strict";
function setControl(c,value,instant=false){
 if(!c)return;
 const v=clamp(value,c.min,c.max);
 // What a path names may only come into being with its first change.
 if(c.id.includes('.')){const {at}=layerPath(c.id);if(at)c.parent=at}
 if(c.parent===S.s){
  if(c.key==='temp')delete S.s.tempKelvin;
  if(c.key==='tempKelvin')delete S.s.temp;
 }
 c.parent[c.key]=v;
 // One noise reduction at a time.
 const other={ai:'denoise',denoise:'ai'}[c.key];
 if(other&&c.parent===S.s&&v>0&&S.s[other])S.s[other]=0;
 $$('[data-key="'+c.id+'"]').forEach(el=>{if(el!==document.activeElement||el.type==='range')el.value=c.step<1?v.toFixed(c.step<.01?3:c.step<.1?2:1):Math.round(v)});
 $$('[data-dial="'+c.id+'"]').forEach(el=>el.style.setProperty('--v',dialTurn(v,c.min,c.max)));
 if(uiOnly(c.parent)){if(c.parent!==S)keepTools(c.parent,c.key);drawOverlay();return}
 if(/^(scale|canvas)\./.test(c.id))S.cropView='result';
 if(S.tool==='mask'&&/^(layer|adjust|effect|fill|image|style|blendIf|text|shape|reshape|face|pin)\./.test(c.id)){
  S.inspect=false;$('[data-do=inspect]')?.classList.remove('on')
 }
 if(c.key.startsWith('grade'))drawWheel();
 // AI denoising is applied when the slider is released, never per frame.
 drawOverlay();if(!instant&&c.key!=='ai')schedule(0,false,true)
}
editor.addEventListener('input',e=>{
 const el=e.target;
 if(['mask','crop','info'].includes(S.tool)&&layerInput(el,false))return;
 if(!el.dataset.key||el.value===''||!Number.isFinite(el.valueAsNumber))return;
 setControl(controls[el.dataset.key],el.valueAsNumber)
});
editor.addEventListener('change',e=>{
 const el=e.target,key=el.dataset.key;
 if(key){
  const c=controls[key];if(uiOnly(c.parent))return;
  setControl(c,Number(el.value)||0,true);commit(c.name,null,key==='ai'||key==='denoise'||/^(scale|canvas)\./.test(key));
  if(key==='ai'&&!aiCleans())toast(S.server.ai.error);
 }else if(['mask','crop','info'].includes(S.tool)&&layerInput(el,true))return;
 else if(el.dataset.check)patch({[el.dataset.check]:el.checked},el.parentElement.textContent);
 else if(el.dataset.meta)mark(el.dataset.meta,el.value).catch(failed);
 else if(el.id==='profile')patch({profile:el.value,bw:false},'プロファイル');
 else if(el.id==='glowStyle'||el.id==='focusShape'||el.id==='vignetteStyle')patch({[el.id]:el.value},'スタイル');
 else if(el.id==='grade'){S.grade=+el.value;drawPanel()}
 else if(el.id==='ratio'){
  S.ratio=+el.value;
  const ratio=adjustedRatio();
  S.draft=ratio>1?[0,.5-.5/ratio,1,.5+.5/ratio]:ratio>0?[.5-.5*ratio,0,.5+.5*ratio,1]:[0,0,1,1];
  drawOverlay()
 }else if(el.id==='wb'){
   const vals={day:5500,cloud:6500,shadow:7500,tungsten:2850,fluor:4000};
   if(el.value==='auto'){neutralize();return}
   if(el.value==='manual')return;
   const k=vals[el.value];
   const s=copy(S.s);delete S.s.temp;delete S.s.tempKelvin;delete S.s.tint;
   if(k){
    if(controls.tempKelvin)S.s.tempKelvin=k;
    else S.s.temp=clamp(Math.round((k-5500)/40),-100,100)
   }
   commit('ホワイトバランス',s,true);drawPanel()
 }
});
function resetControl(c){
 if(!c)return;
 if(uiOnly(c.parent)){c.parent[c.key]=c.def;keepTools();drawPanel();drawOverlay();return}
 if(c.parent===S.s){
  // Missing means use the renderer's own default. In particular RAW white
  // balance must use the original metadata, not a new custom Kelvin override.
  delete S.s[c.key];
  if(c.key==='tempKelvin'||c.key==='temp'){delete S.s.temp;delete S.s.tempKelvin}
 }else{
  // Mask geometry is also read directly by the overlay.
  if((c.parent[c.key]??c.def)!==c.def)setControl(c,c.def,true)
 }
 commit(c.name+'を初期化',null);
 drawPanel();drawOverlay()
}
function resetGradeWheel(){
 delete S.s['gradeHue'+S.grade];delete S.s['gradeSat'+S.grade];
 commit('カラーグレーディングの色を初期化',null);drawPanel()
}
function neutralize(pt){
 const im=pixels(420);if(!im)return;
 wasmPixels(im.data);
 const value=meters.neutral(im.width,pt?pt[0]*im.width:-1,pt?pt[1]*im.height:-1);
 const t=(value>>8)-100,q=(value&255)-100;
 S.picker=false;
 if(controls.tempKelvin)patch({tempKelvin:clamp((S.s.tempKelvin||S.photo.wb.temp)+t*38,2000,15000),tint:q},'ホワイトバランス');
 else patch({temp:clamp((S.s.temp||0)+t,-100,100),tint:q},'ホワイトバランス');
 drawPanel()
}
function drag(el,e,move,up){
 const id=e.pointerId;el.setPointerCapture(id);
 const release=ev=>{
   el.removeEventListener('pointermove',move);el.removeEventListener('lostpointercapture',release);up?.(ev)
 };
 el.addEventListener('pointermove',move);el.addEventListener('lostpointercapture',release)
}
function nearestKnot(pts,x,y,radius){
 let best=-1;
 pts.forEach(([px,py],i)=>{
  const distance=Math.hypot(x-px,y-py);
  if(distance<radius){best=i;radius=distance}
 });
 return best
}
editor.onpointerdown=e=>{
 const el=e.target;
 if(!['curve','wheel','hist'].includes(el.id)||e.button!==0)return;
 const rect=el.getBoundingClientRect(),pos=ev=>[clamp((ev.clientX-rect.left)/rect.width,0,1),clamp((ev.clientY-rect.top)/rect.height,0,1)];
 const prev=copy(S.s);
 if(el.id==='hist'&&!S.scope){
  const c=controls[['blacks','shadows','exposure','highlights','whites'][Math.min(4,Math.floor(pos(e)[0]*5))]];
  drag(el,e,ev=>{setControl(c,Math.round(((prev[c.key]||0)+(ev.clientX-e.clientX)*(c.key==='exposure'?.025:.75))/c.step)*c.step);$('#histInfo').textContent=c.name+'　'+c.parent[c.key]},()=>{commit(c.name,prev);$('#histInfo').innerHTML=photoLine()})
 }
 if(el.id==='wheel'){
  const move=ev=>{
   const [x,y]=pos(ev).map(t=>t*2-1);
   setControl(controls['gradeHue'+S.grade],Math.round((Math.atan2(y,x)*180/Math.PI+360)%360));
   setControl(controls['gradeSat'+S.grade],Math.round(Math.hypot(x,y)*104))
  };
  move(e);drag(el,e,move,()=>commit('カラーグレーディング',prev))
 }
 if(el.id==='curve'){
  const key=S.channel,pts=curveKnots().map(([x,y])=>[x,y]);
  if(!pts.length)return;
  if(pts.length===1)pts.splice(0,1,[0,pts[0][1]],[1,pts[0][1]]);
  const [x,y]=pos(e);
  let i=nearestKnot(pts,x,1-y,(e.pointerType==='touch'?20:14)/rect.width);
  const adding=i<0;
  if(adding){
   if(pts.length>=32)return;
   i=pts.findIndex(p=>p[0]>=x);
   i=i<0?pts.length-1:Math.max(i,1);
   if(pts[i][0]-pts[i-1][0]<.01)return;
   pts.splice(i,0,[x,1-y])
  }
  // Preserve the grab offset so pressing near a point does not move it.
  const [px,py]=pts[i];
  const move=ev=>{
   if(ev.pointerId!==e.pointerId)return;
   const u=(ev.clientX-e.clientX)/rect.width,v=(ev.clientY-e.clientY)/rect.height;
   const left=pts[i-1],right=pts[i+1];
   const gap=left&&right?Math.min(.005,(right[0]-left[0])/3):0;
   const nx=left&&right?clamp(px+u,left[0]+gap,right[0]-gap):px;
   pts[i]=[nx,clamp(py-v,0,1)];S.s[key]=pts;
   drawCurve();schedule(0,false,true)
  };
  if(adding)move(e);
  drag(el,e,move,()=>commit('トーンカーブ',prev))
 }
};
editor.oncontextmenu=e=>{
 if(e.target.id!=='curve')return;e.preventDefault();
 const r=e.target.getBoundingClientRect(),pts=curveKnots().map(([x,y])=>[x,y]);
 const i=nearestKnot(pts,(e.clientX-r.left)/r.width,1-(e.clientY-r.top)/r.height,16/r.width);
 if(i>0&&i<pts.length-1){pts.splice(i,1);patch({[S.channel]:pts},'トーンカーブ')}
};
function adjustedRatio(){
 return S.ratio===-1?1:S.ratio*box.clientHeight/box.clientWidth
}
box.onpointerdown=e=>{
 if(e.button!==0&&e.button!==1)return;
 e.preventDefault();
 const [x,y]=localPoint(e);
 if(S.picker){neutralize([x,y]);return}
 if(S.pointPick){pickPoint([x,y]);return}
 if(S.guidePick){drawGuide(e,x,y);return}
 if(S.target&&S.tool==='edit'){targetDrag(e,x,y);return}
 if(S.compare===1){
  S.split=x;drawOverlay();drag(box,e,ev=>{S.split=localPoint(ev)[0];drawOverlay()});return
 }
 if(S.tool==='info'&&S.noteTool&&e.button===0){noteDown(e);return}
 if(pocket&&!['crop','mask','heal'].includes(S.tool)){phoneGesture(e);return}
 if(S.tool==='crop'&&e.button===0&&cropDown(e))return;
 if(S.tool==='crop'&&e.button===0){
  const orig=S.draft||S.s.crop||[0,0,1,1], [l,t,r,b]=orig;
  const moveMode=x>l+.035&&x<r-.035&&y>t+.035&&y<b-.035&&(r-l<.999||b-t<.999);
  const cx=Math.abs(x-l)<.04?r:Math.abs(x-r)<.04?l:x,cy=Math.abs(y-t)<.04?b:Math.abs(y-b)<.04?t:y;
  drag(box,e,ev=>{
   let [a,d]=localPoint(ev);
   if(moveMode){
    const dx=clamp(a-x,-l,1-r),dy=clamp(d-y,-t,1-b);S.draft=[l+dx,t+dy,r+dx,b+dy]
   }else{
    const z=adjustedRatio();
    if(z>0){
     const w=Math.min(Math.abs(a-cx),Math.abs(d-cy)*z);
     a=cx+Math.sign(a-cx)*w;d=cy+Math.sign(d-cy)*w/z
    }
    if(Math.abs(a-cx)>.01&&Math.abs(d-cy)>.01)S.draft=[Math.min(a,cx),Math.min(d,cy),Math.max(a,cx),Math.max(d,cy)]
   }
   drawOverlay()
  });return
 }
 if(e.button===0&&S.tool==='mask'&&layerPointer(e,x,y))return;
 const mask=maskPart();
 if(e.button===0&&S.tool==='mask'&&mask&&['rect','ellipse','object','lasso','magnetic','wand'].includes(mask.kind)){selectDown(e,mask,x,y);return}
 if(e.button===0&&(S.tool==='heal'||S.tool==='mask'&&(mask?.kind==='brush'||mask?.kind==='quick'))){
  const prev=copy(S.s);
  S.stroke={size:S.brush,erase:!!S.brushEraser,p:[[x,y]]};drawOverlay();
  drag(box,e,ev=>{if(S.stroke&&S.stroke.p.length<3000)S.stroke.p.push(localPoint(ev));drawOverlay()},()=>{
   if(!S.stroke)return;
   const array=S.tool==='heal'?(S.s.heal??=[]):(mask.strokes??=[]);
   array.push(S.stroke);S.stroke=null;drawOverlay();commit(S.tool==='heal'?'削除':mask.kind==='quick'?'クイック選択':'ブラシ',prev)
  });return
 }
 if(e.button===0&&S.tool==='mask'&&mask&&['linear','radial'].includes(mask.kind)){
  const prev=copy(S.s);mask.x=x;mask.y=y;
  drag(box,e,ev=>{
   const [a,b]=localPoint(ev),dx=a-x,dy=b-y;
   if(mask.kind==='linear'){mask.angle=Math.round(Math.atan2(dx,dy)*180/Math.PI);mask.r=clamp(Math.hypot(dx,dy),.01,1)}
   else mask.r=clamp(Math.hypot(dx*box.clientWidth,dy*box.clientHeight)/Math.min(box.clientHeight,box.clientWidth),.01,1);
   drawOverlay()
  },()=>commit('マスクの位置',prev,true));return
 }
 if(S.tool==='mask'&&!S.zoom)return;
 let moved=false;
 const xx=S.x,yy=S.y;
 drag(box,e,ev=>{
  const dx=ev.clientX-e.clientX,dy=ev.clientY-e.clientY;
  if(Math.hypot(dx,dy)>3)moved=true;
  if(S.zoom){S.x=xx+dx;S.y=yy+dy;fit()}
 },()=>{
   if(!moved){const value=S.zoom?0:1;zoom(value);if(value){S.x=(.5-x)*(S.cull?preview.naturalWidth:S.photo.width||preview.naturalWidth);S.y=(.5-y)*(S.cull?preview.naturalHeight:S.photo.height||preview.naturalHeight);fit()}}
 })
};
// Selection tools: a box, a freehand outline, or a clicked colour.
function selectDown(e,mask,x,y){
 const prev=copy(S.s);
 if(mask.kind==='wand'){mask.seed=[+x.toFixed(4),+y.toFixed(4)];commit('自動選択',prev,true);return}
 if(mask.kind==='lasso'||mask.kind==='magnetic'){
  S.lasso=[[x,y]];drawOverlay();
  drag(box,e,ev=>{const p=localPoint(ev),q=S.lasso.at(-1);if(S.lasso.length<2000&&Math.hypot(p[0]-q[0],p[1]-q[1])>.003)S.lasso.push(p);drawOverlay()},()=>{
   const pts=S.lasso;S.lasso=null;
   if(pts.length>2){mask.points=pts.map(p=>p.map(v=>+v.toFixed(4)));commit(mask.kind==='lasso'?'なげなわ':'マグネット選択',prev,true)}else drawOverlay()
  });return
 }
 S.selBox=[x,y,x,y];drawOverlay();
 drag(box,e,ev=>{const [a,b]=localPoint(ev);S.selBox=[x,y,a,b];drawOverlay()},()=>{
  const [a,b,c,d]=S.selBox;S.selBox=null;
  if(Math.abs(c-a)>.01&&Math.abs(d-b)>.01){mask.box=[a,b,c,d].map(v=>+v.toFixed(4));commit({object:'オブジェクト選択',ellipse:'楕円形選択'}[mask.kind]||'長方形選択',prev,true)}else drawOverlay()
 })
}
// Straight lines the photo should show upright or level.
function drawGuide(e,x,y){
 const u=S.s.upright;if(u?.mode!=='guided')return;
 const prev=copy(S.s);S.guide=[x,y,x,y];drawOverlay();
 drag(box,e,ev=>{const [a,b]=localPoint(ev);S.guide=[x,y,a,b];drawOverlay()},()=>{
  const g=S.guide.map(v=>+v.toFixed(5));S.guide=null;
  if(Math.hypot(g[2]-g[0],g[3]-g[1])>.03){u.guides=[...u.guides||[],g].slice(-4);commit('ガイド',prev,true)}
  drawOverlay()
 })
}
// Drag up or down on the photo: the tone or colour under the pointer decides
// which slider moves.
const bandHues=[0,30,60,120,180,240,270,300];
function targetDrag(e,x,y){
 const c=samplePoint([x,y]);if(!c)return;
 const prev=copy(S.s),s=S.s;let moves;
 if(S.target==='tone'){
  const t=c.lum*100,i=[s.paraSplitShadows??25,s.paraSplitMid??50,s.paraSplitHighlights??75].filter(v=>t>=v).length;
  moves=[[['paraShadows','paraDarks','paraLights','paraHighlights'][i],1]]
 }else{
  if(c.sat<.04){toast('色のある部分をドラッグしてください');return}
  // Share the change between the two bands the hue lies between.
  let i=bandHues.findLastIndex(h=>h<=c.hue);
  const next=(i+1)%8,from=bandHues[i],to=next?bandHues[next]:360,t=(c.hue-from)/(to-from);
  moves=[[S.target+i,1-t],[S.target+next,t]].filter(m=>m[1]>.12);
  S.colorBand=t>.5?next:i
 }
 drag(box,e,ev=>{
  const d=(e.clientY-ev.clientY)*.5;
  for(const [key,k] of moves)s[key]=Math.round(clamp((prev[key]||0)+d*k,-100,100));
  schedule(0,false,true)
 },()=>commit({tone:'トーンカーブ',hue:'色相',sat:'彩度',lum:'輝度',bw:'白黒ミックス'}[S.target],prev,true))
}
stage.addEventListener('wheel',e=>{
 if(S.grid||pocket)return;
 e.preventDefault();
 const val=(S.zoom||box.clientWidth/preview.naturalWidth)*(e.deltaY>0?.8:1.25);
 zoom(val<.15?0:clamp(+val.toFixed(2),.15,8))
},{passive:false});
document.addEventListener('keydown',e=>{
 if(document.querySelector('dialog[open]')||e.target.matches('input,textarea,select,[contenteditable]'))return;
 const k=e.key.toLowerCase(),ctrl=e.ctrlKey||e.metaKey;
 // Ctrl+K: the search field, as the Spatial style's command bar.
 if(ctrl&&k==='k'&&!e.shiftKey&&!e.altKey&&$('#query')){e.preventDefault();$('#query').focus();$('#query').select();return}
 if(k==='escape'){
  if(S.compare)compare(0);
  else if(document.body.classList.contains('clean'))document.body.classList.remove('clean');
  else if(!library.hidden)library.hidden=true;
  else if($('#curve')?.clientWidth)toggleCurve();
  else if(S.cull)toggleCulling();
  else if(!S.grid&&!rawLocked()&&S.tool!=='edit')showTool('edit');
  else setGrid(1);
  return
 }
 if(k==='tab'&&!e.shiftKey&&e.target===document.body){e.preventDefault();document.body.classList.toggle('clean');return}
 if(!ctrl&&k==='\\'){if(!e.repeat&&S.photo&&!S.grid)compare(2).catch(failed);return}
 if(!ctrl&&k==='enter'&&S.tool==='crop'){action('cropApply');return}
 if(!ctrl&&k==='enter'&&S.grid&&S.photo){setGrid(0);return}
 if(!ctrl&&k===' '&&e.target.closest('button,summary'))return;
 const number=e.shiftKey&&e.code.startsWith('Digit')?e.code.slice(-1):k;
 const cmd=ctrl?{o:'import',z:e.shiftKey?'redo':'undo',y:'redo',c:'copy',v:e.shiftKey?'pasteOptions':'paste',e:'export',f:'search',a:'allSelect'}[k]:
 ({n:'pairview',q:'cull',j:'peaking',arrowright:'next',arrowleft:'prev',p:'library',g:'grid',d:'grid',e:'edit',y:'compare','/':'strip',f:'clean',' ':'zoom','?':'help',z:'flag',x:'flag',u:'flag',v:'bw',c:'crop',m:'mask',h:'heal',i:'info'}[k]||(/^[0-5]$/.test(number)?'rate':/^[6-9]$/.test(number)?'label':null));
 if(!cmd)return;e.preventDefault();
 if(cmd==='search'){$('#query').focus();return}
 if(cmd==='allSelect'){S.selected=new Set(filtered().map(p=>p.id));drawPhotos(false);return}
 if(['edit','crop','mask','heal','info'].includes(cmd)){showTool(cmd);return}
 if(['flag','rate','label','cull','peaking','pairview'].includes(cmd)&&e.repeat)return;
 const v=cmd==='rate'?number:cmd==='label'?+number-6:cmd==='flag'?({z:1,x:-1,u:0}[k]):cmd==='zoom'?(S.zoom?0:1):k==='g'?1:0;
 action(cmd,String(v),e).catch(failed)
});
document.addEventListener('keyup',e=>{if(e.key==='\\'&&S.compare===2)compare(0)});
window.onblur=()=>{if(S.compare===2)compare(0)};
let beat;
function pulse(){clearTimeout(beat);beat=setTimeout(heartbeat,900)}
async function heartbeat(){
 clearTimeout(beat);
 try{
  const result=await api('ping');if(pocket&&phoneOffline){phoneOffline=false;phoneStatus();retryThumbnails()}
  const n=result.progress[S.photo?.id];
  if(n!==undefined&&$('#busy span'))$('#busy span').textContent='ノイズ除去中　'+n+'%';
  if(n!==undefined&&$('#exProgress'))$('#exProgress').textContent='ノイズ除去中　'+n+'%'
 }catch{if(pocket){phoneOffline=true;phoneStatus()}}
 clearTimeout(beat);beat=setTimeout(heartbeat,rendering||taskRunning?1200:12000)
}
async function start(){
 setOpts();heartbeat();
 const wasm=await WebAssembly.instantiate(await (await fetch('/static/meters.wasm')).arrayBuffer());
 meters=wasm.instance.exports;
 updateStatus(await api('status'));
 if(pocket)phoneStatus();
 else if(location.hash==='#android'){
  history.replaceState(null,'',location.pathname+location.search);
  mobileSettings().catch(failed)
 }else refreshMobileBadge().catch(()=>{});
 S.presets=await api('presets');
 if(S.server.warning)toast(S.server.warning,5000);
 const last=JSON.parse(localStorage.getItem('lumen-last')||'{}');
 S.source=last.source==='cloud'&&!S.server.connected?'sample':last.source||(S.server.connected?'cloud':S.server.local?'local':'sample');
 S.album=S.source==='cloud'?last.album||'':'';
 loadAlbums();
 try{await loadList(pocket||S.source==='cloud'&&!last.id,false,last.id)}catch(err){
  if(S.source!=='cloud')throw err;
  toast('Immich から読み込めません。'+err.message,5500);await switchSource('sample','s00')
 }
}
start().catch(e=>{failed(e);empty('ライブラリを開けません',e.message,pocket?'phoneSettings':'connect','接続を確認')});
