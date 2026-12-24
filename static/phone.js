"use strict";
// All Android networking goes through the paired HTTPS client. Photos, including
// full-resolution exports, never need to be encoded as base64 for the bridge.
const nativeReplies=new Map(),pendingEdits=new Map();
let callNumber=0,writeCount=0,phoneGroup='light',phoneSearch=false,phoneOffline=false;
// Only the gallery owns a thumbnail queue. The hidden filmstrip never fetches
// images on Android. Hold a slot through decoding, release it during backoff.
function phoneThumbnails(){
 const nearby=new Set(),jobs=new WeakMap();
 let active=0;
 const visible=new IntersectionObserver(entries=>{
  for(const e of entries){
   if(e.isIntersecting&&e.target.isConnected)nearby.add(e.target);
   else nearby.delete(e.target)
  }
  pump()
 },{root:collection,rootMargin:'160px 0px'});
 function track(tile){
  if(!tile.matches('.shot'))return;
  jobs.set(tile,{tries:0,waiting:false,preview:false});
  visible.observe(tile)
 }
 function untrack(tile){
  visible.unobserve(tile);nearby.delete(tile);jobs.delete(tile)
 }
 new MutationObserver(changes=>{
  for(const change of changes){
   for(const tile of change.removedNodes)if(tile.nodeType===1)untrack(tile);
   for(const tile of change.addedNodes)if(tile.nodeType===1)track(tile)
  }
 }).observe(collection,{childList:true});
 function pump(){
  if(collection.hidden||document.hidden)return;
  for(const tile of nearby){
   if(active>=4)return;
   const job=jobs.get(tile);
   if(!job||job.waiting||!tile.isConnected)continue;
   job.waiting=true;active++;
   load(tile,job).finally(()=>{active--;pump()})
  }
 }
 async function load(tile,job){
  const img=tile.querySelector('img'),id=tile.dataset.id;
  let objectURL;
  try{
   let src=thumbEdits.get(id);
   if(!src){
    const response=await fetch(thumb({id})+(job.preview?'?preview=true':''),{cache:'no-store'});
    if(!response.ok)throw Object.assign(Error(),{status:response.status});
    const blob=await response.blob();
    if(jobs.get(tile)!==job)return;
    src=objectURL=URL.createObjectURL(blob)
   }
   img.src=src;
   await img.decode();
   if(jobs.get(tile)!==job)return;
   img.classList.add('loaded');
   untrack(tile)
  }catch(e){
   if(jobs.get(tile)!==job)return;
   img.removeAttribute('src');
   // An Immich preview can still be available when its smaller thumbnail is
   // missing or undecodable. Both endpoints leave the cloud original untouched.
   if(!job.preview&&e.status!==401&&e.status!==403&&job.tries<2){
    job.tries++;
    job.preview=S.source==='cloud'&&(job.tries===2||e.status===404||e.name==='EncodingError');
    setTimeout(()=>{job.waiting=false;pump()},job.tries===1?450:1400);
    return
   }
   untrack(tile);
   tile.insertAdjacentHTML('beforeend',`<span class="thumbIssue">${ico('images')}<span>${esc(tile.title)}</span></span>`);
   tile.setAttribute('aria-label',tile.title+'、サムネイルを取得できませんでした')
  }finally{if(objectURL)URL.revokeObjectURL(objectURL)}
 }
 function retry(){
  for(const error of collection.querySelectorAll('.thumbIssue')){
   const tile=error.parentElement;
   error.remove();tile.setAttribute('aria-label',tile.title);track(tile)
  }
 }
 document.addEventListener('visibilitychange',pump);
 window.addEventListener('online',retry);
 return retry
}
const retryThumbnails=pocket?phoneThumbnails():()=>{};
function phonePost(path,body,mode){
 return new Promise((resolve,reject)=>{
  const id=String(++callNumber);
  const timer=setTimeout(()=>{nativeReplies.delete(id);reject(Error(hostName+'の応答がありません。'+(deviceLocal?'アプリを起動し直してください。':'接続を確認してください。')))},900000);
  nativeReplies.set(id,{resolve,reject,timer,mode});
  try{android.post(id,'/api/'+path,JSON.stringify(body))}
  catch(e){clearTimeout(timer);nativeReplies.delete(id);reject(e)}
 })
}
window.LumenReply=async(id,status,url,device,error)=>{
 const record=nativeReplies.get(String(id));if(!record)return;
 const {resolve,reject,timer,mode}=record;
 clearTimeout(timer);nativeReplies.delete(String(id));
 try{
  if(device&&S.server?.ai){S.server.ai.device=device;phoneStatus()}
  if(!url||!status)throw Error(error||hostName+'に接続できません。');
  if(new URL(url,location.href).origin!==location.origin)throw Error('この応答は利用できません。');
  if(status>=200&&status<300&&mode==='file'){resolve(url);return}
  const response=await fetch(url);
  if(status<200||status>=300||!response.ok){
   let detail=error;
   try{detail=(await response.json()).detail||detail}catch{}
   throw Object.assign(Error(detail||hostName+'で処理できませんでした。'),{status})
  }
  resolve(mode?await response.blob():await response.json())
 }catch(e){reject(e)}
};
window.LumenConnected=async()=>{
 try{const info=await api('status');if(!S.server&&!writeCount){location.reload();return}updateStatus(info)}
 catch(e){phoneOffline=true;phoneStatus();failed(e);return}
 phoneOffline=false;phoneStatus();retryThumbnails();
 if(pendingEdits.size){saveProblem();return}
 toast(hostName+'に再接続しました');
 if(!S.grid&&S.photo){if(photoIssue)retryPhoto();else schedule(0)}
};
window.LumenSaved=(ok,message)=>toast(message||(ok?'スマホに保存しました':'保存を中止しました'),3600);
window.LumenImported=async(ids,error)=>{
 try{
  if(ids?.length){
   updateStatus(await api('status'));
   await switchSource('local',ids[0]);toast(ids.length+' 枚を'+hostName+'に追加しました')
  }
  if(error)toast(error,5500)
 }catch(e){failed(e)}
};
window.LumenRecipe=async(text,error)=>{
 if(window.GradePage?.receiveLut(text,error))return;
 try{if(error)throw Error(error);if(text&&S.photo)await setRecipe(JSON.parse(text).edits,'設定の読み込み')}catch(e){failed(e)}
};

