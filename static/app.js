"use strict";
let meters;
const android=window.LumenAndroid;
const pocket=!!android||new URLSearchParams(location.search).has('phone');
// The Android app can develop by itself with the engine bundled in the APK.
// Older apps have no mode() and always use a paired PC.
const deviceLocal=!!android&&typeof android.mode==='function'&&android.mode()==='local';
const hostName=deviceLocal?'このスマホ':'PC';
if(pocket)document.documentElement.classList.add('phone');
function wasmPixels(data){
 const offset=meters.prepare(data.length);
 if(!offset)throw Error('表示サイズが大きすぎます。');
 const target=new Uint8Array(meters.memory.buffer,offset,data.length);
 target.set(data);return target
}
const $=s=>document.querySelector(s), $$=s=>[...document.querySelectorAll(s)];
const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const ico=(name,cls='')=>`<svg aria-hidden="true" class="${cls}"><use href="/static/icons.svg#${name}"/></svg>`;
function btn(id,icon,title,on=false,label='',value='',cls=''){
 return `<button data-do="${id}" data-v="${esc(value)}" title="${esc(title)}" aria-label="${esc(title)}" class="${on?'on ':''}${cls}">${icon?ico(icon):''}${esc(label)}</button>`
}
const options=(arr,selected)=>arr.map(([v,n])=>`<option value="${esc(v)}" ${String(v)===String(selected)?'selected':''}>${esc(n)}</option>`).join('');
const copy=x=>structuredClone(x), clamp=(n,a,b)=>Math.min(b,Math.max(a,n));
const prefs=JSON.parse(localStorage.getItem('lumen-settings')||'{}');
const state={
 source:'sample',album:'',albums:[],items:[],photo:null,s:{},undo:[],redo:[],selected:new Set(),
 cull:localStorage.getItem('lumen-preview-mode')==='1',peaking:false,labelFilter:-1,stack:0,adv:{},
 tool:localStorage.getItem('lumen-preview-mode')==='1'?'':'edit',grid:0,strip:prefs.strip!==false,zoom:0,x:0,y:0,raw:false,favorite:false,stars:0,flag:0,edited:false,
 next:null,query:'',colorBand:0,grade:1,channel:'curve',mask:0,ratio:0,pins:prefs.pins||[],history:[],compare:0,
 sections:new Set(['light','color']),brush:.04,brushEraser:false,clipLo:false,clipHi:false,
 inspect:false,picker:false,sort:'default',gridSize:prefs.gridSize||180,scope:!!prefs.scope
};
const labelColors=['#e66061','#eac146','#4eb752','#5083d5','#b479d2'];
const S=state, preview=$('#preview'), box=$('#canvasBox'), stage=$('#stage'), ov=$('#overlay'), editor=$('#editor'), dialog=$('#modal');
let currentUrl='',beforeImage=null,renderSeq=0,selectSeq=0,listSeq=0,renderTimer,rendering=false,busyTimer,toastTimer,writeChain=Promise.resolve(),lastSaved='',editsAtDown;
const issuePanel=$('#photoIssue');
let photoIssue=null,previewSeq=0,renderedAt=-1;
let library=$('#library'), strip=$('#filmstrip'), collection=$('#collection');
$$('[data-i]').forEach(el=>{el.insertAdjacentHTML('afterbegin',ico(el.dataset.i)); if(el.title)el.setAttribute('aria-label',el.title)});
async function api(url,body,blob=false){
 if(android&&body!==undefined)return phonePost(url,body,blob);
 const isForm=body instanceof FormData;
 const res=await fetch('/api/'+url,body===undefined?{}:{method:'POST',headers:isForm?{'X-Lumen':'1'}:{'X-Lumen':'1','Content-Type':'application/json'},body:isForm?body:JSON.stringify(body)});
 if(!res.ok){let msg;try{msg=(await res.json()).detail}catch{} throw Object.assign(Error(msg||`処理に失敗しました（${res.status}）`),{status:res.status})}
 const provider=res.headers.get('X-Lumen-Device');
 if(provider&&S.server)S.server.ai.device=provider;
 return blob?res.blob():res.json();
}
function toast(message,duration=2900){
 clearTimeout(toastTimer);$('#toast').textContent=message;$('#toast').hidden=false;
 toastTimer=setTimeout(()=>$('#toast').hidden=true,duration);
}
function failed(e){
 console.error(e);
 if(dialog.open&&$('#error'))$('#error').textContent=e.message;
 else toast(e.message,5000);
}
function busy(label,delay=180){
 clearTimeout(busyTimer);
 const el=$('#busy');el.hidden=true;
 if(label)busyTimer=setTimeout(()=>{el.innerHTML=ico('loader-circle')+`<span>${esc(label)}</span>`;el.hidden=false},delay);
}
function setOpts(){
 localStorage.setItem('lumen-settings',JSON.stringify({...prefs,pins:S.pins,strip:S.strip,scope:S.scope,gridSize:S.gridSize}));
 document.documentElement.style.setProperty('--grid',S.gridSize+'px');
 document.documentElement.style.setProperty('--base',prefs.background||'#181818');
 document.documentElement.style.setProperty('--density',prefs.density?prefs.density+'px':'');
 document.documentElement.style.setProperty('--col',prefs.width?prefs.width+'px':'');
 document.documentElement.style.setProperty('--pic',prefs.filmSize?prefs.filmSize+'px':'');
}
function updateStatus(info){
 S.server=info;
 $('#cloud').innerHTML=ico(info.connected?'cloud-check':'cloud');
 $('#cloud').title=info.connected?'Immich 接続済み':'Immich に接続';
 $('#cloud').setAttribute('aria-label',$('#cloud').title);
}
async function loadAlbums(){
 S.albums=[];
 if(S.server.connected)try{S.albums=await api('albums')}catch(e){toast(e.message)}
 drawLibrary();
}
function sourceName(){
 if(S.album)return S.albums.find(a=>a.id===S.album)?.name||'アルバム';
 return S.source==='cloud'?'Immich':S.source==='local'?(pocket?hostName+'の写真':'ローカル'):'サンプル';
}
function drawLibrary(){
 const cloud=S.source==='cloud',localName=pocket?hostName+'の写真':'ローカル';
 const item=(id,icon,label,on=false,count='',v='')=>`<button class="item ${on?'on':''}" data-do="${id}" data-v="${esc(v)}">${ico(icon)}<span class="flex ellipsis">${esc(label)}</span><small class="mute">${esc(count)}</small></button>`;
 library.innerHTML=(pocket?`<div class="between mLibHead"><strong>ライブラリ</strong>${btn('mLibraryClose','x','閉じる')}</div>`:'')+`<div class="tabs">${btn('source','cloud','クラウド',cloud,'クラウド','cloud')}${btn('source','hard-drive',localName,!cloud,localName,'local')}</div>
 ${item('all','images','すべての写真',!S.album&&!S.favorite&&!S.raw&&S.source!=='sample')}
 ${item('favOnly','heart','お気に入り',S.favorite)}
 ${item('rawOnly','aperture','RAW 写真',S.raw)}
 ${cloud?'':item('source','hard-drive','追加した写真',S.source==='local',S.server?.local,'local')}
 ${item('source','gallery-horizontal','サンプル',S.source==='sample'&&!S.raw&&!S.favorite,'','sample')}
 <hr><h3 class="between">Immich ${btn('connect','settings-2','接続設定')}</h3>
 ${S.server?.connected?item('source','cloud-check','クラウド写真',cloud&&!S.album,'','cloud')+S.albums.map(a=>item('album','folder',a.name,a.id===S.album,a.count,a.id)).join(''):`<p class="note">サーバーに接続すると、写真とアルバムをここから開けます。</p>${btn('connect','cloud','Immich に接続',false,'Immich に接続','','outline')}`}`;
}
function drawPath(){
 if(pocket){phoneChrome();return}
 const p=S.photo;
 $('#pathbar').innerHTML=btn('library',S.source==='cloud'?'cloud':S.source==='local'?'hard-drive':'images','ライブラリ',false,sourceName())+
 ico('chevron-right')+btn('grid',null,'写真を一覧表示',false,S.favorite?'お気に入り':S.raw?'RAW 写真':S.query?'検索結果':'すべての写真',1)+
 (p&&!S.grid?ico('chevron-right','arrowName')+`<span class="name">${esc(p.name)}</span>`:'')+
 `<span class="flex"></span><span class="small">${S.selected.size>1?S.selected.size+' 枚を選択':S.grid?filtered().length+(S.next?'+':'')+' 枚':Math.max(0,filtered().findIndex(x=>x.id===p?.id)+1)+' / '+(S.stack||S.flag||S.stars||S.edited||S.labelFilter!==-1||advFns.length?filtered().length+(S.next?'+':''):(S.total??(S.items.length+(S.next?'+':''))))}</span>`+
 workflowTools()+
 (S.grid?btn('sort','arrow-up-down','並べ替え'):btn('prev','chevron-left','前の写真（←）')+btn('next','chevron-right','次の写真（→）'))+
 btn('clean','maximize','全画面（F）',false,'','','hideSm');
}
function drawControls(){
 if(pocket){phoneChrome();syncUndo();return}
 const p=S.photo, m=p?.marks||{};
 const view=(id,icon,label)=>btn('grid',icon,label,S.grid===id,'',id);
 $('#toolbar').innerHTML=`<div class="row">${view(1,'layout-grid','写真グリッド（G）')}${view(2,'grid-3x3','正方形グリッド')}${view(0,'rectangle-horizontal','詳細（D）')}${S.cull?btn('advance','arrow-right','評価後に自動で次へ（Shift で一時反転）',prefs.advance!==false,'自動送り'):btn('compare','columns-2','編集前と比較（Y）',!!S.compare)}${btn('strip','gallery-thumbnails','フィルムストリップ（/）',S.strip&&!S.grid,'','','optional')}</div>
 <div class="row rating">${Array.from({length:5},(_,i)=>btn('rate','star',(i+1)+' つ星',false,'',i+1,i<(m.rating??p?.exif?.rating??0)?'solid':'')).join('')}<i class="divider"></i>
 ${btn('flag','flag','採用（Z）',m.flag===1,'',1,m.flag===1?'solid':'')}${btn('flag','flag-off','除外（X）',m.flag===-1,'',-1)}${btn('heart','heart','お気に入り',false,'','',p?.favorite?'solid':'')}</div>
 <div class="row zoomrow">${S.grid?`${ico('minus')}<input type="range" aria-label="グリッドサイズ" id="gridSize" min="100" max="360" value="${S.gridSize}">${ico('plus')}`:
 btn('zoom',null,'全体表示',!S.zoom,'全体表示','0')+btn('zoom',null,'100% 表示',S.zoom===1,'100%','1')+
 `<select id="zoom" aria-label="拡大率">${options([['','倍率'],[.25,'25%'],[.5,'50%'],[1,'100%'],[2,'200%'],[4,'400%'],[8,'800%']],S.zoom||'')}</select>`}</div>`;
 $('#toolbar select')?.addEventListener('change',ev=>zoom(+ev.target.value));
 $('#gridSize')?.addEventListener('input',e=>{S.gridSize=+e.target.value;setOpts()});
 syncUndo();drawPath();
}
function drawFilters(){
 $('#filters').innerHTML=`<label><input type="checkbox" id="raw" ${S.raw?'checked':''}>RAW</label>
 <label><input type="checkbox" id="fav" ${S.favorite?'checked':''}>お気に入り</label>
 <label><input type="checkbox" id="ed" ${S.edited?'checked':''}>編集済み</label>
 <select id="stack" aria-label="RAW と JPEG の表示" title="読み込み済みの写真から、同じファイル名と撮影秒のペアだけをまとめます">${options([[0,'ペアを分けて表示'],[1,'RAW 優先で重ねる'],[2,'JPEG 優先で重ねる']],S.stack)}</select>
 <select id="stars" aria-label="評価">${options([[0,'すべての評価'],[-1,'星なし'],...[1,2,3,4,5].map(i=>[i,'★ '+i+' 以上'])],S.stars)}</select>
 <select id="flagFilter" aria-label="フラグ">${options([[0,'フラグ'],[1,'採用'],[-1,'除外'],[2,'未選別'],[3,'除外を隠す']],S.flag)}</select>
 <select id="labelFilter" aria-label="カラーラベル">${options([[-1,'全ラベル'],[0,'赤'],[1,'黄'],[2,'緑'],[3,'青'],[4,'紫'],[5,'ラベルなし']],S.labelFilter)}</select>
 ${advBar()}<span class="flex"></span>${btn('all','rotate-ccw','すべて解除')}${btn('filters','x','閉じる')}`;
 $('#filters').onchange=e=>{
  if(e.target.id==='preset'){if(e.target.value!=='')applyPreset(e.target.value).catch(failed);return}
  const k={fav:'favorite',ed:'edited',flagFilter:'flag'}[e.target.id]||e.target.id;
  if(!['raw','favorite','edited','stack','stars','flag','labelFilter'].includes(k))return;
  S[k]=e.target.type==='checkbox'?e.target.checked:+e.target.value;
  if(k==='stack'){
   strip._list=collection._list=null;
   if(S.stack){const reload=S.raw;S.raw=false;$('#raw').checked=false;
    toast('同名・同時刻の RAW と JPEG を重ねます。編集と書き出しは表示中の 1 枚だけです。',4300);
    if(reload){loadList(true).catch(failed);return}
   }
  }
  if(k==='raw'&&S.raw)S.stack=0;
  if(['raw','favorite'].includes(k))loadList(true).catch(failed);
  else refreshFilter().catch(failed)
 };
}
// Conditions from the detailed filter (filters.js), compiled once per change.
let advFns=[];
function quickPass(p){
 return (S.stars===-1?!p.rating:(p.rating||0)>=S.stars)&&
  (!S.flag||(S.flag===2?!p.marks.flag:S.flag===3?p.marks.flag!==-1:p.marks.flag===S.flag))&&
  (S.labelFilter===-1||(p.marks.label??5)===S.labelFilter)&&(!S.edited||p.edited)
}
function filtered(){
 const fns=advFns;
 let a=S.items.filter(p=>quickPass(p)&&(!fns.length||fns.every(f=>f.fn(p))));
 a=groupLoadedPairs(a);
 if(S.sort==='name')a.sort((a,b)=>a.name.localeCompare(b.name,'ja',{numeric:true}));
 if(S.sort==='stars')a.sort((a,b)=>b.rating-a.rating);
 if(S.sort==='date')a.sort((a,b)=>String(b.date).localeCompare(String(a.date)));
 return a;
}
function shotClass(p){return 'shot'+(labelColors[p.marks?.label]?' label':'')+(S.selected.has(p.id)?' sel':'')+(S.photo?.id===p.id?' current':'')}
const thumb=p=>'/api/thumb/'+encodeURIComponent(p.id);
const thumbEdits=new Map();
function shot(p){
 const mark=(p.rating?'★'.repeat(p.rating):'')+(p.marks.flag?ico(p.marks.flag>0?'flag':'flag-off'):'')+(p.favorite?ico('heart'):'');
 const picture=pocket?'<img draggable="false" decoding="async" alt="">':`<img draggable="false" loading="lazy" src="${thumbEdits.get(p.id)||thumb(p)}" alt="${esc(p.name)}">`;
 return `<button data-id="${esc(p.id)}" aria-label="${esc(p.name)}" class="${shotClass(p)}" title="${esc(p.name)}" style="--label:${labelColors[p.marks?.label]||'transparent'};--ar:${clamp((p.width||3)/(p.height||2),.4,3)}">${picture}${mark?`<small>${mark}</small>`:''}${stackedPair(p.id)?'<span class="pairBadge" title="N で RAW と JPEG を比較">'+ico('layers-2')+' 2</span>':''}${p.raw||p.edited?`<span class="badge">${p.raw?'RAW':''}${p.edited?ico('sliders-horizontal'):''}</span>`:''}</button>`;
}
function drawPhotos(full=true,appendFrom=null){
 const a=filtered();
 const parent=S.grid?collection:strip;
 strip.hidden=!!S.grid||!S.strip;collection.hidden=!S.grid;
 collection.className=S.grid===1?'tight':'';
 const old=parent.querySelectorAll('.shot');
 if(full&&(parent._list!==S.items||old.length!==a.length||a.some((p,i)=>p.id!==old[i].dataset.id))){
  // Remaining pages load in the background, so there is no "show more" tile.
  // A sorted or stacked page can change earlier tiles. Only extend a stable prefix.
  if(appendFrom&&parent._list===appendFrom&&[...old].every((tile,i)=>tile.dataset.id===a[i]?.id)){
   parent.insertAdjacentHTML('beforeend',a.slice(old.length).map(shot).join(''))
  }else parent.innerHTML=a.map(shot).join('');
  parent._list=S.items
 }else old.forEach((el,i)=>{if(a[i])el.className=shotClass(a[i])});
 if(!S.grid&&S.strip)parent.querySelector('.current')?.scrollIntoView({block:'nearest',inline:'nearest'});
 if(!a.length&&S.grid){
  if(S.next)empty('写真を読み込んでいます','条件に合う写真を残りのページから探しています。');
  else empty('写真がありません','検索条件を変えるか、写真を追加してください。','import','写真を追加');
 }
 else $('#empty').hidden=true;
 drawControls()
}
function empty(title,detail,action,label){
 const el=$('#empty');el.innerHTML=ico('images')+`<h2>${esc(title)}</h2><p>${esc(detail)}</p>`+(action?btn(action,null,label,false,label,'','primary'):'');el.hidden=false;
}
// After the first page appears, the remaining pages load in the background until
// every photo is listed. A new list (source, album, filter or search) restarts it.
let fillSeq=0;
async function fillAll(){
 const mine=++fillSeq;
 try{
  while(S.next&&mine===fillSeq){
   const before=S.next;
   await loadList(false,true,null,true);
   // A page that was superseded by another request is simply requested again.
   if(S.next===before)await new Promise(r=>setTimeout(r,300));
  }
 }catch(e){if(mine===fillSeq)toast('残りの写真を読み込めませんでした。'+e.message,5000)}
}
async function loadList(grid=false,append=false,wanted=null,quiet=false){
 if(!append){fillSeq++;if(writeCount||pendingEdits.size)await syncBeforeNavigation()}
 const seq=++listSeq;
 if(!quiet)busy('写真を読み込み中');
 const query=new URLSearchParams({source:S.source,page:append?S.next:1,album:S.album,query:S.query,raw:S.raw,favorite:S.favorite});
 if(S.source==='cloud'){if(S.adv.noAlbum&&!S.album)query.set('noAlbum',true);if(S.adv.tag)query.set('tag',S.adv.tag)}
 try{
  const res=await api('photos?'+query);
  if(seq!==listSeq)return;
  const appendFrom=append&&!S.stack?S.items:null;
  S.items=append?[...new Map([...S.items,...res.items].map(a=>[a.id,a])).values()]:res.items;
  S.next=res.next;S.total=res.total;drawLibrary();drawFilters();
  if(append){
   let first=filtered()[0];
   if(S.stack&&[...visiblePairs.values()].some(pair=>S.selected.has(pair[1].id))){
    S.stack=0;drawFilters();first=filtered()[0];toast('選択写真を保持するため、ペアを分けて表示しました。')
   }
   if(!S.photo&&first){await choose(first.id,!S.grid);return}
   drawPhotos(true,appendFrom);return
  }
  if(wanted&&!S.items.some(p=>p.id===wanted)&&S.next){
   do{await loadList(false,true)}while(!S.items.some(p=>p.id===wanted)&&S.next&&S.source==='local')
  }
  S.selected.clear();
  if(S.next)setTimeout(fillAll);
  const p=filtered().find(p=>p.id===wanted)||filtered()[0];
  if(!p){selectSeq++;S.photo=null;S.s={};S.undo=[];S.redo=[];setGrid(1);return}
  S.grid=grid?1:0;
  await choose(p.id,!grid)
 }finally{if(!quiet&&seq===listSeq&&!rendering)busy()}
}
async function choose(uid,detail=true,keep=false){
 const seq=++selectSeq;
 if(S.cull)S.tool='';
 else localStorage.removeItem('lumen-preview-mode');
 if(writeCount||pendingEdits.size)await syncBeforeNavigation();
 let p;
 try{p=await api('photo/'+uid)}catch(e){if(seq===selectSeq)throw e;return}
 if(seq!==selectSeq)return;
 clearPhotoIssue();
 if(S.stack&&[...visiblePairs.values()].some(pair=>pair[1].id===uid)){S.stack=0;drawFilters()}
 if(!keep)S.selected.clear();
 S.selected.add(uid);
 S.photo=p;S.s=copy(p.edits);S.addMask=S.addLayer=S.fxPoint=S.guidePick=false;S.fxPick='';S.poly=null;S.layer=Math.max(0,(S.s.layers?.length||0)-1);preview.style.filter='';S.undo=[];S.redo=[];S.history=[];S.compare=0;S.mask=0;S.inspect=false;S.picker=false;S.point=0;S.pointPick=S.pointAdd=S.pointView=false;
 rest();S.cropView=S.noteTool='';S.ruler=S.quadDraw=S.penWhole=false;S.source=S.srcOffset=S.lastPoint=S.liveBox=S.hover=S.line=null;
 if(detail)S.grid=0;
 if(pocket&&detail){S.multi=false;document.body.classList.remove('multi');resetPhoneZoom()}
 S.zoom=S.x=S.y=0;beforeImage?.close?.();beforeImage=null;S.draft=null;lastSaved=JSON.stringify(S.s);
 if(['crop','mask','heal'].includes(S.tool))S.tool=pocket?'':'edit';
 setGrid(S.grid);
 localStorage.setItem('lumen-last',JSON.stringify({id:uid,source:S.source,album:S.album}));
}
const inspected=new WeakSet();
async function inspectRaw(p){
 if(inspected.has(p))return;
 inspected.add(p);
 try{
  const info=await api('inspect/'+p.id);
  if(S.photo===p){
   Object.assign(p,info);
   if(!S.grid&&!S.cull&&!editor.contains(document.activeElement)&&['edit','info'].includes(S.tool))drawPanel()
  }
 }catch(e){if(p===S.photo&&!S.grid&&!S.cull&&!photoIssue)failed(e)}
}
function setGrid(g){
 if(g&&S.tool==='gradePage')S.tool='edit';
 clearPhotoIssue();
 resetPreview();
 if(S.cull)S.tool='';
 if(pocket){document.body.classList.toggle('mGrid',!!g);if(g){S.tool='';resetPhoneZoom()} }
 S.grid=g;editor.hidden=!!g||!S.tool;
 if(g){S.compare=0;S.zoom=0;renderSeq++;busy()}
 else if(S.photo){
  loadPreview(S.photo).catch(failed);
  schedule(0)
 }
 drawRail();drawPanel();drawPhotos();fit();
}
async function go(delta){
 const a=filtered(),i=a.findIndex(p=>p.id===S.photo?.id);
 if(i+delta>=a.length&&S.next)await loadList(false,true);
 const p=filtered()[i+delta];if(p)await choose(p.id,!S.grid)
}
function updateItem(){
 const p=S.photo,item=S.items.find(i=>i.id===p?.id);
 if(!item)return;
 Object.assign(item,{marks:p.marks,rating:p.marks.rating??p.exif?.rating??0,favorite:p.favorite,edited:Object.keys(S.s).length>0});
 $$('[data-id="'+item.id+'"]').forEach(el=>el.outerHTML=shot(item));
}
function save(fields={edits:S.s}){
 if(!S.photo)return;
 const p=S.photo,data=copy(fields);
 Object.assign(p,data); updateItem();
 queuePhotoSave(p,data);
 return writeChain
}
function syncUndo(){
 for(const b of $$('[data-do=undo]'))b.disabled=(!S.undo.length||!!S.grid||S.cull)&&!canUndoBatch();
 for(const b of $$('[data-do=redo]'))b.disabled=!S.redo.length||!!S.grid||S.cull
}
function commit(name,old=editsAtDown,redraw=false){
 if(!S.photo)return;
 const next=JSON.stringify(S.s);
 // A drag can end where it started: the screen still shows a live frame.
 if(next===lastSaved){if(liveOnScreen)refresh();return}
 beforeImage?.close?.();beforeImage=null;S.compare=0;
 S.undo.push({s:old||JSON.parse(lastSaved),name});
 if(S.undo.length>80)S.undo.shift();
 S.redo=[];lastSaved=next;
 save();syncUndo();if(redraw)drawPanel();refresh()
}
// After an edit: a fast frame from the editing session, then the exact render.
// Noise reduction works at full size and has no sharp fast frame.
function refresh(){schedule(0,false,S.s.ai>0||S.s.denoise>0?false:'sharp')}
function patch(values,name,redraw=true){
 const was=copy(S.s);
 Object.assign(S.s,values);
 commit(name,was,redraw)
}
function undo(redo=false){
 const from=redo?S.redo:S.undo,to=redo?S.undo:S.redo;
 if(!from.length||S.grid)return;
 beforeImage?.close?.();beforeImage=null;S.compare=0;
 const rec=from.pop();to.push({s:S.s,name:rec.name});S.s=rec.s;S.mask=0;S.inspect=false;S.liveBox=S.trail=S.area=null;S.layer=clamp(S.layer||0,0,Math.max(0,(S.s.layers?.length||0)-1));
 lastSaved=JSON.stringify(S.s);syncUndo();save();drawPanel();refresh();toast((redo?'やり直し　':'元に戻す　')+rec.name,1000)
}
function actualEdits(){
 const s=copy(S.s);
 if((rawLocked()?photoIssue.tool:S.tool)==='crop'&&S.cropView!=='result'){
  for(const k of ['masks','layers','heal','contentScale','canvas'])delete s[k];
  if(!S.cropView){delete s.crop;delete s.cropQuad}
 }
 // Guides are drawn on the photo as it was taken.
 if(S.guidePick)for(const k of ['upright','crop','cropQuad','contentScale','canvas','angle','turn','flipX','flipY','vertical','horizontal','aspect','scale','offsetX','offsetY','layers','heal'])delete s[k];
 return s;
}
// A preview is useful for identification and rating, never for developing or exporting.
function rawLocked(){return !!photoIssue?.missing&&photoIssue.photo===S.photo&&!S.grid}
function clearPhotoIssue(){
 if(!photoIssue)return;
 if(photoIssue.missing&&!S.cull&&photoIssue.photo===S.photo)S.tool=photoIssue.tool;
 photoIssue=null;
 document.body.classList.remove('rawLocked');
 issuePanel.hidden=true;
 issuePanel.querySelector('.issueActions').replaceChildren()
}
function previewStatus(){
 if(!photoIssue||photoIssue.retrying)return;
 issuePanel.querySelector('span').textContent=!box.hidden?'プレビューのみ · 編集は未反映':
  preview.hasAttribute('src')?'プレビューを取得中':S.cull?'':'プレビューも取得できません';
}
function showPhotoIssue(p,e){
 const missing=!S.cull&&p.source==='cloud'&&[404,410].includes(e.status);
 const locked=rawLocked(),tool=locked?photoIssue.tool:S.tool;
 photoIssue={photo:p,missing,tool};
 document.body.classList.toggle('rawLocked',missing);
 if(missing){
  S.tool='';S.picker=S.inspect=S.peaking=false;S.compare=0;S.stroke=null;
  beforeImage?.close?.();beforeImage=null;
  if(thumbEdits.delete(p.id))updateItem()
 }else if(locked)S.tool=tool;
 // Never leave an earlier edit, a crop view or a mask overlay looking current.
 if(currentUrl||preview.getAttribute('src')?.startsWith('data:')){
  resetPreview();
  loadPreview(p,true).catch(failed)
 }
 issuePanel.querySelector('strong').textContent=S.cull?'プレビューを表示できません':missing?'原本を開けません':'現像できません';
 issuePanel.querySelector('p').textContent=e.message;
 issuePanel.querySelector('.issueActions').innerHTML=
  btn('photoBack','layout-grid','一覧へ戻る',false,'一覧へ')+
  (missing&&p.checksum&&S.server?.originalRecovery?btn('recoverRaw','folder-open','原本を指定',false,'原本を指定','','outline'):'')+
  btn('retryPhoto','refresh-cw','再試行',false,'再試行','','primary');
 previewStatus();issuePanel.hidden=false;
 if(missing)offerLocalCopies(p,photoIssue);
 if(locked!==missing){drawRail();drawPanel();drawControls();fit()}
}
function retryPhoto(){
 if(!S.photo||S.grid||photoIssue?.retrying)return;
 if(photoIssue){
  photoIssue.retrying=true;
  issuePanel.querySelector('[data-do=retryPhoto]').disabled=true;
  issuePanel.querySelector('span').textContent='再試行中…'
 }
 if(S.cull||!preview.hasAttribute('src')){
  resetPreview();loadPreview(S.photo,true).catch(failed)
 }
 if(S.cull)return;
 schedule(0,true)
}
function resetPreview(){
 previewSeq++;renderedAt=-1;
 box.hidden=true;preview.removeAttribute('src');preview.style.filter='';
 if(currentUrl){URL.revokeObjectURL(currentUrl);currentUrl=''}
}
async function loadPreview(p,plain=false){
 const seq=++previewSeq,valid=()=>seq===previewSeq&&p===S.photo&&!S.grid;
 const full=thumb(p)+'?preview=true';
 // A phone that develops by itself would develop its own photo a second time
 // for the larger stand-in, just when the photo itself is being developed.
 const small=deviceLocal&&p.source!=='cloud'&&!S.cull;
 const sources=new Set(small?[thumbEdits.get(p.id)||thumb(p)]:[plain?full:previewSource(p),full,thumb(p)]);
 preview.alt=p.name;
 for(const src of sources){
  preview.src=src;
  try{await preview.decode()}catch{if(!valid())return;continue}
  if(!valid())return;
  if(S.cull)clearPhotoIssue();
  box.hidden=false;fit();previewStatus();
  if(!S.cull&&!rawLocked())drawHistogram();
  if(S.cull&&src===thumb(p))toast('小さいサムネイルを表示しています。');
  return
 }
 preview.removeAttribute('src');box.hidden=true;previewStatus();
 if(S.cull)showPhotoIssue(p,Error('接続を確認して再試行するか、別の写真を選んでください。'))
}
// While a slider or curve is dragged, Lumen develops the real image continuously:
// one develop is in flight at a time and, when it ends, the newest values follow
// at once. Every frame comes from the same engine as the final render, at a
// smaller size while the photo is fitted to the window. Releasing the control
// shows a full-size frame from the same session at once, then the 16-bit render
// that exports use.
let shownSeq=0,queuedPaint=null,liveOnScreen=false,liveRunning=false,exactRunning=0;
// Drawing a frame takes time on a phone. The next one is developed meanwhile,
// and waits here if it is ready first.
let liveDrawn=Promise.resolve();
// The photo whose noise is being removed; the next exact render need not wait for it.
let cleaningId='';
function schedule(delay=100,force=false,live=false){
 if(S.cull||rawLocked()&&!force)return;
 const seq=++renderSeq;
 clearTimeout(renderTimer);
 if(live&&!delay){paint(seq,live).catch(failed);return}
 renderTimer=setTimeout(()=>paint(seq,live).catch(failed),delay)
}
// The size of a live frame follows how fast this computer develops, so a drag
// stays smooth on a slow phone and sharp on a fast PC.
let liveSize=0;
function liveEdge(full){
 if(!full)return 0;
 const cap=Math.min(full,Math.max(720,Math.round(Math.max(stage.clientWidth,stage.clientHeight)*Math.min(devicePixelRatio,2)*.75)));
 if(!liveSize)liveSize=Math.min(cap,960);
 return Math.round(clamp(liveSize,Math.min(cap,400),cap))
}
function liveTook(ms){
 if(ms>75)liveSize=Math.max(400,liveSize*.85);
 else if(ms<40)liveSize=liveSize*1.08;
}
async function paint(seq,live=false){
 if(seq!==renderSeq||S.grid||!S.photo||S.cull)return;
 // One live frame at a time, but a slider never waits for a slow full render
 // (a phone downloading the original): that render is outdated and its result
 // is dropped when it ends.
 if(live?liveRunning:rendering){
  queuedPaint={seq,live};
  if(!live&&cleaningId&&(cleaningId!==S.photo.id||!actualEdits().denoise)){api('stop/'+cleaningId,{}).catch(()=>{});cleaningId=''}
  return
 }
 if(live){liveRunning=true;busy()}else exactRunning++;
 rendering=true;
 const p=S.photo,settings=actualEdits(),tool=rawLocked()?photoIssue.tool:S.tool;
 // A live frame is still newer than the image on screen when the slider has moved on.
 const valid=()=>(live?seq>shownSeq:seq===renderSeq)&&p===S.photo&&!S.grid&&!S.cull;
 const full=pocket?phoneEdge():S.zoom>=1?0:Math.min(3600,Math.max(1500,Math.round(stage.clientWidth*devicePixelRatio*1.25)));
 const edge=live===true&&(pocket||S.zoom<1)?liveEdge(full):full;
 const inspect=tool==='mask'&&S.inspect&&settings.layers?.[S.layer]?2000+S.layer:tool==='edit'&&S.pointView&&settings.pointColors?.[S.point||0]?1000+(S.point||0):-1;
 const gradeView=tool==='gradePage'&&GradePage.previewSettings(settings);
 let pendingUrl='',held=true,drawn=()=>{};
 // Let the next frame start: a live one as soon as this one is developed.
 const release=()=>{
  if(!held)return;
  held=false;
  if(live)liveRunning=false;else {exactRunning--;cleaningId=''}
  rendering=liveRunning||exactRunning>0;
  if(!live&&!exactRunning)busy();
  const next=queuedPaint;queuedPaint=null;
  if(next&&next.seq===renderSeq)setTimeout(()=>paint(next.seq,next.live).catch(failed));
  else if(live==='sharp'&&seq===renderSeq)setTimeout(()=>schedule(0))
 };
 const img=new Image();
 if(!live)busy(settings.ai||settings.denoise?'ノイズ除去中':p.source==='cloud'?'オリジナルを現像中':'現像中',450);
 try{
  const nodeThumbs=tool==='gradePage'&&!!settings.gradeGraph?.nodes?.length;
  const started=performance.now();
  if(!live){cleaningId=settings.denoise&&!settings.ai?p.id:'';if(cleaningId)pulse()}
  let blob=await api('render/'+p.id,{edits:settings,edge,inspect,nodeThumbs,thumbnail:!live&&tool!=='crop'&&!gradeView,
   live:!!live,liveEdge:live?0:(pocket||S.zoom<1?liveEdge(full):0)},true);
  if(live===true&&edge)liveTook(performance.now()-started);
  if(live){
   const before=liveDrawn;liveDrawn=new Promise(done=>drawn=done);
   await before;release()
  }
  if(!valid())return;
  if(nodeThumbs)blob=await GradePage.unpack(blob,settings.gradeGraph.nodes,valid);
  if(!valid())return;
  pendingUrl=URL.createObjectURL(blob);
  img.src=pendingUrl;await img.decode();
  if(!valid())return;
  previewSeq++;shownSeq=seq;if(S.trail?.seq<=seq)S.trail=null;
  if(currentUrl)URL.revokeObjectURL(currentUrl);
  currentUrl=pendingUrl;pendingUrl='';preview.src=currentUrl;preview.style.filter='';
  await preview.decode();
  if(!valid()&&!live)return
 }catch(e){
  if(seq===renderSeq&&p===S.photo&&!S.grid&&!S.cull){preview.style.filter='';showPhotoIssue(p,e)}
  return
 }finally{
  if(pendingUrl)URL.revokeObjectURL(pendingUrl);
  drawn();release()
 }
 const locked=rawLocked();
 clearPhotoIssue();renderedAt=live?-1:seq;liveOnScreen=!!live;box.hidden=false;
 if(locked){drawRail();drawPanel();drawControls()}
 fit();if(live)histogramSoon();else drawHistogram();
 if(pocket)phoneStatus();
 if(live)return;
 // Metadata and development both need the original. Start metadata only after
 // a successful render so an unavailable file triggers just one download.
 if(p.raw&&!p.wb)inspectRaw(p);
 if(tool!=='crop'&&inspect<0&&!gradeView){
   if(thumbEdits.size>160)thumbEdits.delete(thumbEdits.keys().next().value);
   const cv=document.createElement('canvas');cv.width=270;cv.height=Math.max(1,Math.round(270*img.height/img.width));
   if(cv.height<1000){cv.getContext('2d').drawImage(img,0,0,cv.width,cv.height);thumbEdits.set(p.id,cv.toDataURL('image/jpeg',.89));updateItem()}
 }
}
function fit(){
 if(!preview.naturalWidth||S.grid)return;
 const w=stage.clientWidth,h=stage.clientHeight;
 const nw=preview.naturalWidth,nh=preview.naturalHeight;
 const scale=pocket?phoneScale(w,h,nw,nh):S.zoom||Math.min(Math.max(1,w-48)/nw,Math.max(1,h-18)/nh);
 const W=Math.max(1,Math.round(scale*nw)),H=Math.max(1,Math.round(scale*nh));
 box.style.width=W+'px';box.style.height=H+'px';
 S.x=clamp(S.x,-Math.max(0,(W-w)/2),Math.max(0,(W-w)/2));S.y=clamp(S.y,-Math.max(0,(H-h)/2),Math.max(0,(H-h)/2));
 box.style.transform=`translate(${S.x}px,${S.y}px)`;
 box.style.cursor=S.picker||S.pointPick||S.noteTool&&S.tool==='info'||['crop','heal','mask'].includes(S.tool)?'crosshair':S.zoom?'grab':'zoom-in';
 drawOverlay()
}
function zoom(value){
 const old=S.zoom;S.zoom=value;S.x=S.y=0;
 fit();drawControls();
 if((old>=1)!==(value>=1))schedule(0)
}
async function compare(mode){
 if(rawLocked())return;
 if(S.cull){if(mode)toast('選別中の写真比較は N キーを使います。');return}
 S.compare=mode;drawControls();
 if(!mode){drawOverlay();return}
 if(!beforeImage){
  const p=S.photo;busy('編集前を読み込み中',250);
  try{
   const geo=Object.fromEntries(['angle','turn','flipX','flipY','crop','vertical','horizontal','aspect','scale','offsetX','offsetY'].filter(k=>k in S.s).map(k=>[k,S.s[k]]));
   const data=await api('render/'+p.id,{edits:geo,edge:pocket?phoneEdge():S.zoom>=1?0:1800},true);
   const img=await createImageBitmap(data);
   if(p===S.photo&&!rawLocked()&&!S.cull&&!S.grid)beforeImage=img;else img.close()
  }finally{busy()}
 }
 drawOverlay()
}
function localPoint(e){
 const r=box.getBoundingClientRect();return [clamp((e.clientX-r.left)/r.width,0,1),clamp((e.clientY-r.top)/r.height,0,1)]
}
function drawOverlay(){
 if(pocket&&!S.compare&&!S.peaking&&!S.clipLo&&!S.clipHi&&!S.stroke&&!['crop','mask'].includes(S.tool)&&!(S.tool==='heal'&&S.spots)&&!(S.tool==='info'&&(S.noteTool||S.s.notes?.length))){
  if(ov.width!==1||ov.height!==1){ov.width=1;ov.height=1}
  return
 }
 const width=box.clientWidth,height=box.clientHeight;
 if(!width||!height)return;
 const ratio=Math.min(1,(pocket?2048:3500)/Math.max(width,height));
 const w=Math.max(1,Math.round(width*ratio)),h=Math.max(1,Math.round(height*ratio));
 const ctx=ov.getContext('2d');
 if(ov.width!==w||ov.height!==h){ov.width=w;ov.height=h}
 else ctx.clearRect(0,0,w,h);
 if(S.compare&&beforeImage){
  const split=S.compare===2?1:(S.split??.5);
  ctx.save();ctx.beginPath();ctx.rect(0,0,w*split,h);ctx.clip();ctx.drawImage(beforeImage,0,0,w,h);ctx.restore();
  if(split<1){ctx.fillStyle='#fff';ctx.fillRect(w*split-1,0,2,h);ctx.beginPath();ctx.arc(w*split,h/2,11,0,Math.PI*2);ctx.fill()}
  for(const [text,x] of [['編集前',8],['編集後',w-68]].slice(0,split===1?1:2)){
   ctx.fillStyle='#111a';ctx.fillRect(x,8,60,24);ctx.fillStyle='white';ctx.font='12px Meiryo';ctx.fillText(text,x+12,24)
  }return
 }
 if(S.peaking&&preview.naturalWidth&&(S.cull||S.tool==='edit'||!S.tool)){
  drawPeaking(ctx,w,h);return
 }
 if((S.clipLo||S.clipHi)&&S.tool==='edit'&&preview.naturalWidth){
  ctx.drawImage(preview,0,0,w,h);
  const frame=ctx.getImageData(0,0,w,h),d=frame.data;
  const rgba=wasmPixels(d);meters.clipping(+S.clipLo,+S.clipHi);d.set(rgba);
  ctx.putImageData(frame,0,0)
 }
 if(S.tool==='heal'&&S.spots&&preview.naturalWidth)drawSpots(ctx,w,h);
 if(S.tool==='crop'&&!S.cropView&&!S.s.cropQuad){
  const [x,y,r,b]=S.draft||S.s.crop||[0,0,1,1];
  const l=x*w,t=y*h,a=(r-x)*w,d=(b-y)*h;
  ctx.fillStyle='#0009';ctx.fillRect(0,0,w,h);ctx.clearRect(l,t,a,d);ctx.strokeStyle='#ffffffee';ctx.strokeRect(l+.5,t+.5,a-1,d-1);
  ctx.strokeStyle='#fffb';ctx.beginPath();
  for(let z=1;z<3;z++){ctx.moveTo(l+z*a/3,t);ctx.lineTo(l+z*a/3,t+d);ctx.moveTo(l,t+z*d/3);ctx.lineTo(l+a,t+z*d/3)}ctx.stroke();
  ctx.fillStyle='white';
  for(const xx of [l,l+a])for(const yy of [t,t+d])ctx.fillRect(xx-4,yy-4,8,8)
 }
 if(S.tool==='mask'){
  const m=maskPart();
  if(m&&!m.hidden&&['radial','linear'].includes(m.kind)){
   const x=m.x*w,y=m.y*h;
   ctx.lineWidth=1.5;ctx.strokeStyle='#fffd';ctx.beginPath();
   if(m.kind==='radial')ctx.arc(x,y,m.r*Math.min(w,h),0,Math.PI*2);
   else{const a=(m.angle||0)*Math.PI/180;ctx.moveTo(x-w*2*Math.cos(a),y+h*2*Math.sin(a));ctx.lineTo(x+w*2*Math.cos(a),y-h*2*Math.sin(a))}
   ctx.stroke();ctx.beginPath();ctx.arc(x,y,6,0,Math.PI*2);ctx.fillStyle='#151515';ctx.fill();ctx.stroke()
  }
 }
 if(S.guidePick){
  ctx.lineWidth=2;ctx.strokeStyle='#ffd34d';
  for(const g of [...S.s.upright?.guides||[],...S.guide?[S.guide]:[]]){ctx.beginPath();ctx.moveTo(g[0]*w,g[1]*h);ctx.lineTo(g[2]*w,g[3]*h);ctx.stroke()}
 }
 if(S.tool==='mask'){
  const l=curLayer(),fx=l?.kind==='effect'&&effectOf(l.effect?.type)?.point?l.effect:null;
  if(fx&&!l.hidden){
   const x=(fx.x??.5)*w,y=(fx.y??.5)*h;
   ctx.lineWidth=1.5;ctx.strokeStyle='#fffd';ctx.beginPath();ctx.arc(x,y,9,0,Math.PI*2);ctx.moveTo(x-15,y);ctx.lineTo(x+15,y);ctx.moveTo(x,y-15);ctx.lineTo(x,y+15);ctx.stroke()
  }
  const m=maskPart(),shown=m&&!m.hidden,b=S.selBox||(shown&&['rect','ellipse','object'].includes(m.kind)?m.box:null),pts=S.lasso||S.poly||(shown&&['lasso','polygon','magnetic'].includes(m.kind)?m.points:null);
  ctx.lineWidth=1.5;ctx.strokeStyle='#fffd';ctx.setLineDash([5,4]);
  if(b&&m?.kind==='ellipse'){const [x0,y0,x1,y1]=b;ctx.beginPath();ctx.ellipse((x0+x1)/2*w,(y0+y1)/2*h,Math.abs(x1-x0)/2*w,Math.abs(y1-y0)/2*h,0,0,Math.PI*2);ctx.stroke()}
  else if(b){const [x0,y0,x1,y1]=b;ctx.strokeRect(Math.min(x0,x1)*w,Math.min(y0,y1)*h,Math.abs(x1-x0)*w,Math.abs(y1-y0)*h)}
  if(pts?.length>1){ctx.beginPath();ctx.moveTo(pts[0][0]*w,pts[0][1]*h);for(const [x,y] of pts)ctx.lineTo(x*w,y*h);if(!S.lasso&&!S.poly)ctx.closePath();ctx.stroke()}
  if(S.poly?.length){ctx.setLineDash([]);S.poly.forEach(([x,y],i)=>{ctx.beginPath();ctx.arc(x*w,y*h,i?3:6,0,Math.PI*2);ctx.stroke()})}
  if(shown&&m.seed&&(m.kind==='wand'||m.kind==='color'&&(m.range||'sample')==='sample')){ctx.setLineDash([]);ctx.beginPath();ctx.arc(m.seed[0]*w,m.seed[1]*h,6,0,Math.PI*2);ctx.stroke()}
  ctx.setLineDash([])
 }
 if(S.stroke){
  const st=S.stroke;ctx.beginPath();ctx.lineCap=ctx.lineJoin='round';ctx.strokeStyle=st.erase?'#ffffffaa':'#fc4832bb';ctx.lineWidth=st.size*Math.min(w,h);
  ctx.moveTo(st.p[0][0]*w,st.p[0][1]*h);st.p.forEach(([x,y])=>ctx.lineTo(x*w,y*h));ctx.stroke()
 }
 if(['mask','crop','heal','info'].includes(S.tool)&&S.photo)drawOver(ctx,w,h)
}
new ResizeObserver(fit).observe(stage);
if(!pocket)window.addEventListener('resize',()=>{
 const curve=editor.querySelector('#curve');
 if(!curve?.clientWidth)return;
 const box=curve.getBoundingClientRect(),panel=editor.getBoundingClientRect();
 if(box.top<panel.bottom&&box.bottom>panel.top)showCurve()
});
strip.onwheel=e=>{if(Math.abs(e.deltaY)>Math.abs(e.deltaX)){e.preventDefault();strip.scrollLeft+=e.deltaY}};
