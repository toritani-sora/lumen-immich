"use strict";
// Working on the photo itself: the box around text, shapes and placed photos,
// the pen, brushes, clone sources, pins, nets, faces and planes. Places are
// kept in parts of the canvas; here they are pixels of the shown photo.
const wide=()=>Math.max(1,box.clientWidth),tall=()=>Math.max(1,box.clientHeight),short=()=>Math.min(wide(),tall());
const r4=v=>+v.toFixed(4);
const spot=e=>{const r=box.getBoundingClientRect();return [e.clientX-r.left,e.clientY-r.top]};
const turn=(x,y,deg)=>{const a=deg*Math.PI/180,c=Math.cos(a),s=Math.sin(a);return [x*c-y*s,x*s+y*c]};
const within=(a,b,d)=>Math.hypot(a[0]-b[0],a[1]-b[1])<d;

// ---- What the pointer works on
function subject(){
 const l=curLayer();
 if(!l||S.tool!=='mask')return null;
 if(onContent()){
  if(l.locked||l.hidden)return null;
  switch(l.kind){
  case 'text':return l.text?{type:'text',v:l.text}:null;
  case 'shape':return l.shape?{type:l.shape.type==='path'&&!S.penWhole&&!S.grip?'pen':'shape',v:l.shape}:null;
  case 'image':return l.image?.asset?{type:'image',v:l.image}:null;
  case 'paint':return {type:'paint',v:l.paint??={strokes:[]}};
  case 'reshape':return l.reshape?{type:l.reshape.type||'liquify',v:l.reshape}:null
  }
 }
 if(S.addLayer||S.addMask||S.fxPick)return null;
 const m=curPart();
 if(m?.kind==='text'&&m.text)return {type:'text',v:m.text};
 if(m?.kind==='path'&&m.shape)return {type:S.penWhole?'shape':'pen',v:m.shape};
 return null
}
const penShape=()=>{const l=curLayer(),m=curPart();return onContent()?l?.shape?.type==='path'?l.shape:null:m?.kind==='path'?m.shape:null};
const hasBox=t=>['text','shape','image','free'].includes(t?.type);

// Only the engine knows how large set text is and how a placed photo is cut.
const boxes=new Map();
function askBox(layer){
 const h=Math.max(1,Math.round(1600*tall()/wide())),key=h+JSON.stringify(layer);
 if(boxes.has(key))return boxes.get(key);
 if(boxes.size>300)boxes.clear();
 boxes.set(key,undefined);
 api('boxes',{layers:[layer],w:1600,h}).then(r=>{boxes.set(key,r[0]);S.liveBox=null;drawOverlay()}).catch(()=>boxes.delete(key))
}
const textOnly=t=>{const {fill,line,warp,...rest}=t;return {kind:'text',text:rest}};
// The box: its middle, size and turn.
function boxOf(t){
 const v=t.v,own=(w,h)=>({cx:v.x??.5,cy:v.y??.5,w:v.w??w,h:v.h??h,angle:v.angle||0,flip:!!v.flip,flipY:!!v.flipY,warp:v.warp});
 if(t.type==='shape'||t.type==='pen')return own(.4,.3);
 if(t.type==='free')return own(1,1);
 if(t.type==='image'){
  const one=v.asset==='@base'?[0,0,1,1]:askBox({kind:'image',image:{asset:v.asset}}),k=v.scale??1;
  return one&&{cx:.5+(v.x||0),cy:.5+(v.y||0),w:one[2]*k,h:one[3]*k,angle:v.angle||0,flip:!!v.flip,warp:v.warp}
 }
 const b=askBox(textOnly(v)),live=S.liveBox;
 if(b)return {cx:b[0],cy:b[1],w:b[2],h:b[3],angle:v.angle||0,flip:!!v.flip,flipY:!!v.flipY,warp:v.warp};
 return b===undefined&&live?live:null
}
function setBox(t,old,b,n){
 const v=t.v;n.angle=((n.angle+540)%360)-180;
 if(t.type==='image'){
  v.x=r4(clamp(n.cx-.5,-2,2));v.y=r4(clamp(n.cy-.5,-2,2));v.scale=r4(clamp((old.scale??1)*n.w/b.w,.05,10))
 }else if(t.type==='text'){
  // The text hangs on the edge it is set from; carry that point along.
  const at=[((old.x??.5)-b.cx)*wide(),((old.y??.5)-b.cy)*tall()],[lx,ly]=turn(...at,-b.angle),kx=n.w/b.w,ky=n.h/b.h;
  const [dx,dy]=turn(lx*kx,ly*ky,n.angle);
  v.x=r4(clamp(n.cx+dx/wide(),-3,4));v.y=r4(clamp(n.cy+dy/tall(),-3,4));
  if(Math.abs(kx-ky)<1e-6){
   if(kx!==1){v.size=+clamp((old.size??8)*kx,.1,400).toFixed(2);if(old.room)v.room=r4(clamp(old.room*kx,.02,8))}
  }else if(old.room&&!old.vertical&&ky===1)v.room=r4(clamp(old.room*kx,.02,8));
  else if(old.room&&old.vertical&&kx===1)v.room=r4(clamp(old.room*ky,.02,8));
  else{if(kx!==1)v.wide=Math.round(clamp((old.wide??100)*kx,10,500));if(ky!==1)v.tall=Math.round(clamp((old.tall??100)*ky,10,500))}
  S.liveBox={...b,...n}
 }else{
  v.x=r4(clamp(n.cx,-3,4));v.y=r4(clamp(n.cy,-3,4));v.w=r4(clamp(n.w,.001,8));v.h=r4(clamp(n.h,.001,8))
 }
 if(n.angle!==b.angle||v.angle!==undefined)v.angle=+n.angle.toFixed(1)
}
// Between the unit square of a box and the photo.
const turned=(b,u,v)=>{const [x,y]=turn((u-.5)*b.w*wide(),(v-.5)*b.h*tall(),b.angle);return [b.cx*wide()+x,b.cy*tall()+y]};
const unturned=(b,x,y)=>{const [u,v]=turn(x-b.cx*wide(),y-b.cy*tall(),-b.angle);return [u/(b.w*wide())+.5,v/(b.h*tall())+.5]};
const flipped=(b,u,v)=>[b.flip?1-u:u,b.flipY?1-v:v];
function squareTo(q){
 const [a,b,c,d]=q,dx1=b[0]-c[0],dy1=b[1]-c[1],dx2=d[0]-c[0],dy2=d[1]-c[1],sx=a[0]-b[0]+c[0]-d[0],sy=a[1]-b[1]+c[1]-d[1],det=dx1*dy2-dx2*dy1;
 if(Math.abs(det)<1e-9)return null;
 const g=(sx*dy2-dx2*sy)/det,h=(dx1*sy-sx*dy1)/det;
 return (u,v)=>{const w=g*u+h*v+1||1e-4;return [((b[0]-a[0]+g*b[0])*u+(d[0]-a[0]+h*d[0])*v+a[0])/w,((b[1]-a[1]+g*b[1])*u+(d[1]-a[1]+h*d[1])*v+a[1])/w]}
}
const unit=[[0,0],[1,0],[1,1],[0,1]];
// Where a bend with a net or free corners takes a point of the square. The
// named bends are left to the engine: the box shows the plain outline then.
function bender(w){
 const net=w?.net,to=w?.corners&&squareTo(unit.map((p,i)=>[p[0]+w.corners[i][0],p[1]+w.corners[i][1]]));
 const bern=t=>[(1-t)**3,3*t*(1-t)**2,3*t*t*(1-t),t**3];
 return (u,v)=>{
  if(net){const a=bern(u),b=bern(v);let du=0,dv=0;for(let j=0;j<4;j++)for(let i=0;i<4;i++){const k=a[i]*b[j];du+=net[4*j+i][0]*k;dv+=net[4*j+i][1]*k}u+=du;v+=dv}
  return to?to(u,v):[u,v]
 }
}
// Pins as the engine moves them: what lies between turns rather than stretches.
function pinned(pins,loose,x,y){
 let sum=0,a=[0,0],b=[0,0];const w=pins.map(([p])=>1/((p[0]-x)**2+(p[1]-y)**2+1e-3));
 pins.forEach(([p,q],i)=>{sum+=w[i];for(const k of [0,1]){a[k]+=p[k]*w[i];b[k]+=q[k]*w[i]}});
 if(!sum)return [x,y];
 a=a.map(v=>v/sum);b=b.map(v=>v/sum);let dot=0,cross=0,size=0;
 pins.forEach(([p,q],i)=>{const u=[p[0]-a[0],p[1]-a[1]],v=[q[0]-b[0],q[1]-b[1]],k=w[i]/sum;dot+=k*(u[0]*v[0]+u[1]*v[1]);cross+=k*(u[0]*v[1]-u[1]*v[0]);size+=k*(u[0]**2+u[1]**2)});
 const len=Math.hypot(dot,cross);let c=len>1e-9?dot/len:1,s=len>1e-9?cross/len:0;
 if(loose&&size>1e-9){const k=clamp(len/size,.05,20);c*=k;s*=k}
 return [b[0]+(x-a[0])*c-(y-a[1])*s,b[1]+(x-a[0])*s+(y-a[1])*c]
}

