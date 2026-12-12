"use strict";

// The reference and candidate share a zoom ratio and a normalized focal point.
// Only the explicit Edit command changes the library selection.
async function openPairView(){
 if(dialog.open||$('#pairView'))return;
 const start=S.photo,choice=new Set(S.selected),cull=!!S.cull;
 const pair=choice.size===1&&start&&stackedPair(start.id);
 const subset=!!pair||choice.size>2;
 const visible=()=>pair||filtered().filter(p=>!subset||choice.has(p.id));
 let photos=visible();
 if(!subset&&S.next&&(photos.length<2||(choice.size<2&&start?.id===photos.at(-1)?.id))){
  await loadList(false,true);
  if(start!==S.photo||cull!==!!S.cull||dialog.open||$('#pairView'))return;
  if(choice.size!==S.selected.size||[...choice].some(id=>!S.selected.has(id)))return;
  photos=visible();
 }
 if(photos.length<2)throw Error('比較する写真を 2 枚以上表示してください。');
 const first=photos.find(p=>p.id===start?.id)||photos.find(p=>choice.has(p.id))||photos[0];
 const second=photos.find(p=>p!==first&&choice.has(p.id))||photos[(photos.indexOf(first)+1)%photos.length];
 const win=document.createElement('dialog');
 win.id='pairView';win.setAttribute('aria-labelledby','pvTitle');
 const button=(id,icon,title,text='',cls='')=>`<button type="button" data-pv="${id}" title="${title}" aria-label="${title}" class="${cls}">${icon?ico(icon):''}${text}</button>`;
 const panel=`<article>
  <div class="pv-caption row">
   <span class="pv-role"></span><span class="pv-filename ellipsis flex"></span>
   <span class="pv-rating"></span>${button('edit','sliders-horizontal','この写真を編集','編集','outline')}
  </div>
  <div class="pv-port"><div class="pv-status row" role="status"></div></div>
 </article>`;
 win.innerHTML=`<header class="row">
   ${ico('split-square-horizontal')}<h2 id="pvTitle">写真を比較</h2>
   <span class="pv-mode">${cull?'選別中はプレビューで比較':'拡大率と表示位置を同期'}</span>
   <span class="flex"></span>
   <div class="pv-zoom row" role="group" aria-label="拡大率">
    ${button(0,null,'全体表示（0）','全体表示')}${button(1,null,'100% 表示（1）','100%')}${button(2,null,'200% 表示（2）','200%')}
   </div><i class="divider"></i>${button('exit','x','比較を終了（Esc）')}
  </header>
  <section class="pv-panes" tabindex="-1" autofocus>${panel}${panel}</section>
  <footer>
   <div class="pv-tip small">${pocket?'タップで拡大・縮小':'クリックで拡大・縮小'}　ドラッグで移動</div>
   <div class="pv-nav row">
    ${button('prev','chevron-left','前の候補（←）')}
    <span aria-live="polite"></span>
    ${button('next','chevron-right','次の候補（→）')}
   </div>
   <div class="row pv-actions">
    ${button('more','plus','さらに表示','さらに表示')}
    ${button('swap','arrow-up-down','左右を入れ替え（↓）')}
    ${button('pin','pin','候補を基準にする（↑）','候補を基準にする','primary')}
   </div>
   <div class="pv-alert error" role="alert" hidden></div>
  </footer>`;
 const find=s=>win.querySelector(s);
 const grid=find('.pv-panes'),alertBox=find('.pv-alert');
 const panes=Array.from(grid.children,el=>({
  el,port:el.querySelector('.pv-port'),status:el.querySelector('.pv-status'),rev:0
 }));
 let zoom=0,cx=.5,cy=.5,opening=false,loadingMore=false;
 const actual=p=>zoom&&(cull||p.full);
 function layout(){
  for(const p of panes){
   const img=p.img;if(!img)continue;
   const w=p.port.clientWidth,h=p.port.clientHeight,nw=img.naturalWidth,nh=img.naturalHeight;
   const scale=actual(p)?zoom:Math.max(.001,Math.min((w-24)/nw,(h-24)/nh));
   const W=Math.max(1,Math.round(nw*scale)),H=Math.max(1,Math.round(nh*scale));
   // At the edges, only pan as far as the image permits.
   const offset=(vw,iw,center)=>Math.round(iw<=vw?(vw-iw)/2:clamp(vw/2-iw*center,vw-iw,0));
   const x=offset(w,W,cx),y=offset(h,H,cy);
   img.style.width=W+'px';img.style.height=H+'px';
   img.style.transform=`translate(${x}px,${y}px)`;
   p.port.classList.toggle('pv-actual',!!actual(p));
  }
 }
 function release(p){
  if(p.url)URL.revokeObjectURL(p.url);
  p.img?.remove();p.img=null;p.url=null;p.full=false;
 }
 // Each side can have at most one expensive render in progress. Rapid navigation
 // drops superseded work before it reaches the renderer, including stale errors.
 async function load(p){
  if(!win.open||p.running)return;
  p.running=true;
  try{
   while(win.open&&p.request){
    const {item,rev,full}=p.request;
    p.request=null;
    const stale=()=>!win.open||p.rev!==rev;
    let url;
    try{
     const img=new Image();img.alt=item.name;img.draggable=false;
     if(cull){
      img.src=thumb(item)+'?preview=true';
     }else{
      const id=encodeURIComponent(item.id);
      const edits=item.id===start?.id?copy(S.s):(await api('photo/'+id)).edits;
      if(stale())continue;
      const edge=full?(pocket?2800:0):clamp(Math.ceil(Math.max(p.port.clientWidth,p.port.clientHeight)*devicePixelRatio*1.4),1400,3200);
      const blob=await api('render/'+id,{edits,edge},true);
      if(stale())continue;
      img.src=url=URL.createObjectURL(blob);
     }
     await img.decode();
     if(stale())continue;
     release(p);
     p.img=img;p.url=url;url=null;p.full=full;p.port.prepend(img);
     p.status.hidden=true;layout();
    }catch(err){
     if(stale())continue;
     p.status.innerHTML=`<span>${esc(cull?'プレビューを取得できません。':err.message)}</span>${button('retry','refresh-cw','再試行','再試行')}`;
     p.status.hidden=false;
    }finally{if(url)URL.revokeObjectURL(url)}
   }
  }finally{p.running=false}
 }
 function request(p,delay=0){
  clearTimeout(p.timer);p.request=null;p.rev++;
  const full=!cull&&zoom>0;
  if(p.img&&(!full||p.full)){p.status.hidden=true;return}
  p.status.innerHTML=ico('loader-circle','spin')+(cull?'プレビューを読み込み中':full?'原寸を読み込み中':'現像中');
  p.status.hidden=false;
  const req={item:p.item,rev:p.rev,full};
  p.timer=setTimeout(()=>{p.request=req;load(p)},delay);
 }
 function setPhoto(p,item,delay=0){
  release(p);p.item=item;
  const name=p.el.querySelector('.pv-filename');
  name.textContent=name.title=item.name;
  p.el.querySelector('.pv-rating').textContent='★'.repeat(clamp(+item.rating||0,0,5));
  request(p,delay);
 }
 function update(){
  panes[0].el.querySelector('.pv-role').innerHTML=ico('pin')+'基準';
  panes[1].el.querySelector('.pv-role').textContent='候補';
  const n=photos.indexOf(panes[1].item)+1;
  find('.pv-nav span').textContent=`${pair?'RAW + JPEG ':subset?'選択内 ':''}${n} / ${photos.length}${!subset&&S.next?'+':''}`;
  for(const id of ['prev','next'])find(`[data-pv="${id}"]`).disabled=photos.length<3;
  // Remaining pages load automatically in the library, so the button stays hidden.
  find('[data-pv=more]').hidden=true;
  find('[data-pv=more]').disabled=loadingMore;
  for(const b of win.querySelectorAll('.pv-zoom button')){
   const on=+b.dataset.pv===zoom;
   b.classList.toggle('on',on);b.setAttribute('aria-pressed',String(on));
  }
  layout();
 }
 function scaleTo(value,x=cx,y=cy){
  const changeResolution=!!value!==!!zoom&&!cull;
  zoom=value;cx=zoom?x:.5;cy=zoom?y:.5;
  if(changeResolution)panes.forEach(p=>request(p));
  update();
 }
 function swap(){
  // Move the pane itself so switching sides never requests a second copy.
  panes.reverse();grid.prepend(panes[0].el);grid.focus({preventScroll:true});
 }
 function move(dir,promote=false){
  if(photos.length<3&&!promote)return;
  const current=panes[1].item;
  if(promote)swap();
  let i=photos.indexOf(current);
  do{i=(i+dir+photos.length)%photos.length}while(photos[i]===panes[0].item);
  if(photos[i]!==panes[1].item)setPhoto(panes[1],photos[i],95);
  update();
 }
 async function more(){
  if(loadingMore||!S.next||subset)return;
  loadingMore=true;update();
  try{
   await loadList(false,true);
   if(!win.open)return;
   const seen=new Set(photos.map(p=>p.id));
   const added=visible().filter(p=>!seen.has(p.id));
   photos.push(...added);
   if(added.length)setPhoto(panes[1],added[0]);
   else{alertBox.textContent='このページには条件に合う写真がありません。';alertBox.hidden=false}
  }finally{loadingMore=false;update()}
 }
 async function edit(p){
  const oldTool=S.tool,oldGrid=S.grid,oldPeaking=S.peaking,oldSelection=new Set(S.selected);
  opening=true;
  try{
   await writeChain;
   if(!win.open)return;
   if(p.item.id===S.photo?.id&&!cull){
    S.selected=new Set([p.item.id]);if(pocket)S.multi=false;showTool('edit');drawPhotos(false);
   }else{
    S.cull=false;S.tool='edit';
    if(cull)S.peaking=false;
    await choose(p.item.id,true);
    if(cull)leaveCulling();
   }
   closeView();
  }catch(err){
   S.cull=cull;S.tool=oldTool;S.grid=oldGrid;S.peaking=oldPeaking;S.selected=oldSelection;throw err
  }finally{opening=false}
 }
 async function run(id,p){
  if(opening||!win.open)return;
  alertBox.hidden=true;
  try{
   switch(id){
    case 'exit':closeView();break;
    case 'prev':move(-1);break;
    case 'next':move(1);break;
    case 'pin':move(1,true);break;
    case 'swap':swap();update();break;
    case 'edit':await edit(p);break;
    case 'retry':request(p);break;
    case 'more':await more();break;
    case 'toggle':scaleTo(zoom?0:1);break;
    case '0':case '1':case '2':scaleTo(+id);break;
   }
  }catch(err){alertBox.textContent=err.message;alertBox.hidden=false}
 }
 const ro=new ResizeObserver(layout);
 function closeView(){
  ro.disconnect();
  for(const p of panes){clearTimeout(p.timer);p.rev++;p.request=null;release(p)}
  win.close();win.remove();
 }
 for(const p of panes){
  const port=p.port;
  port.onpointerdown=e=>{
   if(e.button!==0||!e.isPrimary||!p.img||e.target.closest('.pv-status'))return;
   const rect=p.img.getBoundingClientRect();
   const x0=e.clientX,y0=e.clientY;
   const x=(x0-rect.left)/rect.width,y=(y0-rect.top)/rect.height;
   if(x<0||x>1||y<0||y>1)return;
   const bounds=port.getBoundingClientRect();
   const startX=(bounds.left+bounds.width/2-rect.left)/rect.width;
   const startY=(bounds.top+bounds.height/2-rect.top)/rect.height;
   const rev=p.rev;
   let moved=false;
   e.preventDefault();grid.focus({preventScroll:true});port.setPointerCapture(e.pointerId);
   port.onpointermove=ev=>{
    if(p.rev!==rev||ev.pointerId!==e.pointerId||!actual(p))return;
    const dx=ev.clientX-x0,dy=ev.clientY-y0;
    if(!moved&&Math.hypot(dx,dy)<3)return;
    moved=true;
    if(rect.width>bounds.width)cx=clamp(startX-dx/rect.width,0,1);
    if(rect.height>bounds.height)cy=clamp(startY-dy/rect.height,0,1);
    layout();
   };
   port.onpointerup=ev=>{
    if(ev.pointerId===e.pointerId&&!moved&&p.rev===rev)scaleTo(zoom?0:1,x,y)
   };
   port.onlostpointercapture=()=>{port.onpointermove=port.onpointerup=null};
  }
 }
 win.onclick=e=>{
  const b=e.target.closest('[data-pv]');
  if(b)run(b.dataset.pv,panes.find(p=>p.el.contains(b)));
 };
 win.oncancel=e=>{e.preventDefault();run('exit')};
 win.onkeydown=e=>{
  e.stopPropagation();
  if(e.ctrlKey||e.altKey||e.metaKey||e.isComposing)return;
  if(e.key==='Enter'&&e.target.closest('button'))return;
  const id={ArrowLeft:'prev',ArrowRight:'next',ArrowUp:'pin',ArrowDown:'swap',Escape:'exit',' ':'toggle',Enter:'edit',0:'0',1:'1',2:'2'}[e.key];
  if(!id)return;
  e.preventDefault();
  if(!e.repeat||id==='next'||id==='prev')run(id,panes[e.shiftKey?0:1]);
 };
 win.onkeyup=e=>e.stopPropagation();
 win.ondrop=win.ondragover=e=>{e.preventDefault();e.stopPropagation()};
 document.body.append(win);win.showModal();grid.focus();
 setPhoto(panes[0],first);setPhoto(panes[1],second);
 ro.observe(grid);update();
}
