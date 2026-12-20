"use strict";
// Runs before the page is drawn: the last UI colours and style, so a reload does not
// flash the default theme before themes.json arrives.
try{
 const root=document.documentElement.style,hex=/^#[0-9a-f]{6}$/i;
 const vars=JSON.parse(localStorage.getItem('lumen-theme-vars')||'{}');
 for(const [k,v] of Object.entries(vars))if(/^--[a-z]+$/.test(k)&&hex.test(v))root.setProperty(k,v);
 const p=JSON.parse(localStorage.getItem('lumen-settings')||'{}');
 if(hex.test(p.background||''))root.setProperty('--base',p.background);
 if(['glass','dial','spatial'].includes(p.uiStyle))document.documentElement.dataset.ui=p.uiStyle;
}catch{}
