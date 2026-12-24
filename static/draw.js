"use strict";
// Layers that bring their own picture (text, shapes, painting), bend what lies
// below, or hold a piece of the photo; and what the crop tool can do beyond a
// box. What exists, with every range and default, comes from draw.json, which
// the engine and the native app read too. The photo side is in handles.js.
let DRAW={kinds:[],ink:[],line:[],warp:[],text:[],shapes:[],shape:[],radii:[],toolGroups:[],tools:[],reshapes:[],liquify:{tools:[],params:[]},face:[],free:[],image:[],channels:[],channel:[],scale:[],canvas:[],parts:[],labels:[],notes:[]};
fetch('/static/draw.json').then(r=>r.json()).then(v=>{
 DRAW=v;layerKinds.splice(0,layerKinds.length,...v.kinds);
 if(['mask','crop','info'].includes(S.tool)&&S.photo&&!S.grid)drawPanel()
}).catch(()=>{});

// ---- Settings of the tools. They are this browser's, not the photo's.
const uiValues=new WeakSet();
const uiOnly=at=>at===S||uiValues.has(at);
S.draw={tool:'brush',group:'draw',last:{},set:{},ink:{},push:'push',liquify:{}};
try{Object.assign(S.draw,JSON.parse(localStorage.getItem('lumen-draw')||'{}'))}catch{}
uiValues.add(S.draw.liquify);
const toolOf=(id=S.draw.tool)=>DRAW.tools.find(t=>t.id===id)||DRAW.tools[0];
const toolSettings=(kind,id)=>{const at=S.draw[kind][id]??={};uiValues.add(at);return at};
const toolValues=()=>toolSettings('set',S.draw.tool);
const toolInk=()=>toolSettings('ink',S.draw.tool);
// The painting colour is one for all tools.
function keepTools(at,key){
 if(key==='color'&&at===toolValues())for(const t of DRAW.tools)if(t.params.some(p=>paramKey(p)==='color'))toolSettings('set',t.id).color=at.color;
 localStorage.setItem('lumen-draw',JSON.stringify(S.draw))
}
// The value of a tool's setting, or its default.
function toolValue(key){
 const t=toolOf(),p=t&&[...t.params,...t.more||[]].find(p=>paramKey(p)===key);
 return toolValues()[key]??(p?paramDef(p):undefined)
}
const pinList=l=>l?.kind==='reshape'&&(l.reshape?.type||'liquify')==='puppet'?l.reshape.pins:warpHome(l)?.warp?.pins;
// What carries a layer's `warp`.
const warpHome=l=>l&&({text:l.text,shape:l.shape,image:l.image,reshape:l.reshape?.type==='free'?l.reshape:null}[l.kind]||null);
function drawRoot(root,l){
 switch(root){
 case 'tool':return toolValues();
 case 'toolInk':return toolInk();
 case 'liquify':return S.draw.liquify;
 case 'scale':return S.s.contentScale??={};
 case 'canvas':return S.s.canvas??={};
 case 'face':return l?.reshape?.faces?.[S.face];
 case 'pin':return pinList(l)?.[S.pin]
 }
}
// Leave every way of working on the photo that belongs to one layer.
function rest(){
 Object.assign(S,{editMask:!drawnKinds.includes(curLayer()?.kind)||curLayer()?.kind==='image'&&!!maskOf(curLayer())?.parts?.length&&!ownPhoto(curLayer()),
  grip:'',pin:-1,face:0,srcPick:false,area:null,knot:null,shapeDraw:false,quadFrom:false,trail:null})
}
const drawnKinds=['text','shape','paint','reshape','image'];
// True while the photo works on the layer itself, not on its mask.
const onContent=()=>{const l=curLayer();return S.tool==='mask'&&!S.addLayer&&!S.addMask&&!S.fxPick&&!!l&&drawnKinds.includes(l.kind)&&(!S.editMask||!curPart())};
const maskPart=()=>onContent()?undefined:curPart();

// ---- New layers and mask parts
function startLayer(layer,under){
 const v=layer.kind;
 if(v==='text')layer.text={text:'テキスト',size:12,weight:700,align:'center',x:.5,y:.45,fill:{color:'#ffffff'}};
 if(v==='shape')layer.shape={type:'rect',x:.5,y:.5,w:.4,h:.3,fill:{color:toolSettings('set','brush').color||'#e03a2f'}};
 if(v==='paint')layer.paint={strokes:[]};
 if(v==='reshape')layer.reshape={type:'liquify'};
 if(v==='cut'){
  // Cut out what the layer below selects, or ask what to cut out.
  const from=maskOf(under),own=from?.parts?.length;
  layer.kind='image';layer.image={asset:'@base',cut:own?copy(from):{}};S.addMask=!own
 }
}
function startPart(part){
 if(part.kind==='text')part.text={text:'テキスト',size:18,weight:800,align:'center',x:.5,y:.4};
 if(part.kind==='path')part.shape={type:'path',x:.5,y:.5,w:1,h:1,paths:[]};
 if(part.kind==='channel')part.channel='luma';
 if(['text','path','channel','saved'].includes(part.kind)){delete part.strokes;delete part.x;delete part.y;delete part.r}
}
const partName=m=>m.kind==='saved'?S.s.selections?.find(v=>v.id===m.id)?.name||'保存した範囲':[...maskTypes,...DRAW.parts].find(a=>a[0]===m.kind)?.[m.kind==='path'||m.kind==='text'||m.kind==='channel'?2:2]||'マスク';

