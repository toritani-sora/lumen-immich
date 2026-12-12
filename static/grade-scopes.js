"use strict";
// Scopes use the same rendered preview the user sees, including the phone's remote render.
window.GradeScopes=(()=>{
 const trace=document.createElement('canvas');
 function draw(canvas,mode){
  if(!canvas?.clientWidth||!canvas.clientHeight||!preview.complete||!preview.naturalWidth)return;
  const dpr=Math.min(devicePixelRatio,2),w=canvas.clientWidth,h=canvas.clientHeight;
  canvas.width=w*dpr;canvas.height=h*dpr;
  const ctx=canvas.getContext('2d');
  ctx.scale(dpr,dpr);ctx.font='10px "Segoe UI",sans-serif';
  const vectors=mode===2,left=vectors?0:33;
  const W=w-left-8,H=h-18;
  if(W<20||H<20)return;
  const frame=pixels(768);if(!frame)return;
  wasmPixels(frame.data);
  ctx.save();
  const edge=Math.min(W,H),offsetX=(w-edge)/2;
  if(mode===4){
   const off=meters.histogram(),hist=new Uint32Array(meters.memory.buffer,off,768);
   let peak=1;
   for(let i=0;i<hist.length;i++)if(i%256>0&&i%256<255)peak=Math.max(peak,hist[i]);
   ctx.globalCompositeOperation='lighter';
   for(let c=0;c<3;c++){
    ctx.fillStyle=['#e73d43a0','#35dd69a0','#448cfaa0'][c];
    for(let x=0;x<256;x++){
     const y=H*Math.min(1,Math.sqrt(hist[c*256+x]/peak));
     ctx.fillRect(left+x*W/256,H+8-y,W/256+.1,y)
    }
   }
  }else{
   const ptr=meters.color_scope(frame.width,mode);
   if(!ptr)return;
   trace.width=vectors?256:768;trace.height=256;
   const data=new Uint8ClampedArray(meters.memory.buffer,ptr,trace.width*256*4);
   trace.getContext('2d').putImageData(new ImageData(data,trace.width,256),0,0);
   ctx.drawImage(trace,vectors?offsetX:left,vectors?(h-edge)/2:8,vectors?edge:W,vectors?edge:H)
  }
  ctx.restore();
  ctx.strokeStyle='#c5c9ce46';ctx.fillStyle='#999fa3';ctx.lineWidth=.8;
  const line=(x,y,X,Y)=>{ctx.beginPath();ctx.moveTo(x,y);ctx.lineTo(X,Y);ctx.stroke()};
  if(vectors){
   ctx.translate(w/2,h/2);
   const r=edge/2;
   for(const k of [.25,.5,.75,1]){ctx.beginPath();ctx.arc(0,0,r*k,0,Math.PI*2);ctx.stroke()}
   line(-r,0,r,0);line(0,-r,0,r);line(0,0,-r*.42,-r*.907);
   ctx.textAlign='center';
   for(const [name,x,y,color] of [['R',-.23,-1,'#ff6969'],['Yl',-1,-.09,'#e9d864'],['G',-.77,.91,'#6ddd8a'],['Cy',.23,1,'#60dfed'],['B',1,.09,'#729eff'],['Mg',.77,-.91,'#db77dd']]){
    ctx.strokeStyle=ctx.fillStyle=color;
    ctx.strokeRect(r*x*.75-3,r*y*.75-3,6,6);ctx.fillText(name,r*x*.88,r*y*.88+3)
   }
  }else{
   ctx.textAlign='right';
   for(let i=0;i<=8;i++){
    const y=8+H*i/8;line(left,y,left+W,y);
    if(mode!==4&&(!(i%2)||H>=170))ctx.fillText(i?1024-i*128:1023,left-6,y+3)
   }
   for(let i=0;i<=12;i++)line(left+W*i/12,8,left+W*i/12,H+8);
   if(mode===0){
    ctx.strokeStyle='#aaa9';
    for(let i=1;i<=2;i++)line(left+W*i/3,8,left+W*i/3,H+8)
   }
  }
 }
 return {draw}
})();