// ---- The points that can be dragged now, and the lines to show
// A grip: {x, y, look, move(x, y, event), tap(event)}
function grips(){
 const out=[],lines=[],t=subject();
 const add=(x,y,look,move,tap,on=false)=>out.push({x,y,look,move,tap,on});
 if(S.tool==='crop'&&!S.cropView&&S.s.cropQuad){
  const [l,tp,r,b]=S.draft||S.s.crop||[0,0,1,1],q=S.s.cropQuad,at=p=>[(l+p[0]*(r-l))*wide(),(tp+p[1]*(b-tp))*tall()];
  lines.push({p:q.map(at),closed:true,shade:true});
  q.forEach((p,i)=>add(...at(p),'square',(x,y)=>{q[i]=[r4(clamp((x/wide()-l)/(r-l),0,1)),r4(clamp((y/tall()-tp)/(b-tp),0,1))]}));
  return {out,lines}
 }
 if(!t)return {out,lines};
 const v=t.v;
 if(hasBox(t)){
  const b=boxOf(t);if(!b)return {out,lines};
  const old=copy(v),bend=bender(b.warp),edge=[];
  for(let s=0;s<4;s++)for(let i=0;i<12;i++){const k=i/12,[u,w]=[[k,0],[1,k],[1-k,1],[0,1-k]][s];edge.push(turned(b,...bend(u,w)))}
  lines.push({p:edge,closed:true});
  if(S.grip==='corners'){
   unit.forEach((p,i)=>{const c=v.warp?.corners?.[i]||[0,0];add(...turned(b,p[0]+c[0],p[1]+c[1]),'square',(x,y)=>{
    const q=unturned(b,x,y);v.warp??={};v.warp.corners??=[[0,0],[0,0],[0,0],[0,0]];v.warp.corners[i]=[r4(clamp(q[0]-p[0],-4,4)),r4(clamp(q[1]-p[1],-4,4))]
   })});
   return {out,lines}
  }
  if(S.grip==='net'){
   const net=v.warp?.net||Array.from({length:16},()=>[0,0]),at=i=>[(i%4)/3+net[i][0],Math.floor(i/4)/3+net[i][1]];
   for(let j=0;j<4;j++){lines.push({p:[0,1,2,3].map(i=>turned(b,...at(4*j+i))),thin:true});lines.push({p:[0,1,2,3].map(i=>turned(b,...at(4*i+j))),thin:true})}
   net.forEach((c,i)=>add(...turned(b,...at(i)),'round',(x,y)=>{
    const q=unturned(b,x,y),w=v.warp??={};w.net??=Array.from({length:16},()=>[0,0]);w.net[i]=[r4(clamp(q[0]-(i%4)/3,-4,4)),r4(clamp(q[1]-Math.floor(i/4)/3,-4,4))]
   }));
   return {out,lines}
  }
  if(S.grip==='pins'){pinGrips(v.warp?.pins||[],(u,w)=>turned(b,u,w),(x,y)=>unturned(b,x,y),add);return {out,lines}}
  if(S.shapeDraw)return {out:[],lines};
  // The eight points of the box, and the one that turns it.
  const only=t.type==='image';
  for(const hy of [-1,0,1])for(const hx of [-1,0,1]){
   if(!hx&&!hy||only&&(!hx||!hy))continue;
   const p=turned(b,(hx+1)/2,(hy+1)/2);
   add(...p,'square',(x,y,ev)=>{
    const [u,w]=unturned(b,x,y),alt=ev.altKey,grow=(h,q)=>h?Math.max(.01,alt?(h>0?2*q-1:1-2*q):h>0?q:1-q):1;
    let kx=grow(hx,u),ky=grow(hy,w);
    const keep=hx&&hy&&(only||(t.type==='shape'||t.type==='free'?ev.shiftKey:!ev.shiftKey));
    if(keep){const a=(b.w*wide())**2,c=(b.h*tall())**2;kx=ky=(kx*a+ky*c)/(a+c)}
    const mid=(h,k)=>alt||!h?.5:h>0?k/2:1-k/2,[cx,cy]=turned(b,mid(hx,kx),mid(hy,ky));
    setBox(t,old,b,{...b,cx:cx/wide(),cy:cy/tall(),w:b.w*kx,h:b.h*ky})
   })
  }
  const top=turned(b,.5,0),up=turn(0,-28,b.angle);let q=[top[0]+up[0],top[1]+up[1]];
  if(q[0]<8||q[1]<8||q[0]>wide()-8||q[1]>tall()-8)q=[clamp(top[0],8,wide()-8)-up[0],clamp(top[1],8,tall()-8)-up[1]];
  lines.push({p:[top,q]});
  add(...q,'turn',(x,y,ev)=>{
   const from=Math.atan2(q[1]-b.cy*tall(),q[0]-b.cx*wide()),to=Math.atan2(y-b.cy*tall(),x-b.cx*wide());
   let a=b.angle+(to-from)*180/Math.PI;
   const step=ev.shiftKey?15:45,snap=Math.round(a/step)*step;if(ev.shiftKey||Math.abs(a-snap)<1.2)a=snap;
   setBox(t,old,b,{...b,angle:a})
  });
  return {out,lines}
 }
 if(t.type==='pen'){penGrips(v,add,lines);return {out,lines}}
 if(t.type==='puppet'){pinGrips(v.pins||[],(u,w)=>[u*wide(),w*tall()],(x,y)=>[x/wide(),y/tall()],add);return {out,lines}}
 if(t.type==='perspective'){
  (v.quads||[]).forEach((q,n)=>{
   const on=n===(S.quad||0),pts=S.quadFrom?q.from:q.to,at=p=>[p[0]*wide(),p[1]*tall()],map=squareTo(pts);
   lines.push({p:pts.map(at),closed:true,thin:!on});
   if(on&&map)for(const k of [.25,.5,.75]){lines.push({p:[at(map(k,0)),at(map(k,1))],thin:true});lines.push({p:[at(map(0,k)),at(map(1,k))],thin:true})}
   pts.forEach((p,i)=>add(...at(p),'square',(x,y)=>{
    const to=[r4(clamp(x/wide(),-1,2)),r4(clamp(y/tall(),-1,2))],same=q.from[i][0]===q.to[i][0]&&q.from[i][1]===q.to[i][1];
    if(S.quadFrom){q.from[i]=to;if(same)q.to[i]=[...to]}else q.to[i]=to
   },()=>{S.quad=n;drawPanel()},on))
  });
  return {out,lines}
 }
 if(t.type==='liquify'&&S.grip==='face')faceGrips(v.faces?.[S.face],add,lines);
 return {out,lines}
}
function pinGrips(list,show,read,add){
 list.forEach((p,i)=>add(...show(p[0]+p[2],p[1]+p[3]),'pin',(x,y)=>{
  const q=read(x,y);p[2]=r4(clamp(q[0]-p[0],-4,4));p[3]=r4(clamp(q[1]-p[1],-4,4));S.pin=i
 },ev=>{if(ev.altKey){list.splice(i,1);S.pin=-1;commit('ピンを抜く',null,true)}else{S.pin=i;drawPanel()}},i===S.pin))
}
// A new pin holds the place it is set on, moved or not.
function addPin(home,scale,q){
 const list=home.pins??=[];if(list.length>=40){toast('ピンは 40 本までです');return -1}
 const back=list.map(p=>[[(p[0]+p[2])*scale[0],(p[1]+p[3])*scale[1]],[p[0]*scale[0],p[1]*scale[1]]]);
 const from=back.length?pinned(back,home.mode==='similar',q[0]*scale[0],q[1]*scale[1]):[q[0]*scale[0],q[1]*scale[1]];
 const p=[r4(from[0]/scale[0]),r4(from[1]/scale[1])];
 list.push([...p,r4(q[0]-p[0]),r4(q[1]-p[1])]);return list.length-1
}
const facePoints={eyeL:[-.42,-.13],eyeR:[.42,-.13],nose:[0,.18],mouthL:[-.33,.48],mouthR:[.33,.48]};
function faceGrips(f,add,lines){
 if(!f)return;
 const old=copy(f),mid=[f.x*wide(),f.y*tall()],at=(u,v)=>{const [x,y]=turn(u*f.w*wide()/2,v*f.h*tall()/2,f.angle||0);return [mid[0]+x,mid[1]+y]};
 const ring=[];for(let i=0;i<48;i++){const a=i/48*Math.PI*2;ring.push(at(Math.cos(a),Math.sin(a)))}
 lines.push({p:ring,closed:true});
 for(const [hx,hy] of [[1,0],[-1,0],[0,1]])add(...at(hx,hy),'square',(x,y)=>{
  const [u,v]=turn(x-mid[0],y-mid[1],-(old.angle||0));
  if(hx)f.w=r4(clamp(Math.abs(u)*2/wide(),.02,2));else f.h=r4(clamp(Math.abs(v)*2/tall(),.02,2))
 });
 const top=at(0,-1);
 add(...top,'turn',(x,y)=>{f.angle=+(((Math.atan2(y-mid[1],x-mid[0])*180/Math.PI+90+540)%360)-180).toFixed(1);f.h=r4(clamp(Math.hypot(x-mid[0],y-mid[1])*2/tall(),.02,2))});
 for(const [k,p] of Object.entries(facePoints)){
  const own=f.points?.[k],q=own?[own[0]*wide(),own[1]*tall()]:at(...p);
  add(...q,'eye',(x,y)=>{(f.points??={})[k]=[r4(x/wide()),r4(y/tall())]})
 }
}