// ---- Panels
const tiles=(id,list,on)=>`<div class="toolgrid ${list.some(v=>v[2].length>5)?'three':''}">${list.map(([k,i,n])=>btn(id,i,n,k===on,n,k)).join('')}</div>`;
const seg=(id,list,on)=>`<div class="seg">${list.map(([k,n])=>btn(id,null,n,k===on,n,k)).join('')}</div>`;
function targetRow(l){
 return drawnKinds.includes(l.kind)&&maskOf(l)?.parts?.length?`<div class="small">写真の上で操作するもの</div>${seg('editMask',[['0',ownPhoto(l)?'位置と大きさ':'レイヤー'],['1',ownPhoto(l)?'切り抜く範囲':'マスク']],S.editMask?'1':'0')}`:''
}
const boxed=l=>['text','shape','image'].includes(l?.kind);
function placeFold(l){
 let body='';
 if(boxed(l)){
  const near=siblings(S.s.layers,l).filter(i=>boxed(S.s.layers[i])).length;
  body=`<div class="alignrow">${[['left','align-start-vertical','左端'],['center','align-center-vertical','左右の中央'],['right','align-end-vertical','右端'],['top','align-start-horizontal','上端'],['middle','align-center-horizontal','上下の中央'],['bottom','align-end-horizontal','下端']].map(([k,i,n])=>btn('alignTo',i,n+'にそろえる',false,'',k)).join('')}${near>2?btn('spread','columns-3','同じ階層のレイヤーを横に等間隔',false,'','x')+btn('spread','rows-3','同じ階層のレイヤーを縦に等間隔',false,'','y'):''}</div>`
 }
 const label=DRAW.labels[l.label-1];
 return fold('layer-place',body?'整列と目印':'色の目印',body+laySelect('layer.label','一覧に付ける色',[['','なし'],...DRAW.labels.map((v,i)=>[i+1,v[1]])],l.label||''),label?label[1]:'')
}
function textBody(t,at){
 const name=fontList?.find(f=>f.id===t.font)?.name||t.font||'標準の書体';
 return `<label class="field">文字<textarea data-lay="${at}.text" data-of="${fieldOf()}" data-name="文字" rows="3" maxlength="4000">${esc(t.text||'')}</textarea></label>
 <button class="item fontBtn" data-do="fontPick" data-v="${at}" title="書体を選ぶ">${ico('type')}<span class="flex ellipsis">${esc(name)}</span>${ico('chevron-right')}</button>${params(DRAW.text,t,at)}`
}
// Fill and outline of text and shapes, each of which can be left out.
function inkFolds(v,at){
 const has=(key,name)=>`<label class="check"><input type="checkbox" data-part="${at}.${key}" ${v[key]?'checked':''}>${name}</label>`;
 return fold('ink-fill','塗り',has('fill','塗る')+(v.fill?params(DRAW.ink,v.fill,at+'.fill'):''),v.fill?'':'なし')+
  fold('ink-line','線',has('line','線を付ける')+(v.line?params(DRAW.line,v.line,at+'.line'):''),v.line?'使用中':'')
}
function warpFold(v,at,own=false){
 const w=v.warp||{},used=w.style&&w.style!=='none'&&w.bend||w.side||w.tall||w.net||w.corners||w.pins?.length;
 const notes={corners:'写真の上で、4 隅の点を動かします。',net:'写真の上で、16 個の点を動かして曲げます。',pins:'写真の上でクリックしてピンを刺し、ドラッグして引っぱります。動かしたくない所にもピンを刺します。'};
 return fold('layer-warp','ワープ',params(DRAW.warp,w,at+'.warp')+`<div class="small">写真の上で動かすもの</div>${seg('grip',[['','全体'],['corners','4 隅'],['net','網'],['pins','ピン']],S.grip||'')}${notes[S.grip]?`<p class="note">${notes[S.grip]}</p>`:''}${S.grip==='pins'?pinRow(w,at+'.warp'):''}${used?btn('warpReset','rotate-ccw','曲げ方をすべて戻す',false,'曲げ方を戻す'):''}`,used?'使用中':'')
}
function pinRow(v,at){
 const list=v.pins||[],p=list[S.pin];
 return laySelect(at+'.mode','動き方',[['rigid','形を保つ'],['similar','伸び縮みする']],v.mode||'rigid')+
  (p?lay('pin.4','選んだピンの回転',-180,180,1,0,p):'')+`<div class="row"><span class="small flex">ピン ${list.length} 本</span>${p?btn('pinRemove','trash-2','選んだピンを抜く',false,'ピンを抜く'):''}${list.length?btn('pinClear','rotate-ccw','すべてのピンを抜く',false,'すべて抜く'):''}</div>`
}
function penRow(s){
 const parts=s.paths||[],open=parts.length&&!parts.at(-1).closed&&parts.at(-1).points.length;
 return `<div class="small">写真の上で動かすもの</div>${seg('penMode',[['pen','点と曲線'],['','全体']],S.grip===''&&S.penWhole?'':'pen')}
 <p class="note">クリックで角、ドラッグで曲線の点を置きます。最初の点をクリックすると閉じます。点をダブルクリックすると、角と曲線が入れ替わります。</p>
 <div class="row wrap">${btn('knotRemove','trash-2','選んだ点を削除',false,'点を削除')}${btn('knotUndo','undo-2','最後の点を取り消す',false,'1 点戻す')}${open?btn('pathClose','circle-dot','今の線を閉じる',false,'閉じる')+btn('pathNext','plus','今の線を終えて、次の線を引く',false,'次の線'):''}${parts.length?btn('pathClear','rotate-ccw','描いた線をすべて消す',false,'描き直す'):''}</div>`
}
// The settings of one of these layers, or null for the other kinds.
function drawBody(l){
 switch(l.kind){
 case 'fill':return `<h3>塗りつぶし</h3>${params(DRAW.ink,l.fill??={},'fill')}`;
 case 'text':return `<h3>文字</h3>${textBody(l.text??={},'text')}<p class="note">写真の上でドラッグすると動きます。四角の点で大きさ、上の丸で回転します。</p>`;
 case 'shape':{
  const s=l.shape??={type:'rect'};
  return `<h3>図形</h3>${tiles('shapeType',DRAW.shapes,s.type||'rect')}${s.type==='path'?penRow(s):`<div class="row">${btn('shapeDraw','square-dashed-mouse-pointer','写真の上をドラッグして、大きさと場所を決める',S.shapeDraw,'ドラッグして描く')}</div>`}${params(DRAW.shape,s,'shape')}`
 }
 case 'image':{
  const g=l.image??={},own=ownPhoto(l),src=!own&&g.asset&&S.items.find(p=>p.id===g.asset);
  return `<h3>${own?'切り抜きのコピー':'画像'}</h3>${own?'<p class="note">この写真の一部を写し取ったものです。写真の上で動かしたり、大きさを変えたり、曲げたりできます。</p>':`<div class="row">${src?`<img src="${thumb(src)}" alt="" style="width:64px;height:48px;object-fit:cover">`:''}<span class="flex small ellipsis">${esc(g.name||(g.asset?'選択した写真':'写真が選ばれていません'))}</span>${btn('layerImage','image','写真を選択',false,'選択')}</div>`}
  ${params(DRAW.image,g,'image')}${!own&&g.asset?btn('autoAlign','move-diagonal','同じ場所を写した 2 枚の位置を自動で合わせる',false,'位置を自動で合わせる','','outline'):''}${own?'':'<p class="note">選んだ写真に保存してある編集を反映して重ねます。</p>'}`
 }
 case 'paint':return paintBody(l);
 case 'reshape':return reshapeBody(l)
 }
 return null
}
function layerFolds(l){
 switch(l.kind){
 case 'text':return inkFolds(l.text,'text')+warpFold(l.text,'text');
 case 'shape':return inkFolds(l.shape,'shape')+(l.shape.type==='rect'?fold('shape-radii','角ごとの丸み',params(DRAW.radii.map(p=>[...p.slice(0,5),l.shape.radius||0]),l.shape,'shape')):'')+warpFold(l.shape,'shape');
 case 'image':return warpFold(l.image,'image');
 case 'paint':return paintFolds(l);
 case 'reshape':return reshapeFolds(l)
 }
 return ''
}
function paintBody(l){
 const t=toolOf();if(!t)return '';
 const at=toolValues(),group=S.draw.group,src=S.source;
 return `<h3>描画と修復</h3>${seg('paintGroup',DRAW.toolGroups,group)}${tiles('paintTool',DRAW.tools.filter(v=>v.group===group).map(v=>[v.id,v.icon,v.name]),t.id)}
 <p class="note"><b>${esc(t.name)}</b>　${esc(t.note)}</p>${t.way==='source'?`<div class="row">${btn('srcPick','crosshair','写真の上でコピー元をクリック（Alt を押しながらクリックでも決まります）',S.srcPick,'コピー元を指定')}<span class="small flex">${S.srcPick?'写真をクリック':src?'指定済み':'まだありません'}</span></div>
 <label class="check"><input type="checkbox" data-tool-flag="loose" ${S.draw.loose?'checked':''}>線ごとに同じ場所から写す</label>`:''}${t.way==='patch'&&S.area?`<div class="row"><span class="small flex">囲んだ範囲をドラッグしてください</span>${btn('areaClear','x','囲み直す',false,'囲み直す')}</div>`:''}${params(t.params,at,'tool')}${t.ink?params(t.ink,toolInk(),'toolInk'):''}`
}
function paintFolds(l){
 const t=toolOf(),list=l.paint?.strokes||[];if(!t)return '';
 const from=Math.max(0,list.length-60);
 const rows=list.map((v,i)=>[v,i]).slice(from).reverse().map(([v,i])=>{const o=toolOf(v.tool);return `<div class="row">${ico(o?.icon||'brush')}<span class="flex small ellipsis">${esc(o?.name||'')} ${i+1}</span>${v.color?`<i class="dot" style="--c:${esc(v.color)}"></i>`:''}${btn('strokeHide',v.hidden?'eye-off':'eye','表示切り替え',false,'',i)}${btn('strokeRemove','trash-2','削除',false,'',i)}</div>`}).join('');
 return (t.more?fold('paint-more','ブラシの詳細',params(t.more,toolValues(),'tool')):'')+
  fold('paint-list','描いたもの',(list.length?`<div class="row">${btn('strokeUndo','undo-2','最後の 1 つを取り消す',false,'1 つ戻す')}${btn('strokeClear','trash-2','すべて消す',false,'すべて消す')}</div>`:'<p class="note">まだ何も描いていません。</p>')+rows+(from?`<p class="note">ほかに ${from} 個あります。</p>`:''),list.length?list.length+' 個':'')
}
function reshapeBody(l){
 const r=l.reshape??={type:'liquify'},type=r.type||'liquify';
 // Where the photo no longer reaches.
 const edge=params(DRAW.free.filter(p=>p.key==='edge'),r,'reshape');
 const head=`<h3>ゆがみと変形</h3>${tiles('reshapeType',DRAW.reshapes,type)}`;
 if(type==='liquify')return head+tiles('pushTool',DRAW.liquify.tools,S.grip==='face'?'':S.draw.push)+'<p class="note">写真の上をなぞります。渦巻き、縮小、膨張は、押し続けるほど強くかかります。「固定」でなぞった所は動きません。</p>'+
  params(DRAW.liquify.params,S.draw.liquify,'liquify')+(r.strokes?.length?`<div class="row">${btn('pushUndo','undo-2','最後のひと筆を取り消す',false,'1 つ戻す')}${btn('pushClear','trash-2','ブラシのゆがみをすべて消す',false,'すべて消す')}</div>`:'');
 if(type==='puppet')return head+'<p class="note">写真の上をクリックしてピンを刺し、ドラッグして引っぱります。動かしたくない所にもピンを刺します。</p>'+pinRow(r,'reshape')+edge;
 if(type==='perspective'){
  const n=r.quads?.length||0;
  return head+`<p class="note">${n?S.quadFrom?'建物の壁など、平らな面の角に 4 点を合わせます。':'4 点を動かすと、その面の向きが変わります。':'建物の壁など、平らな面をドラッグで囲みます。'}</p>${n?seg('quadFrom',[['1','面に合わせる'],['','向きを変える']],S.quadFrom?'1':''):''}<div class="row">${btn('quadAdd','plus','面を追加',false,'面を追加')}${n?btn('quadStraight','square','選んだ面を長方形に見えるようにする',false,'正面向きにする')+btn('quadRemove','trash-2','選んだ面を削除',false,'削除'):''}</div>${edge}`
 }
 return head+'<p class="note">写真の上の四角で、大きさ、位置、回転を変えます。</p>'+params(DRAW.free,r,'reshape')+btn('freeReset','rotate-ccw','変形を元に戻す',false,'元に戻す')
}
function reshapeFolds(l){
 const r=l.reshape,type=r.type||'liquify';
 if(type==='free')return warpFold(r,'reshape');
 if(type!=='liquify')return '';
 const faces=r.faces||[],f=faces[S.face];
 return fold('faces','顔のパーツ',`<div class="row wrap">${faces.map((_,i)=>btn('faceSelect','scan-face','顔 '+(i+1),i===S.face&&S.grip==='face','顔 '+(i+1),i)).join('')}${btn('faceAdd','user-round-plus','顔の位置を指定',false,'顔を追加')}</div>`+
  (f?`<p class="note">写真の上の枠を顔に合わせ、5 つの点を目、鼻、口の両端に合わせます。</p>${DRAW.face.map(([name,list])=>`<h3>${name}</h3>`+list.map(([k,n])=>lay('face.'+k,n,-100,100,1,0,f)).join('')).join('')}${btn('faceRemove','trash-2','この顔の調整を削除',false,'この顔を削除')}`:'<p class="note">「顔を追加」を押し、写真の上で顔の位置を合わせると、目や口、輪郭を調整できます。</p>'),faces.length?faces.length+' 人':'')
}
// The settings of the mask parts of this file, or null for the others.
function drawPart(m){
 if(m.kind==='text')return textBody(m.text??={},'part.text')+partEdges();
 if(m.kind==='path')return penRow(m.shape??={type:'path',x:.5,y:.5,w:1,h:1,paths:[]})+layCheck('part.shape.holes','重なりをくり抜く',m.shape.holes)+partEdges();
 if(m.kind==='channel')return laySelect('part.channel','チャンネル',DRAW.channels,m.channel||'luma')+params(DRAW.channel,m,'part')+partEdges();
 if(m.kind==='saved')return `<p class="note">保存した範囲をそのまま使います。元の範囲を保存し直すと、ここにも反映されます。</p><div class="row">${btn('savedRename','pencil','名前を変更',false,'名前を変更',m.id)}${btn('savedRemove','trash-2','保存した範囲を削除',false,'保存から削除',m.id)}</div>`+partEdges();
 return null
}
const partEdges=()=>lay('part.feather','ぼかし',0,100,1,0,curPart())+lay('part.refine','境界を調整',0,100,1,0,curPart());

