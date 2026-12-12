(()=>{
'use strict';
const limit=(v,lo,hi)=>Math.max(lo,Math.min(hi,v)),clone=structuredClone;
const icon=name=>`<svg aria-hidden="true"><use href="/static/icons.svg#${name}"/></svg>`;
const reset=(key,label)=>`<button data-clear="${key}" title="${label}をリセット" aria-label="${label}をリセット">${icon('rotate-ccw')}</button>`;
const zero=[0,0,0,0],identity=[[0,0],[1,1]],sectors=[0,0,0,0,0,0];
const defaults={
 lift:zero,gamma:zero,gain:zero,offset:zero,temp:0,tint:0,exposure:0,contrast:0,pivot:.435,
 saturation:0,hue:0,vibrance:0,shadows:0,highlights:0,
 curve:identity,redCurve:identity,greenCurve:identity,blueCurve:identity,
 warp:Array.from({length:12},()=>[0,0]),
 hueHue:sectors,hueSat:sectors,hueLum:sectors,rgbMix:[1,0,0,0,1,0,0,0,1],
 qualifier:{enabled:false,hue:0,width:30,sMin:0,sMax:1,lMin:0,lMax:1,soft:.15,invert:false},
 window:{enabled:false,shape:'circle',x:.5,y:.5,rx:.3,ry:.3,angle:0,soft:.15,invert:false}
};
const wheels={lift:'リフト',gamma:'ガンマ',gain:'ゲイン',offset:'オフセット'};
const axis=[[0,-1],[-Math.sqrt(3)/2,.5],[Math.sqrt(3)/2,.5]];
const colors=['#e5e5e6','#fc746c','#78d184','#68a7ff'];
const hueColors=['#fc746c','#f3de68','#78d184','#52cecf','#68a7ff','#d982db'];
const curves={curve:'Y',redCurve:'R',greenCurve:'G',blueCurve:'B'};
const hues={hueHue:'色相 vs 色相',hueSat:'色相 vs 彩度',hueLum:'色相 vs 輝度'};
const titles={primaries:'プライマリー ・ カラーホイール',curves:'カーブ ・ カスタム',hues:'色相カーブ',mixer:'RGBミキサー',qualifier:'クオリファイアー ・ HSL',window:'ウィンドウ',warper:'カラーワーパー ・ 色相と彩度'};
const groups={
 warper:['warp'],
 primaries:[...Object.keys(wheels),'temp','tint','exposure','contrast','pivot','saturation','hue','vibrance','shadows','highlights'],
 curves:Object.keys(curves),hues:Object.keys(hues),mixer:['rgbMix'],qualifier:['qualifier'],window:['window']
};
let channel='curve',hueMode='hueSat';
const mounts=new Map();
function cleanup(root){
 if(!root){for(const key of mounts.keys())cleanup(key);return}
 mounts.get(root)?.();mounts.delete(root)
}
function pointer(e,move,finish){
 const el=e.currentTarget,id=e.pointerId;
 e.preventDefault();e.stopPropagation();el.setPointerCapture(id);
 const onMove=ev=>{if(ev.pointerId===id)move(ev)};
 const done=ev=>{
  if(ev.pointerId!==id)return;
  el.removeEventListener('pointermove',onMove);
  el.removeEventListener('lostpointercapture',done);
  finish()
 };
 el.addEventListener('pointermove',onMove);el.addEventListener('lostpointercapture',done)
}

function render(root,ctx){
 cleanup(root);
 const {palette,viewer,box}=ctx;
 const p=clone(ctx.params||{}),fields=new Map(),teardown=new AbortController(),options={signal:teardown.signal};
 let observer,layer,selected=-1,drawing=null,active=true;
 const scope=selector=>root.querySelector(selector),all=selector=>[...root.querySelectorAll(selector)];
 mounts.set(root,()=>{active=false;teardown.abort();observer?.disconnect();layer?.remove()});
 const get=key=>{
  const [a,b]=key.split('.');
  return b===undefined?p[a]??defaults[a]:p[a]?.[b]??defaults[a][b]
 };
 function put(key,v){
  const [a,b]=key.split('.');
  if(b===undefined)p[a]=v;
  else{
   if(!p[a]||typeof p[a]!=='object')p[a]=clone(defaults[a]);
   p[a][b]=v
  }
 }
 function send(final=true,label=titles[palette]){
  if(!active)return;
  const fresh=clone(ctx.read?.()||ctx.params||{});
  for(const k of groups[palette])if(Object.hasOwn(p,k))fresh[k]=clone(p[k]);else delete fresh[k];
  ctx.change(fresh,label,final)
 }
 // Display scales are distinct from stored channel trims and normalized mask positions.
 function number(key,name,min,max,step=1,mul=1,offset=0){
  const precision=(String(step).split('.')[1]||'').length;
  fields.set(key,{min,max,step,mul,offset,precision,name});
  return `<input data-num="${key}" type="number" inputmode="decimal" aria-label="${name}" title="${name}" min="${min}" max="${max}" step="${step}">`
 }
 const caption=(key,name)=>`<span data-scrub="${key}" title="左右ドラッグで調整">${name}</span>`;
 function compact(key,name,...range){
  return `<div class="gtField">${caption(key,name)}${number(key,name,...range)}</div>`
 }
 function track(key,name,range,gradient=''){
  const input=number(key,name,...range);
  const {min,max,step}=fields.get(key);
  return `<div class="gtTrack">${caption(key,name)}<input aria-label="${name}" data-slide="${key}" type="range" min="${min}" max="${max}" step="${step}" style="--track:${gradient||'#626469'}">${input}</div>`
 }
 const check=(key,name)=>`<label class="gtCheck"><input type="checkbox" data-flag="${key}">${name}</label>`;
 function display(key){
  const f=fields.get(key);
  return +limit(+get(key)*f.mul+f.offset,f.min,f.max).toFixed(f.precision)
 }
 function sync(except){
  for(const el of all('[data-num],[data-slide]')){
   if(el===except)continue;
   const key=el.dataset.num||el.dataset.slide;
   el.value=display(key).toFixed(fields.get(key).precision)
  }
  for(const el of all('[data-flag]'))el.checked=!!get(el.dataset.flag);
  drawing?.()
 }
 function set(key,value,except){
  const f=fields.get(key);
  if(!Number.isFinite(value))return;
  let v=+((limit(value,f.min,f.max)-f.offset)/f.mul).toFixed(6);
  if(key.startsWith('qualifier.')){
   if(key.endsWith('Min'))v=Math.min(v,get(key.replace('Min','Max')));
   if(key.endsWith('Max'))v=Math.max(v,get(key.replace('Max','Min')))
  }
  put(key,v);sync(except)
 }
 // Use the stored defaults, before the display offsets for gain, saturation, etc.
 function resetFields(keys,name){
  let changed=false;
  for(const key of keys){
   const [a,b]=key.split('.');
   const value=b===undefined?defaults[a]:defaults[a][b];
   if(get(key)===value)continue;
   put(key,value);changed=true
  }
  sync();
  if(changed)send(true,name+'をリセット')
 }
 function wire(){
  for(const el of all('[data-num],[data-slide],[data-scrub]')){
   const key=el.dataset.num||el.dataset.slide||el.dataset.scrub;
   window.bindLumenReset(el,()=>resetFields([key],fields.get(key).name))
  }
  for(const el of all('[data-num],[data-slide]')){
   const key=el.dataset.num||el.dataset.slide;
   el.oninput=()=>{if(Number.isFinite(el.valueAsNumber)){set(key,el.valueAsNumber,el);send(false)}};
   el.onchange=()=>{set(key,el.valueAsNumber);send()};
   if(el.dataset.num){
    el.onfocus=()=>el.select();
    el.onblur=()=>sync();
    el.onkeydown=e=>{if(e.key==='Enter')el.blur()}
   }
  }
  for(const el of all('[data-flag]'))el.onchange=()=>{put(el.dataset.flag,el.checked);sync();send()};
  for(const el of all('[data-scrub]')){
   const key=el.dataset.scrub;
   el.onpointerdown=e=>{
    if(e.button!==0||!e.isPrimary)return;
    const base=display(key),f=fields.get(key);
    let dirty=false;
    pointer(e,ev=>{
     const distance=ev.clientX-e.clientX;
     if(!dirty&&Math.abs(distance)<2)return;
     dirty=true;
     const step=ev.shiftKey?f.step:Math.max(f.step,(f.max-f.min)/360);
     set(key,base+distance*step);send(false)
    },()=>{if(dirty)send()})
   };
  }
  for(const el of all('[data-clear]'))el.onclick=()=>{
   const keys=el.dataset.clear==='all'?groups[palette]:[el.dataset.clear];
   for(const k of keys)delete p[k];
   selected=-1;sync();send(true,'カラー調整のリセット')
  }
 }

 function primaries(){
  const trim=(k,n)=>{
   const range=k==='gain'?[0,2,.01,1,1]:k==='offset'?[-75,125,.01,100,25]:[-1,1,.01];
   const nums=[3,0,1,2].map(i=>`<div style="--gt-color:${colors[(i+1)%4]}">${number(k+'.'+i,n+' '+['R','G','B','Y'][i],...range)}</div>`).join('');
   return `<div class="gtWheelUnit">
    <div class="gtWheelHead"><span data-wheel-name="${k}">${n}</span>${reset(k,n)}</div>
    <div class="gtDisk" role="group" tabindex="0" aria-label="${n} カラーバランス" data-wheel="${k}"><i></i></div>
    <div class="gtTrims">${nums}</div>
    <input type="range" class="gtJog" data-slide="${k}.3" min="${range[0]}" max="${range[1]}" step="${range[2]}" aria-label="${n} マスター">
   </div>`
  };
  return `<div class="gtSettings">
   ${compact('temp','色温度',-100,100,.1)}${compact('tint','ティント',-100,100,.1)}
   ${compact('contrast','コントラスト',0,2,.001,.01,1)}${compact('pivot','ピボット',0,1,.001)}${compact('exposure','露光量',-5,5,.01)}
   </div><div class="gtWheels">${Object.entries(wheels).map(([k,n])=>trim(k,n)).join('')}</div>
   <div class="gtSettings">
   ${compact('vibrance','カラーブースト',-100,100,.1)}${compact('shadows','シャドウ',-100,100,.1)}${compact('highlights','ハイライト',-100,100,.1)}
   ${compact('saturation','彩度',0,100,.1,.5,50)}${compact('hue','色相',-180,180,.1)}</div>`
 }
 function mountWheels(){
  const disks=all('[data-wheel]');
  function xy(key){
   return [0,1].map(i=>axis.reduce((total,v,c)=>total+v[i]*get(key+'.'+c),0)*4/3)
  }
  drawing=()=>{
   for(const disk of disks){
    const [x,y]=xy(disk.dataset.wheel),length=Math.max(1,Math.hypot(x,y));
    disk.firstChild.style.left=50+47*x/length+'%';disk.firstChild.style.top=50+47*y/length+'%'
   }
  };
  for(const disk of disks){
   const k=disk.dataset.wheel;
   function update(x,y){
    const d=Math.max(1,Math.hypot(x,y));
    axis.forEach(([u,v],i)=>put(k+'.'+i,+((x*u+y*v)*.5/d).toFixed(6)));
    sync()
   }
   disk.onpointerdown=e=>{
    if(e.button!==0||!e.isPrimary)return;
    const r=disk.getBoundingClientRect(),[sx,sy]=xy(k);
    const u=ev=>(ev.clientX-r.left-r.width/2)/(.47*r.width),v=ev=>(ev.clientY-r.top-r.height/2)/(.47*r.height);
    const near=Math.hypot(u(e)-sx,v(e)-sy)*r.width<26;
    const move=ev=>{
     const pace=ev.shiftKey ? .2 : 1;
     update(near?sx+(u(ev)-u(e))*pace:u(ev),near?sy+(v(ev)-v(e))*pace:v(ev));send(false)
    };
    pointer(e,move,()=>send());if(!near)move(e)
   };
   // The circle sets the color balance, the heading includes the master trim.
   const rgb=[0,1,2].map(i=>k+'.'+i);
   window.bindLumenReset(disk,()=>resetFields(rgb,wheels[k]+'のカラーバランス'));
   window.bindLumenReset(scope('[data-wheel-name="'+k+'"]'),()=>resetFields([...rgb,k+'.3'],wheels[k]));
   disk.onkeydown=e=>{
    if(!['ArrowRight','ArrowLeft','ArrowUp','ArrowDown','Home'].includes(e.key))return;
    e.preventDefault();e.stopPropagation();
    const [x,y]=xy(k),step=e.shiftKey ? .002 : .02;
    if(e.key==='Home')update(0,0);
    else update(x+step*((e.key==='ArrowRight')-(e.key==='ArrowLeft')),y+step*((e.key==='ArrowDown')-(e.key==='ArrowUp')));
    send()
   }
  }
 }
 function mixer(){
  const labels=['レッド','グリーン','ブルー'];
  return '<div class="gtMixer">'+labels.map((name,i)=>`<div><b style="color:${colors[i+1]}">${name}出力</b>`+
   labels.map((n,j)=>track('rgbMix.'+(i*3+j),n,[-2,2,.01],colors[j+1])).join('')+'</div>').join('')+'</div>'
 }

 function graphPanel(){
  const hue=palette==='hues';
  return `<div class="gtGraphBar">${Object.entries(hue?hues:curves).map(([k,name],i)=>
   `<button data-channel="${k}" style="--gt-color:${hue?'#eee':colors[i]}">${name}</button>`).join('')}
   <span></span>${hue?'':`<button data-remove aria-label="制御点を削除" title="制御点を削除">${icon('trash-2')}</button>`}
   <button data-reset-line title="選択したカーブをリセット" aria-label="選択したカーブをリセット">${icon('rotate-ccw')}</button></div>
   <div class="gtGraph"><canvas aria-label="カーブ編集"></canvas></div>
   <div class="gtFoot">${hue?'色域を上下にドラッグ':'タップで追加 ・ ドラッグで移動'}<output></output></div>`
 }
 function mountGraph(){
  const hue=palette==='hues',canvas=scope('.gtGraph canvas'),remove=scope('[data-remove]');
  const key=()=>hue?hueMode:channel;
  function knots(k){
   if(hue)return [0,1,2,3,4,5,0].map((i,j)=>[j/6,.5+get(k+'.'+i)/200]);
   const value=get(k),src=Array.isArray(value)&&value.length>=2?value:identity;
   const count=Math.min(src.length,32),ptr=meters.curve_points();
   const buf=new Float64Array(meters.memory.buffer,ptr,count*3);
   for(let i=0;i<count;i++){buf[i*3]=+src[i]?.[0];buf[i*3+1]=+src[i]?.[1]}
   const n=meters.curve_fit(count);
   return n<2?identity.map(([x,y])=>[x,y,1]):Array.from({length:n},(_,i)=>[buf[i*3],buf[i*3+1],buf[i*3+2]])
  }
  const histogram=new Float32Array(128);
  function analyze(){
   if(!viewer?.naturalWidth||hue)return;
   const temp=document.createElement('canvas');temp.width=180;temp.height=120;
   const g=temp.getContext('2d');
   try{
    g.drawImage(viewer,0,0,180,120);
    const data=g.getImageData(0,0,180,120).data;
    histogram.fill(0);
    const j=Object.keys(curves).indexOf(channel)-1;
    for(let i=0;i<data.length;i+=4){
     const x=j<0 ? .2126*data[i]+.7152*data[i+1]+.0722*data[i+2] : data[i+j];
     histogram[x>>1]++
    }
    const max=Math.max(...histogram,1);
    for(let i=0;i<128;i++)histogram[i]=Math.sqrt(histogram[i]/max)
   }catch{histogram.fill(0)}
  }
  drawing=()=>{
   const w=canvas.clientWidth,h=canvas.clientHeight,d=Math.min(devicePixelRatio,3);
   if(!w||!h)return;
   if(canvas.width!==Math.round(w*d)||canvas.height!==Math.round(h*d)){
    canvas.width=Math.round(w*d);canvas.height=Math.round(h*d)
   }
   const g=canvas.getContext('2d');g.setTransform(d,0,0,d,0,0);g.clearRect(0,0,w,h);
   if(hue){
    const grad=g.createLinearGradient(0,0,w,0);
    [...hueColors,hueColors[0]].forEach((c,i)=>grad.addColorStop(i/6,c));
    g.fillStyle=grad;g.globalAlpha=.17;g.fillRect(0,0,w,h);g.globalAlpha=1;g.fillRect(0,h-4,w,4)
   }else{
    g.fillStyle='#45474a';g.beginPath();g.moveTo(0,h);
    histogram.forEach((y,i)=>g.lineTo((i+.5)/128*w,h-y*h*.92));g.lineTo(w,h);g.fill()
   }
   const cols=hue?6:8;
   g.strokeStyle='#b5bfd337';g.lineWidth=.85;g.beginPath();
   for(let i=1;i<cols;i++){g.moveTo(i*w/cols,0);g.lineTo(i*w/cols,h)}
   for(let i=1;i<8;i++){g.moveTo(0,i*h/8);g.lineTo(w,i*h/8)}
   g.stroke();g.beginPath();g.moveTo(0,hue?h/2:h);g.lineTo(w,hue?h/2:0);g.strokeStyle='#ffffff66';g.stroke();
   const pts=knots(key()),tint=hue?'#f5f5f5':colors[Object.keys(curves).indexOf(channel)];
   g.strokeStyle=tint;g.lineWidth=1.8;g.beginPath();g.moveTo(0,h*(1-pts[0][1]));
   g.lineTo(w*pts[0][0],h*(1-pts[0][1]));
   for(let i=1;i<pts.length;i++){
    const [x,y,m]=pts[i-1],[u,v,t]=pts[i],dx=(u-x)/3;
    if(hue)g.lineTo(u*w,(1-v)*h);
    else g.bezierCurveTo((x+dx)*w,(1-y-dx*m)*h,(u-dx)*w,(1-v+dx*t)*h,u*w,(1-v)*h)
   }
   g.lineTo(w,h*(1-pts.at(-1)[1]));g.stroke();
   pts.forEach(([x,y],i)=>{
    g.fillStyle=hue?hueColors[i%6]:'#1a1c20';
    g.strokeStyle=selected===i?'#ff9466':tint;g.beginPath();
    g.arc(w*x,h*(1-y),selected===i?6:4.2,0,2*Math.PI);g.fill();g.stroke()
   });
   const current=pts[selected];
   if(remove)remove.disabled=selected<=0||selected>=pts.length-1;
   scope('.gtFoot output').textContent=!current?'':hue?Math.round((current[1]-.5)*200):
    Math.round(current[0]*1023)+' → '+Math.round(current[1]*1023);
   for(const b of all('[data-channel]'))b.setAttribute('aria-pressed',b.dataset.channel===key())
  };
  for(const b of all('[data-channel]'))b.onclick=()=>{
   if(hue)hueMode=b.dataset.channel;else channel=b.dataset.channel;
   selected=-1;analyze();sync()
  };
  scope('[data-reset-line]').onclick=()=>{delete p[key()];selected=-1;sync();send()};
  if(remove)remove.onclick=()=>{
   const pts=knots(key()).map(([x,y])=>[x,y]);
   if(selected<=0||selected>=pts.length-1)return;
   pts.splice(selected,1);put(key(),pts);selected=-1;sync();send()
  };
  function nearest(e,pts,r){
   let j=-1,best=e.pointerType==='touch'?22:12;
   pts.forEach(([x,y],i)=>{
    const d=Math.hypot((e.clientX-r.left)-x*r.width,(e.clientY-r.top)-(1-y)*r.height);
    if(d<best){best=d;j=i}
   });
   return j
  }
  canvas.oncontextmenu=e=>{
   e.preventDefault();if(!remove)return;
   selected=nearest(e,knots(key()),canvas.getBoundingClientRect());sync();remove.click()
  };
  canvas.onpointerdown=e=>{
   if(e.button!==0||!e.isPrimary)return;
   const r=canvas.getBoundingClientRect(),pts=knots(key()).map(([x,y])=>[x,y]);
   const a=(e.clientX-r.left)/r.width,b=1-(e.clientY-r.top)/r.height;
   let i=nearest(e,pts,r),adding=i<0,dirty=false;
   if(hue)i=Math.round(a*6);
   else if(adding){
    if(pts.length>=32)return;
    const next=pts.findIndex(([x])=>x>=a);
    i=next<0?pts.length-1:Math.max(1,next);
    if(pts[i][0]-pts[i-1][0]<.004)return;
    pts.splice(i,0,[a,b])
   }
   selected=i;sync();
   const [x0,y0]=pts[i];
   const move=ev=>{
    const x=x0+(ev.clientX-e.clientX)/r.width;
    const y=limit((adding?b:y0)+(e.clientY-ev.clientY)/r.height,0,1);
    if(hue)put(key()+'.'+(i%6),Math.round(y*200-100));
    else{
     const l=pts[i-1],u=pts[i+1],gap=l&&u?Math.min(.003,(u[0]-l[0])/3):0;
     pts[i]=[l&&u?limit(x,l[0]+gap,u[0]-gap):x0,y];put(key(),pts)
    }
    dirty=true;sync();send(false)
   };
   pointer(e,move,()=>{if(dirty)send()});if(adding)move(e)
  };
  analyze();
  viewer?.addEventListener('load',()=>{analyze();drawing()},options);
  observer=new ResizeObserver(drawing);observer.observe(canvas)
 }

 const percent=[0,100,.1,100],rainbow='linear-gradient(90deg,'+[...hueColors,hueColors[0]].join(',')+')';
 function qualifier(){
  return `<div class="gtGraphBar">${check('qualifier.enabled','有効')}${check('qualifier.invert','反転')}<span></span>
   <button data-picker aria-pressed="false">${icon('pipette')} 色を選択</button></div>
   <div class="gtTracks">
   ${track('qualifier.hue','色相',[0,360],rainbow)}
   ${track('qualifier.width','幅 ±°',[0,180])}
   ${track('qualifier.sMin','彩度 下限',percent)}${track('qualifier.sMax','彩度 上限',percent)}
   ${track('qualifier.lMin','輝度 下限',percent,'linear-gradient(90deg,#111,#eee)')}
   ${track('qualifier.lMax','輝度 上限',percent,'linear-gradient(90deg,#111,#eee)')}
   ${track('qualifier.soft','ソフトネス',percent)}</div>`
 }
 function windowPanel(){
  return `<div class="gtGraphBar">${check('window.enabled','有効')}${check('window.invert','反転')}<span></span>
   ${[['circle','circle','楕円'],['rectangle','rectangle-horizontal','長方形'],['linear','venetian-mask','グラデーション']].map(([k,i,n])=>
    `<button data-shape="${k}" aria-label="${n}" title="${n}">${icon(i)}</button>`).join('')}</div>
   <div class="gtTracks">
    ${track('window.x','中心 X',percent)}${track('window.y','中心 Y',percent)}
    ${track('window.rx','半径 X',[1,150,.1,100])}${track('window.ry','半径 Y',[1,150,.1,100])}
    ${track('window.angle','回転 °',[-180,180,.1])}${track('window.soft','ソフトネス',percent)}
   </div><div class="gtFoot">写真上でドラッグして移動 ・ 白い点でサイズ調整</div>`
 }
 function overlay(){
  layer=document.createElement('canvas');layer.className='gtOverlay';box.append(layer);
  layer.onclick=layer.ondblclick=e=>e.stopPropagation();
  layer.oncontextmenu=e=>{e.preventDefault();e.stopPropagation()}
 }
 function mountPicker(){
  const button=scope('[data-picker]');
  function done(){
   layer?.remove();layer=null;button.setAttribute('aria-pressed','false')
  }
  button.onclick=()=>{
   if(layer){done();return}
   if(!viewer?.naturalWidth){ctx.toast('写真の読み込みを待ってください');return}
   overlay();button.setAttribute('aria-pressed','true');
   ctx.toast('写真から対象の色を選んでください');
   layer.onpointerdown=e=>{
    e.preventDefault();e.stopPropagation();
    const r=layer.getBoundingClientRect(),canvas=document.createElement('canvas');
    canvas.width=canvas.height=1;
    const g=canvas.getContext('2d'),x=(e.clientX-r.left)/r.width,y=(e.clientY-r.top)/r.height;
    g.drawImage(viewer,limit(x*viewer.naturalWidth-1.5,0,viewer.naturalWidth-1),limit(y*viewer.naturalHeight-1.5,0,viewer.naturalHeight-1),3,3,0,0,1,1);
    try{
     const [R,G,B]=Array.from(g.getImageData(0,0,1,1).data,v=>v/255);
     const mx=Math.max(R,G,B),d=mx-Math.min(R,G,B);
     const hue=(360+60*(!d?0:mx===R?(G-B)/d:mx===G?2+(B-R)/d:4+(R-G)/d))%360;
     const s=mx?d/mx:0,y=.2126*R+.7152*G+.0722*B;
     p.qualifier={...defaults.qualifier,enabled:true,hue:Math.round(hue),width:s<.07?180:24,
       sMin:Math.max(0,s-.25),sMax:Math.min(1,s+.25),lMin:Math.max(0,y-.25),lMax:Math.min(1,y+.25)};
     sync();send()
    }catch{ctx.toast('選択した色を取得できませんでした')}
    done()
   }
  }
 }
 function mountWindow(){
  overlay();
  let handles=[];
  drawing=()=>{
   const shape=get('window.shape'),linear=shape==='linear';
   for(const b of all('[data-shape]'))b.setAttribute('aria-pressed',b.dataset.shape===shape);
   scope('[data-slide="window.ry"]').parentElement.hidden=linear;
   layer.hidden=!get('window.enabled');
   const w=layer.clientWidth,h=layer.clientHeight;
   if(!w||!h)return;
   const scale=Math.min(devicePixelRatio,2400/Math.max(w,h));
   layer.width=Math.round(w*scale);layer.height=Math.round(h*scale);
   const g=layer.getContext('2d');g.setTransform(scale,0,0,scale,0,0);
   const x=+get('window.x'),y=+get('window.y'),a=get('window.angle')*Math.PI/180,c=Math.cos(a),s=Math.sin(a);
   const rx=+get('window.rx'),ry=+get('window.ry'),soft=+get('window.soft');
   const xy=(i,j)=>[w*(x+i*c-j*s),h*(y+i*s+j*c)];
   const path=(f,feather)=>{
    g.beginPath();
    if(linear){
     g.moveTo(...xy(f*rx,-2));g.lineTo(...xy(f*rx,2))
    }else{
     const n=shape==='circle'?128:4;
     for(let i=0;i<n;i++){
      const t=i/n*Math.PI*2;
      const pt=n===4?xy((i===0||i===3?-1:1)*rx*f,(i<2?-1:1)*ry*f):xy(Math.cos(t)*rx*f,Math.sin(t)*ry*f);
      if(i)g.lineTo(...pt);else g.moveTo(...pt)
     }
     g.closePath()
    }
    g.setLineDash(feather?[4,4]:[]);
    g.lineWidth=3;g.strokeStyle='#15151599';g.stroke();g.lineWidth=1.2;g.strokeStyle=feather?'#ffffffc0':'#fff';g.stroke()
   };
   if(soft)for(const f of linear?[-soft,soft]:[1-soft])path(f,true);
   path(linear?0:1,false);
   handles=[['x',...xy(0,0)],['rx',...xy(rx,0)],['rx',...xy(-rx,0)]];
   if(!linear)handles.push(['ry',...xy(0,ry)],['ry',...xy(0,-ry)]);
   for(const [key,i,j] of handles){
    g.fillStyle=key==='x'?'#ff825f':'white';g.strokeStyle='#151515';g.beginPath();g.arc(i,j,5,0,Math.PI*2);g.fill();g.stroke()
   }
  };
  layer.onpointerdown=e=>{
   if(e.button!==0||!e.isPrimary)return;
   const r=layer.getBoundingClientRect(),x0=+get('window.x'),y0=+get('window.y'),a=get('window.angle')*Math.PI/180;
   const dx=e.clientX-r.left,dy=e.clientY-r.top;
   const match=handles.find(([,x,y])=>Math.hypot(dx-x,dy-y)<(e.pointerType==='touch'?20:11));
   const key=match?.[0]||'x';
   const move=ev=>{
    const i=(ev.clientX-r.left)/r.width,j=(ev.clientY-r.top)/r.height;
    if(key==='x'){
     put('window.x',limit(match?x0+i-dx/r.width:i,0,1));
     put('window.y',limit(match?y0+j-dy/r.height:j,0,1))
    }else{
     const u=i-x0,v=j-y0;
     put('window.'+key,limit(Math.abs(key==='rx'?u*Math.cos(a)+v*Math.sin(a):v*Math.cos(a)-u*Math.sin(a)),.01,1.5))
    }
    sync();send(false)
   };
   pointer(e,move,()=>send());if(!match)move(e)
  };
  for(const button of all('[data-shape]'))button.onclick=()=>{
   put('window.shape',button.dataset.shape);put('window.enabled',true);sync();send()
  };
  observer=new ResizeObserver(drawing);observer.observe(box)
 }


 function warper(){
  const names=['レッド','イエロー','グリーン','シアン','ブルー','マゼンタ'];
  const choices=defaults.warp.map((_,i)=>`<option value="${i}">${names[i%6]} ・ ${i<6?'50':'100'}%</option>`).join('');
  return `<div class="gtWarp">
   <canvas aria-label="色相と彩度のグリッド" title="点をドラッグ ・ Shiftで色相を固定 ・ Altで彩度を固定"></canvas>
   <div class="gtWarpSettings">
    <select data-warp-point aria-label="調整する色と彩度">${choices}</select>
    <label><span>色相差 °</span><input type="number" inputmode="decimal" min="-60" max="60" step="0.1" data-warp-axis="0"></label>
    <label><span>彩度差 %</span><input type="number" inputmode="decimal" min="-100" max="100" step="0.1" data-warp-axis="1"></label>
    <label><input type="checkbox" data-warp-lock>色相を固定</label>
    <button data-warp-clear>${icon('rotate-ccw')} この点を戻す</button>
   </div>
  </div>`
 }
 function mountWarper(){
  const canvas=scope('.gtWarp canvas'),fields=all('[data-warp-axis]'),choice=scope('[data-warp-point]');
  const lock=scope('[data-warp-lock]'),deg=Math.PI/180;
  let index=0,handles=[],center,radius,editing=null;
  function pair(i){
   const v=get('warp.'+i);
   return [limit(+v?.[0]||0,-60,60),limit(+v?.[1]||0,-1,1)]
  }
  function edit(h,s,final){
   if(!Array.isArray(p.warp)||p.warp.length!==12)p.warp=defaults.warp.map((_,i)=>pair(i));
   p.warp[index]=[+limit(h,-60,60).toFixed(3),+limit(s,-1,1).toFixed(5)];
   sync();send(final)
  }
  choice.onchange=()=>{index=+choice.value;sync()};
  scope('[data-warp-clear]').onclick=()=>edit(0,0,true);
  fields.forEach((field,j)=>{
   const resetAxis=()=>{
    const value=pair(index);
    editing=null;
    if(value[j]===0){sync();return}
    value[j]=0;edit(...value,true)
   };
   window.bindLumenReset(field,resetAxis);
   window.bindLumenReset(field.previousElementSibling,resetAxis);
   const apply=final=>{
    const v=pair(index);
    if(Number.isFinite(field.valueAsNumber))v[j]=field.valueAsNumber/(j?100:1);
    editing=final?null:field;
    edit(...v,final)
   };
   field.oninput=()=>apply(false);
   field.onchange=()=>apply(true);
   field.onfocus=()=>field.select();
   field.onblur=()=>{editing=null;sync()};
   field.onkeydown=e=>{if(e.key==='Enter')field.blur()}
  });
  // HSV hue increases anticlockwise from red at the top, as on the primary wheels.
  const xy=(h,s)=>[center-radius*s*Math.sin(h*deg),center-radius*s*Math.cos(h*deg)];
  drawing=()=>{
   choice.value=String(index);
   pair(index).forEach((v,i)=>{if(fields[i]!==editing)fields[i].value=(v*(i?100:1)).toFixed(1)});
   const side=canvas.clientWidth,d=Math.min(devicePixelRatio,3);
   if(!side)return;
   center=side/2;radius=side*.44;
   if(canvas.width!==Math.round(side*d))canvas.width=canvas.height=Math.round(side*d);
   const g=canvas.getContext('2d');
   g.setTransform(d,0,0,d,0,0);g.clearRect(0,0,side,side);
   const points=defaults.warp.map((_,i)=>pair(i));
   function mapped(h,s){
    const a=Math.floor(h/60),t=h/60-a;
    const at=(ring,j)=>points[(a%6)+6*ring][j]*(1-t)+points[((a+1)%6)+6*ring][j]*t;
    const shift=j=>s<=.5?2*s*at(0,j):2*(1-s)*at(0,j)+(2*s-1)*at(1,j);
    return xy(h+shift(0),limit(s+shift(1),0,1))
   }
   g.lineWidth=1;g.strokeStyle='#e8e8ec55';g.setLineDash([2,4]);
   for(const r of [.25,.5,.75,1]){
    g.beginPath();g.arc(center,center,radius*r,0,Math.PI*2);g.stroke()
   }
   g.setLineDash([]);
   function stroke(path){
    g.beginPath();
    for(let j=0;j<=96;j++)g.lineTo(...path(j/96));
    g.lineWidth=2.7;g.strokeStyle='#16181a90';g.stroke();
    g.lineWidth=1;g.strokeStyle='#eeeff2c4';g.stroke()
   }
   for(const r of [.5,1])stroke(t=>mapped(t*360,r));
   for(let i=0;i<6;i++)stroke(t=>mapped(i*60,t));
   handles=points.map((_,i)=>mapped(i%6*60,i<6 ? .5 : 1));
   g.fillStyle='#ddd';g.beginPath();g.arc(center,center,2.5,0,Math.PI*2);g.fill();
   function point(i){
    const [x,y]=handles[i],on=i===index;
    g.beginPath();g.arc(x,y,on?7:5,0,Math.PI*2);
    g.fillStyle=hueColors[i%6];g.fill();g.strokeStyle='#131415';g.lineWidth=3;g.stroke();
    g.lineWidth=on?2:1;g.strokeStyle=on?'#fff':'#ccc';g.stroke()
   }
   for(let i=0;i<12;i++)if(i!==index)point(i);
   point(index)
  };
  // Picking empty space still selects the nearest point for a drag. A reset
  // requires two direct hits on the same handle, never just the canvas.
  let previousHit=-1,hit=-1;
  canvas.addEventListener('pointerdown',e=>{
   if(e.button!==0||!e.isPrimary||!handles.length)return;
   const rect=canvas.getBoundingClientRect();
   const distance=([x,y])=>Math.hypot(e.clientX-rect.left-x,e.clientY-rect.top-y);
   let best=distance(handles[index]);
   handles.forEach((pt,i)=>{const d=distance(pt);if(d<best){index=i;best=d}});
   previousHit=hit;
   hit=best<=(e.pointerType==='touch'?20:11)?index:-1;
  },true);
  window.bindLumenReset(canvas,()=>{
   if(hit===index&&previousHit===index&&pair(index).some(Boolean))edit(0,0,true)
  });
  canvas.onpointerdown=e=>{
   if(e.button!==0||!e.isPrimary||!handles.length)return;
   const [x,y]=handles[index],h=60*(index%6),s=index<6 ? .5 : 1;
   const [initialHue,initialSat]=pair(index);
   let moved=false;
   sync();
   pointer(e,ev=>{
    if(!moved&&Math.hypot(ev.clientX-e.clientX,ev.clientY-e.clientY)<2)return;
    hit=-1;
    const u=x+ev.clientX-e.clientX-center,v=y+ev.clientY-e.clientY-center;
    const length=Math.hypot(u,v);
    const dh=ev.shiftKey||lock.checked||length<2?initialHue:(Math.atan2(-u,-v)/deg-h+540)%360-180;
    moved=true;
    edit(dh,ev.altKey?initialSat:length/radius-s,false)
   },()=>{if(moved)send()})
  };
  observer=new ResizeObserver(drawing);observer.observe(canvas)
 }

 const content={primaries,curves:graphPanel,hues:graphPanel,qualifier,window:windowPanel,mixer,warper}[palette];
 if(!content)return;
 root.classList.add('gradeTools');
 root.innerHTML=`<div class="gtBody"><div class="gtHeader"><strong>${titles[palette]}</strong>${reset('all',titles[palette])}</div>${content()}</div>`;
 wire();
 if(palette==='primaries')mountWheels();
 else if(palette==='warper')mountWarper();
 else if(palette==='curves'||palette==='hues')mountGraph();
 else if(palette==='window')mountWindow();
 else if(palette==='qualifier')mountPicker();
 sync()

}
window.GradeTools={render,cleanup};
})();