// ---- The pen. A point is [x, y] or [x, y, inX, inY, outX, outY], the handles
// counted from the point, all in parts of the shape's box.
const knotAt=(b,p,k=0)=>turned(b,...flipped(b,p[0]+(k?p[2*k]||0:0),p[1]+(k?p[2*k+1]||0:0)));
const intoBox=(b,x,y)=>flipped(b,...unturned(b,x,y));
const curved=p=>p.length===6&&p.slice(2).some(v=>v);
function onCurve(a,b,t){
 const r=1-t,p=[a[0],a[1]],q=[a[0]+(a[4]||0),a[1]+(a[5]||0)],s=[b[0]+(b[2]||0),b[1]+(b[3]||0)],e=[b[0],b[1]];
 return [0,1].map(i=>r**3*p[i]+3*r*r*t*q[i]+3*r*t*t*s[i]+t**3*e[i])
}
const pairsOf=part=>part.points.map((p,i)=>[p,part.points[i+1]||(part.closed?part.points[0]:null),i]).filter(p=>p[1]);
function penGrips(s,add,lines){
 const b=boxOf({type:'shape',v:s});
 (s.paths||[]).forEach((part,n)=>{
  const pts=[];for(const [p,q] of pairsOf(part))for(let i=0;i<=(curved(p)||curved(q)?16:1);i++)pts.push(turned(b,...flipped(b,...onCurve(p,q,i/(curved(p)||curved(q)?16:1)))));
  if(pts.length)lines.push({p:pts});
  part.points.forEach((p,i)=>{
   const on=S.knot?.[0]===n&&S.knot[1]===i;
   if(on&&curved(p))for(const k of [1,2]){
    const q=knotAt(b,p,k);lines.push({p:[knotAt(b,p),q],thin:true});
    add(...q,'round',(x,y,ev)=>{
     const m=intoBox(b,x,y),d=[r4(m[0]-p[0]),r4(m[1]-p[1])],o=k===1?4:2,even=Math.abs(p[2]+p[4])+Math.abs(p[3]+p[5])<.002;
     p[2*k]=d[0];p[2*k+1]=d[1];if(even&&!ev.altKey){p[o]=-d[0];p[o+1]=-d[1]}
    })
   }
   add(...knotAt(b,p),'knot',(x,y)=>{const m=intoBox(b,x,y);p[0]=r4(m[0]);p[1]=r4(m[1]);S.knot=[n,i]},ev=>knotTap(s,n,i,ev),on)
  })
 })
}
function knotTap(s,n,i,ev){
 const part=s.paths[n],p=part.points[i],last=n===s.paths.length-1;
 if(ev.altKey){S.knot=[n,i];penAction('knotRemove');return}
 if(pressedTwice){
  // A corner becomes a curve along its neighbours, and back.
  if(curved(p))p.length=2;
  else{const m=part.points.length,a=part.points[(i+m-1)%m],c=part.points[(i+1)%m],d=[(c[0]-a[0])*.2,(c[1]-a[1])*.2].map(r4);p.splice(2,4,-d[0],-d[1],d[0],d[1])}
  S.knot=[n,i];commit('角と曲線',null,true);return
 }
 if(!i&&last&&!part.closed&&part.points.length>2){part.closed=true;S.knot=null;commit('線を閉じる',null,true);return}
 S.knot=[n,i];drawPanel();drawOverlay()
}
function penDown(e,s,x,y){
 const b=boxOf({type:'shape',v:s}),prev=copy(S.s),paths=s.paths??=[];
 // On a line that is already there: a new point between two others.
 for(const [n,part] of paths.entries())for(const [p,q,i] of pairsOf(part))for(let k=1;k<24;k++){
  if(!within(turned(b,...flipped(b,...onCurve(p,q,k/24))),[x,y],5))continue;
  const t=k/24,m=onCurve(p,q,t).map(r4),mix=(a,c)=>[0,1].map(j=>a[j]+(c[j]-a[j])*t);
  let fresh=m;
  if(curved(p)||curved(q)){
   const P=[p[0],p[1]],A=[p[0]+(p[4]||0),p[1]+(p[5]||0)],B=[q[0]+(q[2]||0),q[1]+(q[3]||0)],Q=[q[0],q[1]],pa=mix(P,A),ab=mix(A,B),bq=mix(B,Q),l=mix(pa,ab),r=mix(ab,bq);
   while(p.length<6)p.push(0);while(q.length<6)q.push(0);
   p[4]=r4(pa[0]-p[0]);p[5]=r4(pa[1]-p[1]);q[2]=r4(bq[0]-q[0]);q[3]=r4(bq[1]-q[1]);
   fresh=[...m,r4(l[0]-m[0]),r4(l[1]-m[1]),r4(r[0]-m[0]),r4(r[1]-m[1])]
  }
  part.points.splice(i+1,0,fresh);S.knot=[n,i+1];drag(box,e,ev=>{const c=intoBox(b,...spot(ev));fresh[0]=r4(c[0]);fresh[1]=r4(c[1]);liveEdit()},()=>commit('点を追加',prev,true));drawOverlay();return
 }
 if(!paths.length||paths.at(-1).closed){if(paths.length>=40){toast('線は 40 本までです');return}paths.push({closed:false,points:[]})}
 const part=paths.at(-1),at=intoBox(b,x,y).map(r4),p=[...at];if(part.points.length>=2000)return;
 part.points.push(p);S.knot=[paths.length-1,part.points.length-1];drawOverlay();
 drag(box,e,ev=>{
  const c=spot(ev);if(within(c,[x,y],4)&&p.length===2)return;
  const m=intoBox(b,...c),d=[r4(m[0]-p[0]),r4(m[1]-p[1])];p.splice(2,4,-d[0],-d[1],d[0],d[1]);liveEdit()
 },()=>commit('点を追加',prev,true))
}
function penAction(id){
 const s=penShape(),paths=s?.paths;if(!paths?.length)return;
 const last=paths.at(-1);
 if(id==='knotRemove'){
  const part=S.knot&&paths[S.knot[0]];if(!part?.points[S.knot[1]]){toast('削除する点をクリックして選んでください');return}
  part.points.splice(S.knot[1],1);if(!part.points.length)paths.splice(S.knot[0],1);else if(part.points.length<3)part.closed=false
 }else if(id==='knotUndo'){if(last.closed)last.closed=false;else last.points.pop();if(!last.points.length)paths.pop()}
 else if(id==='pathClose'){if(last.points.length<3){toast('3 点以上あると閉じられます');return}last.closed=true}
 else if(id==='pathNext'){if(last.points.length<2)return;paths.push({closed:false,points:[]});S.knot=null;drawPanel();drawOverlay();return}
 else s.paths=[];
 S.knot=null;commit('ペン',null,true);drawOverlay()
}
// Draw the box close around the lines, so that it can be moved as a whole.
function fitPath(s){
 const b=boxOf({type:'shape',v:s});let l=Infinity,t=Infinity,r=-Infinity,d=-Infinity;
 for(const part of s.paths||[])for(const [p,q] of pairsOf(part).length?pairsOf(part):part.points.map(p=>[p,p]))for(let i=0;i<=16;i++){const [x,y]=onCurve(p,q,i/16);l=Math.min(l,x);r=Math.max(r,x);t=Math.min(t,y);d=Math.max(d,y)}
 const w=r-l,h=d-t;if(!(w>.0005||h>.0005)||Math.abs(l)+Math.abs(t)+Math.abs(r-1)+Math.abs(d-1)<.001)return false;
 const kw=Math.max(w,.001),kh=Math.max(h,.001),mid=turned(b,...flipped(b,l+w/2,t+h/2));
 for(const part of s.paths)for(const p of part.points){
  p[0]=(p[0]-l-w/2)/kw+.5;p[1]=(p[1]-t-h/2)/kh+.5;for(let i=2;i<p.length;i++)p[i]/=i%2?kh:kw;
  p.forEach((v,i)=>p[i]=+v.toFixed(5))
 }
 Object.assign(s,{x:r4(mid[0]/wide()),y:r4(mid[1]/tall()),w:+(b.w*kw).toFixed(5),h:+(b.h*kh).toFixed(5)});return true
}

