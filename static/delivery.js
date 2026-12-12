"use strict";
const deliveryDefaults={format:'jpg',edge:0,quality:94,ratio:'off',padding:4,color:'#ffffff',maxKB:0};
const deliveryPresets=[
 ['フルサイズ JPEG',{}],
 ['正方形　1080 × 1080',{edge:1080,ratio:'1:1',padding:0}],
 ['縦長投稿　1080 × 1350',{edge:1350,ratio:'4:5'}],
 ['ストーリー　1080 × 1920',{edge:1920,ratio:'9:16',padding:0,color:'#171717'}],
 ['横長　1920 × 1080',{edge:1920,ratio:'16:9',padding:0,color:'#171717'}],
 ['メール用　1,024 KB 以内',{edge:2048,maxKB:1024,quality:90}],
 ['フルサイズ TIFF 16 bit',{format:'tif'}]
];
function exportDialog(){
 const p=S.photo;
 if(!p)throw Error('書き出す写真を選んでください。');
 const ids=S.selected.size>1?[...S.selected]:[p.id],multiple=ids.length>1;
 if(ids.length>80)throw Error('1 回の書き出しは 80 枚までです。');
 const canPush=S.server.connected&&!multiple;
 const saved=JSON.parse(localStorage.getItem('lumen-export-presets')||'[]');
 const built=deliveryPresets.length;
 const formats=[['jpg','JPEG'],['tif','TIFF 16 bit'],['tif32','TIFF 32 bit 浮動小数点'],['png','PNG 16 bit'],['webp','WebP'],['original','オリジナル（未編集）']];
 const ratios=[['off','余白なし'],['original','元の比率'],...['1:1','4:5','5:4','2:3','3:2','9:16','16:9'].map(r=>[r,r])];
 const edges=[0,4096,2560,2048,1920,1600,1350,1080];
 const simpleButton=(id,icon,name)=>`<button id="${id}" type="button" title="${name}" aria-label="${name}">${ico(icon)}</button>`;
 modal('写真の書き出し',`<div id="delivery">
  <section class="exPreview">
    <div class="frameWell"><div id="exPaper"><img id="exImage" alt="余白のプレビュー"></div></div>
    <div id="exDims"></div><div class="ellipsis">${esc(p.name)}</div>
    <div class="small" id="exHint">${multiple?'代表の 1 枚を表示　計 '+ids.length+' 枚を ZIP に保存':'余白の配置イメージ'}</div>
  </section>
  <section class="exForm">
    <div class="between">プリセット<span id="presetMessage" role="status" class="small"></span></div>
    <div class="row exPreset"><select id="exPreset" aria-label="書き出しプリセット"></select>${simpleButton('exAdd','plus','現在の設定を保存')}${simpleButton('exDelete','trash-2','このプリセットを削除')}</div>
    <div hidden id="exSaveRow" class="row"><input type="text" id="exName" aria-label="プリセット名" placeholder="新しいプリセットの名前" maxlength="36"><button type="button" id="exSave" class="outline">保存</button></div>
    ${field('保存先',panelSelect('dest',[['local',android?'スマホに保存':'この PC に保存'],...(canPush?[['cloud','Immich に別画像として保存']]:[])],'local','保存先'))}
    <div id="albumField" hidden>${field('保存先アルバム',panelSelect('exportAlbum',[['','ライブラリのみ'],...S.albums.map(a=>[a.id,a.name])],S.album,'アルバム'))}</div>
    <div class="exGrid">${field('ファイル形式',panelSelect('format',formats,'jpg','ファイル形式'))}
     <div id="edgeBox">${field('長辺のサイズ',panelSelect('edge',[...edges.map(n=>[n,n?n+' px':'フルサイズ']),['custom','カスタム…']],0,'長辺のサイズ'))}
     <input hidden type="number" id="edgePx" min="16" max="32000" value="1200" aria-label="カスタム長辺 px"></div></div>
    <div id="editOpts">
     <div class="exGrid"><div>${field('余白を含む縦横比',panelSelect('exRatio',ratios,'off','余白を含む縦横比'))}</div>
     <div id="frameColors" hidden>余白の色<div class="row"><button id="exWhite" type="button" aria-label="白"></button><button id="exBlack" type="button" aria-label="黒"></button><input type="color" id="exColor" value="#ffffff" aria-label="余白の色"></div></div></div>
     <div id="framePadding" hidden><div class="between">最小余白 <output id="padLabel">4%</output></div>
      <input type="range" id="exPadding" min="0" max="25" value="4" step=".5" aria-label="短辺に対する余白"></div>
     <div id="lossy"><div class="between">画質 <output id="qualityLabel">94</output></div><input id="quality" aria-label="画質" type="range" min="1" max="100" value="94"></div>
     <div id="jpegExtras"><div class="between"><label><input type="checkbox" id="exLimit"> 1 枚の容量上限</label><label id="exKbBox" hidden><input id="exKB" type="number" min="100" max="50000" value="1024" aria-label="上限 KB"> KB</label></div>
       <label><input type="checkbox" id="metadata"> 基本情報を含める（位置情報は除く）</label></div>
    </div>
    <p class="note" id="exportNote"></p><div id="exProgress" class="small" role="status"></div>
  </section></div>`,'書き出し',async()=>{
   const opts=read(),upload=$('#dest').value==='cloud';
   const data={ids,format:opts.format,upload,album:$('#exportAlbum').value,quality:opts.quality,edge:opts.edge,
    metadata:opts.format==='jpg'&&$('#metadata').checked,maxKB:opts.maxKB};
   if(opts.ratio!=='off'&&opts.format!=='original')data.frame={ratio:opts.ratio,color:opts.color,padding:opts.padding};
   if(upload&&opts.format==='original')throw Error('オリジナルは端末に保存できます。');
   $('#exProgress').textContent='書き出しています…';
   $('#delivery').inert=true;
   try{
    await writeChain;
    const name=multiple?'Lumen.zip':opts.format==='original'?p.name:p.name.replace(/\.[^.]+$/,'')+'-Lumen.'+(opts.format==='tif32'?'tif':opts.format);
    if(android&&!upload){const file=await phonePost('export',data,'file');android.save(file,name);return}
    const b=await api('export',data,!upload);
    if(upload){
     toast(b.warning||(b.status==='duplicate'?'同一の画像が Immich にあります':'Immich に別画像を保存しました'),5000);loadAlbums()
    }else{
     download(b,multiple?'Lumen.zip':opts.format==='original'?p.name:p.name.replace(/\.[^.]+$/,'')+'-Lumen.'+(opts.format==='tif32'?'tif':opts.format));
     toast('書き出しが完了しました　'+(b.size/1024).toLocaleString('ja-JP',{maximumFractionDigits:1})+' KB')
    }
   }finally{$('#delivery').inert=false;$('#exProgress').textContent=''}
  });
 const image=$('#exImage'),paper=$('#exPaper'),preset=$('#exPreset');
 const previewReady=!S.grid&&!S.cull&&S.tool!=='crop'&&!S.inspect&&!GradePage.isTemporary()&&renderedAt===renderSeq&&currentUrl&&preview.src===currentUrl;
 let ratio=p.width&&p.height?p.width/p.height:1.5;
 function read(){
  const format=$('#format').value;
  const edge=format==='original'?0:$('#edge').value==='custom'?+$('#edgePx').value:+$('#edge').value;
  const maxKB=format==='jpg'&&$('#exLimit').checked?+$('#exKB').value:0;
  if(format!=='original'&&$('#edge').value==='custom'&&(!Number.isInteger(edge)||edge<16||edge>32000))throw Error('長辺は 16 ～ 32,000 px の整数で入力してください。');
  if(format==='jpg'&&$('#exLimit').checked&&(!Number.isInteger(maxKB)||maxKB<100||maxKB>50000))throw Error('容量の上限は 100 ～ 50,000 KB の整数で入力してください。');
  return {format,edge,maxKB,ratio:$('#exRatio').value,padding:+$('#exPadding').value,color:$('#exColor').value,quality:+$('#quality').value}
 }
 function update(){
  if(!image.isConnected)return;
  const cloud=$('#dest').value==='cloud';
  $('#albumField').hidden=!cloud;
  $('#format option[value=original]').disabled=cloud;
  if(cloud&&$('#format').value==='original')$('#format').value='jpg';
  const format=$('#format').value,orig=format==='original',jpeg=format==='jpg';
  const shape=$('#exRatio').value,framed=!orig&&shape!=='off';
  const custom=$('#edge').value==='custom',limit=jpeg&&$('#exLimit').checked;
  $('#editOpts').hidden=$('#edgeBox').hidden=orig;
  $('#edgePx').hidden=$('#edgePx').disabled=orig||!custom;
  $('#frameColors').hidden=$('#framePadding').hidden=!framed;
  $('#lossy').hidden=!['jpg','webp'].includes(format);
  $('#jpegExtras').hidden=!jpeg;
  $('#exKbBox').hidden=$('#exKB').disabled=!limit;
  $('#padLabel').textContent=$('#exPadding').value+'%';
  $('#qualityLabel').textContent=(limit?'上限 ':'')+$('#quality').value;
  $('#exDelete').disabled=+preset.value<built||!preset.value;
  const [rw,rh]=shape.split(':').map(Number);
  const ar=framed&&rw&&rh?rw/rh:ratio;
  const edge=orig?0:custom?+$('#edgePx').value:+$('#edge').value;
  const side=paper.parentElement.getBoundingClientRect();
  const w=Math.max(10,Math.min(side.width-32,(side.height-32)*ar)),h=w/ar;
  const pad=framed?Math.min(w,h)* +$('#exPadding').value/100:0;
  Object.assign(paper.style,{width:w+'px',height:h+'px',padding:pad+'px',background:framed?$('#exColor').value:'transparent'});
  const exact=framed&&!!rw&&!!rh&&edge>0;
  $('#exDims').textContent=orig?'オリジナル':exact?Math.round(edge*Math.min(1,ar))+' × '+Math.round(edge*Math.min(1,1/ar))+' px':edge>0?'長辺 '+edge+' px':'フルサイズ';
  $('#exportNote').textContent=orig?'原本には撮影場所などのメタデータが含まれる場合があります。':
   [framed?'写真全体が収まるように余白を追加します。':'現像後の色空間は sRGB です。',limit?'解像度を維持し、上限に収まるよう画質を調整します。':''].join(' ');
 }
 function rebuild(selected){
  preset.innerHTML=options([['','カスタム'],...[...deliveryPresets,...saved].map(([name],i)=>[i,name])],selected);
  update()
 }
 function fill(value){
  const s={...deliveryDefaults,...value};
  $('#format').value=s.format;
  $('#edge').value=edges.includes(s.edge)?String(s.edge):'custom';
  $('#edgePx').value=s.edge||1200;$('#quality').value=s.quality;
  $('#exRatio').value=s.ratio;$('#exColor').value=s.color;$('#exPadding').value=s.padding;
  $('#exLimit').checked=!!s.maxKB;$('#exKB').value=s.maxKB||1024;
  $('#metadata').checked=false;
  update()
 }
 function changed(){preset.value='';$('#presetMessage').textContent='';update()}
 function saveList(){localStorage.setItem('lumen-export-presets',JSON.stringify(saved))}
 $('#exAdd').onclick=()=>{const row=$('#exSaveRow');row.hidden=!row.hidden;if(!row.hidden)$('#exName').focus()};
 $('#exName').onkeydown=e=>{if(e.key==='Enter'&&!e.isComposing){e.preventDefault();$('#exSave').click()}};
 $('#exSave').onclick=()=>{
  try{
   const name=$('#exName').value.trim();
   if(!name||[...deliveryPresets,...saved].some(([n])=>n===name))throw Error('別のプリセット名を入力してください。');
   if(saved.length>=50)throw Error('書き出しプリセットは 50 件までです。');
   const value=read();
   if(value.format==='original')throw Error('現像後のファイル形式を選んでください。');
   saved.push([name,value]);saveList();rebuild(built+saved.length-1);
   $('#exSaveRow').hidden=true;$('#exName').value='';$('#error').textContent='';
   $('#presetMessage').textContent='保存先と基本情報を除いて保存しました'
  }catch(e){failed(e)}
 };
 $('#exDelete').onclick=()=>{
  const i=+preset.value-built;if(i<0)return;
  saved.splice(i,1);saveList();rebuild('');$('#presetMessage').textContent='プリセットを削除しました'
 };
 $('#exWhite').onclick=$('#exBlack').onclick=e=>{$('#exColor').value=e.target.id==='exWhite'?'#ffffff':'#000000';changed()};
 preset.onchange=()=>{if(preset.value!=='')fill([...deliveryPresets,...saved][+preset.value][1]);$('#presetMessage').textContent=''};
 $('#delivery').oninput=e=>{
  if(['exName','exPreset','exportAlbum','metadata'].includes(e.target.id))return;
  if(e.target.id==='dest'){update();return}
  changed()
 };
 image.onload=()=>{ratio=image.naturalWidth/image.naturalHeight;update()};
 image.src=previewReady?currentUrl:thumbEdits.get(p.id)||thumb(p);
 if(!previewReady)$('#exHint').textContent+=(multiple?'　':' · ')+'サムネイルを使用';
 const resize=new ResizeObserver(update);resize.observe(paper.parentElement);
 dialog.addEventListener('close',()=>resize.disconnect(),{once:true});
 rebuild(0);fill({});preset.focus()
}
