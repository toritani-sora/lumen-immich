// Run with node --test tests/tone_curve.cjs after building static/meters.wasm.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const vm = require('node:vm');
const asset = name => readFileSync(join(__dirname,'../static',name));
const meters = new WebAssembly.Instance(new WebAssembly.Module(asset('meters.wasm'))).exports;
const noop = ()=>{};

function editorFixture(width, pointerType){
 const state={channel:'curve',s:{}}, events={}, commits=[], segments=[];
 const ctx={clearRect(){segments.length=0},moveTo:noop,lineTo:noop,arc:noop,beginPath:noop,stroke:noop,fill:noop,
  bezierCurveTo(...coords){segments.push(coords.map(v=>v/canvas.width))}};
 const canvas={id:'curve',width:480,height:480,clientWidth:width,setPointerCapture:noop,getContext:()=>ctx,
  getBoundingClientRect:()=>({left:0,top:0,width,height:width}),
  addEventListener:(name,fn)=>events[name]=fn,removeEventListener:name=>delete events[name]};
 const editor={addEventListener:noop};
 const sandbox=vm.createContext({S:state,meters,editor,box:{},stage:editor,window:{devicePixelRatio:pointerType==='touch'?3:1},document:editor,
  $:()=>canvas,clamp:(v,l,h)=>Math.min(h,Math.max(l,v)),copy:structuredClone,
  commit:(name,prev)=>commits.push(prev),patch:values=>Object.assign(state.s,values),schedule:noop});
 vm.runInContext(asset('panels.js').toString(),sandbox);
 const interaction=asset('interact.js').toString().split('\nstart().catch')[0];
 vm.runInContext(interaction,sandbox);
 const point=(x,y)=>({pointerType,pointerId:1,button:0,target:canvas,clientX:x*width,clientY:(1-y)*width,preventDefault:noop});
 return {state,canvas,segments,commits,draw:sandbox.drawCurve,down:(x,y)=>editor.onpointerdown(point(x,y)),
  move:(x,y)=>events.pointermove(point(x,y)),up:()=>events.lostpointercapture({pointerId:1}),
  remove:(x,y)=>editor.oncontextmenu(point(x,y))};
}

for (const [width,pointer] of [[310,'mouse'],[246,'touch'],[520,'mouse'],[366,'touch']]){
 test(pointer+' drag at '+width+'px preserves the grab offset and draws an exact cubic through each knot',()=>{
  const e=editorFixture(width,pointer);
  for(const key of ['curve','redCurve','greenCurve','blueCurve']){
   e.state.channel=key;
   e.state.s[key]=[[0,0],[1,0]];
   e.down(.5,.65);e.up();
   assert.equal(e.canvas.width,width*(pointer==='touch'?3:1));
   assert.equal(e.canvas.width,e.canvas.height);
   e.down(.51,.63);
   assert.equal(e.state.s[key][1][1],.65);
   e.move(.51,.98);e.up();
   assert.equal(e.state.s[key][1][1],1);
   assert.equal(e.segments.length,2);
   const [a,b]=e.segments;
   assert.deepEqual(a.slice(-2),[.5,0]);
   assert.equal(a[3],0);assert.equal(b[1],0);
   assert.ok(Math.abs((1-(1+3*a[1]+3*a[3]+a[5])/8)-.75)<1e-12);
   e.remove(.5,1);assert.equal(e.state.s[key].length,2);
  }
  assert.equal(e.commits.length,8);
 });
}
test('uneven knots, plateaus and closely spaced peaks stay inside their local range',()=>{
 const e=editorFixture(246,'touch');
 const p=e.state.s.curve=[[0,0],[.15,.3],[.45,.3],[.455,.88],[.86,.7],[1,1]];
 e.draw();
 assert.equal(e.segments.length,p.length-1);
 e.segments.forEach(([x1,y1,x2,y2,x3,y3],i)=>{
  const [x0,v0]=p[i], [end,v3]=p[i+1];
  assert.equal(x3,end);assert.ok(x0<x1&&x1<x2&&x2<x3);
  for(let j=0;j<=500;j++){
   const t=j/500,u=1-t;
   const value=1-(u**3*(1-v0)+3*u*u*t*y1+3*u*t*t*y2+t**3*y3);
   assert.ok(value>=Math.min(v0,v3)-1e-12&&value<=Math.max(v0,v3)+1e-12);
  }
  if(i) {
   const prev=e.segments[i-1];
   assert.ok(Math.abs((prev[5]-prev[3])/(prev[4]-prev[2])-(y1-prev[5])/(x1-prev[4]))<1e-9);
  }
 });
});
