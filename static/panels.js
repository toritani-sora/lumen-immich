"use strict";
const lightKeys=['exposure','contrast','highlights','shadows','whites','blacks'];
const colors=['#ff4b46','#ff9337','#f8d939','#76c449','#41d4ca','#4394ff','#9c6eff','#ed5abd'];
const profileNames=[
 ['color','カラー'],['neutral','ニュートラル'],['vivid','ビビッド'],['landscape','風景'],['portrait','ポートレート'],['mono','モノクロ'],
 ['film.warm-print','ウォームプリント'],['film.cool-fade','クールフェード'],['film.golden-hour','ゴールデンアワー'],['film.faded-slide','褪色スライド'],
 ['cine.teal-amber','ティール＆アンバー'],['cine.night-blue','ナイトブルー'],['cine.desert-heat','砂漠の熱気'],['cine.neon-dusk','ネオンの夕暮れ'],
 ['muted.matte-soft','ソフトマット'],['muted.bleached','ブリーチ'],['muted.pastel-haze','パステル'],['muted.quiet-green','静かな緑'],
 ['bw.mono-rich','リッチモノクロ'],['bw.red-filter','赤フィルター'],['bw.soft','ソフトモノクロ'],['bw.sepia','セピア']
];
const maskTypes=[['subject','scan-face','被写体'],['background','image','背景'],['brush','brush','ブラシ'],['linear','venetian-mask','線形グラデーション'],['radial','circle-dashed','円形グラデーション'],['depth','layers','深度範囲'],['luma','sun-medium','輝度範囲']];
const sceneKinds=[['sky','cloud','空'],['people','user-round','人物'],['vegetation','image','植物'],['water','droplet','水面'],['mountains','mountain','山'],['buildings','library','建物'],['roads','split-square-horizontal','道路'],['ground','layers','地面'],['animals','scan-eye','動物'],['vehicles','scan','乗り物']];
const selectKinds=[['rect','square-dashed','長方形選択'],['lasso','pen-tool','なげなわ'],['wand','wand-2','自動選択'],['quick','paintbrush','クイック選択'],['object','square-dashed-mouse-pointer','オブジェクト選択']];
maskTypes.push(...sceneKinds,...selectKinds);
const titles={edit:'編集',mask:'レイヤー',heal:'削除',crop:'切り抜きと回転',info:'情報',presets:'プリセット',history:'バージョン',favoriteTools:'お気に入り'};
// RAW photos are cleaned by a network of their own, which needs no ONNX Runtime.
const rawAI=()=>!!(S.server.ai.raw&&S.photo?.raw);
const aiCleans=()=>S.server.ai.available||rawAI();
const aiNote=()=>rawAI()?'RAW 専用モデル · Lumen':`AI と Lumen 方式の組み合わせ · ${esc(S.server.ai.model)} · ${esc(S.server.ai.device||'使用不可')}`;
let controls={},defaultCurve=[[0,0],[1,1]],dragRange=false;
function drawRail(){
 if(pocket){phoneRail();return}
 const tool=(v,icon,k='')=>btn('tool',icon,titles[v]+k,!S.grid&&S.tool===v,'',v);
 $('#rail').innerHTML=tool('edit','sliders-horizontal','（E）')+btn('gradePage','palette','カラー  ·  ノードで現像（Shift+6）')+tool('presets','blend')+tool('crop','crop','（C）')+tool('heal','eraser','（H）')+tool('mask','layers','（M）')+
 '<hr>'+tool('favoriteTools','star')+btn('moreTools','ellipsis','その他の操作')+'<div class="flex"></div>'+tool('history','history')+tool('info','info','（I）')
}
function title(name,right=''){
 return `<div class="between title"><strong>${esc(name)}</strong><div class="row">${right}</div></div>`
}
// How far round a Dial-style gauge is: 0..1 over the slider's range.
const dialTurn=(v,min,max)=>max>min?+clamp((v-min)/(max-min),0,1).toFixed(4):0;
const slider=(key,name,min=-100,max=100,step=1,def=0,gradient='',parent=S.s)=>{
 const value=parent[key]??def;
 controls[key]={key,name,min,max,step,def,gradient,parent};
 const v=step<1?Number(value).toFixed(step<.1?2:1):Math.round(value);
 const attr=`min="${min}" max="${max}" step="${step}" value="${v}" data-key="${key}" aria-label="${name}"`;
 return `<div class="control" data-control="${key}"><div class="cap"><span>${name}</span><i class="dial" data-dial="${key}" style="--v:${dialTurn(value,min,max)}"></i><input type="number" ${attr}></div><input type="range" ${attr} ${gradient?'style="--track:linear-gradient(90deg,'+gradient+')"':''}></div>`
};
const check=(key,label,value=S.s[key])=>`<label class="check"><input type="checkbox" data-check="${key}" ${value?'checked':''}>${esc(label)}</label>`;
function group(id,name,content){
 return `<details class="group" data-sec="${id}" ${S.sections.has(id)?'open':''}><summary>${ico('chevron-right','arrow')}${esc(name)}${btn('resetGroup','rotate-ccw',name+'を初期化',false,'',id,'reset')}</summary><div class="body">${content}</div></details>`
}
const panelSelect=(id,list,value,label)=>`<select id="${id}" aria-label="${label}">${options(list,value)}</select>`;
function lightPanel(){
 const labels=['露光量','コントラスト','ハイライト','シャドウ','白レベル','黒レベル'];
 return lightKeys.map((key,i)=>i?slider(key,labels[i]):slider(key,labels[i],-5,5,.01)).join('')+
 (S.curveOpen?curvePanel():btn('curve','chevron-right','カーブ',false,'カーブ','','subbtn'))
}
function curvePanel(){
 const channels=['curve','redCurve','greenCurve','blueCurve'].map((v,i)=>{
  const title=['RGB','レッド','グリーン','ブルー'][i];
  return `<button data-do="channel" data-v="${v}" title="${title}" aria-label="${title}" aria-pressed="${S.channel===v}" style="--c:${['#ddd','#ef5555','#59bb68','#4f8ef6'][i]}"></button>`
 }).join('');
 return `<div class="curveBox"><div class="curveTools">
  ${btn('curve','chevron-down','カーブを閉じる',false,'カーブ')}
  <div class="curveChannels" role="group" aria-label="チャンネル">${channels}</div>
  ${btn('curveReset','rotate-ccw','カーブを初期化')}
 </div><canvas id="curve" width="480" height="480" aria-label="トーンカーブ"></canvas>
 ${pocket?'':'<div class="small">クリックで追加・右クリックで削除</div>'}</div>`
}
function toggleCurve(){
 S.curveOpen=!S.curveOpen;
 if(S.curveOpen)S.curveScroll=editor.scrollTop;
 drawPanel();
 if(S.curveOpen)editor.querySelector('.curveBox')?.scrollIntoView({block:'nearest'});
 else editor.scrollTop=S.curveScroll||0
}
function colorPanel(){
 const s=S.s;
 const wb=(!s.temp&&!s.tint&&!s.tempKelvin)?'as':'manual';
 return `<div class="sub"><span>ホワイトバランス</span>${panelSelect('wb',[['as','撮影時'],['manual','カスタム'],['auto','自動'],['day','昼光'],['cloud','曇天'],['shadow','日陰'],['tungsten','白熱灯'],['fluor','蛍光灯']],wb,'ホワイトバランス')}${btn('picker','pipette','写真内の無彩色をクリック',S.picker)}</div>`+
 (s.tempKelvin||(S.photo.raw&&S.photo.wb?.scale==='kelvin'&&!s.ai&&!s.temp)?slider('tempKelvin','色温度 (K)',2000,15000,10,Math.round(S.photo.wb?.temp||6500),'#4889ff,#b1bdc1,#f4cc48'):slider('temp','色温度',-100,100,1,0,'#4889ff,#b1bdc1,#f4cc48'))+
 slider('tint','色かぶり補正',-100,100,1,0,'#5abc54,#aaabb4,#ed64df')+
 slider('vibrance','自然な彩度',-100,100,1,0,'#777,#a6aaa9,#f2959d,#f3e48c,#90dee9')+
 slider('saturation','彩度',-100,100,1,0,'#777,#aaa,#d77f86,#d6bd78,#72b37f,#5495ed')
}
function mixer(){
 let n=S.colorBand;
 return `<div class="swatches">${colors.map((c,i)=>`<button data-do="band" data-v="${i}" aria-label="${['赤','オレンジ','黄','緑','水色','青','紫','マゼンタ'][i]}" class="swatch ${i===n?'on':''}" style="--c:${c}"></button>`).join('')}</div>`+
 (S.s.bw?slider('bw'+n,'輝度'):slider('hue'+n,'色相',-100,100,1,0,colors[(n+7)%8]+','+colors[n]+','+colors[(n+1)%8])+slider('sat'+n,'彩度',-100,100,1,0,'#888,'+colors[n])+slider('lum'+n,'輝度',-100,100,1,0,'#383838,'+colors[n]+',#fff'))
}
// Point color: sample a colour on the photo, then shift its hue, saturation
// and luminance. The engine keeps the sampled colour and the ranges.
function hslCss(p){return `hsl(${Math.round(p.hue||0)} ${Math.round((p.sat??.5)*100)}% ${Math.round((p.lum??.5)*100)}%)`}
function pointPanel(){
 const list=S.s.pointColors||[],n=Math.min(S.point||0,Math.max(0,list.length-1)),p=list[n];
 const pick=btn('pointPick','pipette',p?'写真をクリックして色を選び直す':'写真をクリックして色を選ぶ',S.pointPick&&!S.pointAdd,p?'選び直す':'色を選択');
 const swatches=list.map((q,i)=>`<button data-do="pointSelect" data-v="${i}" aria-label="ポイント ${i+1}" class="swatch ${i===n?'on':''}" style="--c:${hslCss(q)}"></button>`).join('');
 if(!p)return `<div class="row">${pick}</div><p class="note">写真の中の色をクリックすると、その色だけの色相・彩度・輝度を調整できます。</p>`;
 return `<div class="row">${swatches}${list.length<8?btn('pointAdd','plus','色を追加',S.pointAdd,''):''}<div class="flex"></div>${btn('pointView','eye','範囲を表示',S.pointView)}${btn('pointRemove','trash-2','このポイントを削除')}</div><div class="row">${pick}</div>`+
 slider('hueShift','色相',-100,100,1,0,'',p)+slider('satShift','彩度',-100,100,1,0,'#888,'+hslCss(p),p)+slider('lumShift','輝度',-100,100,1,0,'#383838,'+hslCss(p)+',#fff',p)+
 '<div class="small">範囲</div>'+slider('hueRange','色相の範囲',0,100,1,30,'',p)+slider('satRange','彩度の範囲',0,100,1,50,'',p)+slider('lumRange','輝度の範囲',0,100,1,50,'',p)
}
function samplePoint([x,y]){
 const im=pixels(420);if(!im)return null;
 const cx=Math.round(x*(im.width-1)),cy=Math.round(y*(im.height-1));let r=0,g=0,b=0,k=0;
 for(let j=-2;j<=2;j++)for(let i=-2;i<=2;i++){
  const u=clamp(cx+i,0,im.width-1),v=clamp(cy+j,0,im.height-1),o=4*(v*im.width+u);
  r+=im.data[o];g+=im.data[o+1];b+=im.data[o+2];k++
 }
 r/=k*255;g/=k*255;b/=k*255;
 const max=Math.max(r,g,b),min=Math.min(r,g,b),l=(max+min)/2,d=max-min;
 if(d<1e-6)return {hue:0,sat:0,lum:+l.toFixed(3)};
 const s=l>.5?d/(2-max-min):d/(max+min);
 let h=max===r?(g-b)/d+(g<b?6:0):max===g?(b-r)/d+2:(r-g)/d+4;
 return {hue:Math.round(h*60)%360,sat:+s.toFixed(3),lum:+l.toFixed(3)}
}
function pickPoint(pt){
 const c=samplePoint(pt);S.pointPick=false;
 if(!c){drawPanel();return}
 const list=copy(S.s.pointColors||[]);
 if(S.pointAdd||!list.length){list.push(c);S.point=list.length-1}
 else Object.assign(list[Math.min(S.point||0,list.length-1)],c);
 S.pointAdd=false;S.sections.add('point');
 patch({pointColors:list},'ポイントカラー');drawPanel();fit()
}
function grade(){
 let n=S.grade;
 return panelSelect('grade',[[0,'シャドウ'],[1,'中間調'],[2,'ハイライト'],[3,'全体']],n,'色調範囲')+'<canvas width="350" height="350" id="wheel"></canvas>'+
 slider('gradeHue'+n,'色相',0,360,1,0,'#f54,#ff3,#5d5,#5dd,#45f,#e3d,#f54')+slider('gradeSat'+n,'彩度',0)+slider('gradeLum'+n,'輝度')+slider('blending','ブレンド',0,100,1,50)+slider('balance','バランス')
}
function editPanel(){
 const s=S.s;
 let quick=btn('auto','wand-sparkles','自動補正',false,'自動')+btn('bw',null,'白黒（V）',s.bw,'白黒')+btn('jumpAI','sparkles','ノイズ除去',!!(s.ai||s.denoise),'ノイズ除去');
 return title('編集',(pocket?'':btn('gradePage','palette','カラー  ·  ノードで現像（Shift+6）',false,'カラー','','gradeStart'))+btn('scope','gauge',S.scope?'ヒストグラム':'ベクトルスコープ',S.scope)+btn('reset','rotate-ccw','すべての編集を初期化')+btn('moreTools','ellipsis','編集オプション'))+
 (prefs.hist===false?'':`<div class="hist"><canvas id="hist" width="512" height="160" title="左右にドラッグして階調を調整"></canvas>${S.scope?'':btn('clipLo','triangle','シャドウのクリッピング',S.clipLo)+btn('clipHi','triangle','ハイライトのクリッピング',S.clipHi,'','','right')}<div class="between small" id="histInfo">${photoLine()}</div></div>`)+
 `<div class="row quick">${quick}</div><div class="row profile"><span>プロファイル</span>${panelSelect('profile',profileNames,s.profile||'color','プロファイル')}${btn('tool','grid-2x2','プリセット',false,'','presets')}</div>`+
 (s.profile&&s.profile!=='color'?'<div class="body">'+slider('profileAmount','適用量',0,200,1,100)+'</div>':'')+
 group('light','ライト',lightPanel())+group('color','カラー',colorPanel())+group('mixer',s.bw?'白黒ミックス':'カラーミキサー',mixer())+group('point','ポイントカラー',pointPanel())+
 group('grading','カラーグレーディング',grade())+
 group('effects','効果',slider('texture','テクスチャ')+slider('clarity','明瞭度')+slider('dehaze','かすみの除去')+slider('vignette','周辺光量補正')+
 slider('vignetteMidpoint','中心点',0,100,1,50)+slider('vignetteFeather','ぼかし',0,100,1,50)+slider('vignetteRoundness','丸み')+
 slider('grain','粒子',0)+slider('grainSize','サイズ',0,100,1,25)+slider('grainRoughness','粗さ',0,100,1,50))+
 group('glow','光彩',panelSelect('glowStyle',[['bloom','ブルーム'],['halation','ハレーション'],['diffuse','拡散']],s.glowStyle,'スタイル')+'<br><br>'+slider('glow','適用量',0)+slider('radius','半径',1,100,1,35))+
 group('detail','ディテール',`<div class="section"><div class="between"><b>ノイズ除去</b>${btn('denoise','sparkles',s.denoise?'オフ':'適用',!!s.denoise,s.denoise?'オフ':'適用','','outline')}</div><div class="note">Lumen 方式 · 写真ごとにノイズを測定 · モデル不要</div>${slider('denoise','適用量',0)}<div class="small">原寸で処理します。初回は時間がかかります。AI ノイズ除去とは、どちらか一方を使います。</div></div><div class="section"><div class="between"><b>AI ノイズ除去</b>${btn('ai','sparkles',s.ai?'オフ':'適用',!!s.ai,s.ai?'オフ':'適用','','outline')}</div><div class="note">${aiNote()}</div>${slider('ai','適用量',0)}<div class="small">${rawAI()?'センサーの値から、色を組み立てる前にノイズを取り除きます。':'AI の結果を手がかりに、元の写真から細部を取り出します。'}初回は時間がかかります。</div></div>`+
 slider('sharpen','シャープ',0,150)+slider('sharpenRadius','半径',.5,3,.1,1)+slider('sharpenDetail','ディテール',0,100,1,25)+slider('sharpenMasking','マスク',0)+slider('noise','輝度ノイズ軽減',0)+slider('colorNoise','カラーノイズ軽減',0))+
 group('optics','レンズ',check('removeCA','色収差を除去')+check('lensProfile','レンズ補正を使用')+`<p class="note">${S.photo.hasLensProfile?'対応プロファイルあり':'Lensfun に一致するレンズ情報がある場合に適用します。'}</p>`+
 slider('distortion','ゆがみ')+slider('vignetting','周辺減光')+slider('caRed','赤の色収差')+slider('caBlue','青の色収差'))+
 group('blur','レンズぼかし',slider('blur','AI 深度ぼかし',0)+slider('focus','焦点距離（遠 → 近）',0,100,1,65)+'<hr>'+slider('lensBlur','光学ぼかし',0)+slider('bokeh','玉ボケの強さ',0)+slider('blurTransition','遷移',0,100,1,50)+panelSelect('focusShape',[['auto','自動'],['round','円形'],['wide','横長'],['tall','縦長']],s.focusShape,'焦点の形'))+
 group('geometry','ジオメトリ',slider('vertical','垂直')+slider('horizontal','水平')+slider('aspect','縦横比')+slider('scale','拡大・縮小',50,150,1,100)+slider('offsetX','X オフセット')+slider('offsetY','Y オフセット'))+'<div style="height:24px"></div>'
}
function cropPanel(){
 return title(titles.crop,btn('resetCrop','rotate-ccw','切り抜きをリセット'))+
 `<div class="space"><div class="between">${btn('rotate','rotate-ccw','左に回転',false,'','-1')}${btn('rotate','rotate-cw','右に回転',false,'','1')}${btn('flip','flip-horizontal','水平方向に反転',false,'','flipX')}${btn('flip','flip-vertical','垂直方向に反転',false,'','flipY')}</div>
 <hr><label class="field">縦横比${panelSelect('ratio',[[0,'自由形式'],[-1,'元の比率'],[1,'1 × 1'],[1.5,'3 × 2'],[4/3,'4 × 3'],[16/9,'16 × 9'],[.8,'4 × 5'],[2/3,'2 × 3'],[9/16,'9 × 16']],S.ratio,'縦横比')}</label>
 ${slider('angle','角度',-45,45,.1)}<p class="note">写真をドラッグして範囲を指定します。選択した範囲はドラッグで移動できます。</p>
 <div class="between">${btn('resetBox',null,'範囲を解除',false,'範囲を解除')}${btn('cropApply','check','切り抜きを適用（Enter）',false,'完了','','primary')}</div></div>`
}
function brushControls(){
 return slider('brush','ブラシサイズ',.005,.25,.005,.04,'',S)+`<div class="row">${btn('brushMode','brush','描画',!S.brushEraser,'描画','draw')}${btn('brushMode','eraser','消しゴム',S.brushEraser,'消去','erase')}</div>`
}
const layerKinds=[['adjust','sliders-horizontal','調整レイヤー'],['fill','palette','塗りつぶし'],['image','image','画像レイヤー']];
const blendModes=[['normal','通常'],['multiply','乗算'],['screen','スクリーン'],['overlay','オーバーレイ'],['soft-light','ソフトライト'],['hard-light','ハードライト'],['darken','比較（暗）'],['lighten','比較（明）'],['difference','差の絶対値'],['hue','色相'],['saturation','彩度'],['color','カラー'],['luminosity','輝度']];
const partOps={add:['plus','追加'],subtract:['minus','除外'],intersect:['squares-intersect','交差']};
const curLayer=()=>S.s.layers?.[S.layer];
const curPart=()=>curLayer()?.mask?.parts?.[S.mask];
const layerName=(l,i)=>l.name||(layerKinds.find(k=>k[0]===l.kind)?.[2]||'レイヤー')+' '+(i+1);
function maskPanel(){
 const layers=S.s.layers||[],l=layers[S.layer];
 const list=layers.map((v,i)=>i).reverse().map(i=>{const v=layers[i];return `<div class="row">${btn('layerToggle',v.hidden?'eye-off':'eye','表示切り替え',false,'',i)}${btn('layerSelect',layerKinds.find(k=>k[0]===v.kind)?.[1]||'layers','レイヤーを選択',i===S.layer,layerName(v,i),i,'item flex ellipsis')}${btn('layerUp','arrow-up','上へ',false,'',i)}${btn('layerDown','arrow-down','下へ',false,'',i)}</div>`}).join('');
 const add=`<div class="maskgrid">${layerKinds.map(([k,i,n])=>btn('layerAdd',i,n,false,n,k)).join('')}</div>`;
 if(!l||S.addLayer)return title('新規レイヤー',l?btn('layerClose','x','戻る'):'')+`<div class="body">${list}${list?'<hr>':''}${add}<p class="note">調整レイヤーで部分的な補正、塗りつぶしで色やグラデーションを重ね、画像レイヤーで別の写真を重ねます。マスクを付けると範囲を限定できます。</p></div>`;
 if(S.addMask)return title('マスクの部品を追加',btn('maskClose','x','戻る'))+`<div class="body">${maskTiles()}</div>`;
 const head=`<div class="row"><input type="text" class="flex" data-layer-name value="${esc(l.name||'')}" placeholder="${esc(layerName(l,S.layer))}" aria-label="レイヤー名">${btn('layerDuplicate','copy','複製',false,'',S.layer)}${btn('layerRemove','trash-2','削除',false,'',S.layer)}</div>
 <label class="field">描画モード<select id="layerBlend">${options(blendModes,l.blend||'normal')}</select></label>${slider('opacity','不透明度',0,100,1,100,'',l)}`;
 return title('レイヤー',btn('layerNew','plus','新規レイヤー',false,'新規'))+`<div class="body">${list}<hr>${head}<hr>${layerBody(l)}<hr>${maskSection(l)}</div>`
}
function layerBody(l){
 if(l.kind==='fill'){
  const f=l.fill||{},grad=!!f.color2;
  return `<h3>塗りつぶし</h3><div class="row"><label class="field flex">色<input type="color" data-fill="color" value="${esc(f.color||'#808080')}"></label>${grad?`<label class="field flex">終わりの色<input type="color" data-fill="color2" value="${esc(f.color2)}"></label>`:''}</div>
  <label class="check"><input type="checkbox" data-fill-gradient ${grad?'checked':''}>グラデーション</label>${grad?slider('angle','グラデーションの角度',-180,180,1,90,'',f):''}`
 }
 if(l.kind==='image'){
  const g=l.image||{},src=g.asset&&S.items.find(p=>p.id===g.asset);
  return `<h3>画像</h3><div class="row">${src?`<img src="${thumb(src)}" alt="" style="width:64px;height:48px;object-fit:cover">`:''}<span class="flex small ellipsis">${esc(g.name||(g.asset?'選択した写真':'写真が選ばれていません'))}</span>${btn('layerImage','image','写真を選択',false,'選択')}</div>
  ${slider('scale','拡大',.05,4,.01,1,'',g)}${slider('x','横の位置',-1,1,.01,0,'',g)}${slider('y','縦の位置',-1,1,.01,0,'',g)}${slider('angle','回転',-180,180,.1,0,'',g)}
  <label class="check"><input type="checkbox" data-image-flip ${g.flip?'checked':''}>左右反転</label><p class="note">選んだ写真に保存してある編集を反映して重ねます。</p>`
 }
 const a=l.adjust||(l.adjust={}),s=(k,n,min=-100,max=100,step=1)=>slider(k,n,min,max,step,0,'',a);
 return `<h3>調整</h3>${s('exposure','露光量',-5,5,.01)}${s('contrast','コントラスト')}${s('highlights','ハイライト')}${s('shadows','シャドウ')}${s('whites','白レベル')}${s('blacks','黒レベル')}${s('temp','色温度')}${s('tint','色かぶり補正')}${s('vibrance','自然な彩度')}${s('saturation','彩度')}${s('glow','光彩',0,100)}`
}
function maskTiles(){
 const tiles=items=>`<div class="maskgrid">${items.map(([k,i,n])=>btn('maskAdd',i,n,false,n,k)).join('')}</div>`;
 return tiles(maskTypes)+'<hr><h3>選択ツール</h3>'+tiles(selectKinds)+'<hr><h3>AI 自動選択</h3>'+tiles(sceneKinds)
}
function maskSection(l){
 const mask=l.mask||{},parts=mask.parts||[],m=parts[S.mask];
 const rows=parts.map((v,i)=>`<div class="row">${btn('partOp',partOps[v.op||'add'][0],partOps[v.op||'add'][1]+'（クリックで切り替え）',false,partOps[v.op||'add'][1],i)}${btn('maskSelect',v.hidden?'eye-off':'circle-dashed','部品を選択',i===S.mask,[...maskTypes,...selectKinds,...sceneKinds].find(a=>a[0]===v.kind)?.[2],i,'item flex')}${btn('maskToggle',v.hidden?'eye-off':'eye','表示切り替え',false,'',i)}${btn('maskRemove','trash-2','削除',false,'',i)}</div>`).join('');
 const top=`<div class="between"><h3>マスク</h3>${btn('maskNew','plus','マスクの部品を追加',false,'部品を追加')}</div>${rows||'<p class="note">マスクがないため、写真全体にかかります。</p>'}
 <div class="between">${btn('inspect','eye','マスク範囲を表示',S.inspect,'範囲を表示')}${btn('maskInvert','contrast','反転',!!mask.invert,'反転')}</div>${parts.length?slider('density','マスクの濃度',0,100,1,100,'',mask):''}`;
 if(!m)return top;
 const range=['depth','luma'].includes(m.kind);
 const slide=(key,n,min=-100,max=100,step=1,def=0)=>slider(key,n,min,max,step,def,'',m);
 return top+`<hr>
 ${m.kind==='brush'||m.kind==='quick'?brushControls():''}
 ${selectNote(m)}
 ${['wand','quick'].includes(m.kind)?slide('tolerance','許容値',0,100,1,25):''}
 ${m.kind==='wand'?`<label class="check"><input type="checkbox" data-mask-check="contiguous" ${m.contiguous===false?'':'checked'}>隣接する範囲のみ</label>`:''}
 ${range?slide('center',m.kind==='depth'?'距離（遠 → 近）':'輝度',0,100,1,55):''}
 ${m.kind==='linear'?slide('angle','角度',-180,180):''}
 ${['radial','linear'].includes(m.kind)?'<p class="note">写真上でドラッグして位置と大きさを指定します。</p>':''}
 ${['radial','linear','depth','luma'].includes(m.kind)?slide('r',range?'範囲':'サイズ',.01,1,.01,.28):''}
 ${!['subject','background','linear','wand','quick','object'].includes(m.kind)?slide('feather','ぼかし',['rect','lasso'].includes(m.kind)?0:1,100,1,['rect','lasso'].includes(m.kind)?10:50):''}
 ${slide('refine','境界を調整',0,100,1,0)}`
}
function selectNote(m){
 const notes={rect:'写真上でドラッグして範囲を囲みます。',lasso:'写真上でドラッグして範囲をなぞります。',wand:'選びたい色をクリックします。',quick:'選びたい部分をなぞると、似た色の範囲に広がります。',object:'選びたい物をドラッグで囲むと、AI がその中の物を選びます。'};
 return notes[m.kind]?`<p class="note">${notes[m.kind]}</p>`:''
}
function photoLine(){
 const e=S.photo?.exif||{};
 return [e.iso?'ISO '+e.iso:'',e.focal_mm||e.focalLength?Math.round(e.focal_mm||e.focalLength)+' mm':'',e.aperture||e.fNumber?'ƒ/'+Number(Number(e.aperture||e.fNumber).toFixed(1)):'',e.shutter||e.exposureTime||''].filter(Boolean).map(v=>'<span>'+esc(v)+'</span>').join('')
}
function infoPanel(){
 const p=S.photo,e=p.exif||{},v=p.marks;
 const rows=[['ファイル名',p.name],['撮影日時',p.date?.replace('T',' ').slice(0,19)],['サイズ',p.width?p.width+' × '+p.height:''],['カメラ',e.camera||e.model],['レンズ',e.lens||e.lensModel],['フォーマット',p.format||p.name.split('.').pop().toUpperCase()],['保存先',sourceName()],['デコーダー',p.decoder]];
 return title('情報')+`<div class="body"><img src="${thumb(p)}" style="width:100%;max-height:180px;object-fit:contain" alt=""><div class="between">${photoLine()}</div><hr>
 ${rows.filter(a=>a[1]).map(([n,x])=>`<div class="keyval"><span>${n}</span><span>${esc(x)}</span></div>`).join('')}<hr>
 <label class="field">タイトル<input type="text" data-meta="title" value="${esc(v.title||e.title)}"></label>
 <label class="field">説明<textarea data-meta="caption">${esc(v.caption||e.caption||e.description)}</textarea></label>
 <label class="field">キーワード<input type="text" data-meta="tags" value="${esc(v.tags||(e.keywords||[]).join(', '))}"></label>
 <div class="small">カラーラベル</div><div class="swatches">${['#e66061','#eac146','#4eb752','#5083d5','#b479d2','#777'].map((c,i)=>`<button class="swatch ${v.label===i?'on':''}" style="--c:${c}" data-do="label" data-v="${i}" aria-label="${['赤','黄','緑','青','紫','解除'][i]}"></button>`).join('')}</div>
 <p class="note">評価、フラグ、ラベル、説明はこの PC に保存します。</p></div>`
}
function presetsPanel(){
 return title('プリセット',btn('createPreset','plus','プリセットを作成'))+`<div class="body"><h3>ユーザー</h3>${S.presets.map((a,i)=>`<div class="row">${btn('preset',null,a.name,false,a.name,i,'flex item ellipsis')}${btn('deletePreset','trash-2','削除',false,'',i)}</div>`).join('')||'<p class="note">＋ で現在の編集設定を保存できます。</p>'}<hr><h3>プロファイル</h3><div class="presetgrid">${profileNames.map(([v,n])=>`<button class="${(S.s.profile||'color')===v?'on':''}" data-do="profile" data-v="${v}"><img alt="" src="${thumb(S.photo)}" data-profile="${v}">${n}</button>`).join('')}</div></div>`
}
let presetObserver;
function watchPresets(){
 presetObserver?.disconnect();
 const id=S.photo.id;
 presetObserver=new IntersectionObserver(entries=>{for(const {target:t,isIntersecting} of entries)if(isIntersecting){
  presetObserver.unobserve(t);
  const v=t.dataset.profile;
  api('render/'+id,{edits:{profile:v},edge:270},true).then(b=>{
   if(t.isConnected){const u=URL.createObjectURL(b);t.onload=()=>URL.revokeObjectURL(u);t.src=u}
  }).catch(()=>{});
 }},{root:editor});
 $$('[data-profile]').forEach(el=>presetObserver.observe(el))
}
function historyPanel(){
 const p=S.photo;
 return title('バージョン',btn('versionNew','plus','バージョンを作成'))+
 `<div class="body">${btn('versionNew','plus','バージョンを作成',false,'現在の設定を保存','','outline')}${p.versions.map((v,i)=>`<div class="row">${btn('version',null,v.date,false,v.name,i,'flex item ellipsis')}${btn('versionDelete','trash-2','削除',false,'',i)}</div>`).join('')}
 ${p.source==='cloud'?'<hr>'+btn('push','cloud-upload','Immich に設定を保存',false,'Immich に設定を保存','','item')+btn('pull','cloud-download','Immich から設定を復元',false,'Immich から設定を復元','','item'):''}
 <hr><h3>編集履歴</h3><p class="note">この写真を開いてからの変更</p>
 ${[...S.undo].reverse().map((u,i)=>btn('rewind','history',u.name,false,u.name+' の前',i,'item')).join('')}</div>`
}
let curveResize;
function drawPanel(){
 curveResize?.disconnect();
 if(S.photo&&!S.grid&&S.tool==='gradePage'){
  editor.hidden=true;controls={};presetObserver?.disconnect();GradePage.render();return
 }
 window.GradePage?.leave();
 const scroll=editor.scrollTop;
 if(!S.photo||S.grid||!S.tool){editor.hidden=true;return}
 controls={};editor.hidden=false;
 const heal=()=>title('削除',btn('clearHeal','trash-2','すべて消去'))+`<div class="body"><h3>修復ブラシ</h3>${check('aiHeal','AI で削除（LaMa）')}<p class="note">${S.s.aiHeal?'不要なものの輪郭より少し広く塗ると、周囲に合わせて補完します。':'ゴミや小さな傷をなぞると周辺の画素で補います。'}</p>${brushControls()}<hr>${btn('undo','undo-2','取り消し',false,'取り消し')}${btn('tool','check','完了',false,'完了','edit','primary')}</div>`;
 const favoriteTools=()=>{
  editPanel();const c=Object.values(controls);
  return title('お気に入り',btn('pinEdit','settings-2','コントロールを選択'))+`<div class="body">${S.pins.map(k=>controls[k]).filter(Boolean).map(v=>slider(v.key,v.name,v.min,v.max,v.step,v.def,v.gradient)).join('')||'<p class="note">よく使う調整を選ぶと、このパネルから操作できます。</p>'}${btn('pinEdit','plus','選択',false,'コントロールを選択','','outline')}</div>`
 };
 editor.innerHTML=({edit:editPanel,mask:maskPanel,heal,crop:cropPanel,presets:presetsPanel,history:historyPanel,info:infoPanel,favoriteTools})[S.tool]();
 if(pocket&&S.tool==='edit')phoneTabs();
 for(const row of editor.querySelectorAll('[data-control]')){
  const key=row.dataset.control;
  bindLumenReset(row,()=>resetControl(controls[key]),S.tool+'/'+S.mask+'/'+key)
 }
 bindLumenReset(editor.querySelector('#wheel'),resetGradeWheel);
 editor.scrollTop=scroll;
 $$('.group').forEach(d=>{d.ontoggle=()=>{
  if(pocket||!d.isConnected)return;
  if(d.open){
   S.sections.add(d.dataset.sec);
   if(prefs.solo)$$('.group[open]').filter(e=>e!==d).forEach(v=>v.open=false);
  }else S.sections.delete(d.dataset.sec);
 }});
 if(S.tool==='presets')watchPresets();else presetObserver?.disconnect();
 const curve=$('#curve');
 if(curve){
  curveResize??=new ResizeObserver(drawCurve);
  curveResize.observe(curve);
  drawCurve()
 }
 drawHistogram();drawWheel();syncUndo();fit()
}
// Read back every frame, so the browser must not keep it on the graphics chip.
let pixelCanvas;
function pixels(size=320){
 if(!preview.naturalWidth)return;
 const c=pixelCanvas??=document.createElement('canvas');c.width=size;c.height=Math.round(size*preview.naturalHeight/preview.naturalWidth)||1;
 if(c.height>2400)c.height=2400;
 const ctx=c.getContext('2d',{willReadFrequently:true});ctx.drawImage(preview,0,0,c.width,c.height);return ctx.getImageData(0,0,c.width,c.height)
}
// While a slider moves, the photo comes first and the histogram follows it a
// few times a second.
let histogramTimer=0;
function histogramSoon(){
 if(!histogramTimer)histogramTimer=setTimeout(drawHistogram,pocket?200:60)
}
function drawHistogram(){
 clearTimeout(histogramTimer);histogramTimer=0;
 const c=$('#hist');if(!c||!preview.naturalWidth)return;
 const g=c.getContext('2d'),W=c.width,H=c.height,d=pixels().data;
 g.clearRect(0,0,W,H);
 wasmPixels(d);
 if(S.scope){
  const offset=meters.vectorscope();
  const data=new Uint8ClampedArray(meters.memory.buffer,offset,W*H*4);
  g.putImageData(new ImageData(data,W,H),0,0);
  g.strokeStyle='#8888';g.beginPath();g.arc(W/2,H/2,H*.47,0,Math.PI*2);g.moveTo(W/2,0);g.lineTo(W/2,H);g.moveTo(W/2-90,H/2);g.lineTo(W/2+90,H/2);g.stroke();return
 }
 const offset=meters.histogram();
 const bins=[0,1,2].map(i=>new Uint32Array(meters.memory.buffer,offset+1024*i,256));
 const max=Math.max(1,...bins.flatMap(a=>[...a.slice(2,253)]));
 g.globalCompositeOperation='lighter';
 for(let i=0;i<3;i++){
  g.fillStyle=['#ad3033','#35963a','#314caf'][i];g.beginPath();g.moveTo(0,H);
  for(let j=0;j<256;j++)g.lineTo(j*2,H-H*Math.pow((bins[i][j]+(bins[i][j-1]||0)+(bins[i][j+1]||0))/3/max,.57)*.98);
  g.lineTo(W,H);g.closePath();g.fill()
 }
 g.globalCompositeOperation='source-over'
}
// Use the same Rust tangents as the 16-bit pixel lookup table.
function curveKnots(){
 const pts=S.s[S.channel]?.length?S.s[S.channel]:defaultCurve;
 const count=Math.min(pts.length,32),offset=meters.curve_points();
 const data=new Float64Array(meters.memory.buffer,offset,3*count);
 for(let i=0;i<count;i++){
  data[i*3]=pts[i]?.[0];data[i*3+1]=pts[i]?.[1]
 }
 const n=meters.curve_fit(count);
 return Array.from({length:n},(_,i)=>[data[3*i],data[3*i+1],data[3*i+2]])
}
function drawCurve(){
 const c=$('#curve');if(!c)return;
 const size=c.clientWidth;
 if(!size)return;
 const w=Math.round(size*Math.min(window.devicePixelRatio||1,3)),scale=w/size;
 if(c.width!==w)c.width=c.height=w;
 const g=c.getContext('2d');
 g.clearRect(0,0,w,w);g.strokeStyle='#454545';g.lineWidth=scale;
 for(let i=1;i<4;i++){const x=w*i/4;g.beginPath();g.moveTo(x,0);g.lineTo(x,w);g.moveTo(0,x);g.lineTo(w,x);g.stroke()}
 const pts=curveKnots();if(!pts.length)return;
 g.strokeStyle={curve:'#eee',redCurve:'#ff5555',greenCurve:'#69dc71',blueCurve:'#509aff'}[S.channel];g.lineWidth=2*scale;g.beginPath();
 g.moveTo(0,(1-pts[0][1])*w);
 if(pts[0][0]>0)g.lineTo(pts[0][0]*w,(1-pts[0][1])*w);
 for(let i=1;i<pts.length;i++){
  const [x0,y0,m0]=pts[i-1],[x1,y1,m1]=pts[i],dx=(x1-x0)/3;
  // A cubic Bézier with equally spaced x handles is exactly the Hermite segment.
  g.bezierCurveTo((x0+dx)*w,(1-y0-dx*m0)*w,(x1-dx)*w,(1-y1+dx*m1)*w,x1*w,(1-y1)*w)
 }
 const end=pts[pts.length-1];
 if(end[0]<1)g.lineTo(w,(1-end[1])*w);
 g.stroke();for(const [x,y] of pts){g.beginPath();g.arc(x*w,(1-y)*w,5*scale,0,Math.PI*2);g.fillStyle='#333';g.fill();g.stroke()}
}
function drawWheel(){
 const c=$('#wheel');if(!c)return;
 const g=c.getContext('2d'),r=c.width/2;
 g.clearRect(0,0,2*r,2*r);
 const grad=g.createConicGradient(0,r,r);
 for(let i=0;i<=6;i++)grad.addColorStop(i/6,`hsl(${i*60},82%,53%)`);
 g.fillStyle=grad;g.beginPath();g.arc(r,r,r-8,0,2*Math.PI);g.fill();
 const white=g.createRadialGradient(r,r,0,r,r,r-8);white.addColorStop(0,'#bbb');white.addColorStop(1,'#bbb0');g.fillStyle=white;g.fill();
 const a=(S.s['gradeHue'+S.grade]||0)*Math.PI/180,t=(S.s['gradeSat'+S.grade]||0)/100*(r-8);
 g.beginPath();g.arc(r+t*Math.cos(a),r+t*Math.sin(a),10,0,2*Math.PI);g.lineWidth=7;g.strokeStyle='#333';g.stroke();g.lineWidth=3;g.strokeStyle='#fff';g.stroke()
}
