"use strict";
let batchUndo=null, ratingInProgress=false, peakLayer=null;
function workflowTools(){
 const count=S.selected.size;
 const more=!!S.photo;
 const linked=more&&count===1&&stackedPair(S.photo.id);
 return (batchUndo?btn('undoBatch','undo-2','直前の一括編集を取り消す',false,'一括取消','','compactLabel'):'')+
 (count>1?btn('offsetExposure','sun','露光量をまとめて加減',false,'露光量 ±','','compactLabel')+
 (clipboard?btn('pasteOptions','clipboard-paste','項目を選んで貼り付け（Ctrl+Shift+V）'):''):'')+
 (more||S.cull?btn('cull','list-checks',S.cull?'選別を終了して現像（Q）':'プレビューで選別（Q）',S.cull,S.cull?'選別中 · プレビュー':'選別','','modeButton'):'')+
 (more?btn('pairview','split-square-horizontal',linked?'RAW と JPEG を比較（N）':'別の写真と比較（N）',false,linked?'RAW + JPEG':''):'')+
 (!S.grid&&more?btn('peaking','focus','ピントの輪郭（J）',S.peaking):'')
}
function previewSource(p){
 return (!S.cull&&thumbEdits.get(p.id))||thumb(p)+'?preview=true'
}
function leaveCulling(){
 peakLayer=null;S.cull=false;S.peaking=false;S.tool='edit';S.zoom=S.x=S.y=0;
 localStorage.removeItem('lumen-preview-mode')
}
function toggleCulling(){
 if(S.cull){
  leaveCulling();box.hidden=true;setGrid(S.grid);
  return
 }
 if(!S.photo)return;
 peakLayer=null;S.cull=true;S.tool='';S.compare=0;S.inspect=S.picker=S.peaking=false;
 S.draft=null;S.stroke=null;S.zoom=S.x=S.y=0;renderSeq++;clearTimeout(renderTimer);busy();
 localStorage.setItem('lumen-preview-mode','1');
 box.hidden=true;setGrid(0);
 toast(pocket?'プレビューで選別　下の「編集」で現像へ':'プレビューで選別　 J で輪郭、E で編集',3400)
}
function togglePeaking(){
 if(!S.photo)return;
 const enabled=!S.peaking;
 if(S.grid)setGrid(0);
 if(!S.cull&&S.tool&&S.tool!=='edit')showTool('edit');
 S.compare=0;S.peaking=enabled;if(!enabled)peakLayer=null;
 if(enabled){S.clipLo=S.clipHi=false;toast('緑は明暗差の大きい輪郭です。ピントの目安に使えます。',3300)}
 if(!S.cull)drawPanel();
 drawControls();drawOverlay()
}
// Use the pixels actually shown, including preview compression. Reuse the
// overlay during panning. A call into Wasm may grow memory, invalidating views.
function drawPeaking(ctx,w,h){
 const src=preview.currentSrc||preview.src;
 if(!peakLayer||peakLayer.src!==src||peakLayer.w!==w||peakLayer.h!==h){
  const canvas=document.createElement('canvas');
  canvas.width=w;canvas.height=h;
  const c=canvas.getContext('2d');
  c.drawImage(preview,0,0,w,h);
  const frame=c.getImageData(0,0,w,h),offset=wasmPixels(frame.data).byteOffset;
  meters.peaking(w,48);
  frame.data.set(new Uint8Array(meters.memory.buffer,offset,frame.data.length));
  c.putImageData(frame,0,0);
  peakLayer={src,w,h,canvas}
 }
 ctx.drawImage(peakLayer.canvas,0,0)
}
async function refreshFilter(){
 const a=filtered(),id=a.find(p=>p.id===S.photo?.id)?.id||a[0]?.id;
 S.selected.clear();
 if(!id){selectSeq++;S.photo=null;S.undo=[];S.redo=[];S.s={};setGrid(1);return}
 if(id===S.photo?.id){S.selected.add(id);setGrid(1);return}
 S.grid=1;await choose(id,false)
}
async function rateAndMove(type,value,shift){
 if(!S.photo||ratingInProgress)return;
 const p=S.photo,list=filtered(),i=list.findIndex(x=>x.id===p.id),seq=selectSeq;
 const auto=(S.cull&&prefs.advance!==false)!==shift;
 const k={flag:'flag',rate:'rating',label:'label'}[type];
 if(type==='label'&&(value===5||value===p.marks.label))value=null;
 if(type==='flag'&&!auto&&p.marks.flag===value)value=0;
 const prev=copy(p.marks);
 ratingInProgress=true;
 try{
  try{await mark(k,value)}catch(err){p.marks=prev;if(S.photo===p){updateItem();drawControls()}throw err}
  if(p!==S.photo||seq!==selectSeq)return;
  const after=filtered(),removed=!after.some(x=>x.id===p.id);
  if(!removed&&!auto){if(S.sort==='stars')drawPhotos();return}
  let next=list[i+1];
  if(!next&&S.next){
   const prior=new Set(S.items.map(x=>x.id));
   await loadList(false,true);
   if(p!==S.photo||seq!==selectSeq)return;
   next=filtered().find(x=>!prior.has(x.id))
  }
  if(!next&&removed)next=filtered()[Math.max(i-1,0)]||filtered()[0];
  if(next){
   await choose(next.id,!S.grid);
   if(S.grid)collection.querySelector('.current')?.scrollIntoView({block:'nearest'})
  }else if(removed)await refreshFilter();
  else {drawPhotos();toast(S.next?'残りの写真を読み込み中です。少し待ってから続けてください。':'最後の写真です。')}
 }finally{ratingInProgress=false}
}