function compsPart(){
 const list=S.s.comps||[];
 return fold('layer-comps','レイヤーカンプ',`<p class="note">今のレイヤーの並び、表示、設定をまとめて残し、いつでも切り替えられます。</p>${list.map((c,i)=>`<div class="row">${btn('compUse','layers',c.name,false,c.name,i,'item flex ellipsis')}${btn('compSave','refresh-cw','今の状態で上書き',false,'',i)}${btn('compRemove','trash-2','削除',false,'',i)}</div>`).join('')}${btn('compAdd','plus','今の状態を残す',false,'今の状態を残す','','outline')}`,list.length?list.length+' 件':'')
}

// ---- What the crop tool can do beyond a box
function cropExtras(){
 const quad=!!S.s.cropQuad,view=S.cropView;
 const c=S.s.contentScale||{},v=S.s.canvas||{};
 return `${view?`<div class="space"><p class="note">${view==='keep'?'残したい所をなぞります。':'仕上がりを表示しています。'}</p>${btn('cropView','crop','切り抜きの枠を表示',false,'切り抜きの枠に戻る','','outline')}</div>`:`<div class="space"><div class="row wrap">${btn('ruler','ruler','まっすぐにしたい線を写真の上でなぞり、傾きを直す',S.ruler,'線で傾きを直す')}${btn('cropQuad','box','斜めに写った看板や書類を、4 隅を合わせて正面から切り抜く',quad,'遠近法の切り抜き')}</div>${S.ruler?'<p class="note">水平または垂直にしたい線を、写真の上でドラッグします。</p>':quad?'<p class="note">4 つの点を、まっすぐにしたい面の角に合わせます。</p>':''}</div>`}`+
 fold('crop-scale','内容に応じた拡大・縮小',params(DRAW.scale,c,'scale')+`<div class="row wrap">${btn('keepBrush','brush','縮めたくない所を写真の上でなぞる',view==='keep','残す所を塗る')}${c.keep?.length?btn('keepClear','trash-2','塗った所をすべて消す',false,'塗りを消す'):''}${S.s.contentScale?btn('scaleReset','rotate-ccw','元の大きさに戻す',false,'元に戻す'):''}</div>${view==='keep'?brushControls():''}<p class="note">人や建物の形をなるべく保ったまま、幅や高さを変えます。</p>`,(c.w??100)!==100||(c.h??100)!==100?`${c.w??100} × ${c.h??100} %`:'')+
 fold('crop-canvas','キャンバスサイズ',params(DRAW.canvas,v,'canvas')+(S.s.canvas?btn('canvasReset','rotate-ccw','余白をなくす',false,'余白をなくす'):'')+'<p class="note">写真のまわりに余白を足します。「写真の続きを描く」を選ぶと、余白を写真の模様で埋めます。</p>',v.left||v.top||v.right||v.bottom?'使用中':'')
}