// ---- Pointer
function liveEdit(){schedule(0,false,true);showValues();drawOverlay()}
// The sliders follow what is dragged on the photo.
function showValues(){
 for(const c of Object.values(controls)){
  if(!c.id.includes('.'))continue;
  const v=c.parent?.[c.key]??c.def,text=c.step<1?Number(v).toFixed(c.step<.01?3:c.step<.1?2:1):String(Math.round(v));
  for(const el of $$('[data-key="'+c.id+'"]'))if(el.value!==text&&el!==document.activeElement)el.value=text;
  for(const el of $$('[data-dial="'+c.id+'"]'))el.style.setProperty('--v',dialTurn(v,c.min,c.max))
 }
}
const reach=e=>e.pointerType==='touch'?24:11;
// Small points are drawn inside the photo even when they lie beyond it.
const shownAt=g=>g.look==='square'||g.look==='turn'?[clamp(g.x,7,wide()-7),clamp(g.y,7,tall()-7)]:[g.x,g.y];
function grab(e,x,y){
 const list=grips().out.map(g=>{const p=shownAt(g);return {g,p,d:Math.hypot(p[0]-x,p[1]-y)-(g.look==='round'||g.look==='eye'?2:0)}}).filter(o=>o.d<reach(e)).sort((a,b)=>a.d-b.d);
 const hit=list[0];if(!hit)return false;
 const prev=copy(S.s),{g}=hit;let moved=false;
 drag(box,e,ev=>{
  const p=spot(ev);if(!moved&&within(p,[x,y],3))return;
  moved=true;g.move(p[0]-x+g.x,p[1]-y+g.y,ev);liveEdit()
 },()=>{if(moved)commit('写真上で調整',prev,true);else g.tap?.(e);drawOverlay()});
 return true
}
// Pointer events carry no click count of their own.
let lastPress=null,pressedTwice=false;
function countPress(e,x,y){
 const p=lastPress;pressedTwice=!!p&&e.timeStamp-p.time<400&&within(p.at,[x,y],reach(e)/2);
 lastPress=pressedTwice?null:{time:e.timeStamp,at:[x,y]}
}
function drawPointer(e){
 const l=curLayer();
 if(S.tool!=='mask'||e.button!==0)return false;
 const [x,y]=spot(e),t=subject();countPress(e,x,y);
 if(!t){
  if(l?.locked&&onContent()){toast('このレイヤーはロックされています');return true}
  return false
 }
 if(t.type==='paint'){paintDown(e,t.v,x,y);return true}
 if(grab(e,x,y))return true;
 if(t.type==='pen'){penDown(e,t.v,x,y);return true}
 if(t.type==='liquify'){
  if(S.grip==='face'){faceDown(e,t.v.faces?.[S.face],x,y);return true}
  pushDown(e,t.v,x,y);return true
 }
 if(t.type==='puppet'){newPin(e,t.v,[wide(),tall()],[x/wide(),y/tall()],(a,b)=>[a/wide(),b/tall()]);return true}
 if(t.type==='perspective'){quadDown(e,t.v,x,y);return true}
 const b=boxOf(t);if(!b)return true;
 if(t.type==='shape'&&S.shapeDraw){shapeDown(e,t.v,x,y);return true}
 if(S.grip==='pins'){newPin(e,t.v.warp??={},[b.w*wide(),b.h*tall()],unturned(b,x,y),(a,c)=>unturned(b,a,c));return true}
 if(S.grip)return true;
 const [u,v]=unturned(b,x,y);
 if(u<0||v<0||u>1||v>1){if(!S.zoom)return true;return false}
 if(t.type==='text'&&pressedTwice){
  // After the press, which would take the focus away again.
  addEventListener('pointerup',()=>{const el=$('textarea[data-lay$=".text"]');el?.focus();el?.select()},{once:true});return true
 }
 const prev=copy(S.s),old=copy(t.v);
 drag(box,e,ev=>{
  const p=spot(ev);let dx=p[0]-x,dy=p[1]-y;
  if(ev.shiftKey)if(Math.abs(dx)>Math.abs(dy))dy=0;else dx=0;
  const n={...b,cx:b.cx+dx/wide(),cy:b.cy+dy/tall()};S.snap=[];
  // The middle of the photo holds on to the box a little.
  if(!ev.ctrlKey&&!ev.metaKey){if(Math.abs(n.cx-.5)*wide()<5){n.cx=.5;S.snap.push('x')}if(Math.abs(n.cy-.5)*tall()<5){n.cy=.5;S.snap.push('y')}}
  setBox(t,old,b,n);liveEdit()
 },()=>{S.snap=null;commit('移動',prev,true);drawOverlay()});
 return true
}
function newPin(e,home,scale,q,read){
 const prev=copy(S.s),i=addPin(home,scale,q);if(i<0)return;
 const p=home.pins[i];S.pin=i;drawOverlay();
 drag(box,e,ev=>{const c=read(...spot(ev));p[2]=r4(clamp(c[0]-p[0],-4,4));p[3]=r4(clamp(c[1]-p[1],-4,4));liveEdit()},()=>commit('ピン',prev,true))
}
function shapeDown(e,s,x,y){
 const prev=copy(S.s);
 drag(box,e,ev=>{
  const p=spot(ev);let dx=p[0]-x,dy=p[1]-y;
  if(s.type==='line'||s.type==='arrow'){
   let a=Math.atan2(dy,dx)*180/Math.PI;if(ev.shiftKey)a=Math.round(a/45)*45;
   Object.assign(s,{x:r4((x+dx/2)/wide()),y:r4((y+dy/2)/tall()),w:r4(Math.max(3,Math.hypot(dx,dy))/wide()),h:r4(s.type==='line'?.01:Math.max(.03,Math.hypot(dx,dy)*.3/tall())),angle:+a.toFixed(1)});liveEdit();return
  }
  if(ev.shiftKey){const m=Math.max(Math.abs(dx),Math.abs(dy));dx=Math.sign(dx||1)*m;dy=Math.sign(dy||1)*m}
  if(Math.abs(dx)<3||Math.abs(dy)<3)return;
  Object.assign(s,{x:r4((x+dx/2)/wide()),y:r4((y+dy/2)/tall()),w:r4(Math.abs(dx)/wide()),h:r4(Math.abs(dy)/tall()),angle:0});liveEdit()
 },()=>{S.shapeDraw=false;commit('図形を描く',prev,true)})
}
function faceDown(e,f,x,y){
 if(!f)return;const prev=copy(S.s),old=copy(f);
 drag(box,e,ev=>{
  const p=spot(ev),dx=(p[0]-x)/wide(),dy=(p[1]-y)/tall();f.x=r4(clamp(old.x+dx,-1,2));f.y=r4(clamp(old.y+dy,-1,2));
  for(const [k,q] of Object.entries(old.points||{}))f.points[k]=[r4(q[0]+dx),r4(q[1]+dy)];liveEdit()
 },()=>commit('顔の位置',prev,true))
}
function straightQuad(q){
 const mid=[0,1].map(k=>q.reduce((s,p)=>s+p[k],0)/4),len=(a,b,k)=>Math.abs(q[a][k]-q[b][k]);
 const w=(len(0,1,0)+len(3,2,0))/4,h=(len(0,3,1)+len(1,2,1))/4;
 return [[-w,-h],[w,-h],[w,h],[-w,h]].map(([x,y])=>[r4(mid[0]+x),r4(mid[1]+y)])
}
function quadDown(e,v,x,y){
 if(v.quads?.length&&!S.quadDraw)return;
 if((v.quads?.length||0)>=6){toast('面は 6 つまでです');return}
 const prev=copy(S.s);S.area=[[x,y]];
 drag(box,e,ev=>{const p=spot(ev);S.area=[[x,y],[p[0],y],p,[x,p[1]]];drawOverlay()},()=>{
  const q=S.area;S.area=null;if(q.length<4||Math.abs(q[2][0]-x)<12||Math.abs(q[2][1]-y)<12){drawOverlay();return}
  const xs=[Math.min(x,q[2][0]),Math.max(x,q[2][0])].map(n=>r4(n/wide())),ys=[Math.min(y,q[2][1]),Math.max(y,q[2][1])].map(n=>r4(n/tall()));
  const from=[[xs[0],ys[0]],[xs[1],ys[0]],[xs[1],ys[1]],[xs[0],ys[1]]];
  (v.quads??=[]).push({from,to:copy(from)});S.quad=v.quads.length-1;S.quadDraw=false;S.quadFrom=true;commit('面を追加',prev,true)
 })
}

