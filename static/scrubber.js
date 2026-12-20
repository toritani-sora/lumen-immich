"use strict";
// Grid scroll slider (same as the app's): a track at the right edge of the
// photo grid. Dragging it jumps anywhere in the list, and a bubble shows the
// month of the photos there (or the position when they have no date).
(()=>{
 const stage=$('#stage'),bar=document.createElement('div');
 bar.id='gridScrub';bar.hidden=true;bar.setAttribute('aria-hidden','true');
 bar.innerHTML='<i class="knob"></i><span class="bubble"></span>';
 stage.append(bar);
 const knob=bar.querySelector('.knob'),bubble=bar.querySelector('.bubble');
 let drag=false,fade=0,byId=null,byIdOf=null,frame=0;
 const max=()=>collection.scrollHeight-collection.clientHeight;
 function month(d){
  const t=new Date(d);
  return d&&!isNaN(t)?t.getFullYear()+'年'+(t.getMonth()+1)+'月':''
 }
 // The tile at a height of the grid, found by bisection over the tiles.
 function tileAt(y){
  const tiles=collection.querySelectorAll('.shot');
  let lo=0,hi=tiles.length-1;
  if(hi<0)return null;
  while(lo<hi){const mid=lo+hi>>1,t=tiles[mid];if(t.offsetTop+t.offsetHeight<y)lo=mid+1;else hi=mid}
  return [tiles[lo],lo,tiles.length]
 }
 function label(){
  const hit=tileAt(collection.scrollTop+collection.clientHeight*.25);if(!hit)return '';
  if(byIdOf!==S.items){byId=new Map(S.items.map(p=>[p.id,p]));byIdOf=S.items}
  return month(byId.get(hit[0].dataset.id)?.date)||`${hit[1]+1} / ${hit[2]}`
 }
 function draw(){
  frame=0;
  const m=max(),show=!collection.hidden&&m>1;
  bar.hidden=!show;stage.classList.toggle('scrubbing',show);
  if(!show)return;
  const t=Math.min(1,Math.max(0,collection.scrollTop/m));
  const h=bar.clientHeight,k=knob.offsetHeight||36,y=t*(h-k);
  knob.style.transform=`translateY(${y}px)`;
  bubble.style.transform=`translateY(${y+k/2}px)`;
  bubble.textContent=label();
 }
 const update=()=>{if(!frame)frame=requestAnimationFrame(draw)};
 function awake(){
  bar.classList.add('live');clearTimeout(fade);
  if(!drag)fade=setTimeout(()=>bar.classList.remove('live'),900)
 }
 function seek(e){
  const r=bar.getBoundingClientRect(),k=knob.offsetHeight||36;
  const t=Math.min(1,Math.max(0,(e.clientY-r.top-k/2)/(r.height-k)));
  collection.scrollTop=t*max();draw()
 }
 bar.addEventListener('pointerdown',e=>{
  if(e.button)return;
  drag=true;bar.setPointerCapture(e.pointerId);bar.classList.add('drag');awake();seek(e);e.preventDefault()
 });
 bar.addEventListener('pointermove',e=>{if(drag)seek(e)});
 const end=()=>{if(!drag)return;drag=false;bar.classList.remove('drag');awake()};
 bar.addEventListener('pointerup',end);bar.addEventListener('pointercancel',end);
 collection.addEventListener('scroll',()=>{update();awake()},{passive:true});
 new ResizeObserver(update).observe(collection);
 new MutationObserver(update).observe(collection,{childList:true,attributes:true,attributeFilter:['hidden','class']});
 update()
})();
