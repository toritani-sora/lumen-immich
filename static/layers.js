"use strict";
// The layer tool: the list with its groups, each kind's settings, layer
// styles, "blend if" and the mask parts. Effects, blend modes and styles come
// from effects.json, which the engine and the native app read too.
let FX={blends:[['normal','通常']],groups:[],effects:[],styles:[]};
fetch('/static/effects.json').then(r=>r.json()).then(v=>{FX=v;if(S.tool==='mask')drawPanel()}).catch(()=>{});
const MAX_LAYERS=60;
const layerKinds=[['adjust','sliders-horizontal','調整レイヤー'],['effect','wand-sparkles','フィルター・色調補正'],['fill','palette','塗りつぶし'],['image','image','画像レイヤー'],['group','folder','グループ']];
const partOps={add:['plus','追加'],subtract:['minus','除外'],intersect:['squares-intersect','交差']};
const curLayer=()=>S.s.layers?.[S.layer];
// A piece cut out of the photo itself keeps its outline with the piece.
const ownPhoto=l=>l?.kind==='image'&&l.image?.asset==='@base';
const maskOf=l=>ownPhoto(l)?l.image.cut:l?.mask;
const setMask=(l,m)=>{if(!ownPhoto(l))l.mask=m;else if(m)l.image.cut=m;else delete l.image.cut};
const curPart=()=>maskOf(curLayer())?.parts?.[S.mask];
const effectOf=type=>FX.effects.find(e=>e.id===type);
const layerName=(l,i)=>l.name||(l.kind==='effect'&&effectOf(l.effect?.type)?.name)||(l.kind==='text'&&l.text?.text?.trim().split('\n')[0].slice(0,24))||(layerKinds.find(k=>k[0]===(ownPhoto(l)?'cut':l.kind))?.[2]||'レイヤー')+' '+(i+1);
const layerId=()=>'l'+Date.now().toString(36)+Math.floor(Math.random()*1296).toString(36);
const isGroup=id=>!!id&&!!S.s.layers?.some(l=>l.kind==='group'&&l.id===id);
const parentOf=l=>isGroup(l.parent)&&l.parent!==l.id?l.parent:undefined;
const siblings=(layers,l)=>layers.map((v,i)=>i).filter(i=>parentOf(layers[i])===parentOf(l));
// A group and all layers inside it, as indexes.
function insideOf(layers,i){
 const ids=new Set([layers[i].id]),found=new Set([i]);
 if(layers[i].kind!=='group')return found;
 for(let more=true;more;){
  more=false;
  layers.forEach((l,k)=>{if(!found.has(k)&&l.parent&&ids.has(l.parent)){found.add(k);if(l.kind==='group')ids.add(l.id);more=true}})
 }
 return found
}