// ---- Brushes
const parts=(x,y)=>[r4(x/wide()),r4(y/tall())];
const plainTip=()=>{const v=toolValues();return !['tip','spacing','scatter','sizeJitter','angleJitter','mixJitter','hueJitter','satJitter','lightJitter'].some(k=>v[k]&&v[k]!=='round')&&(v.round??100)===100};
function newStroke(t,p){
 const s={tool:t.id,p},take=(list,from,to)=>{for(const q of list||[])if(paramShown(q,from,list))to[paramKey(q)]=from[paramKey(q)]??paramDef(q)};
 take(t.params,toolValues(),s);take(t.more,toolValues(),s);
 if(t.ink)take(t.ink,toolInk(),s.ink={});
 if(['brush','erase','art','mixer'].includes(t.id))s.seed=Math.floor(Math.random()*1e6);
 return s
}
function paintDown(e,v,x,y){
 const t=toolOf(),list=v.strokes??=[],prev=copy(S.s),at=parts(x,y);if(!t)return;
 if(list.length>=600){toast('1 枚のレイヤーに描けるのは 600 回までです。新しいレイヤーを追加してください。');return}
 const put=s=>{list.push(s);commit(t.name,prev,true)};
 if(t.way==='source'){
  if(S.srcPick||e.altKey){S.source=at;S.srcPick=false;S.srcOffset=null;drawPanel();drawOverlay();return}
  if(!S.source){toast('先にコピー元を決めてください（Alt を押しながらクリック、または「コピー元を指定」）');return}
  if(S.draw.loose||!S.srcOffset)S.srcOffset=[r4(S.source[0]-at[0]),r4(S.source[1]-at[1])]
 }
 if(t.way==='point'){put(newStroke(t,[at]));return}
 if(t.way==='line'){
  S.line=[[x,y],[x,y]];
  drag(box,e,ev=>{let p=spot(ev);if(ev.shiftKey){const a=Math.round(Math.atan2(p[1]-y,p[0]-x)/(Math.PI/4))*Math.PI/4,d=Math.hypot(p[0]-x,p[1]-y);p=[x+Math.cos(a)*d,y+Math.sin(a)*d]}S.line[1]=p;drawOverlay()},()=>{
   const [a,b]=S.line;S.line=null;if(within(a,b,4)){drawOverlay();return}put(newStroke(t,[parts(...a),parts(...b)]))
  });return
 }
 if(t.way==='patch'&&S.area&&insideArea(S.area,x,y)){
  const area=S.area;
  drag(box,e,ev=>{const p=spot(ev);S.areaBy=[p[0]-x,p[1]-y];drawOverlay()},()=>{
   const by=S.areaBy;S.areaBy=null;if(!by||Math.hypot(...by)<4){drawOverlay();return}
   const s=newStroke(t,area.map(p=>parts(...p)));s.to=[r4(by[0]/wide()),r4(by[1]/tall())];S.area=null;put(s)
  });return
 }
 if(t.way==='patch'||t.way==='area'){
  S.area=[[x,y]];
  drag(box,e,ev=>{const p=spot(ev);if(S.area.length<1500&&!within(p,S.area.at(-1),2))S.area.push(p);drawOverlay()},()=>{
   const area=S.area;if(area.length<4){S.area=null;drawOverlay();return}
   if(t.way==='area'){S.area=null;put(newStroke(t,area.map(p=>parts(...p))))}else{drawPanel();drawOverlay()}
  });return
 }
 // Along the pointer. Plain colours are shown at once; what needs the photo
 // below is developed while drawing.
 const press=ev=>ev.pointerType==='pen'&&ev.pressure?[+ev.pressure.toFixed(3)]:[];
 const s=newStroke(t,[]);if(t.way==='source')s.src=[...S.srcOffset];
 if(e.shiftKey&&S.lastPoint)s.p.push([...S.lastPoint]);
 s.p.push([...at,...press(e)]);
 const quick=['brush','pencil','erase'].includes(t.id)&&plainTip(),slow=['spot','heal','art'].includes(t.id);
 if(quick||slow)S.trail={s,look:quick&&t.id!=='erase'};else list.push(s);
 const show=()=>{if(quick||slow)drawOverlay();else liveEdit()};show();
 drag(box,e,ev=>{
  for(const c of ev.getCoalescedEvents?.()||[ev]){
   const p=spot(c.clientX===undefined?ev:c),q=s.p.at(-1);
   if(ev.shiftKey){s.p.splice(1,s.p.length,[...parts(...p),...press(ev)]);break}
   if(s.p.length<4000&&Math.hypot(p[0]/wide()-q[0],p[1]/tall()-q[1])>.0015)s.p.push([...parts(...p),...press(ev)])
  }
  S.hover=spot(ev);show()
 },()=>{
  S.lastPoint=s.p.at(-1).slice(0,2);if(quick||slow)list.push(s);
  if(t.way==='source'&&S.draw.loose)S.srcOffset=null;
  commit(t.name,prev,true);if(S.trail)S.trail.seq=renderSeq
 })
}
function insideArea(p,x,y){
 let hit=false;for(let i=0,j=p.length-1;i<p.length;j=i++)if(p[i][1]>y!==p[j][1]>y&&x<(p[j][0]-p[i][0])*(y-p[i][1])/(p[j][1]-p[i][1])+p[i][0])hit=!hit;
 return hit
}
function pushDown(e,v,x,y){
 const list=v.strokes??=[],prev=copy(S.s),set=S.draw.liquify,def=k=>DRAW.liquify.params.find(p=>p[0]===k)?.[5];
 if(list.length>=400){toast('ブラシは 400 回までです。新しいレイヤーを追加してください。');return}
 const s={tool:S.draw.push,p:[parts(x,y)],size:set.size??def('size'),strength:set.strength??def('strength')};
 const still=!['push','freeze','thaw'].includes(s.tool);list.push(s);liveEdit();
 // Held in place, these brushes go on working.
 const timer=still&&setInterval(()=>{if(s.p.length<3000){s.p.push([...s.p.at(-1)]);liveEdit()}},60);
 drag(box,e,ev=>{const p=parts(...spot(ev)),q=s.p.at(-1);if(s.p.length<4000&&Math.hypot(p[0]-q[0],p[1]-q[1])>.002)s.p.push(p);S.hover=spot(ev);liveEdit()},()=>{clearInterval(timer);commit(DRAW.liquify.tools.find(t=>t[0]===s.tool)?.[2]||'ゆがみ',prev,true)})
}
// The brush that follows the pointer: its width in pixels, or 0.
function brushWidth(){
 if(S.tool==='heal'||S.tool==='crop'&&S.cropView==='keep')return S.brush*short();
 const t=subject();
 if(!t){const m=S.tool==='mask'&&!onContent()&&curPart();return m&&['brush','quick'].includes(m.kind)?S.brush*short():0}
 if(t.type==='paint'){const o=toolOf();return o&&o.params.some(p=>paramKey(p)==='size')?toolValue('size')*short():0}
 return t.type==='liquify'&&S.grip!=='face'?(S.draw.liquify.size??DRAW.liquify.params[0]?.[5]??.2)*short():0
}
function sizeBrush(k){
 const t=subject();
 if(t?.type==='paint'&&brushWidth()){toolValues().size=r4(clamp(toolValue('size')*k,.002,1));keepTools()}
 else if(t?.type==='liquify'){S.draw.liquify.size=r4(clamp((S.draw.liquify.size??.2)*k,.01,1));keepTools()}
 else if(brushWidth())S.brush=r4(clamp(S.brush*k,.005,.25));else return false;
 drawPanel();drawOverlay();return true
}
document.addEventListener('keydown',e=>{
 if(document.querySelector('dialog[open]')||e.target.matches('input,textarea,select')||e.ctrlKey||e.metaKey)return;
 if((e.key==='['||e.key===']')&&sizeBrush(e.key==='['?1/1.18:1.18)){e.preventDefault();return}
 if((e.key==='Delete'||e.key==='Backspace')&&subject()){
  if(penShape()&&S.knot)penAction('knotRemove');else if(pinList(curLayer())?.[S.pin])drawAction('pinRemove');else return;
  e.preventDefault()
 }
});
let hoverFrame=0;
box.addEventListener('pointermove',e=>{
 if(e.pointerType==='touch'||!['mask','heal','crop'].includes(S.tool)||S.grid)return;
 const pen=subject()?.type==='pen';if(!brushWidth()&&!pen){if(S.hover){S.hover=null;drawOverlay()}return}
 S.hover=spot(e);if(!hoverFrame)hoverFrame=requestAnimationFrame(()=>{hoverFrame=0;drawOverlay()})
});
box.addEventListener('pointerleave',()=>{if(S.hover){S.hover=null;drawOverlay()}});

