"use strict";
window.GradePage=(()=>{
 const page=document.createElement('section');
 page.id='gradePage';page.hidden=true;page.setAttribute('aria-label','カラーグレーディング');
 const toolNames={
  nodes:['share-2','ノード'],primaries:['aperture','プライマリー'],curves:['pen-tool','カーブ'],
  hues:['palette','色相別'],warper:['aperture','ワーパー'],qualifier:['pipette','クオリファイアー'],window:['circle-dashed','ウィンドウ'],
  mixer:['sliders-vertical','RGBミキサー'],lut:['grid-3x3','LUT'],scopes:['gauge','スコープ'],
  gallery:['gallery-horizontal','ギャラリー'],clips:['film','クリップ']
 };
 const button=(key,icon,name,label='')=>`<button type="button" data-gc="${key}" title="${esc(name)}" aria-label="${esc(name)}">${icon?ico(icon):''}${label?`<span>${esc(label)}</span>`:''}</button>`;
 const tool=k=>button('tab-'+k,...toolNames[k],toolNames[k][1]);
 const expand=target=>button('full-'+target,'maximize-2','拡大・元のサイズ');
 const bar=(key,label)=>button(key,toolNames[key][0],label,label);
 const pages=Object.keys(toolNames);
 page.innerHTML=`
 <div class="gcTop">
  ${button('leave','chevron-left','編集ページに戻る','編集')}
  <div class="gcDesktop">${bar('gallery','ギャラリー')}${bar('lut','LUT')}${bar('clips','クリップ')}</div>
  <b class="gcTitle ellipsis"></b>
  <div class="gcDesktop">${bar('nodes','ノード')}${bar('scopes','スコープ')}${button('help','circle-help','カラーの使い方')}</div>
  ${btn('undo','undo-2','元に戻す')}${btn('redo','redo-2','やり直す')}
  ${button('export','share','書き出し','書き出し')}
 </div>
 <div class="gcUpper">
  <div class="gcViewer">
   <div class="gcViewBar">
    ${button('zoom','zoom-in','表示倍率','全体表示')}${button('wipe','columns-2','編集前と比較')}
    ${button('bypass','circle-slash-2','全ノードの効果を一時的にオフ（Shift+D）')}
    ${button('matte','wand-2','キーの選択範囲を白黒で表示（Shift+H）')}
    <span class="gcViewMode"></span><i class="flex"></i>
    ${button('prev','chevron-left','前の写真')}${button('next','chevron-right','次の写真')}${expand('viewer')}
   </div>
  </div>
  <div class="gcGraph">
   <div class="gradeNodes"></div>
   <div class="gcMix">
    <b class="gcNumber"></b>
    <select aria-label="レイヤーの合成方法"><option value="normal">通常</option><option value="screen">スクリーン</option><option value="multiply">乗算</option><option value="softlight">ソフトライト</option></select>
    <label>キー出力<input type="range" min="0" max="100" value="100" aria-label="キー出力"><output></output></label>
    ${expand('graph')}
   </div>
  </div>
 </div>
 <div class="gcStrip"></div>
 <div class="gcTabs">
  ${button('menu','grid-2x2','全ツールを表示')}
  <nav aria-label="カラーツール">${pages.map(tool).join('')}</nav>
  ${button('reset','rotate-ccw','選択中のノードの補正をリセット')}${expand('panel')}
 </div>
 <div class="gcBottom">
  <div class="gcPrimary gradeTools"></div>
  <div class="gcSecondary gradeTools"></div>
  <div class="gcScopes">
   <div class="gcScopeBar"><b>スコープ</b>
    <select aria-label="スコープの種類">${['パレード','波形','ベクトルスコープ','RGB波形','ヒストグラム'].map((n,i)=>`<option value="${i}">${n}</option>`).join('')}</select>
    ${expand('scopes')}
   </div>
   <canvas aria-label="レンダリング済みプレビューのスコープ" title="8ビットの現像プレビューを測定。波形は0～1023の目盛りに換算します。"></canvas>
  </div>
 </div>
 <div class="gcPages">
  ${button('grid','layout-grid','ライブラリ','ライブラリ')}${button('leave','sliders-horizontal','編集ページに戻る','編集')}
  <strong>${ico('palette')}カラー</strong>${button('workspace','panels-top-left','ワークスペース','ワークスペース')}${button('export','share','書き出し','書き出し')}
 </div>
 <div class="gcMenu" hidden></div>`;
 document.body.append(page);
 const q=s=>page.querySelector(s),all=s=>[...page.querySelectorAll(s)];
 const viewer=q('.gcViewer'),nodes=q('.gradeNodes'),primary=q('.gcPrimary'),secondary=q('.gcSecondary'),scope=q('.gcScopes canvas');
 const source=document.createComment('viewer'),film=document.createComment('filmstrip');
 let graph,node,photo,selected=1,tab='primaries',second='curves',expanded='',matte=false,bypass=false;
 let compact=false,showScopes=true,showNodes=true,showClips=innerHeight>=865,stills=[],lutRequest=null;
 const graphDefault=()=>({nodes:[{id:1,type:'corrector',inputs:[0],enabled:true,mix:1,params:{}}],output:1});
 const active=()=>!page.hidden&&S.tool==='gradePage'&&!S.grid;
 const small=()=>pocket||innerWidth<980||innerHeight<570;
 const toggle=(key,on)=>all('[data-gc="'+key+'"]').forEach(b=>{b.classList.toggle('gcOn',on);b.setAttribute('aria-pressed',String(on))});
 function open(){
  if(!S.photo||rawLocked()||S.grid||S.cull)return;
  if(!S.server.gradeGraph){
   modal('カラー現像には更新が必要です','<p>Windows の現像サーバーを Lumen 1.3.0 以降に更新してください。接続中のサーバーはカラーノードに対応していません。</p>');return
  }
  document.body.classList.remove('clean');library.hidden=true;
  showTool('gradePage')
 }
 function leave(){
  if(page.hidden)return;
  const refresh=matte||bypass;
  page.hidden=true;document.body.classList.remove('gcActive');
  GradeTools.cleanup();q('.gcMenu').hidden=true;
  GradeNodes.setSheet();
  source.replaceWith(stage);film.replaceWith(strip);
  strip.hidden=!!S.grid||!S.strip;
  expanded='';matte=bypass=false;photo=null;
  if(refresh&&!S.grid)schedule(0)
 }
 function back(){
  if(!active())return false;
  if(!q('.gcMenu').hidden)q('.gcMenu').hidden=true;
  else if(GradeNodes.back())return true;
  else if(expanded){expanded='';layout()}
  else if(matte||bypass||S.compare){matte=bypass=false;compare(0);updateBar();schedule(0)}
  else showTool('edit');
  return true
 }
 function render(){
  if(page.hidden){
   document.body.classList.add('gcActive');page.hidden=false;
   stage.before(source);strip.before(film);
   viewer.append(stage);q('.gcStrip').append(strip)
  }
  if(photo!==S.photo){
   photo=S.photo;matte=bypass=false;selected=1;expanded='';
   GradeNodes.setSheet();
   if(S.s.gradeGraph)schedule(0);
   tab=small()?'nodes':'primaries';second='curves';
  }
  if(!S.s.gradeGraph)GradeNodes.setSheet();
  graph=S.s.gradeGraph?.nodes?.length?S.s.gradeGraph:graphDefault();
  selected=graph.nodes.find(n=>n.id===selected)?.id??graph.nodes[0].id;
  q('.gcTitle').textContent=photo.name;
  refresh()
 }
 function refresh(){
  node=graph.nodes.find(n=>n.id===selected)||graph.nodes[0];
  selected=node.id;
  if(node.type!=='corrector')matte=false;
  GradeNodes.render(nodes,{graph,selected,toast,select(id){
   if(selected===id&&compact){expanded='';setTab('primaries');return}
   const wasMatte=matte;
   selected=id;refresh();if(wasMatte)schedule(0)
  },commit(g,id,label){
   const oldMatte=matte;
   selected=id;graph=g;
   saveGraph(label||'ノードを編集',true);refresh();
   if(oldMatte!==matte)schedule(0)
  }});
  q('.gcNumber').textContent='No. '+String(graph.nodes.indexOf(node)+1).padStart(2,'0');
  q('.gcMix select').hidden=node.type!=='layer';
  q('.gcMix select').value=node.blend||'normal';
  q('.gcMix input').value=Math.round((node.mix??1)*100);
  q('.gcMix output').textContent=q('.gcMix input').value+'%';
  layout();syncUndo()
 }
 function saveGraph(label,final){
  if(!active()||S.photo!==photo)return;
  S.s.gradeGraph=graph;
  if(final){
   commit(label||'カラー補正',null);updateBar();
   const foot=q('.gnSelected:not(.gnMixer) .gnFooter');
   if(foot){
    const mark=foot.querySelector('i');
    if(Object.keys(node.params||{}).length){if(!mark)foot.append(document.createElement('i'))}
    else mark?.remove()
   }
  }
  else schedule(0,false,true)
 }
 function previewSettings(settings){
  if(!active()||!matte&&!bypass)return false;
  settings.gradeGraph??=copy(graph);
  if(bypass)settings.gradeGraph.bypass=true;
  else settings.gradeGraph.inspect=selected;
  return true
 }
 async function unpack(blob,nodes,valid){
  if(blob.type.startsWith('image/'))return blob;
  // A single server render returns both the full JPEG and a contact sheet.
  const len=new DataView(await blob.slice(0,4).arrayBuffer()).getUint32(0,true);
  if(len===0||len+4>=blob.size)throw Error('ノードのプレビューが不完全です。再試行してください。');
  const sheet=await createImageBitmap(blob.slice(4+len,blob.size,'image/jpeg'));
  if(valid()&&active())GradeNodes.setSheet(sheet,nodes.map(n=>n.id));else sheet.close();
  return blob.slice(4,4+len,'image/jpeg')
 }
 function updateBar(){
  toggle('matte',matte);toggle('bypass',bypass);toggle('wipe',!!S.compare);
  toggle('nodes',showNodes);toggle('clips',showClips);toggle('scopes',showScopes);
  toggle('gallery',second==='gallery');toggle('lut',second==='lut');
  q('[data-gc=matte]').disabled=node.type!=='corrector';
  q('.gcViewMode').textContent=matte?'キー表示':bypass?'全ノード オフ':S.compare?'比較':'';
  q('[data-gc=zoom] span').textContent=S.zoom?(pocket?'拡大':'100%'):'全体表示';
 }
 function setTab(name){
  tab=name;
  if(name==='scopes')showScopes=true;
  if(name==='nodes')showNodes=true;
  if(!['primaries','nodes','scopes','clips'].includes(name))second=name;
  if(expanded&&expanded!=='viewer')expanded='';
  layout()
 }
 function mount(root,palette){
  if(palette==='gallery'){gallery(root);return}
  if(node.type!=='corrector'){
   root.innerHTML=`<div class="gcEmpty">${ico('layers')}<b>${node.type==='layer'?'レイヤーミキサー':'パラレルミキサー'}</b><p>${node.type==='layer'?'2つの入力を重ねます。':'複数の入力の平均を取ります。'}ノード欄のキー出力で強さを調整できます。</p>${button('selectInput','sliders-horizontal','入力の補正を編集','入力の補正を編集')}</div>`;return
  }
  if(palette==='lut'){lutPanel(root);return}
  const current=node;
  GradeTools.render(root,{palette,params:copy(node.params||{}),read:()=>copy(current.params||{}),viewer:preview,box,toast,
   change(params,label,final=true){
    if(!active()||current!==node)return;
    node.params=params;saveGraph(label,final)
   }
  })
 }
 function layout(){
  if(!active())return;
  compact=small();
  page.classList.toggle('gcCompact',compact);
  page.classList.toggle('gcWide',compact&&innerWidth>innerHeight&&innerWidth>=540);
  page.dataset.tab=tab;page.dataset.full=expanded;
  const showPanel=!compact||!['nodes','clips'].includes(tab);
  const graphOn=compact?tab==='nodes':showNodes;
  q('.gcGraph').hidden=!graphOn;
  q('.gcStrip').hidden=compact?tab!=='clips':!showClips;
  q('.gcScopes').hidden=compact?tab!=='scopes':!showScopes;
  q('.gcBottom').hidden=!showPanel;
  primary.hidden=compact?tab!=='primaries':false;
  secondary.hidden=compact?tab!==second:false;
  q('.gcMenu').hidden=true;
  for(const k of pages)toggle('tab-'+k,compact?k===tab:k===second||k==='primaries');
  const current=q('[data-gc="tab-'+tab+'"]');
  if(compact)current?.scrollIntoView({block:'nearest',inline:'center'});
  GradeTools.cleanup();
  primary.replaceChildren();secondary.replaceChildren();
  if(!primary.hidden)mount(primary,'primaries');
  if(!secondary.hidden)mount(secondary,second);
  if(!q('.gcStrip').hidden)fillStrip();
  updateBar();fit();requestAnimationFrame(drawScopes)
 }
 function fillStrip(){
  if(!pocket)return;
  const entries=new Map(S.items.map(p=>[p.id,p]));
  for(const item of strip.querySelectorAll('.shot img:not([src])')){
   const id=item.parentElement.dataset.id,entry=entries.get(id);
   if(entry){item.loading='lazy';item.src=thumbEdits.get(id)||thumb(entry)}
  }
 }
 new MutationObserver(()=>{
  if(pocket&&active()&&!q('.gcStrip').hidden)fillStrip()
 }).observe(strip,{childList:true});
 function drawScopes(){
  if(active()&&scope.clientWidth)GradeScopes.draw(scope,+q('.gcScopeBar select').value)
 }
 new ResizeObserver(drawScopes).observe(scope);
 preview.addEventListener('load',drawScopes);
 window.addEventListener('resize',()=>{
  if(!active())return;
  const wide=small()&&innerWidth>innerHeight&&innerWidth>=540;
  if(small()!==compact||page.classList.contains('gcWide')!==wide){expanded='';layout()}
 });
 q('.gcScopeBar select').onchange=drawScopes;
 q('.gcMix select').onchange=e=>{node.blend=e.target.value;saveGraph('合成方法',true)};
 q('.gcMix input').oninput=e=>{
  node.mix=+e.target.value/100;q('.gcMix output').textContent=e.target.value+'%';saveGraph('キー出力',false)
 };
 q('.gcMix input').onchange=()=>saveGraph('キー出力',true);
 bindLumenReset(q('.gcMix label'),()=>{
  const value=node.type==='layer'?.5:1;
  if((node.mix??1)===value)return;
  node.mix=value;
  q('.gcMix input').value=value*100;
  q('.gcMix output').textContent=value*100+'%';
  saveGraph('キー出力を初期化',true)
 });

 function gallery(root){
  root.innerHTML=`<div class="gcLibrary"><div class="gcHead"><b>ギャラリー</b>${button('still','camera','スチルを保存','スチルを保存')}</div>
   <p class="small">このセッション内で写真を切り替えて、保存したノード構成を適用できます。</p>
   <div class="gcStills">${stills.map((s,i)=>`<div><button data-gc="apply-${i}" title="ノードを適用"><img src="${s.url}" alt=""><span class="ellipsis">${esc(s.name)}</span></button>${button('discard-'+i,'x','スチルを外す')}</div>`).join('')}</div></div>`
 }
 function grab(){
  if(!currentUrl||!preview.complete||renderedAt!==renderSeq||matte||bypass||S.compare)return toast('現像結果が表示された状態で保存してください。');
  const c=document.createElement('canvas');
  c.width=256;c.height=Math.min(768,Math.max(1,Math.round(256*preview.naturalHeight/preview.naturalWidth)));
  c.getContext('2d').drawImage(preview,0,0,c.width,c.height);
  stills.unshift({name:photo.name,url:c.toDataURL('image/jpeg',.9),graph:copy(graph)});
  stills.length=Math.min(16,stills.length);
  gallery(secondary)
 }
 function lutPanel(root){
  const lut=node.params?.lut;
  root.innerHTML=`<div class="gcLibrary"><div class="gcHead"><b>3D LUT</b>${button('loadLut','folder-open','3D LUT を読み込む','読み込む')}</div>
  ${lut?`<p class="ellipsis">${esc(lut.name||'LUT')} · ${esc(lut.size)}³</p>${button('clearLut','trash-2','LUT を解除','LUT を解除')}`:'<p>選択したノードに .cube ファイルを適用します。</p>'}
  <p class="small">標準の 0 ～ 1 範囲、2 ～ 65 格子の 3D LUT に対応。18 格子以上は 17 格子に補間して保存します。強さはノード欄の「キー出力」で調整できます。</p></div>`
 }
 function parseCube(text,name){
  let n=0,title='',values=[];
  const bad=()=>{throw Error('標準範囲の 3D LUT（.cube）を選んでください。')};
  if(text.length>8100000)bad();
  for(const raw of text.split(/\r?\n/)){
   const line=raw.split('#',1)[0].trim();if(!line)continue;
   const words=line.split(/\s+/),key=words[0];
   if(key==='TITLE'){title=line.slice(5).trim().replace(/^"|"$/g,'').slice(0,100);continue}
   if(key==='LUT_3D_SIZE'){
    const size=+words[1];
    if(n||!Number.isInteger(size)||size<2||size>65)bad();
    n=size;continue
   }
   if(key==='LUT_3D_INPUT_RANGE'&&+words[1]===0&&+words[2]===1)continue;
   if(key==='DOMAIN_MIN'||key==='DOMAIN_MAX'){
    if(words.length!==4||words.slice(1).some(x=>+x!==(key==='DOMAIN_MIN'?0:1)))bad();
    continue
   }
   if(words.length!==3||!n||values.length>=n**3*3)bad();
   for(const s of words){if(!Number.isFinite(+s)||Math.abs(+s)>16)bad();values.push(+s)}
  }
  if(!n||values.length!==n**3*3)bad();
  const size=Math.min(17,n),data=[];
  // Resample, preserving .cube's red-fastest order and non-power-of-two grids.
  for(let i=0;i<size**3;i++){
   const [r,g,b]=[0,1,2].map(k=>Math.floor(i/size**k)%size*(n-1)/(size-1));
   const R=Math.min(n-2,r|0),G=Math.min(n-2,g|0),B=Math.min(n-2,b|0);
   for(let c=0;c<3;c++){
    let val=0;
    for(let z=0;z<2;z++)for(let y=0;y<2;y++)for(let x=0;x<2;x++){
     const j=(R+x+n*(G+y+n*(B+z)))*3+c;
     val+=values[j]*(x?r-R:1-r+R)*(y?g-G:1-g+G)*(z?b-B:1-b+B)
    }
    data.push(+val.toFixed(6))
   }
  }
  return {name:title||name||'3D LUT',size,data}
 }
 function receiveLut(text,error,name){
  if(!lutRequest)return false;
  const target=lutRequest;lutRequest=null;
  try{
   if(error)throw Error(error);
   if(!active()||node!==target||!text)return true;
   const lut=parseCube(text,name);
   node.params={...node.params,lut};saveGraph('3D LUT を適用',true);refresh()
  }catch(e){failed(e)}
  return true
 }
 const file=$('#gradeLut');
 file.onchange=async()=>{
  const f=file.files[0];file.value='';
  if(!f)return;
  try{
   if(f.size>8100000)throw Error('8.1 MB 以下の .cube ファイルを選んでください。');
   receiveLut(await f.text(),null,f.name)
  }catch(e){receiveLut('',e.message)}
 };
 file.oncancel=()=>{lutRequest=null};
 async function run(key){
  const [id,value]=key.split('-');
  if(id==='tab'){setTab(value);return}
  if(id==='full'){
   const target=value==='panel'?(compact?({nodes:'graph',scopes:'scopes',clips:'strip'}[tab]||'panel'):'panel'):value;
   expanded=expanded?'':target;layout();return
  }
  switch(id){
   case 'menu':{
    const menu=q('.gcMenu');
    menu.innerHTML=pages.map(tool).join('')+button('reset','rotate-ccw','ノードをリセット','リセット')+button('help','circle-help','カラーの使い方','使い方');
    menu.hidden=!menu.hidden;return
   }
   case 'leave':showTool('edit');return;
   case 'workspace':workspaceDialog();return;
   case 'help':
    q('.gcMenu').hidden=true;
    modal('カラーの使い方',`<p>赤枠のノードに補正が入ります。1つ目で色かぶりを直し、次のノードで空だけを選んで色を変えるなど、補正を分けて調整できます。</p>
     <p><b>シリアル</b>　前の補正結果に次の補正を加えます。<br><b>パラレル</b>　同じ入力を別々に補正し、結果を平均します。<br><b>レイヤー</b>　2つの結果を指定したモードと強さで重ねます。</p>
     <p>緑の端子から別の端子へドラッグするか、2つの端子を順番に押して配線します。ノードの追加や名前の変更はノード欄の「…」からも操作できます。</p>
     <p>クオリファイアーで色、ウィンドウで場所を限定できます。写真の上の魔法の杖で適用範囲を白く表示します。斜線のボタンはすべてのノードを一時的にオフにします。どちらも保存や書き出しには影響しません。</p>
     ${compact?'<p>左の四角いメニューで全ツールを表示します。右の矢印でパネルを拡大できます。</p>':'<p>Alt+S で直列、Alt+P で並列、Alt+L でレイヤーを追加します。Ctrl+D で選択ノードを切り替え、Shift+D で全ノードを一時的にオフにします。</p>'}`);
    return;
   case 'grid':setGrid(1);return;
   case 'export':exportDialog();return;
   case 'prev':case 'next':await go(id==='prev'?-1:1);return;
   case 'wipe':await compare(S.compare?0:1);updateBar();return;
   case 'zoom':zoom(S.zoom?0:pocket?2:1);updateBar();return;
   case 'nodes':showNodes=!showNodes;layout();return;
   case 'scopes':showScopes=!showScopes;layout();return;
   case 'clips':showClips=!showClips;layout();return;
   case 'gallery':case 'lut':setTab(second===id?'curves':id);return;
   case 'matte':case 'bypass':
    if(id==='matte'&&node.type!=='corrector')return;
    if(id==='matte'){matte=!matte;bypass=false}else{bypass=!bypass;matte=false}
    await compare(0);schedule(0);updateBar();return;
   case 'selectInput':{
    let n=node;
    for(let i=0;n&&i<32&&n.type!=='corrector';i++)n=graph.nodes.find(p=>p.id===n.inputs[0]);
    n??=graph.nodes.find(p=>p.type==='corrector');
    if(n){selected=n.id;refresh()}else setTab('nodes');return
   }
   case 'loadLut':lutRequest=node;if(android)android.loadRecipe();else file.click();return;
   case 'clearLut':delete node.params.lut;saveGraph('LUT を解除',true);refresh();return;
   case 'still':grab();return;
   case 'discard':stills.splice(+value,1);gallery(secondary);return;
   case 'apply':
    graph=copy(stills[+value].graph);selected=graph.nodes[0].id;matte=bypass=false;
    saveGraph('スチルからノードを適用',true);refresh();schedule(0);return;
   case 'reset':
    q('.gcMenu').hidden=true;
    node.params={};node.mix=node.type==='layer'?.5:1;node.enabled=true;node.blend='normal';
    saveGraph('ノードをリセット',true);refresh();return
  }
 }
 page.addEventListener('click',e=>{
  if(expanded&&e.target.closest('[data-picker]')){
   expanded='';page.dataset.full='';fit()
  }
  const target=e.target.closest('[data-gc]');
  if(target){e.preventDefault();run(target.dataset.gc).catch(failed)}
 });
 // Handle Color page shortcuts before the standard editor's photo hotkeys.
 document.addEventListener('keydown',e=>{
  if(dialog.open||e.target.matches('input,select,textarea,[contenteditable]'))return;
  if(!active()){
   if(e.shiftKey&&e.code==='Digit6'&&!S.grid&&S.photo&&!S.cull){e.preventDefault();e.stopImmediatePropagation();open()}
   return
  }
  const ctrl=e.ctrlKey||e.metaKey,k=e.key.toLowerCase();
  if(e.target.closest('[data-wheel]')&&['arrowleft','arrowright','arrowup','arrowdown','home'].includes(k))return;
  let cmd;
  if(k==='escape')cmd=back;
  else if(k==='?')cmd=()=>run('help');
  else if(ctrl&&k==='z')cmd=()=>undo(e.shiftKey);
  else if(ctrl&&k==='y')cmd=()=>undo(true);
  else if(ctrl&&k==='d')cmd=()=>GradeNodes.command('toggle');
  else if(ctrl&&k==='e')cmd=exportDialog;
  else if(e.shiftKey&&k==='h')cmd=()=>run('matte');
  else if(e.shiftKey&&k==='d')cmd=()=>run('bypass');
  else if(e.altKey&&['s','p','l'].includes(k))cmd=()=>GradeNodes.command({s:'serial',p:'parallel',l:'layer'}[k]);
  else if(k==='delete')cmd=()=>GradeNodes.command('delete');
  else if(k==='f2')cmd=()=>{if(compact)setTab('nodes');GradeNodes.command('rename')};
  else if(k==='arrowleft'||k==='arrowright')cmd=()=>go(k==='arrowleft'?-1:1);
  else if(k==='f')cmd=()=>run('full-viewer');
  else if(k==='y')cmd=()=>run('wipe');
  else if(k==='g')cmd=()=>run('grid');
  else if(k==='e')cmd=()=>run('leave');
  if(cmd){e.preventDefault();Promise.resolve(cmd()).catch(failed)}
  e.stopImmediatePropagation()
 },true);
 return {render,open,leave,back,active,previewSettings,unpack,receiveLut,isTemporary:()=>active()&&(matte||bypass)}
})();
