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
function themeFields(){
 const style=field('UI スタイル',panelSelect('uiStyle',uiStyles,prefs.uiStyle||'standard','UI スタイル'));
 if(!themeList)return style;
 const t=themeBase(),c={...t.colors,...(prefs.themeColors||{})};
 return style+field('UI の色',panelSelect('theme',themeList.themes.map(x=>[x.id,x.name]),t.id,'UI の色'))+
 `<p class="note" id="themeBasis">${esc(t.basis)} ${esc(themeList.note)}</p>
 <details><summary>色を個別に変更</summary><div id="themeColors">${themeList.fields.map(([k,n])=>`<label class="between" style="margin:4px 0">${esc(n)}<input type="color" data-theme="${k}" value="${esc(c[k])}"></label>`).join('')}
 ${btn('themeReset','rotate-ccw','テーマの色に戻す',false,'テーマの色に戻す')}</div></details>`
}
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
 for(const el of $$('[data-theme]'))el.value=t.colors[el.dataset.theme]
});