// ---- Fields. True when the field belongs here.
function drawInput(el,done){
 const d=el.dataset,l=curLayer();
 if(d.toolFlag){if(done){if(el.checked)S.draw[d.toolFlag]=true;else delete S.draw[d.toolFlag];S.srcOffset=null;keepTools()}return true}
 if(d.part!==undefined){
  if(!done)return true;
  const {at,key}=layerPath(d.part);if(!at)return true;
  at[key]=el.checked?key==='line'?{color:'#000000',width:3}:{color:'#ffffff'}:null;
  S.sections.add('ink-'+key);commit(key==='line'?'線':'塗り',null,true);return true
 }
 if(d.noteText!==undefined){
  const n=S.s.notes?.[+d.noteText];if(!n)return true;
  n.text=el.value.slice(0,1000);if(done)commit('メモ',null,true);return true
 }
 if(d.lay&&/^(scale|canvas)\./.test(d.lay)&&S.cropView!=='result'){S.cropView='result';schedule(0)}
 if(d.lay&&done&&d.lay==='text.text'&&l?.text&&!el.value)el.value=' ';
 return false
}

// ---- Buttons. True when the button belongs here.
let fontList=null;
async function pickFont(at){
 fontList??=await api('fonts');
 const now=layerPath(at+'.font'),cur=now.at?.[now.key]||'',here=S.photo;
 const list=[{id:'',name:'標準の書体',ja:true},...fontList];
 modal('書体を選択',`<input type="search" id="fontQuery" placeholder="名前で探す" aria-label="書体を探す"><label class="check"><input type="checkbox" id="fontJa" checked>日本語が使える書体だけ</label><div class="fontlist">${list.map(f=>`<label data-ja="${f.ja?1:0}" data-find="${esc((f.name+' '+f.id).toLowerCase())}"><input type="radio" name="font" value="${esc(f.id)}" ${f.id===cur?'checked':''}><span style="font-family:'${esc(f.id.replace(/['\\]/g,''))}',sans-serif">${esc(f.name)}</span>${f.weights?.length>1?`<small class="mute">太さ ${f.weights.length} 種</small>`:''}</label>`).join('')}</div>`,'選択',async()=>{
  const id=$('input[name=font]:checked')?.value;if(id===undefined)throw Error('書体を選んでください。');
  if(S.photo!==here)return;
  const {at:to,key}=layerPath(at+'.font');if(!to)return;
  if(id)to[key]=id;else delete to[key];commit('書体',null,true)
 });
 const show=()=>{const q=$('#fontQuery').value.trim().toLowerCase(),ja=$('#fontJa').checked;for(const el of $$('.fontlist label'))el.hidden=ja&&el.dataset.ja!=='1'&&!el.querySelector('input').checked||!!q&&!el.dataset.find.includes(q)};
 $('#fontQuery').oninput=show;$('#fontJa').onchange=show;show();
 $('.fontlist input:checked')?.scrollIntoView({block:'center'})
}
function drawAction(id,v){
 const l=curLayer(),i=+v,saved=(name,redraw=true)=>commit(name,null,redraw);
 const look=()=>{drawPanel();drawOverlay()};
 switch(id){
 case 'editMask':S.editMask=v==='1';S.inspect=S.editMask&&S.inspect;look();schedule(0);break;
 case 'layerLock':if(l){if(l.locked)delete l.locked;else l.locked=true;saved(l.locked?'レイヤーをロック':'ロックを解除')}break;
 case 'alignTo':alignLayer(v).catch(failed);break;
 case 'spread':spreadLayers(v).catch(failed);break;
 case 'autoAlign':autoAlign().catch(failed);break;
 case 'fontPick':pickFont(v).catch(failed);break;
 // Shapes and the pen
 case 'shapeType':if(l?.shape){
  l.shape.type=v;S.shapeDraw=false;S.grip='';S.penWhole=false;
  if(v==='path'&&!l.shape.paths?.length)Object.assign(l.shape,{x:.5,y:.5,w:1,h:1,angle:0,paths:[]});
  // A line has no inside to fill.
  if((v==='line'||v==='path')&&!l.shape.line)l.shape.line={color:l.shape.fill?.color||'#e03a2f',width:v==='line'?6:3};
  saved('図形')}break;
 case 'shapeDraw':S.shapeDraw=!S.shapeDraw;look();if(S.shapeDraw)toast('写真の上をドラッグして描いてください（Shift で縦横を同じ長さに）');break;
 case 'penMode':S.penWhole=!v;if(S.penWhole){const s=penShape();if(s&&fitPath(s))commit('ペン',null)}look();break;
 case 'knotRemove':case 'knotUndo':case 'pathClose':case 'pathNext':case 'pathClear':penAction(id);break;
 // Bends
 case 'grip':S.grip=v;S.pin=-1;look();break;
 case 'warpReset':{const h=warpHome(l);if(h){delete h.warp;S.pin=-1;saved('曲げ方を戻す')}break}
 case 'pinRemove':{const p=pinList(l);if(p?.[S.pin]){p.splice(S.pin,1);S.pin=-1;saved('ピン')}break}
 case 'pinClear':{const h=l?.kind==='reshape'&&l.reshape.type==='puppet'?l.reshape:warpHome(l)?.warp;if(h){delete h.pins;S.pin=-1;saved('ピン')}break}
 // Painting
 case 'paintGroup':S.draw.group=v;S.draw.tool=S.draw.last[v]||DRAW.tools.find(t=>t.group===v).id;S.area=null;S.srcPick=false;keepTools();look();break;
 case 'paintTool':S.draw.tool=v;S.draw.last[S.draw.group]=v;S.area=null;S.srcPick=false;S.srcOffset=null;S.editMask=false;keepTools();look();break;
 case 'srcPick':S.srcPick=!S.srcPick;look();break;
 case 'areaClear':S.area=null;look();break;
 case 'strokeHide':{const s=l?.paint?.strokes?.[i];if(s){if(s.hidden)delete s.hidden;else s.hidden=true;saved('描いたものの表示')}break}
 case 'strokeRemove':if(l?.paint?.strokes?.[i]){l.paint.strokes.splice(i,1);saved('描いたものを削除')}break;
 case 'strokeUndo':if(l?.paint?.strokes?.length){l.paint.strokes.pop();saved('1 つ戻す')}break;
 case 'strokeClear':if(l?.paint){l.paint.strokes=[];saved('すべて消す')}break;
 // Reshaping
 case 'reshapeType':if(l?.reshape){l.reshape.type=v;S.grip='';S.pin=-1;S.quad=0;S.quadFrom=false;S.quadDraw=v==='perspective'&&!l.reshape.quads?.length;saved('変形の種類')}break;
 case 'pushTool':S.draw.push=v;S.grip='';S.editMask=false;keepTools();look();break;
 case 'pushUndo':if(l?.reshape?.strokes?.length){l.reshape.strokes.pop();saved('1 つ戻す')}break;
 case 'pushClear':if(l?.reshape){delete l.reshape.strokes;saved('ゆがみを消す')}break;
 case 'faceAdd':if(l?.reshape){(l.reshape.faces??=[]).push({x:.5,y:.45,w:.24,h:+(.36*box.clientWidth/Math.max(1,box.clientHeight)*.9).toFixed(3)});S.face=l.reshape.faces.length-1;S.grip='face';S.sections.add('faces');saved('顔を追加')}break;
 case 'faceSelect':S.grip=S.grip==='face'&&S.face===i?'':'face';S.face=i;look();break;
 case 'faceRemove':if(l?.reshape?.faces){l.reshape.faces.splice(S.face,1);S.face=0;S.grip='';saved('顔の調整を削除')}break;
 case 'quadAdd':S.quadDraw=true;look();toast('平らな面をドラッグで囲んでください');break;
 case 'quadFrom':S.quadFrom=!!v;look();break;
 case 'quadStraight':{const q=l?.reshape?.quads?.[S.quad||0];if(q){q.to=straightQuad(q.from);S.quadFrom=false;saved('面を正面向きに')}break}
 case 'quadRemove':if(l?.reshape?.quads){l.reshape.quads.splice(S.quad||0,1);S.quad=0;saved('面を削除')}break;
 case 'freeReset':if(l?.reshape){l.reshape={type:'free'};saved('変形を戻す')}break;
 // Selections kept for later, and comps
 case 'maskStore':{const mask=copy(maskOf(l)||{});if(mask.parts?.some(p=>p.kind==='saved'))throw Error('保存した範囲を使っているマスクは、保存できません。');
  nameAction('選択範囲を保存','選択範囲 '+((S.s.selections?.length||0)+1),async name=>{const list=copy(S.s.selections||[]),old=list.find(s=>s.name===name);if(old)old.mask=mask;else{if(list.length>=24)throw Error('保存できるのは 24 個までです。');list.push({id:layerId(),name,mask})}patch({selections:list},'選択範囲を保存');toast('保存しました。「部品を追加」から、どのレイヤーでも使えます。')});break}
 case 'maskSaved':{const mask=maskOf(l)||{},parts=mask.parts||[];if(parts.length>=8)throw Error('マスクの部品は 8 個まで追加できます。');setMask(l,{...mask,parts:[...parts,{kind:'saved',id:v,...(parts.length?{op:'add'}:{})}]});S.addMask=false;S.mask=parts.length;S.inspect=true;S.editMask=true;saved('保存した範囲');break}
 case 'savedRename':{const s=S.s.selections?.find(s=>s.id===v);if(s)nameAction('名前を変更',s.name,async name=>{const list=copy(S.s.selections);list.find(s=>s.id===v).name=name;patch({selections:list},'名前を変更')});break}
 case 'savedRemove':{const list=(S.s.selections||[]).filter(s=>s.id!==v),layers=copy(S.s.layers||[]);for(const x of layers){const m=maskOf(x);if(m?.parts)m.parts=m.parts.filter(p=>p.id!==v)}S.mask=0;patch({selections:list.length?list:undefined,layers},'保存した範囲を削除');break}
 case 'compAdd':nameAction('レイヤーカンプ','カンプ '+((S.s.comps?.length||0)+1),async name=>{const list=copy(S.s.comps||[]);if(list.length>=24)throw Error('残せるのは 24 件までです。');list.push({name,layers:copy(S.s.layers||[])});S.sections.add('layer-comps');patch({comps:list},'レイヤーカンプ')});break;
 case 'compUse':if(S.s.comps?.[i]){S.mask=0;rest();patch({layers:copy(S.s.comps[i].layers)},'レイヤーカンプ：'+S.s.comps[i].name,false);S.layer=clamp(S.layer||0,0,Math.max(0,S.s.layers.length-1));drawPanel()}break;
 case 'compSave':if(S.s.comps?.[i]){S.s.comps[i].layers=copy(S.s.layers||[]);saved('レイヤーカンプを上書き');toast('今の状態で上書きしました')}break;
 case 'compRemove':if(S.s.comps?.[i]){S.s.comps.splice(i,1);if(!S.s.comps.length)delete S.s.comps;saved('レイヤーカンプを削除')}break;
 // Crop
 case 'cropView':S.cropView='';look();schedule(0);break;
 case 'ruler':S.ruler=!S.ruler;look();break;
 case 'cropQuad':if(S.s.cropQuad)delete S.s.cropQuad;else S.s.cropQuad=[[.1,.1],[.9,.1],[.9,.9],[.1,.9]];S.ruler=false;saved('遠近法の切り抜き');break;
 case 'keepBrush':S.cropView=S.cropView==='keep'?'result':'keep';S.sections.add('crop-scale');look();schedule(0);break;
 case 'keepClear':if(S.s.contentScale){delete S.s.contentScale.keep;saved('残す所を消す')}break;
 case 'scaleReset':delete S.s.contentScale;S.cropView='result';saved('大きさを戻す');break;
 case 'canvasReset':delete S.s.canvas;S.cropView='result';saved('余白をなくす');break;
 // Notes
 case 'noteTool':S.noteTool=S.noteTool===v?'':v;look();break;
 case 'noteRemove':if(S.s.notes?.[i]){S.s.notes.splice(i,1);if(!S.s.notes.length)delete S.s.notes;saved('注釈を削除')}break;
 case 'noteClear':delete S.s.notes;saved('注釈をすべて削除');break;
 case 'showSpots':S.spots=!S.spots;look();break;
 default:return false
 }
 return true
}