const editGroups=[
 ['露光量',['exposure']],['ライト（露光量以外）',lightKeys.slice(1)],
 ['ホワイトバランス',['tempKelvin','temp','tint']],['彩度',['saturation','vibrance']],
 ['カーブ',['curve','redCurve','greenCurve','blueCurve','paraShadows','paraDarks','paraLights','paraHighlights','paraSplitShadows','paraSplitMid','paraSplitHighlights','curveSaturation']],['プロファイル・白黒',['profile','profileAmount','bw']],
 ['カラーミキサー',Array.from({length:8},(_,i)=>['hue','sat','lum','bw'].map(k=>k+i)).flat()],
 ['ポイントカラー',['pointColors']],
 ['カラーグレーディング',['blending','balance',...Array.from({length:4},(_,i)=>['gradeHue','gradeSat','gradeLum'].map(k=>k+i)).flat()]],
 ['キャリブレーション',['calShadowsTint','calRedHue','calRedSat','calGreenHue','calGreenSat','calBlueHue','calBlueSat']],['カラーノード',['gradeGraph']],
 ['効果',['texture','clarity','dehaze','vignette','vignetteMidpoint','vignetteFeather','vignetteRoundness','vignetteHighlights','vignetteStyle','grain','grainSize','grainRoughness']],
 ['光彩',['glow','glowStyle','radius']],['シャープ',['sharpen','sharpenRadius','sharpenDetail','sharpenMasking']],
 ['ノイズ軽減',['noise','noiseDetail','noiseContrast','colorNoise','colorNoiseDetail','colorNoiseSmooth']],['ノイズ除去',['denoise']],['AI ノイズ除去',['ai']],
 ['レンズ補正',['removeCA','lensProfile','distortion','vignetting','vignettingMidpoint','caRed','caBlue','profileDistortion','profileVignetting','defringePurple','defringePurpleLow','defringePurpleHigh','defringeGreen','defringeGreenLow','defringeGreenHigh']],
 ['レンズぼかし',['blur','focus','lensBlur','bokeh','blurTransition','focusShape']],
 ['ジオメトリ',['upright','constrainCrop','vertical','horizontal','aspect','scale','offsetX','offsetY']],
 ['切り抜き・回転',['crop','turn','angle','flipX','flipY','cropQuad','contentScale','canvas']],['マスク・レイヤー',['masks','layers','selections','comps']],['修復・削除',['heal','aiHeal']]
];
function pasteDialog(){
 const ids=[...S.selected],source=copy(clipboard),p=S.photo;
 const changed=keys=>keys.some(k=>Object.hasOwn(source,k));
 modal('項目を選んで貼り付け',`<div id="pasteChooser">
  <div class="between"><span>${ids.length} 枚に適用</span><div class="row"><button type="button" id="changedOnly">変更済み</button><button type="button" id="pasteAll">すべて</button><button type="button" id="pasteNone">なし</button></div></div>
  <div class="editGroups">${editGroups.map(([name,keys],i)=>`<label><input type="checkbox" data-group="${i}" ${changed(keys)&&i<editGroups.length-3?'checked':''}>${name}${changed(keys)?'<span class="dot" title="コピー元に設定あり">●</span>':''}</label>`).join('')}</div>
  <p class="note">青い点はコピー元で設定された項目です。選んだ項目の値を初期値も含めて置き換えます。選択外の項目はそのまま残します。</p>
  <p id="pasteCount" class="small" aria-live="polite"></p></div>`,'貼り付け',async()=>{
    const checked=$$('[data-group]:checked');
    if(!checked.length)throw Error('1 項目以上選択してください。');
    const keys=checked.length===editGroups.length?null:checked.flatMap(el=>editGroups[el.dataset.group][1]);
    if(ids.length>1)return applyBatch('paste',{ids,edits:source,keys});
    const result=keys?copy(S.s):source;
    if(keys)for(const key of keys){if(Object.hasOwn(source,key))result[key]=source[key];else delete result[key]}
    await pasteSingle(p,result)
  });
 const update=()=>{
  const count=$$('[data-group]:checked').length;
  $('#pasteCount').textContent=count===editGroups.length?'すべての編集設定を置き換えます。':count+' / '+editGroups.length+' 項目を選択';
  $('#submit').disabled=count===0
 };
 const select=which=>{$$('[data-group]').forEach(el=>el.checked=which(editGroups[el.dataset.group][1]));update()};
 $('#changedOnly').onclick=()=>select(changed);$('#pasteAll').onclick=()=>select(()=>true);$('#pasteNone').onclick=()=>select(()=>false);
 $('#pasteChooser').onchange=update;update()
}
async function pasteSingle(p,edits){
 if(p!==S.photo)throw Error('写真をもう一度選んでください。');
 if(S.cull)showTool('edit');
 await setRecipe(edits,'貼り付け');
 await writeChain;drawPhotos();toast('編集設定を貼り付けました')
}
function offsetDialog(){
 const ids=[...S.selected];
 if(ids.length<2)throw Error('写真を 2 枚以上選択してください。');
 modal('露光量をまとめて加減',`<p>選択中の ${ids.length} 枚それぞれの露光量に、同じ EV 値を加えます。</p>
 <div id="offsetForm" class="between">補正量 <input type="number" id="offsetValue" min="-5" max="5" step="0.01" value="0.30" required aria-label="補正量（EV）"> EV</div>
 <input type="range" id="offsetSlider" min="-5" max="5" value="0.30" step="0.01" aria-label="露光量の増減">
 <div class="between" id="quickOffset">${[-1,-.5,-.3,.3,.5,1].map(n=>`<button type="button" data-ev="${n}">${n>0?'+':''}${n}</button>`).join('')}</div>
 <p id="evResult" class="note"></p>`,'適用',()=>applyBatch('paste',{ids,exposureDelta:+$('#offsetValue').value}));
 const val=$('#offsetValue'),range=$('#offsetSlider');
 const update=()=>{
  const was=S.s.exposure??0,n=+val.value;
  $('#evResult').textContent=`現在の写真　${was.toFixed(2)} → ${clamp(was+n,-5,5).toFixed(2)} EV　各写真の結果は ±5 EV までです。`;
  $('#submit').disabled=!n||!val.validity.valid
 };
 range.oninput=()=>{val.value=+range.value;update()};
 val.oninput=()=>{range.value=+val.value;update()};
 $$('[data-ev]').forEach(b=>b.onclick=()=>{val.value=range.value=b.dataset.ev;update()});update()
}
function canUndoBatch(){return !!batchUndo&&(S.grid||S.cull||S.undo.length===0)}
function undoBatchDialog(){
 if(!batchUndo)return;
 const {token,count}=batchUndo;
 confirmAction('一括編集を取り消す',`直前の一括編集で変更した ${count} 枚を元に戻します。その後に編集した写真が含まれる場合はすべての復元を中止します。`,'元に戻す',()=>applyBatch('paste/undo',{token}))
}
async function applyBatch(route,args){
 const active=S.photo?.id;
 await writeChain;
 const res=await api(route,{...args,active});
 if(!res.changed){toast('変更はありません');return}
 const undo=route==='paste/undo';
 batchUndo=undo?null:{token:res.token,count:res.changed};
 const changed=new Map(res.items.map(item=>[item.id,item.edited]));
 for(const item of S.items)if(changed.has(item.id)){item.edited=changed.get(item.id);thumbEdits.delete(item.id)}
 collection._list=strip._list=null;
 if(active&&active===S.photo?.id&&res.edits!=null){
  if(res.revision)S.photo.revision=res.revision;
  S.photo.edits=copy(res.edits);S.s=copy(res.edits);lastSaved=JSON.stringify(S.s);
  S.mask=0;S.compare=0;S.inspect=S.addMask=false;S.draft=null;
  beforeImage?.close?.();beforeImage=null;S.undo=[];S.redo=[];S.history=[];
  drawPanel();if(!S.grid)schedule(0)
 }
 if(S.edited)await refreshFilter();else drawPhotos();
 toast(undo?res.changed+' 枚を元に戻しました':res.changed+' 枚に適用しました。上部の一括取消で戻せます。',3500)
}

