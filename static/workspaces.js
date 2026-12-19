"use strict";
// Workspaces: named window layouts. The list is kept by the server, so the
// browser and the native app offer the same workspaces.
const workspaceTools=['edit','presets','crop','heal','mask','grade','history','info'];
const workspaceSections=['light','color','mixer','point','grading','effects','glow','detail','optics','blur','geometry'];
function currentLayout(){
 const tool=S.tool==='gradePage'?'grade':workspaceTools.includes(S.tool)?S.tool:'edit';
 return {library:!library.hidden,strip:!!S.strip,grid:!!S.grid,tool,
  sections:[...S.sections].filter(s=>workspaceSections.includes(s)),
  width:[0,270,305,355].includes(prefs.width)?prefs.width||0:0,scope:!!S.scope}
}
function applyLayout(l,name){
 library.hidden=!l.library;drawLibrary();
 S.strip=l.strip!==false;S.scope=!!l.scope;prefs.width=l.width||0;
 if(Array.isArray(l.sections))S.sections=new Set(l.sections);
 prefs.workspace=name;setOpts();
 if(S.photo&&!S.cull){
  if(l.grid){if(!S.grid)setGrid(1)}
  else if(l.tool==='grade'){if(S.grid)setGrid(0);if(S.tool!=='gradePage')GradePage.open()}
  else{if(S.tool==='gradePage'||S.grid||S.tool!==l.tool)showTool(l.tool||'edit')}
 }else if(l.grid&&!S.grid&&!S.cull)setGrid(1);
 drawRail();drawPanel();drawPhotos();fit();
 toast('ワークスペース「'+name+'」');
}
async function workspaceDialog(){
 let list=[];
 const draw=()=>{
  const b=(kind,icon,title,on,label,i,cls='')=>`<button type="button" data-ws="${kind}" data-v="${i}" title="${esc(title)}" aria-label="${esc(title)}" class="${on?'on ':''}${cls}">${ico(icon)}${esc(label)}</button>`;
  const rows=list.map((w,i)=>`<div class="row" style="margin:4px 0">${b('apply',w.builtin?'layout-grid':'monitor',w.name+' に切り替え',prefs.workspace===w.name,w.name,i,'item flex')}${w.builtin?'':b('delete','trash-2',w.name+' を削除',false,'',i)}</div>`).join('');
  $('#wsList').innerHTML=rows;
 };
 modal('ワークスペース',`<div id="wsList"><p class="note">${ico('loader-circle','spin')} 読み込んでいます</p></div><hr>
  <label class="field">現在の配置を保存<input type="text" id="wsName" maxlength="40" placeholder="名前" required></label>
  <p class="note">ライブラリとフィルムストリップの表示、グリッド、開いているツールとパネル、パネル幅を保存します。アプリとブラウザ版で共有されます。</p>`,'保存',async()=>{
  const name=$('#wsName').value.trim();
  list=await api('workspaces',{name,layout:currentLayout()});
  prefs.workspace=name;setOpts();toast('ワークスペース「'+name+'」を保存しました')
 });
 $('#wsList').onclick=async e=>{
  const b=e.target.closest('[data-ws]');if(!b)return;
  const w=list[+b.dataset.v];if(!w)return;
  try{
   if(b.dataset.ws==='apply'){dialog.close();applyLayout(w.layout,w.name)}
   else{list=await api('workspaces',{name:w.name,delete:true});if(prefs.workspace===w.name){delete prefs.workspace;setOpts()}draw()}
  }catch(err){$('#error').textContent=err.message}
 };
 try{list=await api('workspaces');if(dialog.open)draw()}catch(e){failed(e)}
}
