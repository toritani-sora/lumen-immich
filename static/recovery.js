"use strict";
// A local candidate opens as a separate record, without applying the
// inaccessible photo's recipe or substituting bytes in its cloud entry.
async function recentCandidates(p){
 // Compatibility with 1.2.1 PCs. Limit lookups to the first local page.
 const seconds=t=>Math.floor(Date.parse(t)/1000);
 const rows=(await api('photos?source=local&page=1')).items;
 const near=rows.filter(r=>r.raw&&seconds(p.date)===seconds(r.date)).slice(0,5);
 const x=p.exif||{},model=x.model?.trim().toUpperCase();
 if(!model||!x.iso||!x.fNumber||!x.focalLength||!x.exposureTime)return [];
 const matches=[];
 for(const r of near){
  if(S.photo!==p||S.grid)break;
  const y=(await api('photo/'+r.id)).exif||{};
  if(y.camera?.toUpperCase().endsWith(model)&&y.iso===x.iso&&y.aperture===x.fNumber&&
    y.focal_mm===x.focalLength&&y.shutter===x.exposureTime)matches.push(r)
 }
 return matches
}
async function offerLocalCopies(p,issue){
 try{
  const current=S.server?.originalRecovery;
  if(!current)issuePanel.querySelector('p').textContent='Immich から原本を取得できません（404）。写真の保存先とアクセス権を確認してください。';
  const rows=current?await api('photo/'+p.id+'?alternatives=true'):await recentCandidates(p);
  if(issue!==photoIssue||!rawLocked()||issue.retrying||!Array.isArray(rows)||!rows.length)return;
  issue.candidates=rows;
  const box=document.createElement('div');
  box.className='candidateRows';
  box.innerHTML='<div>撮影時刻と設定が一致する PC の RAW 候補</div>'+
    rows.map(r=>btn('openCandidate','hard-drive',r.name+' を別の写真として開く',false,r.name+' を開く',r.id)).join('');
  issuePanel.querySelector('.issueActions').prepend(box)
 }catch{/* A local suggestion is optional. Keep the original diagnostic. */}
}
function requestOriginal(p){
 if(!p?.checksum||!S.server?.originalRecovery)return;
 if(android){android.recoverRaw(p.id);return}
 modal('原本を指定',`<p>${esc(p.name)} と同じファイルを指定してください。Immich のチェックサムと一致した場合だけ、復旧用のコピーをこの PC に保存します。Immich のデータは変更しません。</p>
   <input type="file" id="recoverFile" required aria-label="照合するファイル">`,'照合して保存',async()=>{
   const file=$('#recoverFile').files[0];
   if(!file||p!==S.photo||!rawLocked())throw Error('対象の写真を開き直してください。');
   const data=new FormData();data.append('file',file);
   const response=await api('recover/'+p.id,data);
   if(response?.id!==p.id||response.recovered!==true)throw Error('原本の復旧を確認できませんでした。');
   window.LumenRecovered(p.id,true,'')
 })
}
window.LumenRecovered=(id,ok,message)=>{
 if(!ok){if(message)toast(message,6500);return}
 if(S.photo?.id===id){
  S.photo.recovered=true;
  if(rawLocked())retryPhoto()
 }
 collection._list=strip._list=null;
 if(S.grid)drawPhotos();
 toast('一致した原本を PC に保存しました。Immich のファイルは変更していません。',4500)
};