// ---- Values: "effect.radius", "style.shadow.size", "part.center" …
// Tool settings live outside the photo; everything else belongs to a layer.
function layerPath(path){
 const names=path.split('.'),key=names.pop(),root=names.shift(),l=curLayer(),own=drawRoot(root,l);
 let at=own;
 if(own===undefined){
  if(!l)return {};
  if(root==='layer')at=l;
  else if(root==='lmask'){if(!maskOf(l))setMask(l,{});at=maskOf(l)}
  else if(root==='part')at=curPart();
  else at=l[root]??={}
 }
 for(const name of names)at=at&&(at[name]??={});
 return {at,key}
}
const lay=(path,name,min,max,step,def,parent,gradient='')=>slider(path.slice(path.lastIndexOf('.')+1),name,min,max,step,def,gradient,parent,path);
const layCheck=(path,name,on)=>`<label class="check"><input type="checkbox" data-lay="${path}" data-name="${esc(name)}" ${on?'checked':''}>${esc(name)}</label>`;
const laySelect=(path,name,list,value)=>`<label class="field">${esc(name)}<select data-lay="${path}" data-name="${esc(name)}">${options(list,value)}</select></label>`;
const layColor=(path,name,value)=>`<label class="field">${esc(name)}<input type="color" data-lay="${path}" data-name="${esc(name)}" value="${esc(value)}"></label>`;
// One control of a catalogue. `at` holds its value, `n` is the page whose
// default counts.
const paramKey=p=>Array.isArray(p)?p[0]:p.key;
const paramDef=(p,n=0)=>Array.isArray(p)?Array.isArray(p[5])?p[5][n]:p[5]:p.def??p.color??p.flag;
function paramShown(p,at,list){
 if(!p.when)return true;
 const [key,...ok]=p.when,v=at[key]??(key==='type'&&at.color2?'linear':paramDef(list.find(q=>paramKey(q)===key)||[]));
 return ok.includes(v)
}
function oneParam(p,at,section,prefix='',n=0){
 const key=prefix+paramKey(p),path=section+'.'+key,v=at[key]??paramDef(p,n);
 if(Array.isArray(p))return lay(path,p[1],p[2],p[3],p[4],paramDef(p,n),at);
 if(p.range)return lay(path,p.name,...p.range,p.def,at);
 if(p.choices)return laySelect(path,p.name,p.choices==='blends'?FX.blends:p.choices,v);
 if(p.color)return layColor(path,p.name,v);
 if(p.photo)return `<div class="row"><span class="flex small ellipsis">${esc(at.assetName||(at.asset?'選択した写真':p.name))}</span>${btn('layerImage','image','写真を選択',false,'選択')}</div>`;
 return layCheck(path,p.name,v)
}
const params=(list,at,section)=>(list||[]).filter(p=>paramShown(p,at,list)).map(p=>oneParam(p,at,section)).join('');
// The controls of one catalogue entry. `at` holds its values.
function catalogControls(entry,at,section){
 const pages=entry.pages,page=pages?(pages.some(p=>p[0]===S.fxPage)?S.fxPage:pages[0][0]):'',n=pages?pages.findIndex(p=>p[0]===page):0;
 const tabs=pages?`<div class="fxPages">${pages.map(([id,name])=>btn('fxPage',null,name,id===page,name,id)).join('')}</div>`:'';
 return tabs+entry.params.map(p=>oneParam(p,at,section,page?page+'_':'',n)).join('')+(entry.common||[]).map(p=>oneParam(p,at,section)).join('')
}