// ---- The crop tool and notes
function cropDown(e){
 const [x,y]=spot(e);
 if(S.cropView==='keep'){
  const prev=copy(S.s),keep=((S.s.contentScale??={}).keep??=[]);
  const s={size:S.brush,p:[parts(x,y)]};if(S.brushEraser)s.erase=true;keep.push(s);drawOverlay();
  drag(box,e,ev=>{s.p.push(parts(...spot(ev)));drawOverlay()},()=>commit('残す所',prev,true));return true
 }
 if(S.cropView)return true;
 if(S.ruler){
  const prev=copy(S.s);S.line=[[x,y],[x,y]];
  drag(box,e,ev=>{S.line[1]=spot(ev);drawOverlay()},()=>{
   const [a,b]=S.line;S.line=null;S.ruler=false;
   if(!within(a,b,12)){
    let d=Math.atan2(b[1]-a[1],b[0]-a[0])*180/Math.PI;d-=Math.round(d/90)*90;
    S.s.angle=+clamp((S.s.angle||0)-d,-45,45).toFixed(1);commit('傾きを直す',prev,true)
   }
   drawPanel();drawOverlay()
  });return true
 }
 return S.s.cropQuad?grab(e,x,y)||true:false
}
function noteDown(e){
 const [x,y]=spot(e),at=parts(clamp(x,0,wide()),clamp(y,0,tall())),kind=S.noteTool,list=S.s.notes||[];
 if(list.length>=500)return;
 if(kind==='ruler'){
  const prev=copy(S.s),n={kind,x:at[0],y:at[1],x2:at[0],y2:at[1]};S.measure=n;
  drag(box,e,ev=>{const p=spot(ev);n.x2=r4(clamp(p[0]/wide(),0,1));n.y2=r4(clamp(p[1]/tall(),0,1));drawOverlay()},()=>{S.measure=null;if(Math.hypot(n.x2-n.x,n.y2-n.y)>.005){(S.s.notes??=[]).push(n);S.sections.add('notes');commit('ものさし',prev,true)}drawOverlay()});return
 }
 (S.s.notes??=[]).push({kind,x:at[0],y:at[1],...(kind==='note'?{text:''}:{})});S.sections.add('notes');commit(noteName(kind),null,true);
 if(kind==='note')$('[data-note-text="'+(S.s.notes.length-1)+'"]')?.focus();drawOverlay()
}