// ---- Notes, counts, colour readings and measures, shown while editing only
const noteName=k=>DRAW.notes.find(n=>n[0]===k)?.[2]||'';
function notesPart(){
 const list=S.s.notes||[];let count=0;
 const read={note:n=>'',count:n=>'',sample:n=>{const c=colorAt(n.x,n.y);return c?`<i class="dot" style="--c:${c.hex}"></i><span class="small">${c.hex}　R${c.rgb[0]} G${c.rgb[1]} B${c.rgb[2]}</span>`:''},ruler:n=>{const m=measure(n);return `<span class="small">${m.length.toLocaleString()} px　${m.angle.toFixed(1)}°</span>`}};
 const rows=list.map((n,i)=>`<div class="row">${ico(DRAW.notes.find(v=>v[0]===n.kind)?.[1]||'info')}${n.kind==='note'?`<input type="text" class="flex" data-note-text="${i}" value="${esc(n.text||'')}" placeholder="メモ" aria-label="メモ">`:`${n.kind==='sample'?'':`<span class="flex small">${n.kind==='count'?'カウント '+(++count):noteName(n.kind)}</span>`}${read[n.kind]?.(n)||''}${n.kind==='sample'?'<span class="flex"></span>':''}`}${btn('noteRemove','trash-2','削除',false,'',i)}</div>`).join('');
 return fold('notes','注釈と計測',`<div class="toolgrid">${DRAW.notes.map(([k,i,n])=>btn('noteTool',i,n,S.noteTool===k,n,k)).join('')}</div><p class="note">${S.noteTool==='ruler'?'写真の上をドラッグして、長さと角度を測ります。':S.noteTool?'写真の上をクリックします。':'種類を選んでから、写真の上をクリックします。書き出した写真には入りません。'}</p>${rows}${list.length?btn('noteClear','trash-2','すべて削除',false,'すべて削除'):''}`,list.length?list.length+' 件':'')
}
function colorAt(x,y){
 const im=pixels(420);if(!im)return null;
 const cx=clamp(Math.round(x*(im.width-1)),1,im.width-2),cy=clamp(Math.round(y*(im.height-1)),1,Math.max(1,im.height-2)),sum=[0,0,0];
 for(let j=-1;j<2;j++)for(let i=-1;i<2;i++)for(let c=0;c<3;c++)sum[c]+=im.data[4*((cy+j)*im.width+cx+i)+c];
 const rgb=sum.map(v=>Math.round(v/9));
 return {rgb,hex:'#'+rgb.map(v=>v.toString(16).padStart(2,'0')).join('')}
}
// Length in pixels of the finished photo, and the angle against the horizon.
function measure(n){
 const long=Math.max(S.photo.width||0,S.photo.height||0)||Math.max(preview.naturalWidth,preview.naturalHeight),k=long/Math.max(1,preview.naturalWidth,preview.naturalHeight);
 const dx=(n.x2-n.x)*preview.naturalWidth*k,dy=(n.y2-n.y)*preview.naturalHeight*k;
 return {length:Math.round(Math.hypot(dx,dy)),angle:Math.atan2(-dy,dx)*180/Math.PI}
}
