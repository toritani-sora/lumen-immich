"use strict";
let clipboard,taskRunning=false,currentSubmit;
const field=(label,html)=>`<label class="field">${label}${html}</label>`;
const textfield=(id,value='',type='text',ph='')=>`<input id="${id}" type="${type}" value="${esc(value)}" placeholder="${esc(ph)}" autocomplete="off">`;
function modal(title,html,submit='',onSubmit){
 if(dialog.open)dialog.close();
 dialog.innerHTML=`<form id="form"><div class="between"><h2>${esc(title)}</h2><button type="button" data-do="close" aria-label="閉じる">${ico('x')}</button></div>${html}<div id="error" class="error" role="alert"></div>
 ${submit?`<div class="row bottom"><button type="button" data-do="close">キャンセル</button><button type="submit" class="primary" id="submit">${esc(submit)}</button></div>`:''}</form>`;
 currentSubmit=onSubmit;
 dialog.showModal();
 $$('#form button[data-do]').forEach(b=>b.type='button');
 $('#form').onsubmit=async e=>{
  e.preventDefault();if(!onSubmit||taskRunning)return;
  const sub=$('#submit');const text=sub.textContent;
  try{taskRunning=true;sub.disabled=true;sub.innerHTML=ico('loader-circle','spin')+'処理中';$('#error').textContent='';await onSubmit();if(currentSubmit===onSubmit)dialog.close()}
  catch(e){failed(e)}
  finally{taskRunning=false;sub.disabled=false;sub.textContent=text}
 };
 $('#form input[type=text],#form input[type=url]')?.focus()
}
function confirmAction(title,description,submit,fn){modal(title,`<p>${esc(description)}</p>`,submit,fn)}
function nameAction(title,value,fn){
 modal(title,field('名前',textfield('name',value)),'保存',async()=>{const name=$('#name').value.trim().slice(0,80);if(!name)throw Error('名前を入力してください。');await fn(name)})
}
function connectDialog(){
 if(pocket&&!deviceLocal){phoneConnection();return}
 const connected=S.server.connected;
 const where=deviceLocal?'このスマホ':'この PC',crypto=deviceLocal?'Android Keystore で保護した鍵':navigator.platform.startsWith('Mac')?'macOS のキーチェーン':'Windows の暗号化機能';
 modal('Immich に接続',`<p class="note">サーバーにある写真やアルバムを参照し、編集時にオリジナルを取得します。</p>
 ${field('サーバー URL',textfield('host',S.server.url,'url','https://photos.example.com'))}
 ${field('API キー',textfield('key','','password','Immich のアカウント設定で発行'))}
 <label><input type="checkbox" id="remember" checked>${where}に接続情報を保存</label>
 <div class="note">保存には${crypto}を使います。HTTP ではキーと写真が暗号化されないため HTTPS を推奨します。</div>
 <details><summary>API キーの権限</summary><p class="note">閲覧には asset.read、asset.view、asset.download、album.read を選択します。お気に入りと設定の保存には asset.update、別画像の保存には asset.upload、アルバムへの追加には albumAsset.create が必要です。</p></details>
 ${connected?btn('disconnect','cloud-off','接続解除',false,'接続を解除','','danger'):''}`,'接続',async()=>{
  const status=await api('connect',{url:$('#host').value.trim(),key:$('#key').value.trim(),remember:$('#remember').checked});
  $('#key').value='';updateStatus(status);await loadAlbums();await switchSource('cloud');toast('Immich に接続しました')
 })
}
function clearFilters(){
 S.stack=0;S.labelFilter=-1;S.raw=S.favorite=S.edited=false;S.stars=S.flag=0;S.query='';$('#query').value='';S.album='';S.adv={};S.tags=null;compileAdv();drawFilters()
}
async function switchSource(source,id='',album=''){
 if(source==='cloud'&&!S.server.connected)return connectDialog();
 if(writeCount||pendingEdits.size)await syncBeforeNavigation();
 clearFilters();S.album=album;S.source=source;S.tool=(S.cull||pocket)?'':'edit';
 if(pocket){S.multi=false;document.body.classList.remove('multi')}
 if(pocket||innerWidth<=1220)library.hidden=true;
 await loadList(!id,false,id)
}
function preferences(){
 if(pocket){phoneConnection();return}
 modal('環境設定',field('背景色',panelSelect('bg',[['#181818','ダークグレー'],['#101010','ブラック'],['#303030','チャコール'],['#555555','グレー']],prefs.background,'背景色'))+
 field('編集パネルの密度',panelSelect('density',[[0,'自動'],[33,'コンパクト'],[39,'標準'],[46,'広め']],prefs.density,'密度'))+
 field('編集パネルの幅',panelSelect('width',[[0,'自動'],[270,'狭い'],[305,'標準'],[355,'広い']],prefs.width,'パネル幅'))+
 field('フィルムストリップの高さ',panelSelect('filmSize',[[0,'自動'],[56,'小'],[80,'中'],[105,'大']],prefs.filmSize,'高さ'))+themeFields()+
 `<p><label><input type="checkbox" id="histOn" ${prefs.hist===false?'':'checked'}>ヒストグラムを表示</label></p><p><label><input type="checkbox" id="solo" ${prefs.solo?'checked':''}>一度に 1 つの編集パネルを開く</label></p><hr>
 <div class="between">Android 版 ${btn('mobileSettings','smartphone','Android 版と接続',false,'接続設定','','outline')}</div><hr>
 <div class="between">キャッシュ <span id="cacheSize"></span>${btn('cacheClear','trash-2','キャッシュを削除',false,'消去')}</div>
 <div class="note">Immich から取得した原本と AI の結果を消去します。編集設定と追加した写真は残ります。</div>
 <p class="small">Lumen ${esc(S.server.version||"")}　·　LightCraft 0.22.0　·　${esc(S.server.ai.device)}　·　${esc(S.server.ai.model)}</p>`,
 '適用',()=>{readThemeFields();Object.assign(prefs,{background:$('#bg').value,density:+$('#density').value,width:+$('#width').value,filmSize:+$('#filmSize').value,hist:$('#histOn').checked,solo:$('#solo').checked});if(prefs.solo)S.sections=new Set(['light']);setOpts();drawPanel()});
 api('cache').then(x=>{if($('#cacheSize'))$('#cacheSize').textContent=(x.size/1048576).toFixed(1)+' MB'}).catch(failed)
}
function help(){
 modal('Lumen の使い方',`<p>上部の雲のアイコンから Immich に接続します。「写真を追加」またはドラッグ＆ドロップで、この PC の写真も編集できます。</p>
 <p>「編集」と「カラー」で項目名・数値・スライダーをダブルクリックすると、その項目だけが初期値に戻ります。</p>
 <p class="note">Q で選別中はプレビューを表示し、評価やフラグを付けると次の写真に進みます。フィルターで RAW と JPEG を重ね、N で左右に並べて確認できます。E で編集を開始します。</p>
 <p class="note">スライダー名をダブルクリックすると値が戻ります。調整はこの PC に自動保存され、バージョンパネルで Immich に設定を保存できます。編集後の写真は「書き出し」から別画像として保存します。</p><hr>`+
 [['選別モード / ピントの輪郭','Q / J'],['別の写真と比較','N'],['自動送りの一時反転','Shift + 評価'],['ラベル（赤・黄・緑・青）','6 – 9'],['項目を選んで貼り付け','Ctrl+Shift+V'],['グリッド / 詳細','G / D'],['編集 / 切り抜き','E / C'],['修復 / マスク','H / M'],['前後の写真へ','← / →'],['全体表示と拡大','Space'],['編集前を一時表示','\\'],['比較 / 全画面','Y / F'],['パネルを隠す','Tab'],['評価','0 – 5'],['採用 / 除外 / 解除','Z / X / U'],['設定をコピー / 貼り付け','Ctrl+C / V'],['元に戻す / やり直す','Ctrl+Z / Y'],['複数選択','Ctrl / Shift + クリック'],['書き出し','Ctrl+Shift+E']].map(([x,k])=>`<div class="between" style="margin:6px 0">${x}<kbd>${k}</kbd></div>`).join(''))
}
function download(blob,name){
 const a=document.createElement('a');a.download=name;a.href=URL.createObjectURL(blob);document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(a.href),30000)
}
function mergeDialog(){
 const ids=[...S.selected];
 if(ids.length<2)throw Error('グリッドで Ctrl または Shift を押しながら 2 枚以上の写真を選択してください。');
 modal('写真を結合',`<p>選択中の ${ids.length} 枚の原本を結合し、この PC に新しい DNG を追加します。</p>`+
 field('方法',panelSelect('mode',[['hdr','HDR'],['panorama','パノラマ'],['hdr-panorama','HDR パノラマ（3 枚組）']],'hdr','結合方法'))+
 field('ゴースト除去',panelSelect('deghost',[['none','なし'],['low','弱'],['medium','中'],['high','強']],'none','ゴースト除去'))+
 field('パノラマ投影',panelSelect('projection',[['spherical','球面法'],['cylindrical','円筒法'],['perspective','遠近法']],'spherical','投影')),'結合',async()=>{
  const p=await api('merge',{ids,mode:$('#mode').value,deghost:$('#deghost').value,projection:$('#projection').value});
  updateStatus(await api('status'));await switchSource('local',p.id)
 })
}
function menu(){
 const items=[['cull','list-checks',S.cull?'選別を終了（Q）':'プレビューで選別（Q）'],['pairview','split-square-horizontal','別の写真と比較（N）'],['peaking','focus',S.peaking?'輪郭を非表示（J）':'ピントの輪郭を表示（J）'],['copy','copy','編集設定をコピー'],['paste','clipboard-paste','選択した写真に貼り付け'],['pasteOptions','list-checks','項目を選んで貼り付け'],...(S.selected.size>1?[['offsetExposure','sun','露光量をまとめて加減']]:[]),...(batchUndo?[['undoBatch','undo-2','直前の一括編集を取り消す']]:[]),['merge','layers','写真を結合'],['saveRecipe','file-json','編集設定を書き出す'],['loadRecipe','file-up','編集設定を読み込む'],['versionNew','history','バージョンを作成']];
 if(S.photo?.source==='cloud')items.push(['push','cloud-upload','Immich に設定を保存'],['pull','cloud-download','Immich から設定を復元']);
 items.push(['reset','rotate-ccw','編集をリセット']);
 modal('その他の操作',items.map(([k,i,n])=>{
  const label=pocket?n.replace(/（[A-Z]）$/,''):n;
  return btn(k,i,label,false,label,'','item')
 }).join(''))
}
function safeSettings(obj){
 const safe=JSON.parse(JSON.stringify(obj),(k,v)=>{
  if(['__proto__','prototype','constructor'].includes(k))throw Error('使用できない形式です。');
  return v
 });
 if(!safe||typeof safe!=='object'||Array.isArray(safe)||safe.masks&&!Array.isArray(safe.masks)||safe.layers&&!Array.isArray(safe.layers))throw Error('設定データが無効です。');
 for(const m of safe.masks||[])if(!maskTypes.some(t=>t[0]===m?.kind))throw Error('マスク形式が無効です。');
 return safe;
}
async function setRecipe(s,name){
 const next=safeSettings(s),target=S.photo;
 await api('render/'+target.id,{edits:next,edge:380},true);
 if(S.photo!==target)throw Error('写真が切り替わったため、適用を中止しました。');
 const prev=S.s;S.s=next;S.mask=0;S.inspect=false;S.layer=Math.max(0,(S.s.layers?.length||0)-1);
 commit(name,prev,true)
}
async function syncCloud(push){
 if(S.photo?.source!=='cloud')return;
 const id=S.photo.id;
 if(push)confirmAction('Immich に設定を保存','この写真の Lumen 設定、評価、バージョンをサーバーに保存します。既存の Lumen 設定は置き換わります。','保存',async()=>{
  await writeChain;await api('sync/'+id,{direction:'push'});toast('Immich に設定を保存しました')
 });
 else{
  const pack=await api('sync/'+id,{direction:'pull'});
  if(S.photo?.id!==id)return;
  confirmAction('Immich から設定を復元',`${pack.savedAt?new Date(pack.savedAt).toLocaleString('ja-JP')+' に保存した':''}編集、評価、バージョンでこの PC の設定を置き換えます。`,'復元',async()=>{
    await setRecipe(pack.edits,'Immich 設定');await save({marks:pack.marks,versions:pack.versions});drawPanel();drawControls();toast('設定を復元しました')
  })
 }
}
function showTool(tool){
 if(!S.photo||rawLocked())return;
 if(S.cull){leaveCulling();S.tool=tool||'edit';box.hidden=true;setGrid(0);return}
 if(S.grid){S.grid=0;S.tool=tool;S.inspect=false;editor.scrollTop=0;setGrid(0);return}
 const old=S.tool;S.tool=tool;S.picker=false;S.addMask=false;S.addLayer=false;S.inspect=false;S.draft=null;S.compare=0;
 editor.scrollTop=0;drawRail();drawPanel();drawControls();fit();
 if(old==='crop'||tool==='crop'||old==='mask'||preview.src!==currentUrl)schedule(0)
}
async function mark(key,value){
 if(!S.photo)return;
 if(value==null)delete S.photo.marks[key];else S.photo.marks[key]=value;
 await save({marks:S.photo.marks});drawControls();if(S.tool==='info')drawPanel()
}
function resetGroup(id){
 const el=$('[data-sec="'+id+'"]');
 const old=copy(S.s);
 if(id==='point'){S.point=0;S.pointView=false}
 let extra={light:['curve','redCurve','greenCurve','blueCurve'],mixer:Array.from({length:8},(_,i)=>['hue','sat','lum','bw'].map(k=>k+i)).flat(),point:['pointColors'],grading:Array.from({length:4},(_,i)=>['gradeHue','gradeSat','gradeLum'].map(k=>k+i)).flat(),color:['temp','tempKelvin'],glow:['glowStyle'],blur:['focusShape']};
 for(const e of el.querySelectorAll('[data-key],[data-check]'))delete S.s[e.dataset.key||e.dataset.check];
 for(const k of extra[id]||[])delete S.s[k];
 commit('パネルのリセット',old,true)
}
async function action(id,v='',el){
 if(taskRunning&&dialog.open)return;
 if(rawLocked()&&['auto','bw','tool','compare','mobileAI','jumpAI','undo','redo','undoBatch','merge','export','paste','pasteOptions','offsetExposure','moreTools','pairview','peaking','reset','cropApply'].includes(id))return;
 if(dialog.open&&!['cacheClear','close','savePreset','deletePreset','advReset'].includes(id)&&el?.closest('dialog'))dialog.close();
 const p=S.photo,s=S.s,m=curPart();
 if(pocket&&['all','favOnly','rawOnly'].includes(id))library.hidden=true;
 if(pocket&&phoneAction(id,v,el))return;
 switch(id){
 case 'close':dialog.close();break;
 case 'retryPhoto':retryPhoto();break;
 case 'recoverRaw':if(rawLocked())requestOriginal(p);break;
 case 'openCandidate':if(rawLocked()&&photoIssue.candidates?.some(item=>item.id===v))await switchSource('local',v);break;
 case 'photoBack':document.body.classList.remove('clean');setGrid(1);break;
 case 'saveProblem':saveProblem();break;
 case 'discardLocal':{
  const rec=pendingEdits.values().next().value;
  if(rec)confirmAction('未保存の変更を破棄','この端末で保存できなかった変更を破棄し、PC の最新状態を読み込みます。','破棄して再読込',()=>restoreServerPhoto(rec.photo.id));
  break
 }
 case 'connect':connectDialog();break;
 case 'mobileSettings':if(!pocket)await mobileSettings();break;
 case 'disconnect':confirmAction('接続の解除','保存した接続情報を削除します。キャッシュとこの PC の編集設定は残ります。','解除',async()=>{updateStatus(await api('disconnect',{}));S.albums=[];await switchSource('sample','s00')});break;
 case 'library':library.hidden=!library.hidden;drawLibrary();break;
 case 'source':await switchSource(v);break;
 case 'album':await switchSource('cloud','',v);break;
 case 'all':clearFilters();await loadList(true);break;
 case 'advFilter':await openFilterDialog();break;
 case 'advChip':await removeChip(v);break;
 case 'advReset':resetFilterForm();break;
 case 'applyPreset':await applyPreset(v);break;
 case 'deletePreset':deletePreset(v);break;
 case 'savePreset':savePreset();break;
 case 'favOnly':case 'rawOnly':clearFilters();S[id==='favOnly'?'favorite':'raw']=true;await loadList(true);break;
 case 'filters':$('#filters').hidden=!$('#filters').hidden;drawFilters();break;
 case 'more':await loadList(false,true);break;
 case 'sort':modal('並べ替え',[[ 'default','読み込み順'],['date','撮影日時'],['name','ファイル名'],['stars','評価']].map(([k,n])=>btn('order',S.sort===k?'check':null,n,false,n,k,'item')).join(''));break;
 case 'order':S.sort=v;drawPhotos();break;
 case 'help':help();break;
 case 'workspace':workspaceDialog();break;
 case 'themeReset':{const t=themeBase($('#theme').value);for(const x of $$('[data-theme]'))x.value=t.colors[x.dataset.theme];break}
 case 'settings':preferences();break;
 case 'cacheClear':await api('cache/clear',{});$('#cacheSize').textContent='0 MB';break;
 case 'import':if(android)android.pick();else $('#file').click();break;
 case 'export':exportDialog();break;
 case 'merge':mergeDialog();break;
 case 'undo':if(canUndoBatch())undoBatchDialog();else if(!S.cull)undo();break;
 case 'redo':if(!S.cull)undo(true);break;
 case 'cull':toggleCulling();break;
 case 'advance':prefs.advance=prefs.advance===false;setOpts();drawControls();break;
 case 'pairview':await writeChain;await openPairView();break;
 case 'peaking':togglePeaking();break;
 case 'offsetExposure':offsetDialog();break;
 case 'undoBatch':undoBatchDialog();break;
 case 'clean':document.body.classList.toggle('clean');break;
 case 'grid':if(!p&&!+v)return;setGrid(+v);break;
 case 'prev':await go(-1);break;
 case 'next':await go(1);break;
 case 'strip':S.strip=!S.strip;setOpts();drawPhotos();break;
 case 'zoom':zoom(+v);break;
 case 'compare':if(!p)return;if(S.grid)setGrid(0);await compare(S.compare?0:1);break;
 case 'tool':showTool(!S.grid&&S.tool===v?'':v);break;
 case 'gradePage':GradePage.open();break;
 case 'rate':case 'flag':case 'label':await rateAndMove(id,+v,!!el?.shiftKey);break;
 case 'heart':if(p){const r=await api('favorite/'+p.id,{value:!p.favorite});p.favorite=r.favorite;updateItem();drawControls()}break;
 case 'moreTools':if(p)menu();break;
 case 'reset':confirmAction('編集をリセット','すべての現像設定、切り抜き、マスク、修復を初期値に戻します。','リセット',()=>{const old=S.s;S.s={};S.draft=null;commit('リセット',old,true)});break;
 case 'resetGroup':resetGroup(v);break;
 case 'auto':{
  busy('自動補正中');try{const a=await api('auto/'+p.id,{});if(p===S.photo)patch(a,'自動補正')}finally{busy()}break
 }
 case 'bw':if(!p)return;if(S.cull)showTool('edit');patch({bw:!s.bw},'白黒');break;
 case 'picker':S.picker=!S.picker;drawPanel();if(S.picker)toast('白またはグレーの部分をクリックしてください');break;
 case 'scope':S.scope=!S.scope;setOpts();drawPanel();break;
 case 'clipLo':case 'clipHi':S.peaking=false;peakLayer=null;drawPath();S[id]=!S[id];drawPanel();drawOverlay();break;
 case 'jumpAI':S.sections.add('detail');if(prefs.solo)S.sections=new Set(['detail']);drawPanel();$('[data-sec=detail]').scrollIntoView({block:'start',behavior:'smooth'});break;
 case 'denoise':patch(s.denoise?{denoise:0}:{denoise:100,ai:0},'ノイズ除去');break;
 case 'ai':if(!S.server.ai.available)throw Error(S.server.ai.error);patch(s.ai?{ai:0}:{ai:100,denoise:0},'AI ノイズ除去');break;
 case 'curve':toggleCurve();break;
 case 'channel':S.channel=v;drawPanel();break;
 case 'curveReset':patch({[S.channel]:copy(defaultCurve)},'カーブの初期化');break;
 case 'band':S.colorBand=+v;drawPanel();break;
 case 'pointPick':S.pointPick=!S.pointPick||S.pointAdd;S.pointAdd=false;S.picker=false;drawPanel();fit();if(S.pointPick)toast('調整したい色をクリックしてください');break;
 case 'pointAdd':S.pointAdd=!S.pointAdd;S.pointPick=S.pointAdd;S.picker=false;drawPanel();fit();if(S.pointPick)toast('追加する色をクリックしてください');break;
 case 'pointSelect':S.point=+v;drawPanel();if(S.pointView)schedule(0,true);break;
 case 'pointView':S.pointView=!S.pointView;drawPanel();schedule(0,true);break;
 case 'pointRemove':{const list=copy(s.pointColors||[]);list.splice(Math.min(S.point||0,list.length-1),1);S.point=Math.max(0,(S.point||0)-1);if(!list.length)S.pointView=false;patch({pointColors:list.length?list:undefined},'ポイントカラーを削除');drawPanel();break}
 case 'profile':patch({profile:v,bw:false},'プロファイル');break;
 case 'resetCrop':S.draft=null;S.ratio=0;patch({crop:null,angle:0,turn:0,flipX:false,flipY:false},'切り抜きリセット');break;
 case 'resetBox':S.draft=[0,0,1,1];S.ratio=0;drawPanel();break;
 case 'rotate':S.draft=null;patch({turn:((s.turn||0)+(+v)+4)%4,crop:null},'回転');break;
 case 'flip':patch({[v]:!s[v]},'反転');break;
 case 'cropApply':if(S.draft)patch({crop:S.draft},'切り抜き',false);showTool('edit');break;
 case 'brushMode':S.brushEraser=v==='erase';drawPanel();break;
 case 'clearHeal':patch({heal:[]},'修復をリセット');break;
case 'maskNew':S.addMask=true;drawPanel();break;
 case 'maskClose':S.addMask=false;drawPanel();break;
 case 'maskAdd':{
  const layers=copy(s.layers||[]),l=layers[S.layer];if(!l)break;
  const mask=l.mask||{},parts=mask.parts||[];if(parts.length>=8)throw Error('マスクの部品は 8 個まで追加できます。');
  const part={kind:v,x:.5,y:.5,r:.28,strokes:[]};if(['rect','lasso'].includes(v))part.feather=10;if(parts.length)part.op='add';
  l.mask={...mask,parts:[...parts,part]};S.addMask=false;S.mask=parts.length;S.inspect=true;
  patch({layers},'マスクの追加');break
 }
 case 'maskSelect':S.mask=+v;S.addMask=false;drawPanel();schedule(0);break;
 case 'maskToggle':case 'maskRemove':case 'partOp':case 'maskInvert':{
  const layers=copy(s.layers||[]),l=layers[S.layer],parts=l?.mask?.parts;if(!l)break;
  if(id==='maskInvert'){l.mask={...l.mask,invert:!l.mask?.invert};patch({layers},'反転');break}
  if(!parts?.[+v])break;
  if(id==='maskToggle')parts[+v].hidden=!parts[+v].hidden;
  else if(id==='partOp'){const ops=['add','subtract','intersect'];parts[+v].op=ops[(ops.indexOf(parts[+v].op||'add')+1)%3]}
  else{parts.splice(+v,1);S.mask=Math.max(0,Math.min(S.mask,parts.length-1));if(!parts.length&&!l.mask.invert)l.mask=null}
  patch({layers},'マスク');break
 }
 case 'layerNew':S.addLayer=true;drawPanel();break;
 case 'layerClose':S.addLayer=false;drawPanel();break;
 case 'layerAdd':{
  const layers=copy(s.layers||[]);if(layers.length>=30)throw Error('レイヤーは 30 枚まで作成できます。');
  const l={id:'l'+Date.now().toString(36),kind:v,opacity:100,blend:'normal',mask:null};
  if(v==='adjust')l.adjust={};else if(v==='fill')l.fill={color:'#203060'};else l.image={};
  layers.push(l);S.layer=layers.length-1;S.mask=0;S.addLayer=false;
  patch({layers},'レイヤーの追加');if(v==='image')pickLayerImage();break
 }
 case 'layerSelect':S.layer=+v;S.mask=0;S.addLayer=S.addMask=false;drawPanel();schedule(0);break;
 case 'layerToggle':case 'layerRemove':case 'layerUp':case 'layerDown':case 'layerDuplicate':{
  const layers=copy(s.layers||[]),i=+v;if(!layers[i])break;
  if(id==='layerToggle')layers[i].hidden=!layers[i].hidden;
  else if(id==='layerRemove'){layers.splice(i,1);S.layer=Math.max(0,Math.min(S.layer,layers.length-1));S.mask=0}
  else if(id==='layerDuplicate'){if(layers.length>=30)throw Error('レイヤーは 30 枚まで作成できます。');const d=copy(layers[i]);d.id='l'+Date.now().toString(36);if(d.name)d.name=d.name.slice(0,76)+' のコピー';layers.splice(i+1,0,d);S.layer=i+1}
  else{const j=id==='layerUp'?i+1:i-1;if(j<0||j>=layers.length)break;[layers[i],layers[j]]=[layers[j],layers[i]];if(S.layer===i)S.layer=j;else if(S.layer===j)S.layer=i}
  patch({layers:layers.length?layers:undefined},'レイヤー');break
 }
 case 'layerImage':pickLayerImage();break;
 case 'maskInvert':m.invert=!m.invert;commit('マスクの反転',null,true);break;
 case 'inspect':S.inspect=!S.inspect;drawPanel();schedule(0);break;
 case 'versionNew':if(p)nameAction('バージョンの作成','バージョン '+(p.versions.length+1),async name=>{p.versions.unshift({name,date:new Date().toLocaleString('ja-JP'),edits:copy(s)});await save({versions:p.versions});drawPanel()});break;
 case 'version':await setRecipe(p.versions[+v].edits,'バージョン復元');break;
 case 'versionDelete':confirmAction('バージョンを削除',p.versions[+v].name,'削除',async()=>{p.versions.splice(+v,1);await save({versions:p.versions});drawPanel()});break;
 case 'rewind':for(let i=0;i<=+v;i++)undo();break;
 case 'createPreset':nameAction('プリセットの作成','',async name=>{if(S.presets.some(r=>r.name===name))throw Error('同じ名前が使われています。');const edits=copy(s);for(const k of ['crop','masks','heal','turn','angle','flipX','flipY'])delete edits[k];if(edits.layers){edits.layers=edits.layers.filter(l=>l.kind!=='image');if(!edits.layers.length)delete edits.layers}S.presets=await api('presets',{name,edits});drawPanel()});break;
 case 'preset':patch(copy(S.presets[+v].edits),'プリセット');break;
 case 'deletePreset':confirmAction('プリセットを削除',S.presets[+v].name,'削除',async()=>{S.presets=await api('presets',{name:S.presets[+v].name,delete:true});drawPanel()});break;
 case 'copy':if(!p)return;clipboard=copy(s);drawPath();toast('編集設定をコピーしました');break;
 case 'paste':case 'pasteOptions':{
  if(!clipboard)throw Error('先に編集設定をコピーしてください。');
  if(!p)throw Error('貼り付け先の写真を選んでください。');
  if(id==='pasteOptions'||S.selected.size>1)pasteDialog();
  else await pasteSingle(p,clipboard);
  break
 }
 case 'saveRecipe':if(android){android.saveText(p.name+'.lumen.json',JSON.stringify({app:'Lumen',edits:s},null,2));break}download(new Blob([JSON.stringify({app:'Lumen',edits:s},null,2)],{type:'application/json'}),p.name+'.lumen.json');break;
 case 'loadRecipe':if(android)android.loadRecipe();else $('#recipe').click();break;
 case 'push':case 'pull':await syncCloud(id==='push');break;
 case 'pinEdit':modal('お気に入りの調整',Object.values(controls).map(c=>`<p><label><input type="checkbox" data-pin="${c.key}" ${S.pins.includes(c.key)?'checked':''}>${c.name}</label></p>`).join(''),'完了',()=>{S.pins=$$('[data-pin]:checked').map(x=>x.dataset.pin);setOpts();drawPanel()});break
 }
}
dialog.addEventListener('cancel',e=>{if(taskRunning)e.preventDefault()});
document.addEventListener('click',e=>{
 const el=e.target.closest('[data-do]');if(!el)return;e.preventDefault();action(el.dataset.do,el.dataset.v,el).catch(failed)
});
async function pickShot(e){
 const uid=e.target.closest('[data-id]')?.dataset.id;
 if(!uid)return;
 if(pocket&&S.grid&&!S.multi){await choose(uid,true);return}
 if((pocket&&S.multi||e.ctrlKey||e.metaKey)&&S.photo){
   if(S.selected.has(uid)&&S.selected.size>1){S.selected.delete(uid);if(uid===S.photo.id)await choose([...S.selected][0],!S.grid,true);else drawPhotos(false)}
   else{S.selected.add(uid);drawPhotos(false)}
 }else if(e.shiftKey&&S.photo){
   const a=filtered(),i=a.findIndex(p=>p.id===S.photo.id),j=a.findIndex(p=>p.id===uid);
   S.selected=new Set(a.slice(Math.min(i,j),Math.max(i,j)+1).map(p=>p.id));drawPhotos(false)
 }else if(S.grid&&e.detail<2)await choose(uid,false);
 else await choose(uid,true)
}
collection.onclick=strip.onclick=e=>pickShot(e).catch(failed);
collection.ondblclick=e=>{if(pocket)return;const uid=e.target.closest('[data-id]')?.dataset.id;if(uid)choose(uid,true).catch(failed)};
$('#search').onsubmit=e=>{e.preventDefault();S.query=$('#query').value;loadList(true).catch(failed)};
$('#query').oninput=e=>{if(!e.target.value&&S.query){S.query='';loadList(true).catch(failed)}};
async function importFiles(files){
 if(!files.length)return;
 let first,errors=[];
 for(const [i,file] of [...files].entries()){
  busy(`写真を追加中　${i+1} / ${files.length}`,0);
  const form=new FormData();form.append('file',file);
  try{const item=await api('import',form);first??=item.id}catch(e){errors.push(file.name+'　'+e.message)}
 }
 busy();$('#file').value='';
 if(first){updateStatus(await api('status'));await switchSource('local',first)}
 if(errors.length)modal('読み込めなかった写真',errors.map(e=>'<p>'+esc(e)+'</p>').join(''))
}
$('#file').onchange=e=>importFiles(e.target.files).catch(failed);
$('#recipe').onchange=async e=>{
 const file=e.target.files[0];if(!file)return;
 try{const recipe=JSON.parse(await file.text());await setRecipe(recipe.edits,'設定の読み込み')}catch(err){failed(err)}finally{e.target.value=''}
};
window.ondragover=e=>{e.preventDefault();if(e.dataTransfer.types.includes('Files')&&!dialog.open)$('#drop').hidden=false};
window.ondragleave=e=>{if(!e.relatedTarget)$('#drop').hidden=true};
window.ondrop=e=>{e.preventDefault();$('#drop').hidden=true;if(!dialog.open)importFiles(e.dataTransfer.files).catch(failed)};
function pickLayerImage(){
 const here=S.photo,list=filtered().filter(p=>p.id!==here.id).slice(0,300);
 if(!list.length){toast('重ねられる写真がありません。ライブラリに写真を追加してください。');return}
 const cur=S.s.layers?.[S.layer]?.image?.asset;
 modal('重ねる写真を選択',`<p class="note">今のライブラリ表示にある写真から選びます。選んだ写真に保存してある編集を反映して重ねます。</p><div class="layerpick">${list.map(p=>`<label title="${esc(p.name)}"><input type="radio" name="layerAsset" value="${esc(p.id)}" ${p.id===cur?'checked':''}><img src="${thumb(p)}" alt="${esc(p.name)}" loading="lazy"></label>`).join('')}</div>`,'選択',async()=>{
  const id=$('input[name=layerAsset]:checked')?.value,p=list.find(x=>x.id===id);
  if(!p)throw Error('写真を選んでください。');
  if(S.photo!==here)return;
  const layers=copy(S.s.layers||[]),l=layers[S.layer];if(!l||l.kind!=='image')return;
  l.image={...l.image,asset:p.id,name:String(p.name||'').slice(0,200)};
  patch({layers},'画像レイヤー')
 })
}