// ---- The panel
const fold=(id,name,body,mark='')=>`<details class="group fold" data-sec="${id}" ${S.sections.has(id)?'open':''}><summary>${ico('chevron-right','arrow')}${esc(name)}${mark?`<span class="small foldMark">${esc(mark)}</span>`:''}</summary><div class="body">${body}</div></details>`;
function layerList(layers,parent,depth){
 return layers.map((v,i)=>i).filter(i=>parentOf(layers[i])===parent).reverse().map(i=>{
  const v=layers[i],group=v.kind==='group',closed=group&&v.closed;
  const icon=group?(closed?'folder':'folder-open'):v.locked?'lock':layerKinds.find(k=>k[0]===(ownPhoto(v)?'cut':v.kind))?.[1]||'layers';
  return `<div class="row layerRow" style="--in:${Math.min(depth,6)}${v.label?';--mark:'+DRAW.labels[v.label-1]?.[0]:''}">${btn('layerToggle',v.hidden?'eye-off':'eye','表示切り替え',false,'',i)}${group?btn('layerFold',closed?'chevron-right':'chevron-down',closed?'グループを開く':'グループを閉じる',false,'',i,'fold'):v.clip?`<span class="clipMark" title="下のレイヤーでクリッピング">${ico('arrow-down')}</span>`:''}${btn('layerSelect',icon,'レイヤーを選択',i===S.layer,layerName(v,i),i,'item flex ellipsis')}${btn('layerUp','arrow-up','上へ',false,'',i)}${btn('layerDown','arrow-down','下へ',false,'',i)}</div>`+(group&&!closed&&depth<8?layerList(layers,v.id,depth+1):'')
 }).join('')
}
function maskPanel(){
 const layers=S.s.layers||[],l=layers[S.layer],list=layerList(layers,undefined,0);
 const add=`<div class="maskgrid">${layerKinds.map(([k,i,n])=>btn('layerAdd',i,n,false,n,k)).join('')}</div>`;
 if(S.fxPick)return effectPicker();
 if(!l||S.addLayer)return title('新規レイヤー',l?btn('layerClose','x','戻る'):'')+`<div class="body">${list}${list?'<hr>':''}${add}<p class="note">調整レイヤーで部分的な補正、フィルターでぼかしや絵画調などの加工、塗りつぶしで色やグラデーション、画像レイヤーで別の写真を重ねます。「描画と修復」にはコピースタンプや赤目修正、「ゆがみと変形」には顔の調整もあります。文字、図形、ブラシで描いたものも、すべて後から変えられます。</p></div>${compsPart()}`;
 if(S.addMask)return title('マスクの部品を追加',btn('maskClose','x','戻る'))+`<div class="body">${maskTiles()}</div>`;
 const group=l.kind==='group',own=insideOf(layers,S.layer);
 const groups=layers.filter((g,i)=>g.kind==='group'&&!own.has(i)).map(g=>[g.id,layerName(g,layers.indexOf(g))]);
 const first=siblings(layers,l)[0]===S.layer;
 const blends=[...(group?[['pass','通過']]:[]),...FX.blends];
 const head=`<div class="row"><input type="text" class="flex" data-layer-name data-of="${fieldOf()}" value="${esc(l.name||'')}" placeholder="${esc(layerName(l,S.layer))}" aria-label="レイヤー名">${btn('layerGroup','folder-plus','グループ化',false,'',S.layer)}${group?btn('layerUngroup','folder-open','グループを解除',false,'',S.layer):''}${btn('layerLock',l.locked?'lock':'lock-open',l.locked?'ロックを解除':'ロック',!!l.locked)}${btn('layerDuplicate','copy','複製',false,'',S.layer)}${btn('layerRemove','trash-2','削除',false,'',S.layer)}</div>
 ${laySelect('layer.blend','描画モード',blends,l.blend||(group?'pass':'normal'))}${lay('layer.opacity','不透明度',0,100,1,100,l)}${group?'':lay('layer.fillOpacity','塗りの不透明度',0,100,1,100,l)}
 ${first?'':layCheck('layer.clip','下のレイヤーでクリッピング',l.clip)}${groups.length?laySelect('layer.parent','グループ',[['','なし'],...groups],parentOf(l)||''):''}`;
 return title('レイヤー',btn('layerNew','plus','新規レイヤー',false,'新規'))+`<div class="body">${list}<hr>${head}<hr>${targetRow(l)}<div class="layerContent">${layerBody(l)}</div></div>${layerFolds(l)}${placeFold(l)}${stylePart(l)}${blendIfPart(l)}<div class="body">${maskSection(l)}</div>${compsPart()}`
}
function effectPicker(){
 const q=(S.fxQuery||'').trim().toLowerCase();
 const show=e=>!q||e.name.toLowerCase().includes(q)||e.id.includes(q);
 const cards=FX.groups.map(([id,name])=>{
  const list=FX.effects.filter(e=>e.group===id&&show(e));
  if(!list.length)return '';
  const grid=`<div class="fxgrid">${list.map(e=>`<button data-do="fxChoose" data-v="${e.id}" title="${esc(e.name)}" class="${curLayer()?.effect?.type===e.id&&S.fxPick==='change'?'on':''}"><img alt="" loading="lazy" src="/api/effect/${encodeURIComponent(S.photo.id)}?type=${e.id}"><span>${esc(e.name)}</span></button>`).join('')}</div>`;
  return q?`<h3>${esc(name)}</h3>${grid}`:fold('fx-'+id,name,grid,list.length+' 種')
 }).join('');
 return title('フィルターを選択',btn('fxClose','x','戻る'))+`<div class="body"><input type="search" id="fxQuery" value="${esc(S.fxQuery||'')}" placeholder="名前で探す" aria-label="フィルターを探す"></div>${q?`<div class="body" id="fxCards">${cards||'<p class="note">見つかりません。</p>'}</div>`:`<div id="fxCards">${cards}</div>`}`
}
function layerBody(l){
 if(l.kind==='group'){
  const n=insideOf(S.s.layers,S.layer).size-1;
  return `<h3>グループ</h3><p class="note">${n?n+' 枚のレイヤーが入っています。':'まだ空です。レイヤーを選び、「グループ」でここに入れます。'}描画モードが「通過」なら中のレイヤーを順に重ね、それ以外なら全体を 1 枚として重ねます。</p>`
 }
 if(l.kind==='effect'){
  const e=l.effect??={},entry=effectOf(e.type);
  const head=`<div class="between"><h3 class="ellipsis">${esc(entry?.name||'フィルター')}</h3>${btn('fxChange','refresh-cw','別のフィルターに変更',false,'変更')}</div>`;
  if(!entry)return head;
  return head+(entry.point?btn('fxPoint','crosshair','写真をクリックして位置を指定',S.fxPoint,'写真上で位置を指定','','outline'):'')+catalogControls(entry,e,'effect')+
   (entry.params.length?btn('fxReset','rotate-ccw','このフィルターを初期値に戻す',false,'初期値に戻す'):'<p class="note">設定はありません。強さは不透明度で変えられます。</p>')
 }
 const drawn=drawBody(l);
 if(drawn!==null)return drawn;
 const a=l.adjust??={},s=(k,n,min=-100,max=100,step=1)=>lay('adjust.'+k,n,min,max,step,0,a);
 return `<h3>調整</h3>${s('exposure','露光量',-5,5,.01)}${s('contrast','コントラスト')}${s('highlights','ハイライト')}${s('shadows','シャドウ')}${s('whites','白レベル')}${s('blacks','黒レベル')}${s('temp','色温度')}${s('tint','色かぶり補正')}${s('vibrance','自然な彩度')}${s('saturation','彩度')}${s('glow','光彩',0,100)}`
}
function stylePart(l){
 const on=FX.styles.filter(s=>l.style?.[s.id]&&!l.style[s.id].off);
 const body=FX.styles.map(s=>{
  const v=l.style?.[s.id],shown=v&&!v.off;
  return `<label class="check"><input type="checkbox" data-style="${s.id}" ${shown?'checked':''}>${esc(s.name)}</label>${shown?`<div class="styleBox">${catalogControls(s,v,'style.'+s.id)}</div>`:''}`
 }).join('');
 return FX.styles.length?fold('layer-style','レイヤー効果',body+'<p class="note">マスクや画像の輪郭に沿って、影や縁取りを付けます。</p>',on.map(s=>s.name).join('、')):''
}
function blendIfPart(l){
 const v=l.blendIf,s=(k,n,def)=>lay('blendIf.'+k,n,0,255,1,def,v);
 const body=`<label class="check"><input type="checkbox" data-blend-if ${v?'checked':''}>明るさで表示する範囲を限定</label>`+(v?
  laySelect('blendIf.channel','チャンネル',[['gray','グレー'],['red','レッド'],['green','グリーン'],['blue','ブルー']],v.channel||'gray')+
  s('thisLow','このレイヤー：暗い側',0)+s('thisHigh','このレイヤー：明るい側',255)+s('underLow','下のレイヤー：暗い側',0)+s('underHigh','下のレイヤー：明るい側',255)+s('soft','なじませ',20):'');
 return fold('layer-if','ブレンド条件',body,v?'使用中':'')
}