// Pairing is a display-only projection of the currently loaded pages. Neither
// selection nor export expands a representative photo to include its sibling.
let indexedPhotos=null,pairIndex=new Map(),visiblePairs=new Map();
function groupLoadedPairs(items){
 visiblePairs.clear();
 if(!S.stack||!items.length||S.raw)return items;
 if(indexedPhotos!==S.items){
  const rows=S.items.map(p=>{
   const stamp=String(p.date||'').replace(/^(\d{4}):(\d\d):(\d\d) /,'$1-$2-$3T');
   const sec=/[T ]\d\d:\d\d:\d\d/.test(stamp)?Math.floor(Date.parse(stamp)/1000):0;
   if(!Number.isFinite(sec)||!sec||/[\t\r\n]/.test(p.name))return '-\n';
   return (p.raw?'r':'j')+'\t'+sec+'\t'+p.name+'\n'
  }).join('');
  wasmPixels(new TextEncoder().encode(rows));
  const offset=meters.pair_indices();
  const indices=new Uint32Array(meters.memory.buffer,offset,S.items.length);
  pairIndex.clear();
  indices.forEach((n,i)=>{if(n)pairIndex.set(S.items[i].id,S.items[n-1])});
  indexedPhotos=S.items
 }
 const visible=new Set(items.map(p=>p.id));
 return items.filter(p=>{
  const sibling=pairIndex.get(p.id);
  if(!sibling||!visible.has(sibling.id))return true;
  const top=!!p.raw===(S.stack===1);
  if(top)visiblePairs.set(p.id,[p,sibling]);
  return top
 })
}
function stackedPair(uid){return S.stack&&visiblePairs.get(uid)}
