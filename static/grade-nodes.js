// Color-page graph. Coordinates are node centres in unscaled graph space.
// Zero is the photo at the left edge (or the output socket for an input port).
(() => {
 'use strict';
 const MAX=32,WIDTH=108,HEIGHT=72,STEP=154,ROW=112;
 const clamp=(x,a,b)=>Math.max(a,Math.min(x,b));
 const head=n=>n.inputs[0]??0;
 const mixer=n=>n.type==='parallel'||n.type==='layer';
 const half=n=>mixer(n)?23:WIDTH/2;
 const height=n=>mixer(n)?Math.max(HEIGHT,(n.inputs.length+1)*24):HEIGHT;
 const px=n=>n+'px';
 const number=i=>String(i+1).padStart(2,'0');
 const labels={corrector:'カラー補正',parallel:'パラレルミキサー',layer:'レイヤーミキサー'};
 const tools={
  serial:['plus','シリアルノードを追加','シリアル'],parallel:['split-square-horizontal','パラレルノードを追加','パラレル'],
  layer:['layers','レイヤーノードを追加','レイヤー'],before:['arrow-left','前にシリアルノードを追加'],
  toggle:['eye','ノードを無効化'],enable:['eye-off','ノードを有効化'],duplicate:['copy','選択したノードを複製'],
  rename:['pen-tool','ノード名を変更'],reset:['rotate-ccw','選択したノードを初期化'],delete:['trash-2','ノードを削除'],
  swap:['arrow-up-down','入力を入れ替え'],output:['arrow-right','選択したノードを出力につなぐ'],
  layout:['layout-grid','ノードを整列'],smaller:['minus','縮小'],larger:['plus','拡大'],fit:['maximize','全体を表示'],
  more:['ellipsis','ノードの操作'],cancel:['x','閉じる'],save:['check','名前を保存']
 };
 function button(key,mode='',disabled=false){
  const [icon,text,short]=tools[key];
  const desc=mode==='text'?text:mode==='short'?short:'';
  return `<button type="button" data-gn="${key}" aria-label="${text}" title="${text}" ${disabled?'disabled':''}>${ico(icon)}${desc?'<span>'+desc+'</span>':''}</button>`
 }
 function inputCount(node){return Math.max(1,node.inputs.length)}
 // All new nodes use the same automatic layout until dragged.
 function layout(g){
  const byId=new Map(g.nodes.map(n=>[n.id,n])),depths=new Map([[0,0]]),columns=[],pos=new Map();
  function depth(id){
   if(depths.has(id))return depths.get(id);
   const n=byId.get(id);
   if(!n)return 0;
   depths.set(id,0);
   const d=1+Math.max(0,...n.inputs.map(depth));
   depths.set(id,d);return d
  }
  for(const n of g.nodes)(columns[depth(n.id)]??=[]).push(n);
  let left=Infinity,right=-Infinity,top=Infinity,bottom=-Infinity;
  columns.forEach((col,k)=>{
   const gap=ROW-HEIGHT;
   let row=-col.reduce((h,n)=>h+height(n)+gap,0)/2;
   for(const n of col){
    const h=height(n);
    const x=Number.isFinite(n.x)?clamp(n.x,-12000,12000):(k-1)*STEP;
    const y=Number.isFinite(n.y)?clamp(n.y,-12000,12000):row+(h+gap)/2;
    row+=h+gap;pos.set(n.id,{x,y});
    left=Math.min(left,x-half(n));right=Math.max(right,x+half(n));
    top=Math.min(top,y-h/2-24);bottom=Math.max(bottom,y+h/2+10)
   }
  });
  if(!g.nodes.length){left=-20;right=20;top=-40;bottom=40}
  const cy=(top+bottom+14)/2;
  const start={x:left-60,y:cy},end={x:right+60,y:cy};
  return {pos,byId,start,end,cx:(left+right)/2,cy:(top+bottom)/2,w:right-left+172,h:bottom-top+10}
 }
 function depends(g,id,lookFor){
  const todo=[id],seen=new Set();
  while(todo.length){
   const test=todo.pop();
   if(test===lookFor)return true;
   if(!test||seen.has(test))continue;
   seen.add(test);
   const n=g.nodes.find(n=>n.id===test);
   if(n)todo.push(...n.inputs)
  }
  return false
 }
 function reroute(g,from,to){
  for(const n of g.nodes)n.inputs=n.inputs.map(i=>i===from?to:i);
  if(g.output===from)g.output=to
 }
 function removeNode(g,node){
  const fallback=head(node);
  g.nodes=g.nodes.filter(n=>n!==node);
  // Eliminate a mixer when its two branches collapse to the same source.
  for(const n of g.nodes){
   if(!mixer(n)||!n.inputs.includes(node.id))continue;
   const rest=n.inputs.filter(i=>i!==node.id);
   if(rest.some(id=>depends(g,id,fallback)))n.inputs=rest
  }
  reroute(g,node.id,fallback);
  for(;;){
   const empty=g.nodes.find(n=>mixer(n)&&new Set(n.inputs).size<2);
   if(!empty)break;
   g.nodes=g.nodes.filter(n=>n!==empty);reroute(g,empty.id,head(empty))
  }
 }
 function port(side,id,slot,top,title){
  return `<button type="button" class="gnPort" data-port="${side}" data-gn-id="${esc(id)}" data-slot="${slot}"
   aria-label="${esc(title)}" title="${esc(title)}" style="top:${top}%"></button>`
 }
 function socket(el){
  return {side:el.dataset.port,id:Number(el.dataset.gnId),slot:Number(el.dataset.slot)}
 }
 function path(a,b){
  const bend=clamp((b.x-a.x)*.55,24,110);
  return `M${a.x},${a.y} C${a.x+bend},${a.y} ${b.x-bend},${b.y} ${b.x},${b.y}`
 }
 class Editor{
  constructor(root){
   this.root=root;this.auto=true;this.scale=1;this.x=0;this.y=0;this.pointers=new Map();
   this.life=new AbortController();
   root.innerHTML=`<div class="gnBar" role="toolbar" aria-label="ノード操作"></div>
    <div class="gnViewport">
     <div class="gnWorld"><svg class="gnWires" aria-hidden="true"><g></g><path class="gnDraft"/></svg><div class="gnCards"></div></div>
     <div class="gnHint" hidden>接続する端子を選択してください</div>
    </div><div class="gnLayer" hidden></div>`;
   const get=sel=>root.querySelector(sel);
   this.bar=get('.gnBar');this.view=get('.gnViewport');this.world=get('.gnWorld');
   this.cards=get('.gnCards');this.links=get('.gnWires g');this.draft=get('.gnDraft');
   this.hint=get('.gnHint');this.layer=get('.gnLayer');
   const on=(el,event,fn)=>el.addEventListener(event,fn.bind(this),{signal:this.life.signal});
   on(root,'click',this.click);on(root,'keydown',this.key);on(root,'contextmenu',this.menu);
   on(this.view,'pointerdown',this.down);on(this.view,'pointermove',this.move);
   on(this.view,'pointerup',this.up);on(this.view,'pointercancel',this.up);
   on(this.view,'wheel',this.wheel);
   const image=document.querySelector('#preview');
   if(image)on(image,'load',this.thumbnails);
   this.watch=new ResizeObserver(()=>{
    if(!this.view.clientWidth||!this.view.clientHeight||!this.geo)return;
   this.fit();this.thumbnails()
   });
   this.watch.observe(this.view)
  }
  destroy(){this.life.abort();this.watch.disconnect()}
  update(ctx){
   const g=ctx.graph;
   // A parent update (e.g. keyboard photo navigation) supersedes a drag.
   if(this.gesture){this.pointers.clear();this.gesture=null}
   this.ctx=ctx;this.selected=g.nodes.find(n=>n.id===ctx.selected)||g.nodes[0];
   const signature=JSON.stringify(g.nodes.map(n=>[n.id,n.type,n.inputs]));
   if(this.signature!==signature)this.auto=true;
   this.signature=signature;
   this.close();this.pending();
   this.geo=layout(g);
   const toggle=this.selected?.enabled===false?'enable':'toggle';
   this.bar.innerHTML=`<b>ノード</b>${['serial','parallel','layer'].map(k=>button(k,'short')).join('')}
    <i></i>${button(toggle)}${button('delete','',g.nodes.length<2)}<em></em>
    ${button('smaller')}${button('fit')}${button('larger')}${button('more')}`;
   this.cards.innerHTML=`<div class="gnEnd gnSource" style="left:${this.geo.start.x}px;top:${this.geo.start.y}px">${port('out',0,0,50,'入力画像')}<span>入力</span></div>
    <div class="gnEnd gnOutput" style="left:${this.geo.end.x}px;top:${this.geo.end.y}px">${port('in',0,0,50,'最終出力')}<span>出力</span></div>`+
    g.nodes.map((n,i)=>this.card(n,i)).join('');
   this.draw();
   if(this.auto)this.fit();else this.transform();
   this.thumbnails()
  }
  card(n,i){
   const p=this.geo.pos.get(n.id),sel=n===this.selected,mix=mixer(n);
   const text=number(i)+' '+(n.name||labels[n.type]||'ノード');
   const title=n.name||(mix?(n.type==='parallel'?'パラレル':'レイヤー'):'');
   const offline=!depends(this.ctx.graph,this.ctx.graph.output,n.id);
   const tag=n.enabled===false?'無効':offline?'未接続':title;
   const state=mix?ico(n.type==='parallel'?'split-square-horizontal':'layers'):'<canvas width="144" height="84" aria-hidden="true"></canvas>';
   const classes=['gnCard',sel?'gnSelected':'',mix?'gnMixer':'',n.enabled===false?'gnDisabled':'',offline?'gnDetached':''].join(' ');
   const inputs=n.inputs.map((_,slot)=>port('in',n.id,slot,(slot+1)*100/(inputCount(n)+1),text+' 入力 '+(slot+1))).join('');
   return `<div class="${classes}" data-node-id="${esc(n.id)}" style="left:${p.x}px;top:${p.y}px;height:${height(n)}px">
    ${tag?`<span class="gnName">${esc(tag)}</span>`:''}
    <button type="button" class="gnBody" data-gn="select" aria-pressed="${sel}" aria-label="${esc(text)}" title="${esc(text)}">
      ${state}<span class="gnFooter">${number(i)}${!mix&&Object.keys(n.params||{}).length?'<i></i>':''}</span>
    </button>${inputs}${port('out',n.id,0,50,text+' 出力')}</div>`
  }
  thumbnails(){
   const photo=document.querySelector('#preview');
   if(!this.view.clientWidth||!photo?.naturalWidth||!photo.complete)return;
   for(const canvas of this.cards.querySelectorAll('canvas')){
    const row=this.sheetIds?.indexOf(+canvas.closest('[data-node-id]').dataset.nodeId)??-1;
    const src=row<0?photo:this.sheet;
    const sw=row<0?photo.naturalWidth:src.width,sh=row<0?photo.naturalHeight:src.height/this.sheetIds.length;
    const scale=Math.min(canvas.width/sw,canvas.height/sh),w=scale*sw,h=scale*sh;
    const g=canvas.getContext('2d');
    g.clearRect(0,0,canvas.width,canvas.height);
    g.drawImage(src,0,Math.max(0,row)*sh,sw,sh,(canvas.width-w)/2,(canvas.height-h)/2,w,h)
   }
  }
  setSheet(bitmap,ids){
   this.sheet?.close();this.sheet=bitmap;this.sheetIds=ids;
   if(bitmap)this.thumbnails()
  }
  point({id,slot,side}){
   const {byId,pos,start,end}=this.geo;
   if(!id||!byId.has(id))return side==='in'?end:start;
   const n=byId.get(id),p=pos.get(id);
   return side==='out'?{x:p.x+half(n),y:p.y}:{x:p.x-half(n),y:p.y+height(n)*((slot+1)/(inputCount(n)+1)-.5)}
  }
  // With a skipped node or a backwards wire, leave the connector horizontally,
  // then take a lane above or below the intervening cards.
  route(a,b){
   const back=b.x<a.x;
   let high=Infinity,low=-Infinity;
   for(const [id,{x,y}] of this.geo.pos){
    const n=this.geo.byId.get(id),w=half(n),h=height(n)/2;
    if(x-w>=Math.max(a.x,b.x)||x+w<=Math.min(a.x,b.x))continue;
    const dy=back?0:a.y+(b.y-a.y)*(x-a.x)/(b.x-a.x)-y;
    if(back||dy>=-h-20&&dy<=h+8){high=Math.min(high,y-h-25);low=Math.max(low,y+h+10)}
   }
   if(!Number.isFinite(high))return path(a,b);
   const lane=a.y+b.y<high+low?high:low;
   return `M${a.x},${a.y} C${a.x+32},${a.y} ${a.x+12},${lane} ${a.x+26},${lane} H${b.x-26} C${b.x-12},${lane} ${b.x-32},${b.y} ${b.x},${b.y}`
  }
  draw(){
   const g=this.ctx.graph;
   const link=(from,to,slot)=>{
    const a=this.point({id:from,side:'out'}),b=this.point({id:to,slot,side:'in'});
    return `<path d="${this.route(a,b)}" class="${[from,to].includes(this.selected?.id)?'gnHot':''}"/>`
   };
   this.links.innerHTML=g.nodes.map(n=>n.inputs.map((from,i)=>link(from,n.id,i)).join('')).join('')+link(g.output,0,0)
  }
  transform(){
   this.world.style.transform=`translate(${this.x}px,${this.y}px) scale(${this.scale})`;
   this.world.style.setProperty('--gn-hit',px(clamp(26/this.scale,24,38)))
  }
  fit(){
   this.auto=true;
   const w=this.view.clientWidth,h=this.view.clientHeight;
   if(!w||!h)return;
   const {cx,cy,w:gw,h:gh}=this.geo;
   this.scale=clamp(Math.min((w-12)/gw,(h-12)/gh),.035,1.2);
   this.x=w/2-cx*this.scale;this.y=h/2-cy*this.scale;
   this.transform()
  }
  zoom(scale,at,anchor=at){
   this.auto=false;
   const z=clamp(scale,.035,3),factor=z/this.scale;
   this.x=at.x-(anchor.x-this.x)*factor;this.y=at.y-(anchor.y-this.y)*factor;
   this.scale=z;this.transform()
  }
  local(e){
   const r=this.view.getBoundingClientRect();
   return {x:e.clientX-r.left,y:e.clientY-r.top}
  }
  wheel(e){
   e.preventDefault();e.stopPropagation();
   this.zoom(this.scale*Math.exp(-clamp(e.deltaY,-150,150)*.0025),this.local(e))
  }
  pending(el){
   this.cards.querySelector('.gnArmed')?.classList.remove('gnArmed');
   this.port=el?socket(el):null;
   el?.classList.add('gnArmed');
   this.hint.hidden=!el;this.draft.removeAttribute('d')
  }
  connect(a,b){
   this.pending();
   if(a.side===b.side)return this.ctx.toast('出力端子と入力端子をつないでください。');
   const [from,to]=a.side==='out'?[a,b]:[b,a];
   const graph=structuredClone(this.ctx.graph);
   if(to.id===0){
    if(graph.output===from.id)return;
    graph.output=from.id
   }else{
    const n=graph.nodes.find(n=>n.id===to.id);
    if(!n||n.inputs[to.slot]===from.id)return;
    if(depends(graph,from.id,to.id))return this.ctx.toast('接続がループするため、つなげません。');
    if(n.inputs.includes(from.id))return this.ctx.toast('この入力は接続済みです。');
    n.inputs[to.slot]=from.id
   }
   this.ctx.commit(graph,to.id||from.id||this.selected?.id,'ノードの接続を変更')
  }
  choosePort(el){
   if(!this.port)return this.pending(el);
   const target=socket(el);
   if(target.side===this.port.side)return this.pending(el.classList.contains('gnArmed')?null:el);
   this.connect(this.port,target)
  }
  pinch(){
   const [a,b]=this.pointers.values();
   return {x:(a.x+b.x)/2,y:(a.y+b.y)/2,d:Math.max(1,Math.hypot(a.x-b.x,a.y-b.y))}
  }
  down(e){
   if(e.button!==0||this.pointers.size>=2)return;
   const at=this.local(e);
   this.pointers.set(e.pointerId,at);this.view.setPointerCapture(e.pointerId);
   if(this.pointers.size===2){
    this.restore();this.pending();
    this.gesture={pinch:this.pinch()};return
   }
   const el=e.target.closest('[data-port]'),card=e.target.closest('[data-node-id]'),id=Number(card?.dataset.nodeId);
   const p=this.geo.pos.get(id);
   this.gesture={at,card,id,el,x:this.x,y:this.y,initial:p&&{...p}}
  }
  restore(){
   const g=this.gesture;
   if(g?.card&&g.moved&&!g.el)this.position(g,g.initial);
   this.gesture=null;this.draft.removeAttribute('d')
  }
  position(g,p){
   this.geo.pos.set(g.id,p);g.card.style.left=px(p.x);g.card.style.top=px(p.y);this.draw()
  }
  move(e){
   const g=this.gesture;if(!g||!this.pointers.has(e.pointerId))return;
   const at=this.local(e);this.pointers.set(e.pointerId,at);
   if(g.pinch){
    if(this.pointers.size===2){
     const next=this.pinch();this.zoom(this.scale*next.d/g.pinch.d,next,g.pinch);g.pinch=next
    }
    return
   }
   const dx=at.x-g.at.x,dy=at.y-g.at.y;
   if(!g.moved&&Math.hypot(dx,dy)<4)return;
   g.moved=true;
   if(g.el){
    const a=this.point(socket(g.el)),b={x:(at.x-this.x)/this.scale,y:(at.y-this.y)/this.scale};
    this.draft.setAttribute('d',g.el.dataset.port==='out'?path(a,b):path(b,a))
   }else if(g.card){
    this.position(g,{x:clamp(g.initial.x+dx/this.scale,-12000,12000),y:clamp(g.initial.y+dy/this.scale,-12000,12000)})
   }else{
    this.auto=false;this.x=g.x+dx;this.y=g.y+dy;this.transform()
   }
  }
  up(e){
   const g=this.gesture;
   if(!this.pointers.delete(e.pointerId)||!g)return;
   if(g.pinch&&this.pointers.size)return;
   if(e.type==='pointercancel'||g.pinch){this.restore();return}
   this.gesture=null;this.draft.removeAttribute('d');
   if(g.el){
    if(!g.moved)return this.choosePort(g.el);
    const to=document.elementFromPoint(e.clientX,e.clientY)?.closest('[data-port]');
    if(to&&this.cards.contains(to))this.connect(socket(g.el),socket(to));else this.pending();
    return
   }
   this.pending();
   if(!g.card)return;
   if(!g.moved)return this.ctx.select(g.id);
   this.auto=false;
   const graph=structuredClone(this.ctx.graph),node=graph.nodes.find(n=>n.id===g.id);
   if(!node)return;
   const p=this.geo.pos.get(g.id);node.x=Math.round(p.x);node.y=Math.round(p.y);
   this.ctx.commit(graph,g.id,'ノードを移動')
  }
  close(){
   this.layer.hidden=true;this.layer.replaceChildren()
  }
  back(){
   if(!this.root.clientWidth||this.layer.hidden&&!this.port)return false;
   this.close();this.pending();return true
  }
  menu(e){
   e.preventDefault();
   this.pointers.clear();this.restore();
   const card=e.target.closest('[data-node-id]');
   if(card&&Number(card.dataset.nodeId)!==this.selected?.id)this.ctx.select(Number(card.dataset.nodeId));
   this.command('more')
  }
  key(e){
   if(e.key==='Escape'&&(!this.layer.hidden||this.port)){
    e.preventDefault();e.stopPropagation();this.close();this.pending();return
   }
   if(e.target.matches('input')){
    e.stopPropagation();
    if(e.key==='Enter'&&!e.isComposing)this.command('save');
    return
   }
   if(!this.layer.hidden)return;
   const k={Delete:'delete',F2:'rename'}[e.key];
   if(k){e.preventDefault();e.stopPropagation();this.command(k)}
  }
  click(e){
   if(e.target===this.layer)return this.close();
   const btn=e.target.closest('button');
   if(!btn)return;
   if(this.cards.contains(btn)){
    // Pointer interactions are already handled by up(), including touch drags.
    if(e.detail!==0)return;
    if(btn.dataset.port)return this.choosePort(btn);
    return this.ctx.select(Number(btn.closest('[data-node-id]').dataset.nodeId))
   }
   if(btn.dataset.gn)this.command(btn.dataset.gn)
  }
  command(key){
   const selected=this.selected;
   if(key==='cancel')return this.close();
   if(key==='fit'){this.close();return this.fit()}
   if(key==='larger'||key==='smaller'){
    this.close();return this.zoom(this.scale*(key==='larger'?1.3:1/1.3),{x:this.view.clientWidth/2,y:this.view.clientHeight/2})
   }
   if(!selected)return;
   this.pending();
   if(key==='more'){
    const keys=['serial','before','parallel','layer','duplicate',selected.enabled===false?'enable':'toggle','rename','output'];
    if(mixer(selected))keys.push('swap');
    keys.push('reset','delete','layout','fit','smaller','larger');
    this.layer.hidden=false;
    this.layer.innerHTML=`<div class="gnMenu" role="group" aria-label="ノード操作">${keys.map(k=>button(k,'text',k==='delete'&&this.ctx.graph.nodes.length<2)).join('')}</div>`;
    return
   }
   if(key==='rename'){
    this.layer.hidden=false;
    this.layer.innerHTML=`<div class="gnRename"><input type="text" aria-label="ノード名" placeholder="ノード名" maxlength="40">${button('save')}${button('cancel')}</div>`;
    const field=this.layer.querySelector('input');field.value=selected.name||'';field.focus();field.select();return
   }
   const name=this.layer.querySelector('input')?.value.trim();
   this.close();
   const graph=structuredClone(this.ctx.graph),nodes=graph.nodes;
   const node=nodes.find(n=>n.id===selected.id);
   if(!node)return;
   let focus=node.id,label=tools[key]?.[1];
   switch(key){
    case 'serial':case 'before':case 'duplicate':case 'parallel':case 'layer':{
     const branch=key==='parallel'||key==='layer';
     const users=nodes.filter(other=>other.inputs.includes(node.id));
     const append=key==='parallel'&&users.length===1&&users[0].type==='parallel'&&graph.output!==node.id;
     if(nodes.length+(branch&&!append?2:1)>MAX)return this.ctx.toast('ノードは32個まで追加できます。');
     let next=1;
     const newId=()=>{while(nodes.some(n=>n.id===next))next++;return next++};
     const fresh={id:newId(),type:'corrector',enabled:true,mix:1,params:{},name:'',inputs:[head(node)]};
     if(key==='before'){
      node.inputs[0]=fresh.id;
      if(Number.isFinite(node.x)){fresh.x=node.x-STEP;fresh.y=node.y}
     }else if(append){
      // Keep all branches equally weighted instead of averaging averages.
      users[0].inputs.push(fresh.id)
     }else if(branch){
      const join={id:newId(),type:key,enabled:true,mix:key==='layer'?.5:1,blend:'normal',name:'',inputs:[node.id,fresh.id],params:{}};
      reroute(graph,node.id,join.id);
      if(Number.isFinite(node.x)){fresh.x=node.x;fresh.y=(node.y||0)+ROW}
      nodes.push(fresh,join);focus=fresh.id;break
     }else{
      if(key==='duplicate'){
       Object.assign(fresh,structuredClone(node),{id:fresh.id});
       delete fresh.x;delete fresh.y
      }
      fresh.inputs[0]=node.id;
      reroute(graph,node.id,fresh.id);
      if(Number.isFinite(node.x)){fresh.x=node.x+STEP;fresh.y=node.y}
     }
     nodes.push(fresh);focus=fresh.id;break
    }
    case 'save':
     if(name===undefined||name===(node.name||''))return;
     node.name=name;label='ノード名を変更';break;
    case 'output':graph.output=node.id;break;
    case 'swap':if(!mixer(node))return;node.inputs.reverse();break;
    case 'toggle':case 'enable':
     node.enabled=node.enabled===false;label=tools[node.enabled?'enable':'toggle'][1];break;
    case 'reset':
     node.params={};node.enabled=true;node.mix=node.type==='layer'?.5:1;
     if(node.type==='layer')node.blend='normal';
     break;
    case 'delete':
     if(nodes.length===1)return this.ctx.toast('最後のノードは「初期化」で補正を消せます。');
     removeNode(graph,node);
     if(!graph.nodes.length){
      graph.nodes=[{id:1,type:'corrector',inputs:[0],enabled:true,mix:1,params:{}}];
      graph.output=1
     }
     focus=graph.nodes.find(n=>n.id===head(node))?.id||graph.output||graph.nodes[0]?.id;
     break;
    case 'layout':
     for(const n of nodes){delete n.x;delete n.y}
     this.auto=true;break;
    default:return
   }
   this.ctx.commit(graph,focus,label)
  }
 }
 let active;
 window.GradeNodes={
  render(root,ctx){
   if(!active||active.root!==root||!root.contains(active.view)){
    active?.destroy();active=new Editor(root)
   }
   active.update(ctx)
  },
  command(key){active?.command(key)},
  setSheet(bitmap=null,ids=[]){active?.setSheet(bitmap,ids)},
  back(){return active?.back()||false}
 }
})();