// ---- Drawing over the photo
function drawOver(ctx,w,h){
 ctx.save();ctx.scale(w/wide(),h/tall());ctx.lineJoin=ctx.lineCap='round';
 const path=(p,closed)=>{ctx.beginPath();p.forEach(([x,y],i)=>i?ctx.lineTo(x,y):ctx.moveTo(x,y));if(closed)ctx.closePath()};
 // Every line has a dark edge, so it shows on any photo.
 const line=(p,closed,thin)=>{path(p,closed);ctx.strokeStyle='#0007';ctx.lineWidth=thin?2:3;ctx.stroke();ctx.strokeStyle=thin?'#ffffffa0':'#fff';ctx.lineWidth=thin?.8:1.3;ctx.stroke()};
 const strokes=(list,color)=>{for(const s of list){ctx.globalCompositeOperation=s.erase?'destination-out':'source-over';ctx.strokeStyle=color;ctx.lineWidth=(s.size||.04)*short();path(s.p.map(p=>[p[0]*wide(),p[1]*tall()]));if(s.p.length===1)ctx.lineTo(s.p[0][0]*wide()+.01,s.p[0][1]*tall());ctx.stroke()}ctx.globalCompositeOperation='source-over'};
 if(S.tool==='crop'&&S.cropView==='keep')strokes(S.s.contentScale?.keep||[],'#fc483266');
 const t=subject();
 if(S.trail){
  const {s,look}=S.trail;ctx.globalAlpha=look?(s.opacity??100)/100:.45;ctx.strokeStyle=look?s.color:'#fff';path(s.p.map(p=>[p[0]*wide(),p[1]*tall()]));if(s.p.length===1)ctx.lineTo(s.p[0][0]*wide()+.01,s.p[0][1]*tall());
  ctx.lineWidth=s.size*short();ctx.stroke();ctx.globalAlpha=1
 }
 if(t?.type==='liquify'&&['freeze','thaw'].includes(S.draw.push)&&S.grip!=='face')strokes((t.v.strokes||[]).filter(s=>['freeze','thaw'].includes(s.tool)).map(s=>({...s,erase:s.tool==='thaw'})),'#fc483255');
 const {out,lines}=grips();
 for(const l of lines){
  if(l.shade){ctx.fillStyle='#0008';ctx.beginPath();ctx.rect(0,0,wide(),tall());l.p.forEach(([x,y],i)=>i?ctx.lineTo(x,y):ctx.moveTo(x,y));ctx.closePath();ctx.fill('evenodd')}
  line(l.p,l.closed,l.thin)
 }
 for(const g of out){
  const [x,y]=shownAt(g),r=pocket?7:4.5;ctx.beginPath();
  if(g.look==='square'||g.look==='knot')ctx.rect(x-r+.5,y-r+.5,2*r-1,2*r-1);else ctx.arc(x,y,g.look==='pin'?r+2:r,0,Math.PI*2);
  ctx.fillStyle=g.on?'#3d9bff':g.look==='eye'?'#ffd34d':'#fff';ctx.fill();ctx.lineWidth=1.4;ctx.strokeStyle='#1b2a3a';ctx.stroke();
  if(g.look==='pin'){ctx.beginPath();ctx.arc(x,y,1.8,0,Math.PI*2);ctx.fillStyle='#1b2a3a';ctx.fill()}
 }
 for(const k of S.snap||[]){ctx.strokeStyle='#ff4fa3';ctx.lineWidth=1;path(k==='x'?[[wide()/2,0],[wide()/2,tall()]]:[[0,tall()/2],[wide(),tall()/2]]);ctx.stroke()}
 if(S.area?.length>1&&(t?.type==='paint'||t?.type==='perspective')){
  ctx.setLineDash([5,4]);line(S.area,true);
  if(S.areaBy)line(S.area.map(p=>[p[0]+S.areaBy[0],p[1]+S.areaBy[1]]),true);ctx.setLineDash([])
 }
 if(S.line){line(S.line);for(const [x,y] of S.line){ctx.beginPath();ctx.arc(x,y,4,0,Math.PI*2);ctx.fillStyle='#fff';ctx.fill();ctx.stroke()}}
 if(t?.type==='pen'&&S.hover){
  const last=t.v.paths?.at(-1),p=last&&!last.closed&&last.points.at(-1);
  if(p){ctx.setLineDash([3,4]);line([knotAt(boxOf({type:'shape',v:t.v}),p),S.hover],false,true);ctx.setLineDash([])}
 }
 if(t?.type==='paint'&&toolOf()?.way==='source'&&(S.source||S.srcOffset)){
  // While painting, the cross shows what is being copied right now.
  const at=S.srcOffset&&S.hover?[S.hover[0]+S.srcOffset[0]*wide(),S.hover[1]+S.srcOffset[1]*tall()]:[S.source[0]*wide(),S.source[1]*tall()];
  line([[at[0]-9,at[1]],[at[0]+9,at[1]]]);line([[at[0],at[1]-9],[at[0],at[1]+9]])
 }
 const size=brushWidth();
 if(size&&S.hover){ctx.beginPath();ctx.arc(...S.hover,Math.max(1,size/2),0,Math.PI*2);ctx.strokeStyle='#0008';ctx.lineWidth=2.4;ctx.stroke();ctx.strokeStyle='#fff';ctx.lineWidth=1.1;ctx.stroke()}
 if(S.tool==='info')drawNotes(ctx,line);
 ctx.restore()
}
function drawNotes(ctx,line){
 let count=0;ctx.font='600 12px "Segoe UI",Meiryo,sans-serif';ctx.textBaseline='middle';
 const label=(x,y,text)=>{const w=ctx.measureText(text).width+12;x=clamp(x,2,Math.max(2,wide()-w-2));y=clamp(y,12,tall()-12);ctx.fillStyle='#15191fd9';ctx.beginPath();ctx.roundRect(x,y-10,w,20,6);ctx.fill();ctx.fillStyle='#fff';ctx.fillText(text,x+6,y+.5)};
 const dot=(x,y,r,fill)=>{ctx.beginPath();ctx.arc(x,y,r,0,Math.PI*2);ctx.fillStyle=fill;ctx.fill();ctx.strokeStyle='#fff';ctx.lineWidth=1.6;ctx.stroke()};
 for(const n of [...S.s.notes||[],...S.measure?[S.measure]:[]]){
  const x=n.x*wide(),y=n.y*tall();
  if(n.kind==='ruler'){const m=measure(n),b=[n.x2*wide(),n.y2*tall()];line([[x,y],b]);dot(x,y,3.5,'#1678df');dot(...b,3.5,'#1678df');label((x+b[0])/2+8,(y+b[1])/2,`${m.length.toLocaleString()} px  ${m.angle.toFixed(1)}°`)}
  else if(n.kind==='count'){dot(x,y,10,'#1678df');ctx.fillStyle='#fff';ctx.textAlign='center';ctx.fillText(String(++count),x,y+.5);ctx.textAlign='start'}
  else if(n.kind==='sample'){const c=colorAt(n.x,n.y);dot(x,y,7,c?.hex||'#888');if(c)label(x+12,y,c.hex)}
  else{dot(x,y,6,'#e3a008');if(n.text)label(x+12,y,n.text.length>40?n.text.slice(0,40)+'…':n.text)}
 }
}
// Dust shows as white dots on black: what differs from its surroundings.
function drawSpots(ctx,w,h){
 const k=Math.min(1,1400/Math.max(w,h)),W=Math.max(8,Math.round(w*k)),H=Math.max(8,Math.round(h*k)),cv=document.createElement('canvas');cv.width=W;cv.height=H;
 const g=cv.getContext('2d',{willReadFrequently:true});g.drawImage(preview,0,0,W,H);const im=g.getImageData(0,0,W,H),d=im.data,n=W*H;
 let a=new Float32Array(n),b=new Float32Array(n);const gray=new Float32Array(n),R=Math.max(3,Math.round(Math.max(W,H)*.006));
 for(let i=0;i<n;i++)a[i]=gray[i]=.3*d[4*i]+.59*d[4*i+1]+.11*d[4*i+2];
 const pass=(from,to,len,rows,step,row)=>{for(let j=0;j<rows;j++){const o=j*row;let sum=0;for(let i=-R;i<=R;i++)sum+=from[o+clamp(i,0,len-1)*step];for(let i=0;i<len;i++){to[o+i*step]=sum/(2*R+1);sum+=from[o+Math.min(len-1,i+R+1)*step]-from[o+Math.max(0,i-R)*step]}}};
 for(let i=0;i<2;i++){pass(a,b,W,H,1,W);pass(b,a,H,W,W,1)}
 const gain=6+(S.spotLevel??50)*.5;
 for(let i=0;i<n;i++){const v=clamp((Math.abs(gray[i]-a[i])-1)*gain,0,255);d[4*i]=d[4*i+1]=d[4*i+2]=v;d[4*i+3]=255}
 g.putImageData(im,0,0);ctx.drawImage(cv,0,0,w,h)
}