// ---- Masks
const maskTiles=()=>{
 const tiles=items=>`<div class="maskgrid">${items.map(([k,i,n])=>btn('maskAdd',i,n,false,n,k)).join('')}</div>`;
 return tiles(maskTypes.slice(0,7))+'<hr><h3>形とチャンネル</h3>'+tiles(DRAW.parts.filter(p=>p[0]!=='saved'))+(S.s.selections?.length?'<hr><h3>保存した選択範囲</h3><div class="maskgrid">'+S.s.selections.map(v=>btn('maskSaved','bookmark',v.name||'選択範囲',false,v.name||'選択範囲',v.id)).join('')+'</div>':'')+'<hr><h3>選択ツール</h3>'+tiles(selectKinds)+'<hr><h3>AI 自動選択</h3>'+tiles(sceneKinds)
};
const colorRanges=[['sample','クリックした色'],['reds','レッド系'],['yellows','イエロー系'],['greens','グリーン系'],['cyans','シアン系'],['blues','ブルー系'],['magentas','マゼンタ系'],['highlights','ハイライト'],['midtones','中間調'],['shadows','シャドウ'],['skin','スキントーン']];
const outlined=['rect','ellipse','lasso','polygon','magnetic'];
function maskSection(l){
 const mask=maskOf(l)||{},parts=mask.parts||[],m=parts[S.mask],own=ownPhoto(l);
 const rows=parts.map((v,i)=>`<div class="row">${btn('partOp',partOps[v.op||'add'][0],partOps[v.op||'add'][1]+'（クリックで切り替え）',false,partOps[v.op||'add'][1],i)}${btn('maskSelect',v.hidden?'eye-off':'circle-dashed','部品を選択',i===S.mask,partName(v),i,'item flex')}${btn('maskToggle',v.hidden?'eye-off':'eye','表示切り替え',false,'',i)}${btn('maskRemove','trash-2','削除',false,'',i)}</div>`).join('');
 const whole=parts.length?lay('lmask.density','マスクの濃度',0,100,1,100,mask)+lay('lmask.grow','縮小 − 拡張',-100,100,1,0,mask)+lay('lmask.smooth','輪郭を滑らかに',0,100,1,0,mask)+lay('lmask.feather','境界をぼかす',0,100,1,0,mask)+lay('lmask.border','境界線だけにする（幅）',0,100,1,0,mask)+(l.kind==='image'?lay('lmask.clean','縁に残った背景の色を消す',0,100,1,0,mask):''):'';
 const top=`<div class="between"><h3>${own?'切り抜く範囲':'マスク'}</h3>${btn('maskNew','plus','マスクの部品を追加',false,'部品を追加')}</div>${rows||`<p class="note">${own?'写真全体を写しています。':'マスクがないため、写真全体にかかります。'}</p>`}
 <div class="between">${btn('inspect','eye','マスク範囲を表示',S.inspect,'範囲を表示')}${btn('maskInvert','contrast','反転',!!mask.invert,'反転')}${parts.length?btn('maskStore','bookmark','この範囲を保存し、ほかのレイヤーでも使う',false,'保存'):''}</div>${whole}`;
 if(!m)return top;
 const range=['depth','luma'].includes(m.kind),round=outlined.includes(m.kind);
 const slide=(key,n,min=-100,max=100,step=1,def=0)=>lay('part.'+key,n,min,max,step,def,m);
 const tolerance={wand:'許容値',quick:'許容値',color:'許容量',focus:'焦点の範囲',magnetic:'吸着の強さ'}[m.kind];
 const drawn=drawPart(m);
 if(drawn!==null)return top+'<hr>'+drawn;
 return top+`<hr>
 ${m.kind==='brush'||m.kind==='quick'?brushControls():''}
 ${selectNote(m)}
 ${m.kind==='color'?laySelect('part.range','色域',colorRanges,m.range||'sample'):''}
 ${m.kind==='rect'?laySelect('part.line','形',[['','長方形'],['row','1 行（横一線）'],['column','1 列（縦一線）']],m.line||''):''}
 ${tolerance?slide('tolerance',tolerance,0,100,1,25):''}
 ${m.kind==='wand'?layCheck('part.contiguous','隣接する範囲のみ',m.contiguous!==false):''}
 ${m.kind==='polygon'?`<div class="row">${btn('polyUndo','undo-2','最後の点を取り消す',false,'1 点戻す')}${btn('polyNew','rotate-ccw','描き直す',false,'描き直す')}</div>`:''}
 ${range?slide('center',m.kind==='depth'?'距離（遠 → 近）':'輝度',0,100,1,55):''}
 ${m.kind==='linear'?slide('angle','角度',-180,180):''}
 ${['radial','linear'].includes(m.kind)?'<p class="note">写真上でドラッグして位置と大きさを指定します。</p>':''}
 ${['radial','linear','depth','luma'].includes(m.kind)?slide('r',range?'範囲':'サイズ',.01,1,.01,.28):''}
 ${!['subject','background','linear','wand','quick','object','color','focus'].includes(m.kind)?slide('feather','ぼかし',round?0:1,100,1,round?10:50):''}
 ${slide('refine','境界を調整',0,100,1,0)}`
}
function selectNote(m){
 const notes={rect:'写真上でドラッグして範囲を囲みます。',ellipse:'写真上でドラッグして、楕円で範囲を囲みます。',lasso:'写真上でドラッグして範囲をなぞります。',polygon:'写真を順にクリックして多角形で囲みます。最初の点をもう一度クリックすると閉じます。',magnetic:'輪郭をおおまかになぞると、近くの境目に吸い付きます。',wand:'選びたい色をクリックします。',color:(m.range||'sample')==='sample'?'写真をクリックした色に近い範囲を、写真全体から選びます。':'',focus:'ピントが合っている範囲を選びます。',quick:'選びたい部分をなぞると、似た色の範囲に広がります。',object:'選びたい物をドラッグで囲むと、AI がその中の物を選びます。'};
 return notes[m.kind]?`<p class="note">${notes[m.kind]}</p>`:''
}

