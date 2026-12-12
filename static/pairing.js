"use strict";

// Desktop-only controls. The invitation is kept in the dialog, never in
// preferences, browser history or a navigation URL.
let mobileStatusSerial=0;
function setMobileBadge(status){
 const button=$('#phoneLink');
 if(!button)return;
 button.classList.toggle('listening',!!status.enabled);
 button.title=status.enabled?'Android と接続（サーバー稼働中）':'Android と接続';
 button.setAttribute('aria-label',button.title)
}
async function refreshMobileBadge(){
 if(window.LumenAndroid||!$('#phoneLink'))return;
 const request=++mobileStatusSerial;
 try{
  const status=await api('mobile',{action:'status'});
  if(request===mobileStatusSerial)setMobileBadge(status)
 }catch{/* The settings dialog offers a manual retry with the actual error. */}
}

async function mobileSettings(){
 if(window.LumenAndroid)return;
 modal('Android と接続',`<section id="phoneSetup"><p class="note" role="status">${ico('loader-circle','spin')} サーバーの状態を確認しています</p></section>`);
 const root=$('#phoneSetup'),form=$('#form');
 const inside=selector=>root.querySelector(selector);
 const current=()=>dialog.open&&root.isConnected;
 const error=$('#error'),close=form.querySelector('[data-do="close"]');
 const button=(id,icon,label,cls='',attr='')=>`<button type="button" class="${cls}" data-phone="${id}" ${attr}>${icon?ico(icon):''}${label}</button>`;
 const phase=(on)=>`<span class="ph-state ${on?'active':''}">${on?'稼働中':'停止中'}</span>`;
 const ai=S.server?.ai;
 const provider=!ai?.available?'利用不可':ai.device==='DirectML'?'GPU 優先 · DirectML':ai.device||'CPU';
 const deviceTime=stamp=>new Date(stamp*1000).toLocaleString('ja-JP',{year:'numeric',month:'numeric',day:'numeric',hour:'2-digit',minute:'2-digit'});
 const clock=()=>Math.floor(Date.now()/1000);
 let status=null,sequence=0,pending=false,reading=false,removeId='',timer,nextRead=0,lastError='',completed='';
 // Use only the server's interface detection. A shared address range alone
 // is not evidence that an interface belongs to Tailscale.
 const tails=m=>(m.tailscaleHosts||[]).filter(ip=>m.hosts.includes(ip));
 const network=(m,ip)=>ip==='127.0.0.1'?'この PC のみ':tails(m).includes(ip)?'Tailscale':m.hosts.includes(ip)?'LAN':'未接続';
 const tailGuide='この PC とスマートフォンで Tailscale をオンにし、両方を同じ Tailscale ネットワークに接続します。';
 const tailMissing='Tailscale が見つかりません。外出先から使う場合は両端末の Tailscale を同じネットワークに接続し、「再検出」を押してください。';
 function switchPanel(m,confirm=false){
  const hosts=tails(m);
  if(hosts.includes(m.host))return '';
  if(!hosts.length)return `<div class="ph-remote"><span>${tailMissing}</span>${button('status','refresh-cw','再検出')}</div>`;
  if(!confirm)return `<div class="ph-remote"><span>外出先からは Tailscale で接続できます。</span>${button('askSwitch','arrow-right','Tailscale に切り替え','outline')}</div>`;
  return `<div class="ph-remote ph-confirm"><strong>Tailscale に切り替えますか？</strong>
   <div>${tailGuide}</div>
   <div>${hosts.length===1?`切り替え先　${esc(hosts[0])}:${Number(m.port)}`:`<label>Tailscale の IP アドレス<select id="phSwitchHost">${options(hosts.map(ip=>[ip,ip]),hosts[0])}</select></label>`}</div>
   <div>現在の接続と招待が終了します。登録済みの端末では接続先の IP アドレスを変更してください。</div>
   <div class="row">${button('cancelSwitch','','キャンセル')}${button('switch','','切り替える','primary')}</div></div>`
 }

 function connection(m){
  const hosts=[...new Set(m.hosts)];
  const selected=hosts.includes(m.host)?m.host:hosts[0];
  return `<div class="ph-network">
   <div class="ph-networkForm">
    <label>この PC の IP アドレス<select id="phHost" required>${options(hosts.map(h=>[h,network(m,h)+'　'+h]),selected)}</select></label>
    <label>ポート<input id="phPort" type="number" min="1024" max="65535" step="1" value="${Number(m.port)||47640}" required></label>
    ${button('start','server','サーバーを開始','primary',hosts.length?'':'disabled')}
   </div>
   <p class="ph-caution" id="phLocal" hidden>このアドレスではスマートフォンから接続できません。LAN または Tailscale のアドレスを選んでください。</p>
   <p class="note" id="phNetGuide"></p>
   ${tails(m).length?'':`<p class="note">${tailMissing}</p>`}
   <div class="ph-notice">${ico('lock-keyhole')}<span>登録した端末から、Lumen に追加した写真や接続中の Immich の写真を閲覧・編集・書き出しできます。</span></div>
  </div>`
 }
 function invitation(m){
  if(!m.hosts.includes(m.host))return `<p class="ph-caution">稼働中のアドレスが見つかりません。接続を確認するか、停止して別のアドレスを選んでください。</p>`;
  if(!m.invite||m.invite.expiresAt<=clock()){
   return `<div class="ph-complete between"><div>${completed?
     `<strong>${ico('circle-check')} ${esc(completed)} を登録しました</strong>`:
     '<strong>新しい端末を登録</strong>'}
    <p class="note">${completed?'Android 版 Lumen で写真を開けます。':'有効な招待はありません。次の端末には新しい招待が必要です。'}</p></div>
    ${button('invite','plus','招待を作成','primary')}</div>`
  }
  return `<div class="ph-pair">
    <img class="ph-qr" src="${esc(m.invite.qr)}" draggable="false" alt="Android 版 Lumen の登録用 QR コード">
    <div class="ph-guide">
     <div class="between"><strong>スマートフォンを登録</strong><span class="ph-ttl" role="timer"></span></div>
     <p>${tails(m).includes(m.host)?tailGuide:m.host==='127.0.0.1'?'このアドレスは PC 内でのテスト用です。実機で使う場合は LAN または Tailscale を選んでください。':'スマートフォンをこの PC と同じ LAN に接続します。'}</p>
     <p>Android 版 Lumen の「QR コードを読み取る」を使うか、「招待リンク」にリンクを貼り付けて「接続」を押します。</p>
     <div class="row">${button('copy','copy','招待リンクをコピー','outline')}${button('invite','refresh-cw','再発行','','title="今の招待を無効にして新しい招待を作成"')}</div>
     <div class="ph-help" role="status">招待は 1 回限りです。コードやリンクを他の人に見せないでください。</div>
    </div>
   </div>`
 }
 function devices(m){
  const rows=m.devices.map(d=>`<li>
   <span class="ph-phone" aria-hidden="true"></span>
   <div class="flex"><div class="ellipsis" title="${esc(d.name)}">${esc(d.name)}</div><div class="small">${esc(deviceTime(d.createdAt))} に登録</div></div>
   ${removeId===d.id?
    `<span class="small">登録を解除しますか？</span>${button('cancel','','キャンセル')}${button('revoke','','解除する','danger',`data-key-id="${esc(d.id)}"`)}`:
    button('confirm','','登録を解除','',`data-key-id="${esc(d.id)}" aria-label="${esc(d.name)} の登録を解除"`)}
   </li>`).join('');
  return `<h3>登録済みの端末<span>${m.devices.length}</span></h3>${rows?`<ul>${rows}</ul>`:'<p class="note">登録された端末はありません。</p>'}`
 }
 function showLocalWarning(){
  const field=inside('#phHost');
  if(!field)return;
  inside('#phLocal').hidden=!!field.value&&field.value!=='127.0.0.1';
  inside('#phNetGuide').textContent=tails(status).includes(field.value)?tailGuide+' 外出先でも PC の電源を入れたままにしてください。':
   'LAN ではスマートフォンと同じネットワークのアドレスを選びます。信頼できるネットワークでのみ開始してください。'
 }
 function countdown(){
  const el=inside('.ph-ttl');
  if(!el||!status?.invite)return;
  const left=status.invite.expiresAt-clock();
  if(left<=0){
   inside('.ph-invitation').innerHTML=invitation(status);
   nextRead=0;
   return
  }
  el.textContent='残り '+Math.floor(left/60)+'分 '+String(left%60).padStart(2,'0')+'秒';
  el.classList.toggle('short',left<60)
 }
 function render(m){
  const address=`${esc(m.host)}:${Number(m.port)}`;
  root.innerHTML=`<div class="ph-heading">
    <div class="ph-serverIcon">${ico('monitor')}</div>
    <div class="flex"><div class="row"><strong>モバイルサーバー</strong>${phase(m.enabled)}</div>
    <div class="small">この PC で RAW 現像　·　AI ノイズ除去　${esc(provider)}</div></div>
    ${m.enabled?button('stop','','サーバーを停止','outline'):button('status','refresh-cw','再検出','','title="ネットワークの一覧を更新"')}
   </div>
   ${m.enabled?`<div class="ph-endpoint row">${ico('lock-keyhole')} HTTPS <span>${address}</span><b>${network(m,m.host)}</b>
    <details><summary>証明書を確認</summary><div class="small">SHA-256</div><code>${esc(m.fingerprint)}</code></details></div>
    <div class="ph-switch">${switchPanel(m)}</div>
    ${m.devices.length&&m.host!=='127.0.0.1'&&m.hosts.includes(m.host)?`<p class="note ph-update">登録済みの Android では「接続先の IP・ポートを変更」に <code>${address}</code> を入力し、「確認して保存」を押すと再登録せずに接続先を変更できます。</p>`:''}
    <div class="ph-invitation">${invitation(m)}</div>`:connection(m)}
   <section class="ph-devices">${devices(m)}</section>
   ${m.enabled?'<p class="note ph-foot">ウィンドウを閉じてもサーバーは動作します。停止しても端末の登録は残ります。</p>':''}`;
  showLocalWarning();
  countdown()
 }
 async function command(action,extra={},poll=false){
  if(pending||!current()||(poll&&reading))return;
  const ticket=++sequence,serial=++mobileStatusSerial;
  if(poll)reading=true;
  else{
   pending=true;close.disabled=true;root.inert=true;root.setAttribute('aria-busy','true');
   error.textContent='';lastError=''
  }
  try{
   let m;
   if(action==='switch'){
    // Check that the requested destination is still available before
    // interrupting an existing connection. Never fall back to a LAN address.
    const before=await api('mobile',{action:'status'});
    if(!before.enabled||before.host!==status.host||before.port!==status.port||!tails(before).includes(extra.host))
     throw Error('接続先が変わりました。現在の状態をご確認ください。');
    await api('mobile',{action:'stop'});
    m=await api('mobile',{action:'start',host:extra.host,port:before.port})
   }else m=await api('mobile',{action,...extra});
   if(serial===mobileStatusSerial)setMobileBadge(m);
   if(ticket!==sequence||!current())return;
   if(lastError&&lastError===error.textContent)error.textContent='';
   lastError='';
   // Keep the QR and keyboard focus stable while waiting for the phone.
   const added=status&&m.devices.find(d=>!status.devices.some(prev=>prev.id===d.id));
   if(m.invite||!m.enabled||action==='revoke')completed='';
   else if(added)completed=added.name;
   const changed=!poll||!status||status.enabled!==m.enabled||status.host!==m.host||status.port!==m.port||
    status.invite?.url!==m.invite?.url||JSON.stringify(status.devices)!==JSON.stringify(m.devices)||
    status.hosts.includes(status.host)!==m.hosts.includes(m.host)||tails(status).join()!==tails(m).join();
   status=m;
   if(changed){removeId='';render(m)}
  }catch(e){
   if(ticket!==sequence||!current())return;
   if(action==='switch'){
    try{
     const fresh=await api('mobile',{action:'status'});
     if(!current())return;
     status=fresh;removeId='';completed='';setMobileBadge(fresh);render(fresh)
    }catch{
     status=null
    }
   }
   lastError=poll?'サーバーの状態を更新できません。接続を確認しています。':'';
   error.textContent=lastError||(action==='switch'&&!status?'サーバーの状態を取得できません。「再試行」を押してください。':e.message);
   if(!status)root.innerHTML=button('status','refresh-cw','再試行','outline')
  }finally{
   if(poll)reading=false;
   else{
    pending=false;
    if(current()){close.disabled=false;root.inert=false;root.removeAttribute('aria-busy')}
   }
   nextRead=clock()+(status?.invite?2:5)
  }
 }
 async function copyInvite(){
  const invite=status?.invite,help=inside('.ph-help');
  if(!invite||!help||invite.expiresAt<=clock())return;
  try{
   await navigator.clipboard.writeText(invite.url);
   help.textContent='招待リンクをコピーしました。ほかの人には共有しないでください。'
  }catch{
   const field=document.createElement('input');
   field.readOnly=true;field.type='text';field.value=invite.url;field.setAttribute('aria-label','招待リンク');
   help.replaceChildren('選択されたリンクを Ctrl+C でコピーしてください。',field);
   field.select()
  }
 }
 root.onchange=showLocalWarning;
 root.onclick=e=>{
  const b=e.target.closest('[data-phone]');
  if(!b||pending)return;
  const action=b.dataset.phone;
  if(action==='start'){
   if(form.reportValidity())command('start',{host:inside('#phHost').value,port:inside('#phPort').valueAsNumber});
  }else if(action==='askSwitch'||action==='cancelSwitch'){
   inside('.ph-switch').innerHTML=switchPanel(status,action==='askSwitch');
   inside('[data-phone="cancelSwitch"]')?.focus()
  }else if(action==='switch'){
   command('switch',{host:inside('#phSwitchHost')?.value||tails(status)[0]})
  }else if(action==='confirm'||action==='cancel'){
   removeId=b.dataset.keyId||'';
   inside('.ph-devices').innerHTML=devices(status);
   inside('[data-phone="cancel"]')?.focus()
  }else if(action==='copy')copyInvite();
  else if(action==='revoke')command('revoke',{id:b.dataset.keyId});
  else command(action)
 };
 // A queued close event from a previous settings modal may arrive just
 // after showModal(). Do not tear down a new dialog in that case.
 const blockCancel=e=>{if(current()&&pending)e.preventDefault()};
 function dispose(){
  if(current())return;
  clearInterval(timer);
  dialog.removeEventListener('cancel',blockCancel);
  dialog.removeEventListener('close',dispose);
  root.replaceChildren();status=null
 }
 dialog.addEventListener('cancel',blockCancel);
 dialog.addEventListener('close',dispose);
 timer=setInterval(()=>{
  if(!current()){dispose();return}
  countdown();
  if(status&&clock()>=nextRead&&!document.hidden)command('status',{},true)
 },1000);
 await command('status')
}
