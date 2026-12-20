"use strict";
// UI colours: a theme from themes.json (shared with the native app), with
// any colour changed by hand kept in prefs.themeColors.
let themeList=null;
const themeVar={panel:'--panel',strip:'--strip',edge:'--edge',line:'--line',ink:'--ink',dim:'--dim',accent:'--accent',primary:'--blue'};
function themeBase(id=prefs.theme){
 const all=themeList?.themes||[];
 return all.find(t=>t.id===id)||all[0]
}
function applyTheme(){
 const t=themeBase();if(!t)return;
 const c={...t.colors,...(prefs.themeColors||{})};
 const saved={};
 for(const [k,v] of Object.entries(themeVar))if(/^#[0-9a-f]{6}$/i.test(c[k]||'')){document.documentElement.style.setProperty(v,c[k]);saved[v]=c[k]}
 try{localStorage.setItem('lumen-theme-vars',JSON.stringify(saved))}catch{}
}
fetch('/static/themes.json').then(r=>r.json()).then(t=>{themeList=t;applyTheme()}).catch(()=>{});
// UI styles: the shape and material of the panels. Colours stay the theme's.
const uiStyles=[['standard','標準'],['glass','Glass（ガラス）'],['dial','Dial（ダイヤル）'],['spatial','Spatial（空間）']];
function applyStyle(){
 const id=uiStyles.some(s=>s[0]===prefs.uiStyle)?prefs.uiStyle:'standard';
 document.documentElement.dataset.ui=id
}
applyStyle();
// My colours (マイカラー): colour sets the user names and saves. The server
// keeps them, so the native app offers the same ones.
let myColors=[];
const sameColors=(a,b)=>!!a&&!!b&&Object.keys(themeVar).every(k=>String(a[k]).toLowerCase()===String(b[k]).toLowerCase());
function typedColors(){const out={};for(const el of $$('[data-theme]'))out[el.dataset.theme]=el.value.toLowerCase();return out}
function drawMyColors(){
 const box=$('#myColors');if(!box)return;
 const now=typedColors();
 box.innerHTML=myColors.length?myColors.map((p,i)=>`<button type="button" class="myColor${sameColors(p.colors,now)?' on':''}" data-my="use" data-v="${i}" title="${esc(p.name)} を使う"><i style="background:linear-gradient(135deg,${esc(p.colors.panel)} 0 50%,${esc(p.colors.accent)} 50% 75%,${esc(p.colors.primary)} 75%)"></i>${esc(p.name)}</button>`).join('')
  :'<p class="note">まだありません。下の色を変えて「マイカラーに保存」を押すと、ここに並びます。</p>'
}
function loadMyColors(){api('palettes').then(l=>{myColors=l;drawMyColors()}).catch(()=>{})}
function myButton(kind,icon,title,label,extra=''){
 return `<button type="button" data-my="${kind}" ${extra} title="${esc(title)}" aria-label="${esc(title)}" class="outline">${ico(icon)}${esc(label)}</button>`
}
function themeFields(){
 const style=field('UI スタイル',panelSelect('uiStyle',uiStyles,prefs.uiStyle||'standard','UI スタイル'));
 if(!themeList)return style;
 const t=themeBase(),c={...t.colors,...(prefs.themeColors||{})};
 const groups=[...new Set(themeList.themes.map(x=>x.group||''))];
 const label=g=>g==='Lumen'?'標準':g==='日本'?'美術館（日本）':g==='海外'?'美術館（海外）':g;
 const select=`<select id="theme" aria-label="UI の色">${groups.map(g=>`<optgroup label="${esc(label(g))}">${themeList.themes.filter(x=>(x.group||'')===g).map(x=>`<option value="${esc(x.id)}" ${x.id===t.id?'selected':''}>${esc(x.name)}</option>`).join('')}</optgroup>`).join('')}</select>`;
 queueMicrotask(loadMyColors);
 return style+field('UI の色',select)+
 `<p class="note" id="themeBasis">${esc(t.basis)} ${esc(themeList.note)}</p>
 <div class="field"><span>マイカラー</span><div id="myColors" class="myColors"></div></div>
 <details ${prefs.themeColors?'open':''}><summary>カスタムカラー（色を個別に変更）</summary><div id="themeColors">${themeList.fields.map(([k,n])=>`<label class="between" style="margin:4px 0">${esc(n)}<input type="color" data-theme="${k}" value="${esc(c[k])}"></label>`).join('')}
 <div class="row" style="margin:8px 0 4px"><input type="text" id="myName" maxlength="40" placeholder="マイカラーの名前" aria-label="マイカラーの名前">${myButton('save','bookmark','いまの色をマイカラーに保存','保存')}</div>
 <div class="row">${btn('themeReset','rotate-ccw','テーマの色に戻す',false,'テーマの色に戻す')}<span class="flex"></span>${myButton('delete','trash-2','選んでいるマイカラーを削除','削除')}</div></div></details>`
}
function previewColors(){
 // Shows the colours being edited at once; 適用 keeps them.
 const c=typedColors();
 for(const [k,v] of Object.entries(themeVar))if(/^#[0-9a-f]{6}$/i.test(c[k]||''))document.documentElement.style.setProperty(v,c[k]);
 drawMyColors()
}
document.addEventListener('input',e=>{if(e.target.matches?.('[data-theme]'))previewColors()});
document.addEventListener('click',async e=>{
 const b=e.target.closest?.('[data-my]');if(!b)return;
 e.preventDefault();
 try{
  if(b.dataset.my==='use'){
   const p=myColors[+b.dataset.v];if(!p)return;
   for(const el of $$('[data-theme]'))el.value=p.colors[el.dataset.theme];
   if($('#myName'))$('#myName').value=p.name;
   $('#themeColors')?.closest('details')?.setAttribute('open','');
   previewColors()
  }else if(b.dataset.my==='save'){
   const name=$('#myName').value.trim();
   if(!name){$('#myName').focus();toast('マイカラーの名前を入力してください');return}
   myColors=await api('palettes',{name,colors:typedColors()});drawMyColors();toast('マイカラー「'+name+'」を保存しました')
  }else if(b.dataset.my==='delete'){
   const now=typedColors(),typed=$('#myName')?.value.trim(),p=myColors.find(x=>x.name===typed)||myColors.find(x=>sameColors(x.colors,now));
   if(!p){toast('削除するマイカラーを上で選んでください');return}
   myColors=await api('palettes',{name:p.name,delete:true});drawMyColors();toast('マイカラー「'+p.name+'」を削除しました')
  }
 }catch(err){failed(err)}
});
function readThemeFields(){
 const ui=$('#uiStyle');if(ui){prefs.uiStyle=ui.value;applyStyle()}
 const sel=$('#theme');if(!sel||!themeList)return;
 prefs.theme=sel.value;
 const base=themeBase(sel.value).colors,custom={};
 for(const el of $$('[data-theme]'))if(el.value.toLowerCase()!==String(base[el.dataset.theme]).toLowerCase())custom[el.dataset.theme]=el.value.toLowerCase();
 if(Object.keys(custom).length)prefs.themeColors=custom;else delete prefs.themeColors;
 applyTheme()
}
document.addEventListener('change',e=>{
 if(e.target.id!=='theme'||!themeList)return;
 // Choosing a theme shows its own colours; hand changes start again from them.
 const t=themeBase(e.target.value);
 $('#themeBasis').textContent=t.basis+' '+themeList.note;
 for(const el of $$('[data-theme]'))el.value=t.colors[el.dataset.theme];
 previewColors()
});
// Glass: the current photo, blurred, lights the space behind the panels (the
// app draws the same from its preview). A small copy is taken once edits come
// to rest, so live slider frames never repaint the blurred backdrop.
(()=>{
 const img=$('#preview'),cv=document.createElement('canvas');let wait=0;
 const take=()=>{
  if(document.documentElement.dataset.ui!=='glass'||!img.naturalWidth)return;
  const w=96,h=Math.max(1,Math.round(w*img.naturalHeight/img.naturalWidth));
  cv.width=w;cv.height=h;
  try{cv.getContext('2d').drawImage(img,0,0,w,h);
   document.documentElement.style.setProperty('--glass-photo',`url("${cv.toDataURL('image/jpeg',.8)}")`)}catch{}
 };
 img.addEventListener('load',()=>{clearTimeout(wait);wait=setTimeout(take,450)});
 document.addEventListener('change',e=>{if(e.target.id==='uiStyle')setTimeout(take,50)})
})();
// Closing settings without 適用 puts the saved colours back.
$('#modal').addEventListener('close',()=>{if(themeList)applyTheme()});