// ---- Changes from the panel's fields. True when the field belongs here.
// A field that is replaced while it has the focus still reports its last
// change, when another layer may already be the chosen one.
const fieldOf=()=>`${curLayer()?.id||''}/${S.mask}`;
function layerInput(el,done){
 if(el.dataset.of!==undefined&&el.dataset.of!==fieldOf())return true;
 const l=curLayer();
 if(el.id==='fxQuery'){
  S.fxQuery=el.value;
  if(!done){
   // Only the cards are drawn again, so typing goes on.
   const next=document.createElement('template');next.innerHTML=effectPicker();
   $('#fxCards').replaceWith(next.content.querySelector('#fxCards'))
  }
  return true
 }
 const d=el.dataset;
 if(drawInput(el,done))return true;
 if(d.lay){
  if(!done&&el.type!=='color'&&el.tagName!=='TEXTAREA')return true;
  const {at,key}=layerPath(d.lay);if(!at)return true;
  let v=el.type==='checkbox'?el.checked:el.value;
  if(uiValues.has(at)){at[key]=v;keepTools(at,key);if(done)drawPanel();return true}
  // Photoshop's idea of a clean file: what equals the default is not stored.
  if(d.lay==='layer.parent'&&!v||d.lay==='layer.clip'&&!v||d.lay==='image.flip'&&!v||d.lay==='image.pick'&&!v||d.lay==='part.line'&&!v)v=undefined;
  if(d.lay==='layer.label')v=+v||undefined;
  if(v===undefined)delete at[key];else at[key]=v;
  if(done)commit(d.name||'レイヤー',null,true);else schedule(0,false,true);
  return true
 }
 if(!done||!l)return false;
 if(d.layerName!==undefined){l.name=el.value.trim().slice(0,80);if(!l.name)delete l.name;commit('レイヤー名',null,true);return true}
 if(d.style){
  const all=l.style??={},v=all[d.style];
  if(!el.checked)v.off=true;else if(v)delete v.off;else all[d.style]={};
  S.sections.add('layer-style');commit('レイヤー効果',null,true);return true
 }
 if(d.blendIf!==undefined){if(el.checked)l.blendIf={};else delete l.blendIf;S.sections.add('layer-if');commit('ブレンド条件',null,true);return true}
 return false
}

