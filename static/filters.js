"use strict";
// Library filter, modelled on Lightroom's Library Filter (text, attribute, metadata)
// plus the conditions people often ask for: ranges for ISO, aperture, focal length and
// shutter speed, time of day, weekday, orientation, megapixels, places, people, keywords,
// "not in an album", "everything except" and saved filters (smart collections).
// Every photo is listed client-side, so most conditions run on the loaded items.
// "Not in an album" and Immich tags are applied by the Immich server.
const NONE='';
const fmtOf=p=>{
 if(p.raw)return 'RAW';
 const e=String(p.name||'').split('.').pop().toLowerCase();
 return {jpg:'JPEG',jpeg:'JPEG',jpe:'JPEG',heic:'HEIC',heif:'HEIC',hif:'HEIC',png:'PNG',tif:'TIFF',tiff:'TIFF',webp:'WebP',avif:'AVIF',jxl:'JPEG XL'}[e]||'その他'
};
const orientOf=p=>{
 const w=p.width||0,h=p.height||0;if(!w||!h)return NONE;
 const r=w/h;return r>=2||r<=.5?'pano':r>1.05?'land':r<1/1.05?'port':'square'
};
function when(p){
 if(p._whenSrc===p.date)return p._when;
 const d=p.date?new Date(p.date):null;p._whenSrc=p.date;
 return p._when=d&&!isNaN(d)?d:null
}
const dayKey=d=>d.getFullYear()+'-'+String(d.getMonth()+1).padStart(2,'0')+'-'+String(d.getDate()).padStart(2,'0');
const facetDefs={
 fmt:{label:'ファイル形式',get:fmtOf,fixed:['RAW','JPEG','HEIC','PNG','TIFF','WebP','AVIF','JPEG XL','その他']},
 rating:{label:'評価',get:p=>p.rating||0,fixed:[5,4,3,2,1,0],name:v=>+v?'★'.repeat(+v):'星なし'},
 flag:{label:'フラグ',get:p=>p.marks?.flag||0,fixed:[1,0,-1],name:v=>({'1':'採用','0':'未選別','-1':'除外'})[v]},
 label:{label:'カラーラベル',get:p=>p.marks?.label??5,fixed:[0,1,2,3,4,5],name:v=>['赤','黄','緑','青','紫','ラベルなし'][+v]},
 orient:{label:'向き',get:orientOf,fixed:['land','port','square','pano'],name:v=>({land:'横向き',port:'縦向き',square:'正方形',pano:'パノラマ（2:1 以上）'})[v]},
 make:{label:'メーカー',get:p=>p.f?.make},
 cam:{label:'カメラ',get:p=>p.f?.cam},
 lens:{label:'レンズ',get:p=>p.f?.lens},
 year:{label:'年',get:p=>when(p)?.getFullYear(),order:'desc'},
 month:{label:'月',get:p=>{const d=when(p);return d?d.getMonth()+1:undefined},order:'asc',name:v=>v+' 月'},
 wday:{label:'曜日',get:p=>when(p)?.getDay(),fixed:[1,2,3,4,5,6,0],name:v=>'日月火水木金土'[+v]+'曜日'},
 country:{label:'国',get:p=>p.f?.country},
 state:{label:'都道府県・州',get:p=>p.f?.state},
 city:{label:'市区町村',get:p=>p.f?.city},
 people:{label:'人物',get:p=>p.f?.people,multi:true},
 kw:{label:'キーワード・タグ',get:p=>p.f?.kw,multi:true},
};
function shutterText(s){
 if(!(s>0))return '';
 return s>=.3?+s.toFixed(s<10?1:0)+' 秒':'1/'+Math.round(1/s)
}
function parseShutter(t){
 t=String(t).trim().replace(/[秒s"]+$/,'').trim();if(!t)return null;
 const m=t.match(/^(\d+(?:\.\d+)?)\s*\/\s*(\d+(?:\.\d+)?)$/);
 const v=m?+m[1]/+m[2]:+t;
 return v>0&&isFinite(v)?v:NaN
}
const rangeDefs={
 iso:{label:'ISO',get:p=>p.f?.iso,step:1},
 ap:{label:'絞り（F 値）',get:p=>p.f?.ap,step:.1,show:v=>'ƒ/'+v},
 fl:{label:'焦点距離（mm）',get:p=>p.f?.fl,step:1,show:v=>v+' mm'},
 ss:{label:'シャッター速度',get:p=>p.f?.ss,text:true,show:shutterText,parse:parseShutter,hint:'例 1/250、2'},
 ev:{label:'露出補正（EV）',get:p=>p.f?.ev,step:.1,show:v=>(v>0?'+':'')+v+' EV'},
 hour:{label:'撮影時刻（時）',get:p=>when(p)?.getHours(),step:1,show:v=>v+' 時',wrap:true},
 mp:{label:'画素数（MP）',get:p=>p.width&&p.height?p.width*p.height/1e6:undefined,step:.1,show:v=>+(+v).toFixed(1)+' MP'},
 mb:{label:'ファイルサイズ（MB）',get:p=>p.f?.size?p.f.size/1048576:undefined,step:.1,show:v=>+(+v).toFixed(1)+' MB'},
};
const triDefs={
 edited:{label:'編集',get:p=>!!p.edited,names:['編集済み','未編集']},
 fav:{label:'お気に入り',get:p=>!!p.favorite,names:['お気に入り','お気に入り以外']},
 flash:{label:'フラッシュ',get:p=>p.f?.flash,names:['発光','発光なし']},
 gps:{label:'位置情報',get:p=>!!p.f?.gps,names:['位置情報あり','位置情報なし']},
};
const textFields={all:'すべての項目',name:'ファイル名',camera:'カメラ・レンズ',place:'場所',kw:'人物・キーワード',desc:'タイトル・説明'};
const textModes={all:'すべて含む',any:'いずれかを含む',none:'含まない',start:'単語の先頭が一致'};

function valuesOf(p,k){
 const d=facetDefs[k],v=d.get(p);
 if(d.multi)return v?.length?v.map(String):[NONE];
 return [v==null||v===''?NONE:String(v)]
}
const facetName=(k,v)=>v===NONE?'（不明）':facetDefs[k].name?facetDefs[k].name(v):v;
function haystack(p,field){
 const f=p.f||{};
 const parts={name:[p.name],camera:[f.make,f.cam,f.lens],place:[f.country,f.state,f.city],kw:[...(f.kw||[]),...(f.people||[])],desc:[f.text,p.marks?.title]};
 return (field in parts?parts[field]:Object.values(parts).flat()).filter(Boolean).join('\n').toLowerCase()
}
const near=v=>Math.abs(v)*.01+1e-9;

// Turn a filter description into a list of tests. Each test has a key so facet counts
// can leave out the facet's own condition, as Lightroom does.
function compileFilter(A){
 const fns=[];
 if(A.text){
  const words=A.text.toLowerCase().split(/\s+/).filter(Boolean),field=A.textField||'all',mode=A.textMode||'all';
  const has=(h,w)=>mode==='start'?h.split(/[\s/_\-.,()]+/).some(t=>t.startsWith(w)):h.includes(w);
  fns.push({k:'text',fn:p=>{
   const h=haystack(p,field);
   if(mode==='any')return words.some(w=>has(h,w));
   if(mode==='none')return !words.some(w=>has(h,w));
   return words.every(w=>w.startsWith('-')&&w.length>1?!has(h,w.slice(1)):has(h,w))
  }})
 }
 for(const [k,c] of Object.entries(A.fc||{})){
  if(!facetDefs[k]||!c.sel?.length)continue;
  const sel=new Set(c.sel),multi=facetDefs[k].multi;
  const test=multi&&c.all?p=>{const v=valuesOf(p,k);return c.sel.every(s=>v.includes(s))}:p=>valuesOf(p,k).some(v=>sel.has(v));
  fns.push({k:'fc:'+k,fn:c.not?p=>!test(p):test})
 }
 for(const [k,[a,b]] of Object.entries(A.rg||{})){
  const d=rangeDefs[k];if(!d||(a==null&&b==null))continue;
  const wrap=d.wrap&&a!=null&&b!=null&&a>b;
  fns.push({k:'rg:'+k,fn:p=>{
   const v=d.get(p);if(v==null||!isFinite(v))return false;
   const lo=a==null||v>=a-near(a),hi=b==null||v<=b+near(b);
   return wrap?lo||hi:lo&&hi
  }})
 }
 for(const [k,v] of Object.entries(A.tri||{})){
  const d=triDefs[k];if(!d||!v)continue;
  // Unknown flash stays out of both choices; the others are plain yes or no.
  fns.push({k:'tri:'+k,fn:p=>d.get(p)===(v===1)})
 }
 if(A.from||A.to)fns.push({k:'date',fn:p=>{
  const d=when(p);if(!d)return false;const s=dayKey(d);
  return (!A.from||s>=A.from)&&(!A.to||s<=A.to)
 }});
 return fns
}
function compileAdv(){advFns=compileFilter(S.adv||{})}
function cleanFilter(A){
 const out={fc:{},rg:{},tri:{}};
 if(typeof A.text==='string'&&A.text.trim()){out.text=A.text.trim().slice(0,500);out.textMode=A.textMode in textModes?A.textMode:'all';out.textField=A.textField in textFields?A.textField:'all'}
 for(const [k,c] of Object.entries(A.fc||{}))if(facetDefs[k]&&Array.isArray(c?.sel)&&c.sel.length)out.fc[k]={sel:c.sel.map(String).slice(0,500),not:!!c.not,all:!!c.all};
 for(const [k,r] of Object.entries(A.rg||{})){
  if(!rangeDefs[k]||!Array.isArray(r))continue;
  const v=r.map(x=>x==null||x===''||!isFinite(x)?null:+x);
  if(v[0]!=null||v[1]!=null)out.rg[k]=[v[0],v[1]]
 }
 for(const [k,v] of Object.entries(A.tri||{}))if(triDefs[k]&&(v===1||v===2))out.tri[k]=v;
 const date=/^\d{4}-\d{2}-\d{2}$/;
 if(date.test(A.from||''))out.from=A.from;
 if(date.test(A.to||''))out.to=A.to;
 if(A.noAlbum)out.noAlbum=true;
 if(typeof A.tag==='string'&&/^[0-9a-fA-F-]{36}$/.test(A.tag)){out.tag=A.tag;out.tagName=String(A.tagName||'').slice(0,200)}
 return out
}
const serverFilterKey=()=>JSON.stringify([S.raw,S.favorite,S.query,S.source==='cloud'&&!!S.adv.noAlbum,S.source==='cloud'&&S.adv.tag||'']);
function rangeText(k,a,b){
 const d=rangeDefs[k],f=v=>d.show?d.show(v):v;
 return a!=null&&b!=null?f(a)+' 〜 '+f(b):a!=null?f(a)+' 以上':f(b)+' 以下'
}
function advChips(A=S.adv){
 const out=[];
 if(A.text)out.push(['text',`${textFields[A.textField||'all']}「${A.text}」`+(A.textMode==='none'?'を含まない':A.textMode==='any'?'のいずれか':'')]);
 for(const [k,c] of Object.entries(A.fc||{}))out.push(['fc:'+k,facetDefs[k].label+(c.not?'（以外）':'')+'：'+c.sel.slice(0,3).map(v=>facetName(k,v)).join(c.all?' かつ ':'、')+(c.sel.length>3?' ほか '+(c.sel.length-3):'')]);
 for(const [k,[a,b]] of Object.entries(A.rg||{}))out.push(['rg:'+k,rangeDefs[k].label.replace(/（.*）/,'')+' '+rangeText(k,a,b)]);
 for(const [k,v] of Object.entries(A.tri||{}))out.push(['tri:'+k,triDefs[k].names[v-1]]);
 if(A.from||A.to)out.push(['date','撮影日 '+(A.from||'…')+' 〜 '+(A.to||'…')]);
 if(A.noAlbum&&S.source==='cloud')out.push(['noAlbum','どのアルバムにもない']);
 if(A.tag&&S.source==='cloud')out.push(['tag','タグ：'+(A.tagName||'')]);
 return out
}
function advBar(){
 const chips=advChips(),presets=loadPresets();
 return btn('advFilter','sliders-horizontal','詳細フィルター',chips.length>0,'詳細'+(chips.length?' '+chips.length:''),'','fxOpen')+
  chips.map(([k,t])=>`<span class="fxChip" title="${esc(t)}">${esc(t)}${btn('advChip','x','この条件を外す',false,'',k)}</span>`).join('')+
  (presets.length?`<select id="preset" aria-label="保存した条件">${options([['','保存した条件'],...presets.map((p,i)=>[i,p.name])],'')}</select>`:'')
}
async function applyAdv(next){
 const before=serverFilterKey();
 S.adv=cleanFilter(next);compileAdv();
 strip._list=collection._list=null;
 if(serverFilterKey()!==before)await loadList(true);
 else await refreshFilter();
 drawFilters()
}
async function removeChip(k){
 const A=copy(S.adv);
 const [kind,key]=k.split(':');
 if(kind==='text')delete A.text;
 else if(kind==='date'){delete A.from;delete A.to}
 else if(kind==='noAlbum')delete A.noAlbum;
 else if(kind==='tag'){delete A.tag;delete A.tagName}
 else delete A[kind]?.[key];
 await applyAdv(A)
}

// Saved filters (smart collections), kept per device.
const presetKey='lumen-filter-presets';
function loadPresets(){
 try{const a=JSON.parse(localStorage.getItem(presetKey)||'[]');return Array.isArray(a)?a.filter(p=>p&&typeof p.name==='string'):[]}catch{return []}
}
const storePresets=a=>localStorage.setItem(presetKey,JSON.stringify(a.slice(0,100)));
function quickSnapshot(){return {raw:S.raw,favorite:S.favorite,edited:S.edited,stars:S.stars,flag:S.flag,labelFilter:S.labelFilter,stack:S.stack,query:S.query}}
async function applyPreset(i){
 const pr=loadPresets()[+i];if(!pr)return;
 if(dialog.open)dialog.close();
 const before=serverFilterKey(),q=pr.q||{};
 S.raw=!!q.raw;S.favorite=!!q.favorite;S.edited=!!q.edited;
 S.stars=[-1,0,1,2,3,4,5].includes(q.stars)?q.stars:0;S.flag=[0,1,-1,2,3].includes(q.flag)?q.flag:0;
 S.labelFilter=[-1,0,1,2,3,4,5].includes(q.labelFilter)?q.labelFilter:-1;S.stack=[0,1,2].includes(q.stack)?q.stack:0;
 if(S.raw)S.stack=0;
 S.query=typeof q.query==='string'?q.query.slice(0,1024):'';$('#query').value=S.query;
 S.adv=cleanFilter(pr.adv||{});compileAdv();strip._list=collection._list=null;
 if(serverFilterKey()!==before)await loadList(true);else await refreshFilter();
 drawFilters();toast('「'+pr.name+'」を適用しました')
}
function presetList(){
 const a=loadPresets();
 return a.length?a.map((p,i)=>`<div class="fxPreset"><span>${esc(p.name)}</span>${btn('applyPreset','check','この条件を適用',false,'適用',i)}${btn('deletePreset','trash-2','この保存条件を削除',false,'',i)}</div>`).join(''):'<p class="note">保存した条件はありません。</p>'
}
function savePreset(){
 const name=$('#fxPresetName')?.value.trim().slice(0,80);
 if(!name){toast('保存する名前を入力してください。');$('#fxPresetName')?.focus();return}
 const a=loadPresets().filter(p=>p.name!==name);
 a.unshift({name,q:quickSnapshot(),adv:cleanFilter(readFilterForm())});storePresets(a);
 $('#fxPresetName').value='';$('#fxPresets').innerHTML=presetList();drawFilters();toast('「'+name+'」を保存しました')
}
function deletePreset(i){
 const a=loadPresets(),[gone]=a.splice(+i,1);if(!gone)return;
 storePresets(a);if($('#fxPresets'))$('#fxPresets').innerHTML=presetList();drawFilters();toast('「'+gone.name+'」を削除しました')
}

function readFilterForm(){
 const A={fc:{},rg:{},tri:{}};
 A.text=$('#fxText').value;A.textMode=$('#fxTextMode').value;A.textField=$('#fxTextField').value;
 for(const k of Object.keys(facetDefs)){
  const sel=$$(`#fx input[data-fc="${k}"]:checked`).map(x=>x.value);
  if(sel.length)A.fc[k]={sel,not:!!$(`#fx input[data-fcnot="${k}"]`)?.checked,all:!!$(`#fx input[data-fcall="${k}"]`)?.checked}
 }
 for(const k of Object.keys(rangeDefs)){
  const ends=[0,1].map(i=>{
   const el=$(`#fx input[data-rg="${k}"][data-end="${i}"]`);if(!el||el.value.trim()==='')return null;
   const v=rangeDefs[k].parse?rangeDefs[k].parse(el.value):+el.value;
   el.classList.toggle('bad',!isFinite(v));return isFinite(v)?v:null
  });
  if(ends[0]!=null||ends[1]!=null)A.rg[k]=ends
 }
 for(const k of Object.keys(triDefs)){const v=+($(`#fx select[data-tri="${k}"]`)?.value||0);if(v)A.tri[k]=v}
 A.from=$('#fxFrom').value;A.to=$('#fxTo').value;
 A.noAlbum=!!$('#fxNoAlbum')?.checked;
 const tag=$('#fxTag');if(tag?.value){A.tag=tag.value;A.tagName=tag.selectedOptions[0]?.textContent||''}
 return A
}
// Counts for every facet value under all the other conditions.
function facetCounts(fns){
 const counts={};for(const k in facetDefs)counts[k]=new Map();
 let total=0;
 for(const p of S.items){
  if(!quickPass(p))continue;
  let miss=null,bad=0;
  for(const f of fns){if(!f.fn(p)){bad++;miss=f.k;if(bad>1)break}}
  if(bad>1)continue;
  if(!bad)total++;
  for(const k in facetDefs){
   if(bad&&miss!=='fc:'+k)continue;
   const m=counts[k];for(const v of valuesOf(p,k))m.set(v,(m.get(v)||0)+1)
  }
 }
 return {counts,total}
}
let fxTimer=0;
function updateFilterCounts(){
 const A=cleanFilter(readFilterForm()),{counts,total}=facetCounts(compileFilter(A));
 $('#fxCount').textContent=total.toLocaleString()+' 枚が該当'+(S.next?'（読み込み中）':'');
 for(const el of $$('#fx label[data-fk]')){
  const n=counts[el.dataset.fk].get(el.dataset.fv)||0;
  el.querySelector('small').textContent=n.toLocaleString();
  el.classList.toggle('zero',!n&&!el.querySelector('input').checked)
 }
}
async function openFilterDialog(){
 const A=S.adv||{},items=S.items;
 const all={};for(const k in facetDefs)all[k]=new Map();
 const ext={};for(const k in rangeDefs)ext[k]=[Infinity,-Infinity];
 for(const p of items){
  for(const k in facetDefs){const m=all[k];for(const v of valuesOf(p,k))m.set(v,(m.get(v)||0)+1)}
  for(const k in rangeDefs){const v=rangeDefs[k].get(p);if(v!=null&&isFinite(v)){const e=ext[k];if(v<e[0])e[0]=v;if(v>e[1])e[1]=v}}
 }
 const facet=k=>{
  const d=facetDefs[k],m=all[k],c=A.fc?.[k],chosen=new Set(c?.sel||[]);
  let vals=d.fixed?d.fixed.map(String).filter(v=>m.has(v)||chosen.has(v)):[...m.keys()].filter(v=>v!==NONE);
  if(!d.fixed){
   if(d.order==='asc')vals.sort((a,b)=>a-b);
   else if(d.order==='desc')vals.sort((a,b)=>b-a);
   else vals.sort((a,b)=>m.get(b)-m.get(a)||a.localeCompare(b,'ja',{numeric:true}));
   if(m.has(NONE))vals.push(NONE)
  }
  for(const v of chosen)if(!vals.includes(v))vals.push(v);
  if(!d.fixed&&!vals.some(v=>v!==NONE))return '';
  vals=vals.slice(0,3000);
  return `<div class="facet"><h4><span>${esc(d.label)}</span><span class="opts">${d.multi?`<label title="選んだものをすべて含む写真"><input type="checkbox" data-fcall="${k}" ${c?.all?'checked':''}>すべて</label>`:''}<label title="選んだもの以外を表示"><input type="checkbox" data-fcnot="${k}" ${c?.not?'checked':''}>以外</label></span></h4>
  ${vals.length>10?`<input type="search" class="fxFind" data-fsearch="${k}" placeholder="${esc(d.label)}を検索" aria-label="${esc(d.label)}を検索">`:''}
  <div class="vals">${vals.map(v=>`<label data-fk="${k}" data-fv="${esc(v)}"><input type="checkbox" data-fc="${k}" value="${esc(v)}" ${chosen.has(v)?'checked':''}><span>${esc(facetName(k,v))}</span><small></small></label>`).join('')}</div></div>`
 };
 const range=k=>{
  const d=rangeDefs[k],[lo,hi]=ext[k],r=A.rg?.[k]||[null,null];
  if(lo===Infinity)return '';
  const show=v=>v==null?'':d.text?d.show(v):+(+v).toFixed(2);
  const ph=i=>d.text?(i?d.show(hi):d.show(lo)):String(+(i?hi:lo).toFixed(2));
  const input=i=>`<input ${d.text?'type="text"':`type="number" step="${d.step}"`} data-rg="${k}" data-end="${i}" value="${esc(show(r[i]))}" placeholder="${esc(ph(i))}" aria-label="${esc(d.label)}の${i?'上限':'下限'}">`;
  return `<div class="facet"><h4><span>${esc(d.label)}</span>${d.hint?`<span class="opts">${esc(d.hint)}</span>`:''}</h4><div class="range">${input(0)}<span>〜</span>${input(1)}</div>
  <p class="note small">範囲 ${esc(d.show?d.show(+lo.toFixed(2)):lo)} 〜 ${esc(d.show?d.show(+hi.toFixed(2)):hi)}${d.wrap?'　22〜4 のように夜をまたげます':''}</p></div>`
 };
 const tri=k=>{
  const d=triDefs[k];
  if(k==='flash'&&!items.some(p=>typeof p.f?.flash==='boolean'))return '';
  return `<div class="facet"><h4><span>${esc(d.label)}</span></h4><select data-tri="${k}" aria-label="${esc(d.label)}">${options([[0,'指定なし'],[1,d.names[0]],[2,d.names[1]]],A.tri?.[k]||0)}</select></div>`
 };
 const section=(title,parts,open)=>{
  const body=parts.join('');
  return `<details ${open?'open':''}><summary>${esc(title)}</summary>${body?`<div class="fxGrid">${body}</div>`:'<p class="note">この写真の情報には含まれていません。</p>'}</details>`
 };
 const active=new Set(advChips(A).map(([k])=>k.split(':')[1]||k));
 const any=(...keys)=>keys.some(k=>active.has(k));
 let tagHtml='';
 if(S.source==='cloud'){
  if(!S.tags)try{S.tags=await api('tags')}catch{S.tags=null}
  tagHtml=`<div class="facet"><h4><span>アルバム</span></h4><label class="line"><input type="checkbox" id="fxNoAlbum" ${A.noAlbum?'checked':''} ${S.album?'disabled':''}>どのアルバムにも入っていない写真</label></div>
  <div class="facet"><h4><span>Immich のタグ</span></h4>${S.tags?.length?`<select id="fxTag" aria-label="Immich のタグ">${options([['','指定なし'],...S.tags.map(t=>[t.id,t.name])],A.tag||'')}</select>`:`<p class="note small">${S.tags?'タグがありません。':'タグの一覧には API キーの tag.read 権限が必要です。'}</p>`}</div>`
 }
 const html=`<div id="fx" class="fx">
 <div class="fxTop"><input type="text" id="fxText" value="${esc(A.text||'')}" placeholder="テキストで絞り込み（-語 で除外）" aria-label="テキストで絞り込み">
 <select id="fxTextField" aria-label="検索する項目">${options(Object.entries(textFields),A.textField||'all')}</select>
 <select id="fxTextMode" aria-label="一致の方法">${options(Object.entries(textModes),A.textMode||'all')}</select>
 <b id="fxCount" class="count" aria-live="polite"></b></div>
 ${section('属性',[facet('fmt'),facet('rating'),facet('flag'),facet('label'),facet('orient'),tri('edited'),tri('fav')],true)}
 ${section('カメラとレンズ',[facet('make'),facet('cam'),facet('lens')],true)}
 ${section('撮影設定',[range('iso'),range('ap'),range('fl'),range('ss'),range('ev'),tri('flash')],true)}
 ${section('撮影日時',[`<div class="facet"><h4><span>期間</span></h4><div class="range"><input type="date" id="fxFrom" value="${esc(A.from||'')}" aria-label="開始日"><span>〜</span><input type="date" id="fxTo" value="${esc(A.to||'')}" aria-label="終了日"></div></div>`,facet('year'),facet('month'),facet('wday'),range('hour')],any('date','year','month','wday','hour'))}
 ${section('場所',[facet('country'),facet('state'),facet('city'),tri('gps')],any('country','state','city','gps'))}
 ${section('人物とキーワード',[facet('people'),facet('kw')],any('people','kw'))}
 ${section('画像サイズ',[range('mp'),range('mb')],any('mp','mb'))}
 ${S.source==='cloud'?section('Immich',[tagHtml],any('noAlbum','tag')):''}
 <details><summary>保存した条件（スマートコレクション）</summary><div id="fxPresets">${presetList()}</div>
 <div class="row fxSave"><input type="text" id="fxPresetName" maxlength="80" placeholder="名前を付けて今の条件を保存" aria-label="保存する名前">${btn('savePreset','save','今の条件を保存',false,'保存')}</div>
 <p class="note small">上のクイックフィルター（RAW、評価、フラグなど）も一緒に保存されます。</p></details>
 <div class="row fxFoot">${btn('advReset','rotate-ccw','詳細条件をすべて解除',false,'詳細条件を解除')}</div>
 </div>`;
 modal('詳細フィルター',html,'適用',async()=>{await applyAdv(readFilterForm())});
 dialog.classList.add('fxWide');
 dialog.addEventListener('close',()=>dialog.classList.remove('fxWide'),{once:true});
 const fx=$('#fx');
 fx.addEventListener('input',e=>{
  const find=e.target.dataset.fsearch;
  if(find!==undefined){
   const q=e.target.value.trim().toLowerCase();
   for(const el of fx.querySelectorAll(`label[data-fk="${find}"]`))el.hidden=!!q&&!el.textContent.toLowerCase().includes(q);
   return
  }
  if(e.target.id==='fxPresetName')return;
  clearTimeout(fxTimer);fxTimer=setTimeout(updateFilterCounts,140)
 });
 fx.addEventListener('change',e=>{if(e.target.matches('select,input[type=checkbox],input[type=date]')){clearTimeout(fxTimer);updateFilterCounts()}});
 $('#fxPresetName').addEventListener('keydown',e=>{if(e.key==='Enter'){e.preventDefault();savePreset()}});
 updateFilterCounts()
}
function resetFilterForm(){
 for(const el of $$('#fx input[type=checkbox]'))el.checked=false;
 for(const el of $$('#fx input[type=number],#fx input[type=date],#fx input[data-rg],#fx .fxFind,#fxText'))el.value='';
 for(const el of $$('#fx select[data-tri],#fxTag'))el.value=el.id==='fxTag'?'':'0';
 for(const el of $$('#fx label[data-fk]'))el.hidden=false;
 updateFilterCounts()
}