// The phone and desktop share a catalogue. Serialize edits and check the
// version at the time a queued write runs, not when a slider first moves.
function queuePhotoSave(photo,data){
 const id=photo.id;
 writeCount++;phoneStatus();
 writeChain=writeChain.catch(()=>{}).then(async()=>{
  const changes={...pendingEdits.get(id)?.changes,...data};
  try{
   const result=await api('save/'+id,{...changes,ifRevision:photo.revision});
   photo.revision=result.revision;pendingEdits.delete(id);
   return result
  }catch(e){
   pendingEdits.set(id,{photo,changes,error:e});throw e
  }finally{writeCount--;phoneStatus()}
 });
 writeChain.catch(e=>{
  if(!writeCount){
   if(!dialog.open)saveProblem();
   else toast('保存を確認してください　'+e.message,5000)
  }
 })
}
async function syncBeforeNavigation(){
 try{await writeChain}catch{}
 if(pendingEdits.size){saveProblem();throw Error('未保存の変更を確認してください。')}
}
function saveProblem(){
 const rec=pendingEdits.values().next().value;if(!rec)return;
 const {photo,changes,error}=rec,conflict=error.status===409;
 modal(conflict?'ほかの端末で変更されています':'変更を保存できません',`<p class="ellipsis">${esc(photo.name)}</p>
 <p class="note">${conflict?'サーバーの編集を保つため、自動保存を止めました。自分の現像設定を別バージョンとして残せます。評価や説明はサーバー側の値を使います。':esc(error.message)+'　'+hostName+'との接続を確認して再試行してください。'}</p>`+
 btn('discardLocal','refresh-cw','未保存の変更を破棄して再読込',false,'未保存の変更を破棄して再読込','','item')+
 (android?btn('nativeSettings','server',deviceLocal?'接続の設定':'PC への接続',false,'接続を確認','','item'):''),
 conflict?'別バージョンで保存':'再試行',async()=>{
  if(!conflict){queuePhotoSave(photo,changes);await writeChain;toast('保存しました');return}
  const remote=await api('photo/'+photo.id),date=new Date().toLocaleString('ja-JP');
  const versions=[{name:(android?'Android':'PC')+' '+date,date,edits:changes.edits||photo.edits},...remote.versions];
  await api('save/'+photo.id,{ifRevision:remote.revision,versions});
  await restoreServerPhoto(photo.id);toast('バージョンに保存しました')
 })
}
async function restoreServerPhoto(id){
 const remote=await api('photo/'+id);
 pendingEdits.delete(id);writeChain=Promise.resolve();phoneStatus();
 if(S.photo?.id===id){
  const p=S.items.find(v=>v.id===id);
  if(p)Object.assign(p,{edited:!!Object.keys(remote.edits).length,marks:remote.marks,rating:remote.marks.rating||0});
  thumbEdits.delete(id);collection._list=strip._list=null;await choose(id,!S.grid)
 }
}
function phoneStatus(){
 const pending=pendingEdits.size;
 if(!pocket){
  const el=$('#saveWarning');if(el)el.hidden=!pending;
  return
 }
 const device=S.server?.ai?.available?S.server.ai.device||'':'';
 const gpu=/DirectML|GPU|cuda/i.test(device);
 const coreML=/CoreML/i.test(device);
 for(const el of $$('[data-phone-status]')){
  el.classList.toggle('bad',!!pending||phoneOffline);el.classList.toggle('gpu',!pending&&!phoneOffline&&gpu);
  el.textContent=pending?'未保存':phoneOffline?'切断':writeCount?'保存中':deviceLocal?'端末':coreML?'CoreML':gpu?'GPU':device?'CPU':'接続';
  el.title=pending?'未保存の編集設定':phoneOffline?hostName+'との接続を確認':deviceLocal?'このスマホで現像':device?'PC の AI 処理　'+device:'PC 接続';
  el.setAttribute('aria-label',el.title)
 }
}
function phoneConnection(){
 if(pendingEdits.size){saveProblem();return}
 if(deviceLocal){
  const online=S.server;
  modal('このスマホで現像',`<div class="serverCard">${ico('smartphone')}<div><b>単体モード</b>
  <div class="small">Immich ${online?.connected?'接続済み　·　'+esc(online.url||''):'未接続'}</div></div></div>
  <p class="note">RAW 現像と書き出しをこのスマホで行います。ノイズ除去もこのスマホだけで使えます。AI ノイズ除去、AI マスク、AI 削除は、PC 版 Lumen と接続したときに使えます。</p>`+
  btn('connect','cloud',online?.connected?'Immich の接続設定':'Immich に接続',false,'Immich の接続設定','','item')+
  btn('nativeSettings','monitor','PC と接続して AI を使う',false,'PC と接続','','item')+
  btn('phoneRefresh','refresh-cw','再読み込み',false,'ライブラリを再読み込み','','item')+
  btn('phoneHelp','circle-help','操作ガイド',false,'操作ガイド','','item'));
  return
 }
 const online=phoneOffline?null:S.server,ai=online?.ai;
 const network=online?.mobileNetwork==='tailscale'?'Tailscale':online?.mobileNetwork==='lan'?'LAN':'';
 modal('サーバー接続',`<div class="serverCard">${ico('monitor')}<div><b>${online?'Windows 版 Lumen':'接続を確認'}</b>
 <div class="small">${online?(network?network+'　·　':'')+'Immich '+(online.connected?'接続済み':'未接続'):'PC 側の稼働状態と、Tailscale または LAN の接続を確認してください'}</div></div></div>
 <p>AI 処理　<strong>${esc(ai?.device||'確認できません')}</strong></p>
 <p class="note">現像と書き出しは PC で行います。AI は PC の GPU を優先し、利用できない場合は CPU で実行します。Immich の接続先は PC で設定できます。</p>`+
 (typeof android?.useLocal==='function'?btn('useLocal','smartphone','このスマホだけで使う（PC なし）',false,'このスマホだけで使う（PC なし）','','item'):'')+
 (android?btn('nativeSettings','server','ペアリングと接続先',false,'ペアリングと接続先','','item'):'')+
 btn('phoneRefresh','refresh-cw','再接続',false,'ライブラリを再読み込み','','item')+
 btn('phoneHelp','circle-help','操作ガイド',false,'操作ガイド','','item'))
}
function phoneHelp(){
 modal('スマホでの操作',`<p>写真をタップして開き、下部のツールを選びます。左右スワイプで前後の写真、ピンチで拡大、長押しで編集前を表示します。</p>
 <p>「編集」と「カラー」で項目名・数値・スライダーをダブルタップすると、その項目だけが初期値に戻ります。</p>
 <p>選別ではプレビューを表示します。星やフラグでの自動送りを切り替えられます。グリッド右上のチェックから複数選択できます。</p>
 <p>ノイズ除去と AI ノイズ除去は「編集」内の「ディテール」で適用します。初回は原寸で処理するため、時間がかかります。</p>
 <p>変更は${deviceLocal?'このスマホ':' PC '}のライブラリに自動保存されます。書き出し時にはスマホに保存するか、Immich に別画像として保存できます。</p>`+
 (deviceLocal?'<p>単体モードでは AI 機能を使えません。「接続」から PC と接続すると、AI ノイズ除去などを PC の GPU で処理できます。</p>':''))
}
function phoneLogo(){
 return '<img class="miniLogo" src="/static/logo.svg" alt=""><b class="wordmark">Lumen</b>'
}
function phoneChip(){
 return '<button type="button" data-do="phoneSettings" data-phone-status></button>'
}
// Redraw a bar only if it changed, and only its pressed buttons if that is all.
function phoneMarkup(el,html){
 if(el._markup===html)return;
 const plain=html.replaceAll('class="on ','class="');
 if(el._plain===plain&&el.firstElementChild){
  const next=document.createElement('template');next.innerHTML=html;
  const now=el.querySelectorAll('button');
  next.content.querySelectorAll('button').forEach((b,i)=>now[i].className=b.className)
 }else el.innerHTML=html;
 el._markup=html;el._plain=plain
}
function phoneRail(){
 const rail=$('#rail');
 const tab=(id,icon,label,on=false,v='')=>btn(id,icon,label,on,label,v);
 if(S.grid)phoneMarkup(rail,tab('phoneHome','images','写真',true)+tab('library','folders','アルバム')+tab('import','image-plus','追加')+tab('cull','list-checks','選別',S.cull)+tab('phoneSettings','server','接続'));
 else if(rawLocked())phoneMarkup(rail,tab('cull','list-checks','プレビューで選別')+tab('grid','layout-grid','一覧',false,'1')+tab('phoneSettings','server','接続'));
 else if(S.cull)phoneMarkup(rail,tab('advance','arrow-right','自動送り',prefs.advance!==false)+tab('peaking','focus','輪郭',S.peaking)+tab('pairview','split-square-horizontal','比較')+tab('tool','sliders-horizontal','編集',false,'edit')+tab('grid','layout-grid','一覧',false,'1'));
 else phoneMarkup(rail,tab('auto','wand-sparkles','自動')+
  [['presets','blend','プリセット'],['edit','sliders-horizontal','編集']].map(([key,icon,label])=>tab('tool',icon,label,S.tool===key,key)).join('')+
  tab('gradePage','palette','カラー')+tab('mobileAI','sparkles','ノイズ除去',!!(S.s.ai||S.s.denoise))+
  [['crop','crop','切り抜き'],['mask','circle-dashed','マスク'],['heal','eraser','削除']].map(([key,icon,label])=>tab('tool',icon,label,S.tool===key,key)).join('')+
  tab('tool','history','履歴',S.tool==='history','history')+tab('tool','info','情報',S.tool==='info','info')+tab('cull','flag','選別'));
}
function phoneChrome(){
 const bar=$('#mBar'),path=$('#pathbar'),toolbar=$('#toolbar'),p=S.photo;
 bar.hidden=false;
 document.body.classList.toggle('mGrid',!!S.grid);
 document.body.classList.toggle('mCull',!!S.cull);
 document.body.classList.toggle('multi',!!S.multi);
 document.body.classList.toggle('searching',phoneSearch&&!!S.grid);
 if(S.grid){
  phoneMarkup(bar,phoneLogo()+'<span class="flex"></span>'+phoneChip()+btn('mSearch','search','写真を検索')+btn('mGridMenu','ellipsis-vertical','一覧のメニュー'));
  phoneMarkup(path,btn('library',null,'ライブラリを選択',false,sourceName(),'','mSource')+ico('chevron-down')+
   `<span class="flex small">${S.multi?S.selected.size+' 枚を選択':filtered().length+(S.next?'+':'')+' 枚'}</span>`+
   btn('filters','list-filter','フィルター',!!(S.raw||S.favorite||S.edited||S.stars||S.flag||S.stack||S.labelFilter!==-1||advFns.length))+
   btn('mSelect',S.multi?'x':'square-check-big',S.multi?'複数選択を終了':'複数選択',S.multi));
  phoneMarkup(toolbar,S.multi?btn('mSelectAll','list-checks','表示中の写真をすべて選択',false,'すべて')+
   (S.selected.size>=2?btn('pairview','split-square-horizontal','別の写真と比較')+btn('offsetExposure','sun','露光量をまとめて加減'):'')+
   (clipboard?btn('pasteOptions','clipboard-paste','項目を選んで貼り付け'):'')+btn('export','share','書き出し')+btn('moreTools','ellipsis','その他の操作'):'');
  toolbar.hidden=!S.multi;
  path.hidden=false
 }else{
  const pos=filtered().findIndex(x=>x.id===p?.id)+1;
  phoneMarkup(bar,btn('mBack','chevron-left','写真一覧へ戻る')+
   `<div class="flex mName"><b class="ellipsis">${esc(p?.name||'写真')}</b><small>${S.cull?'選別  ·  プレビュー':pos+' / '+filtered().length+(S.next?'+':'')}</small></div>`+
   phoneChip()+(S.cull?'':btn('undo','undo-2','元に戻す')+btn('redo','redo-2','やり直す'))+
   btn('export','share','書き出し')+btn('moreTools','ellipsis-vertical','その他の操作'));
  phoneMarkup(path,'');path.hidden=true;
  const m=p?.marks||{};
  toolbar.hidden=!!S.tool&&!S.cull;
  phoneMarkup(toolbar,btn('prev','chevron-left','前の写真')+
   Array.from({length:5},(_,i)=>btn('rate','star',(i+1)+' つ星',false,'',i+1,i<(m.rating??p?.exif?.rating??0)?'solid':'')).join('')+
   btn('flag','flag','採用',m.flag===1,'',1,m.flag===1?'solid':'')+btn('flag','flag-off','除外',m.flag===-1,'',-1)+
   btn('heart','heart','お気に入り',false,'','',p?.favorite?'solid':'')+btn('next','chevron-right','次の写真'))
 }
 phoneRail();phoneStatus();
 if(!S.grid)$('#filters').hidden=true
}
function phoneTabs(){
 const all=[['basic','基本'],['light','ライト'],['color','カラー'],['effects','効果'],['detail','ディテール'],['mixer','ミキサー'],['point','ポイント'],['grading','グレーディング'],['calibration','キャリブレーション'],['glow','光彩'],['optics','レンズ'],['blur','ぼかし'],['geometry','変形']];
 const bar=document.createElement('div');bar.id='mPanels';
 bar.innerHTML='<div>'+all.map(([k,n])=>btn('phoneGroup',null,n,k===phoneGroup,n,k)).join('')+'</div>'+btn('tool','check','調整を完了',false,'','edit');
 editor.prepend(bar);phoneShowGroup()
}
// Show the chosen group of the edit panel, which already holds all of them.
function phoneShowGroup(){
 const bar=editor.querySelector('#mPanels');if(!bar)return false;
 for(const node of editor.children){
  if(node===bar)continue;
  if(node.matches('details.group')){
   node.open=node.dataset.sec===phoneGroup;node.hidden=!node.open
  }else node.hidden=phoneGroup!=='basic'
 }
 for(const b of bar.querySelectorAll('[data-do=phoneGroup]'))b.classList.toggle('on',b.dataset.v===phoneGroup);
 const active=bar.querySelector('.on');if(active)bar.firstChild.scrollLeft=active.offsetLeft-bar.firstChild.offsetLeft-(bar.firstChild.clientWidth-active.offsetWidth)/2;
 return true
}
function phoneAction(id,v,el){
 switch(id){
 case 'phoneSettings':phoneConnection();break;
 case 'nativeSettings':android?.settings();break;
 case 'useLocal':if(dialog.open)dialog.close();android?.useLocal?.();break;
 case 'phoneHelp':phoneHelp();break;
 case 'phoneRefresh':syncBeforeNavigation().then(()=>location.reload()).catch(failed);break;
 case 'phoneHome':if(!S.server){phoneConnection();break}switchSource(S.server.connected?'cloud':S.server.local?'local':'sample').catch(failed);break;
 case 'phoneGroup':phoneGroup=v;editor.scrollTop=0;if(phoneShowGroup()){drawCurve();drawHistogram();drawWheel()}else drawPanel();break;
 case 'mobileAI':case 'jumpAI':phoneGroup='detail';showTool('edit');editor.scrollTop=0;break;
 case 'mBack':document.body.classList.remove('clean');S.compare=0;setGrid(1);break;
 case 'mSearch':phoneSearch=!phoneSearch;phoneChrome();if(phoneSearch)$('#query').focus();break;
 case 'mGridMenu':{
  const items=[['sort','arrow-up-down','並べ替え'],['mSearch','search','写真を検索'],['mRefresh','refresh-cw','一覧を更新'],['phoneHelp','circle-help','使い方']];
  if(collection.querySelector('.thumbIssue'))items.unshift(['mRetry','refresh-cw','未表示の写真を再取得']);
  if(batchUndo)items.unshift(['undoBatch','undo-2','一括編集を取り消す']);
  modal('ライブラリ',items.map(([k,i,n])=>btn(k,i,n,false,n,'','item')).join(''));break
 }
 case 'mRetry':retryThumbnails();break;
 case 'mRefresh':loadList(true).catch(failed);break;
 case 'mSelect':S.multi=!S.multi;S.selected=new Set(S.photo?[S.photo.id]:[]);drawPhotos(false);break;
 case 'mSelectAll':S.selected=new Set(filtered().map(p=>p.id));drawPhotos(false);break;
 case 'cull':
  if(S.grid&&S.cull&&S.photo){setGrid(0);break}
  if(!S.photo){toast('選別する写真がありません');break}
  S.multi=false;return false;
 case 'library':library.hidden=!library.hidden;drawLibrary();break;
 case 'mLibraryClose':library.hidden=true;break;
 case 'rate':if(!S.cull&&S.photo?.marks?.rating===+v){rateAndMove('rate',0,false).catch(failed);break}return false;
 case 'advance':case 'peaking':return false;
 default:return false
 }
 return true
}
window.LumenBack=()=>{
 if(dialog.open){if(!taskRunning)dialog.close();return true}
 if(window.GradePage?.back())return true;
 const pair=$('#pairView');if(pair){pair.querySelector('[data-pv=exit]')?.click();return true}
 if(!library.hidden){library.hidden=true;return true}
 if(document.body.classList.contains('clean')){document.body.classList.remove('clean');fit();return true}
 if(!$('#filters').hidden){$('#filters').hidden=true;return true}
 if(S.grid&&phoneSearch){phoneSearch=false;phoneChrome();return true}
 if(S.grid&&S.multi){phoneAction('mSelect');return true}
 if(!S.grid){
  if(S.compare){compare(0);return true}
  if($('#curve')?.clientWidth){toggleCurve();return true}
  if(S.zoom){resetPhoneZoom();fit();schedule(0);return true}
  if(S.fxPick){S.fxPick='';drawPanel();return true}
 if(S.tool){showTool('');return true}
  setGrid(1);return true
 }
 if(pendingEdits.size){saveProblem();return true}
 if(writeCount){toast('保存しています');return true}
 return false
};
if(pocket){
 S.tool='';S.strip=false;S.grid=1;
 $('#mBar').hidden=false;$('#mBar').innerHTML=phoneLogo()+'<span class="flex"></span>'+phoneChip();
 document.body.classList.add('mGrid');phoneStatus();
 $('#search').insertAdjacentHTML('beforeend',btn('mSearch','x','検索欄を閉じる'));
 $('#search [data-do=mSearch]').type='button';
 collection.addEventListener('contextmenu',e=>{
  const id=e.target.closest('[data-id]')?.dataset.id;if(!id)return;
  e.preventDefault();S.multi=true;choose(id,false).catch(failed)
 });
 box.oncontextmenu=e=>e.preventDefault()
}
const pointers=new Map();
let pinch=null,motion=null,holdTimer=0,tapTimer=0,lastTap=0;
function phoneEdge(){
 return S.zoom>1.1?3000:clamp(Math.round(Math.max(stage.clientWidth,stage.clientHeight)*Math.min(2.2,devicePixelRatio)),1080,1800)
}
function phoneScale(w,h,nw,nh){return Math.min(w/nw,h/nh)*(S.zoom||1)}
function resetPhoneZoom(){
 pointers.clear();pinch=null;motion=null;clearTimeout(holdTimer);clearTimeout(tapTimer);lastTap=0;
 S.x=S.y=S.zoom=0
}
function phoneGesture(e){
 if(e.button!==0||S.grid)return;
 clearTimeout(holdTimer);clearTimeout(tapTimer);
 const pos=ev=>[ev.clientX,ev.clientY];
 pointers.set(e.pointerId,pos(e));box.setPointerCapture(e.pointerId);
 if(pointers.size===2){
  const [[x,y],[u,v]]=[...pointers.values()];
  const r=stage.getBoundingClientRect();
  pinch={base:S.zoom||1,d:Math.max(4,Math.hypot(x-u,y-v)),x:(x+u-r.left-r.right)/2-S.x,y:(y+v-r.top-r.bottom)/2-S.y};
  if(motion?.held)compare(0);
  motion=null;lastTap=0;return
 }
 if(pointers.size!==1)return;
 const record=motion={at:performance.now(),x:e.clientX,y:e.clientY,ox:S.x,oy:S.y,zoom:S.zoom,photo:S.photo};
 if(!S.cull&&!rawLocked())holdTimer=setTimeout(()=>{
  if(record!==motion||record.moved||pinch||S.photo!==record.photo)return;
  record.held=true;compare(2).catch(failed)
 },400)
}
if(pocket){
 box.addEventListener('pointermove',e=>{
  if(!pointers.has(e.pointerId))return;
  pointers.set(e.pointerId,[e.clientX,e.clientY]);
  if(pinch&&pointers.size===2){
   const [[x,y],[u,v]]=[...pointers.values()],r=stage.getBoundingClientRect();
   const k=clamp(pinch.base*Math.hypot(x-u,y-v)/pinch.d,1,8);
   S.x=(x+u-r.left-r.right)/2-pinch.x*k/pinch.base;
   S.y=(y+v-r.top-r.bottom)/2-pinch.y*k/pinch.base;
   S.zoom=k>1.01?k:0;fit();return
  }
  if(!motion||motion.held||pinch)return;
  const dx=e.clientX-motion.x,dy=e.clientY-motion.y;
  if(Math.hypot(dx,dy)>8){motion.moved=true;clearTimeout(holdTimer)}
  if(motion.zoom){S.x=motion.ox+dx;S.y=motion.oy+dy;fit()}
 });
 const end=ev=>{
  if(!pointers.delete(ev.pointerId))return;
  clearTimeout(holdTimer);
  if(pointers.size)return;
  if(pinch){const prev=pinch.base;pinch=null;motion=null;if((prev>1.1)!==(S.zoom>1.1))schedule(0);return}
  const m=motion;motion=null;
  if(!m||m.photo!==S.photo)return;
  if(m.held){compare(0);return}
  if(ev.type!=='pointerup')return;
  const dx=ev.clientX-m.x,dy=ev.clientY-m.y;
  if(!m.zoom&&Math.abs(dx)>55&&Math.abs(dx)>1.6*Math.abs(dy)){
   go(dx<0?1:-1).catch(failed);return
  }
  if(m.moved||performance.now()-m.at>400)return;
  const now=performance.now();
  if(lastTap&&now-lastTap<300){
   const [x,y]=localPoint(ev),k=m.zoom?0:2.5;
   S.x=(.5-x)*box.clientWidth*k;S.y=(.5-y)*box.clientHeight*k;S.zoom=k;
   fit();schedule(0);lastTap=0
  }else{
   lastTap=now;
   tapTimer=setTimeout(()=>{if(m.photo===S.photo&&!S.grid){document.body.classList.toggle('clean');fit()}},305)
  }
 };
 for(const ev of ['pointerup','pointercancel','lostpointercapture'])box.addEventListener(ev,end);
 window.addEventListener('blur',()=>{clearTimeout(holdTimer);clearTimeout(tapTimer);pointers.clear();motion=pinch=null})
}