// ---- Buttons. True when the button belongs to the layer tool.
function layerAction(id,v){
 if(drawAction(id,v))return true;
 const s=S.s,i=+v,layers=copy(s.layers||[]),l=layers[S.layer];
 const put=(name,list=layers)=>patch({layers:list.length?list:undefined},name);
 const full=()=>{if(layers.length>=MAX_LAYERS)throw Error(`レイヤーは ${MAX_LAYERS} 枚まで作成できます。`)};
 // A new layer goes above the selected one, or into the selected group.
 const place=layer=>{
  full();
  if(l?.kind==='group'){layer.parent=l.id;layers.push(layer);S.layer=layers.length-1;return}
  if(l&&parentOf(l))layer.parent=l.parent;
  const at=l?S.layer+1:layers.length;
  layers.splice(at,0,layer);S.layer=at
 };
 switch(id){
 case 'layerNew':S.addLayer=true;drawPanel();break;
 case 'layerClose':S.addLayer=false;drawPanel();break;
 case 'layerAdd':{
  full();
  if(v==='effect'){S.fxPick='new';S.fxQuery='';drawPanel();editor.scrollTop=0;break}
  const layer={id:layerId(),kind:v,opacity:100,blend:v==='group'?'pass':'normal',mask:null};
  if(v==='adjust')layer.adjust={};else if(v==='fill')layer.fill={color:'#203060'};else if(v==='image')layer.image={};
  else startLayer(layer,l);
  place(layer);S.mask=0;S.addLayer=S.inspect=false;rest();S.editMask=false;S.shapeDraw=v==='shape';
  put('レイヤーの追加');if(v==='image')pickLayerImage();else if(v==='text')$('[data-lay="text.text"]')?.select();
  // The phone's panel is short: go to what the new layer is made of.
  if(document.documentElement.classList.contains('phone'))$('.layerContent')?.scrollIntoView();break
 }
 case 'fxClose':S.fxPick='';drawPanel();break;
 case 'fxChange':S.fxPick='change';S.fxQuery='';drawPanel();editor.scrollTop=0;break;
 case 'fxChoose':{
  const entry=effectOf(v),wants=entry?.params.some(p=>p.photo),change=S.fxPick==='change'&&l?.kind==='effect';
  if(!entry)break;
  if(change)l.effect={type:v};
  else{place({id:layerId(),kind:'effect',effect:{type:v},opacity:100,blend:'normal',mask:null});S.mask=0}
  S.fxPick='';S.addLayer=S.fxPoint=S.inspect=false;S.fxPage='';
  put(entry.name);if(wants)pickLayerImage();break
 }
 case 'fxPage':S.fxPage=v;drawPanel();break;
 case 'fxReset':if(l?.effect){const {type,asset,assetName}=l.effect;l.effect={type,...(asset?{asset,assetName}:{})};put('フィルターを初期化')}break;
 case 'fxPoint':S.fxPoint=!S.fxPoint;drawPanel();if(S.fxPoint)toast('写真をクリックまたはドラッグして位置を決めてください');break;
 case 'layerSelect':S.layer=i;S.mask=0;S.poly=null;S.addLayer=S.addMask=S.fxPoint=S.inspect=false;rest();drawPanel();drawOverlay();schedule(0);break;
 case 'layerFold':if(layers[i]){if(layers[i].closed)delete layers[i].closed;else layers[i].closed=true;put('グループ')}break;
 case 'layerToggle':if(layers[i]){layers[i].hidden=!layers[i].hidden;put('レイヤーの表示')}break;
 case 'layerRemove':{
  if(!layers[i])break;
  if(layers[i].locked)throw Error('ロックされています。先にロックを解除してください。');
  const gone=insideOf(layers,i),rest=layers.filter((_,k)=>!gone.has(k));
  S.layer=Math.max(0,Math.min(S.layer,rest.length-1));S.mask=0;put('レイヤーの削除',rest);break
 }
 case 'layerDuplicate':{
  if(!layers[i])break;
  const old=[...insideOf(layers,i)].sort((a,b)=>a-b),ids=new Map(old.map(k=>[layers[k].id,layerId()+k]));
  if(layers.length+old.length>MAX_LAYERS)throw Error(`レイヤーは ${MAX_LAYERS} 枚まで作成できます。`);
  const twins=old.map(k=>{const d=copy(layers[k]);d.id=ids.get(d.id);if(ids.has(d.parent)&&k!==i)d.parent=ids.get(d.parent);if(k===i&&d.name)d.name=d.name.slice(0,76)+' のコピー';return d});
  layers.splice(i+1,0,...twins);S.layer=i+1+old.indexOf(i);put('レイヤーの複製');break
 }
 case 'layerUp':case 'layerDown':{
  if(!layers[i])break;
  const row=siblings(layers,layers[i]),j=row[row.indexOf(i)+(id==='layerUp'?1:-1)];if(j===undefined)break;
  [layers[i],layers[j]]=[layers[j],layers[i]];if(S.layer===i)S.layer=j;else if(S.layer===j)S.layer=i;
  put('レイヤーの順番');break
 }
 case 'layerGroup':{
  if(!layers[i])break;full();
  const group={id:layerId(),kind:'group',opacity:100,blend:'pass',mask:null};
  if(parentOf(layers[i]))group.parent=layers[i].parent;
  layers[i].parent=group.id;layers.splice(i+1,0,group);S.layer=i+1;put('グループ化');break
 }
 case 'layerUngroup':{
  const g=layers[i];if(g?.kind!=='group')break;
  for(const child of layers)if(child.parent===g.id){if(g.parent)child.parent=g.parent;else delete child.parent}
  layers.splice(i,1);S.layer=Math.max(0,Math.min(i,layers.length)-1);put('グループを解除');break
 }
 case 'layerImage':pickLayerImage();break;
 case 'maskNew':S.addMask=true;drawPanel();editor.scrollTop=0;break;
 case 'maskClose':S.addMask=false;drawPanel();break;
 case 'maskAdd':{
  if(!l)break;
  const mask=maskOf(l)||{},parts=mask.parts||[];if(parts.length>=8)throw Error('マスクの部品は 8 個まで追加できます。');
  const part={kind:v,x:.5,y:.5,r:.28,strokes:[]};if(outlined.includes(v))part.feather=v==='rect'||v==='lasso'?10:0;startPart(part);if(parts.length)part.op='add';
  setMask(l,{...mask,parts:[...parts,part]});S.addMask=S.fxPoint=false;S.mask=parts.length;S.inspect=true;S.poly=null;rest();S.editMask=true;
  put('マスクの追加');break
 }
 case 'maskSelect':S.mask=i;S.poly=null;S.addMask=S.fxPoint=false;rest();S.editMask=true;drawPanel();drawOverlay();schedule(0);break;
 case 'maskInvert':if(l){setMask(l,{...maskOf(l),invert:!maskOf(l)?.invert});put('反転')}break;
 case 'maskToggle':case 'maskRemove':case 'partOp':{
  const parts=maskOf(l)?.parts;if(!parts?.[i])break;
  if(id==='maskToggle')parts[i].hidden=!parts[i].hidden;
  else if(id==='partOp'){const ops=['add','subtract','intersect'];parts[i].op=ops[(ops.indexOf(parts[i].op||'add')+1)%3]}
  else{parts.splice(i,1);S.mask=Math.max(0,Math.min(S.mask,parts.length-1));if(!parts.length&&!maskOf(l).invert)setMask(l,null)}
  put('マスク');break
 }
 case 'polyUndo':case 'polyNew':{
  const m=curPart(),pts=S.poly||m?.points||[];if(m?.kind!=='polygon')break;
  S.poly=id==='polyNew'?[]:pts.slice(0,-1);
  if(m.points&&S.poly.length<3){delete m.points;commit('多角形選択',null,true)}
  drawOverlay();break
 }
 default:return false
 }
 return true
}

