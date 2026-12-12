// Track only controls that opt in. Photo zoom, curves and navigation own their gestures.
(()=>{
 'use strict';
 const bindings=new WeakMap();
 const hint=pocket?'ダブルタップで初期値に戻す':'ダブルクリックで初期値に戻す';
 window.bindLumenReset=(element,reset,key=element)=>{
  if(!element)return;
  bindings.set(element,{reset,key});
  element.dataset.resettable='';
  if(!element.title.includes(hint))element.title=[element.title,hint].filter(Boolean).join(' ・ ')
 };
 const target=e=>e.target.closest?.('[data-resettable]');
 let down,first,pair,timer,handled;
 function clear(){
  clearTimeout(timer);down=first=pair=null
 }
 function reset(el,start){
  const binding=bindings.get(el);
  if(!binding||!el.isConnected||start&&start.photo!==S.photo)return;
  binding.reset();
  if(document.activeElement?.type==='number'&&el.contains(document.activeElement))document.activeElement.blur();
  // A range or wheel changes on the first press. Replace just this gesture's
  // history with the edit that starts before either press, even at the 80-item cap.
  if(start&&start.photo===S.photo&&start.undo.at(-1)!==S.undo.at(-1)){
   const last=S.undo.at(-1);
   S.undo=start.undo;
   if(start.saved===lastSaved)S.redo=start.redo;
   else if(last){
    S.undo.push({name:last.name,s:JSON.parse(start.saved)});
    if(S.undo.length>80)S.undo.shift()
   }
   syncUndo()
  }
 }
 document.addEventListener('pointerdown',e=>{
  const el=target(e),binding=bindings.get(el);
  if(!binding||!e.isPrimary||e.button!==0||e.ctrlKey||e.metaKey||e.altKey){clear();return}
  if(document.activeElement?.type==='number'&&!el.contains(document.activeElement))document.activeElement.blur();
  const time=performance.now(),touch=e.pointerType!=='mouse';
  const second=first&&binding.key===first.key&&first.photo===S.photo&&first.type===e.pointerType
   &&time-first.at<(touch?370:850)&&Math.hypot(e.clientX-first.x,e.clientY-first.y)<(touch?21:9);
  clearTimeout(timer);
  if(!second)first=pair=null;
  down={el,key:binding.key,photo:S.photo,id:e.pointerId,type:e.pointerType,touch,at:time,x:e.clientX,y:e.clientY,
   saved:lastSaved,undo:S.undo.slice(),redo:S.redo};
 },true);
 document.addEventListener('pointermove',e=>{
  if(down&&e.pointerId===down.id&&Math.hypot(e.clientX-down.x,e.clientY-down.y)>(down.touch?10:4))clear()
 },true);
 document.addEventListener('pointercancel',clear,true);
 document.addEventListener('keydown',clear,true);
 document.addEventListener('pointerup',e=>{
  if(!down||down.id!==e.pointerId)return;
  const press=down;down=null;
  if(performance.now()-press.at>550||press.photo!==S.photo){clear();return}
  if(first){
   pair=first;first=null;
   if(press.touch||(!pair.el.isConnected&&press.at-pair.at<400)){
    // Wait for pointer capture to release and for the native range change.
    const start=pair;
    setTimeout(()=>{
     if(pair!==start)return;
     // Enabling AI can replace the entire panel as the WB units change.
     const el=press.el.isConnected?press.el:[...editor.querySelectorAll('[data-resettable]')]
      .find(row=>bindings.get(row)?.key===press.key);
     clear();handled={key:press.key,at:performance.now()};reset(el,start)
    },0)
   }
  }else first=press;
  timer=setTimeout(clear,900)
 },true);
 document.addEventListener('dblclick',e=>{
  const el=target(e),binding=bindings.get(el);
  if(!binding||e.button!==0||e.ctrlKey||e.metaKey||e.altKey)return;
  e.preventDefault();e.stopPropagation();
  if(handled?.key===binding.key&&performance.now()-handled.at<500)return;
  const start=pair?.key===binding.key?pair:null;
  clear();reset(el,start)
 },true)
})();