// ---- Places that depend on more than one layer
async function boxNow(l){
 const h=Math.max(1,Math.round(1600*tall()/wide()));
 const [b]=await api('boxes',{layers:[l.kind==='image'&&ownPhoto(l)?{kind:'shape',shape:{x:.5+(l.image.x||0),y:.5+(l.image.y||0),w:l.image.scale??1,h:l.image.scale??1,angle:l.image.angle||0}}:l],w:1600,h});
 if(!b)return null;
 const a=b[4]*Math.PI/180,w=b[2]*wide(),t=b[3]*tall(),ex=(Math.abs(w*Math.cos(a))+Math.abs(t*Math.sin(a)))/2/wide(),ey=(Math.abs(w*Math.sin(a))+Math.abs(t*Math.cos(a)))/2/tall();
 return {l,x:[b[0]-ex,b[0]+ex],y:[b[1]-ey,b[1]+ey]}
}
function shiftLayer(l,dx,dy){const v=l[l.kind],def=l.kind==='image'?0:.5;v.x=r4((v.x??def)+dx);v.y=r4((v.y??def)+dy)}
async function alignLayer(to){
 const l=curLayer(),here=S.photo,b=l&&await boxNow(l);if(!b||S.photo!==here||curLayer()!==l)return;
 const mid=v=>.5-(v[0]+v[1])/2;
 shiftLayer(l,{left:-b.x[0],center:mid(b.x),right:1-b.x[1]}[to]||0,{top:-b.y[0],middle:mid(b.y),bottom:1-b.y[1]}[to]||0);
 S.liveBox=null;commit('位置をそろえる',null,true);drawOverlay()
}
async function spreadLayers(axis){
 const l=curLayer(),here=S.photo;if(!l)return;
 const all=(await Promise.all(siblings(S.s.layers,l).map(i=>S.s.layers[i]).filter(boxed).map(boxNow))).filter(Boolean).sort((a,b)=>a[axis][0]+a[axis][1]-b[axis][0]-b[axis][1]);
 if(all.length<3||S.photo!==here)return;
 const first=all[0][axis],last=all.at(-1)[axis],sizes=all.map(v=>v[axis][1]-v[axis][0]),gap=(last[1]-first[0]-sizes.reduce((a,b)=>a+b,0))/(all.length-1);
 let at=first[0];all.forEach((v,i)=>{const by=at-v[axis][0];shiftLayer(v.l,axis==='x'?by:0,axis==='y'?by:0);at+=sizes[i]+gap});
 commit('等間隔に並べる',null,true);drawOverlay()
}
async function autoAlign(){
 const l=curLayer(),here=S.photo,g=l?.image;if(!g?.asset)return;
 busy('位置を合わせています',0);
 try{
  const {corners}=await api('align/'+here.id,{edits:S.s,asset:g.asset});if(S.photo!==here||curLayer()!==l)return;
  for(const k of ['x','y','angle','flip'])delete g[k];g.scale=1;g.warp={corners};commit('自動整列',null,true);toast('位置を合わせました。「重ね方」で、ピントの合った所だけを使えます。')
 }finally{busy()}
}