// ---- On the photo
function layerPointer(e,x,y){
 const l=curLayer(),m=maskPart();
 if(S.fxPoint&&l?.kind==='effect'){
  const move=([a,b])=>{l.effect.x=+a.toFixed(3);l.effect.y=+b.toFixed(3);schedule(0,false,true)};
  move([x,y]);drag(box,e,ev=>move(localPoint(ev)),()=>commit('フィルターの位置',null,true));return true
 }
 if(drawPointer(e,x,y))return true;
 if(!m)return false;
 if(m.kind==='polygon'){
  const pts=S.poly||=[],near=pts.length>2&&Math.hypot((x-pts[0][0])*box.clientWidth,(y-pts[0][1])*box.clientHeight)<14;
  if(near){S.poly=null;m.points=pts;commit('多角形選択',null,true);drawOverlay();return true}
  if(pts.length<200)pts.push([r4(x),r4(y)]);
  drawOverlay();return true
 }
 if(m.kind==='color'){
  if((m.range||'sample')!=='sample')return false;
  m.seed=[r4(x),r4(y)];commit('色域指定',null,true);return true
 }
 return false
}
function pickLayerImage(){
 const here=S.photo,list=filtered().filter(p=>p.id!==here.id).slice(0,300);
 if(!list.length){toast('重ねられる写真がありません。ライブラリに写真を追加してください。');return}
 const slot=curLayer()?.kind==='effect'?'effect':'image',cur=curLayer()?.[slot]?.asset;
 modal(slot==='effect'?'参照する写真を選択':'重ねる写真を選択',`<p class="note">今のライブラリ表示にある写真から選びます。選んだ写真に保存してある編集を反映します。</p><div class="layerpick">${list.map(p=>`<label title="${esc(p.name)}"><input type="radio" name="layerAsset" value="${esc(p.id)}" ${p.id===cur?'checked':''}><img src="${thumb(p)}" alt="${esc(p.name)}" loading="lazy"></label>`).join('')}</div>`,'選択',async()=>{
  const id=$('input[name=layerAsset]:checked')?.value,p=list.find(x=>x.id===id);
  if(!p)throw Error('写真を選んでください。');
  if(S.photo!==here)return;
  const layers=copy(S.s.layers||[]),l=layers[S.layer];if(!l?.[slot])return;
  l[slot]={...l[slot],asset:p.id,[slot==='effect'?'assetName':'name']:String(p.name||'').slice(0,200)};
  patch({layers},slot==='effect'?'参照する写真':'画像レイヤー')
 })
}
