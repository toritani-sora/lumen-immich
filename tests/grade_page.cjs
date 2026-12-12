// Run with Playwright against a temporary LUMEN_HOME. This test edits bundled samples.
const {chromium}=require('playwright'),assert=require('node:assert/strict');
const url=new URL(process.argv[2]);assert.equal(url.hostname,'127.0.0.1');
async function run(browser,phone){
 const p=await browser.newPage({isMobile:phone,hasTouch:phone,viewport:phone?{width:390,height:844}:{width:1440,height:900}});
 p.setDefaultTimeout(5200);
 const errors=[];
 p.on('pageerror',e=>{errors.push(e.message);console.error('error',e.message)});
 p.on('console',m=>{if(m.type()==='error')console.log(m.text().slice(0,190))});
 p.on('response',r=>{if(r.status()>=400)console.log('http',r.status(),r.url().slice(0,100))});
 const press=s=>phone?p.tap(s):p.click(s),gc=s=>press('#gradePage [data-gc="'+s+'"]:visible');
 const snap=async name=>{await p.waitForTimeout(230);await p.screenshot({path:'.build/grade-'+name+'.png'})};
 const ready=async()=>p.waitForFunction(()=>!!currentUrl&&renderedAt===renderSeq&&writeCount===0);
 try{
 await p.goto(url.origin+(phone?'/?phone':'/'));
 if(phone)await press('#collection [data-id=s01]');
 await ready();
 await press('#rail [data-do=gradePage]');
 await p.waitForSelector('#gradePage:visible');
 await snap(phone?'phone':'desktop');
 await press('.gnBar [data-gn=serial]');await press('.gnBar [data-gn=parallel]');
 await ready();
 assert.equal(await p.evaluate(()=>S.s.gradeGraph.nodes.length),4);
 await snap(phone?'mobile-nodes':'nodes');
 if(phone)await gc('tab-primaries');
 await p.fill('input[data-num=exposure]','0.32');await p.locator('input[data-num=exposure]').blur();
 await ready();
 assert.ok(await p.evaluate(()=>S.s.gradeGraph.nodes.some(n=>n.params.exposure===.32)));
 if(!phone)assert.ok(await p.evaluate(()=>new Set([...document.querySelectorAll('.gnCard canvas')].map(c=>c.toDataURL())).size>1),'individual node previews');
 if(phone)await snap('mobile-wheel');
 await gc('tab-curves');await press('.gtGraph canvas');await ready();
 assert.ok(await p.evaluate(()=>S.s.gradeGraph.nodes.some(n=>n.params.curve?.length===3)));
 await gc('tab-window');await press('[data-shape=rectangle]');await gc('matte');await ready();
 assert.equal(await p.evaluate(()=>S.s.gradeGraph.inspect),undefined);
 await snap(phone?'mobile-window':'window');
 await gc('matte');await ready();
 await gc('tab-warper');
 await p.fill('[data-warp-axis="0"]','14');await p.locator('[data-warp-axis="0"]').blur();
 await ready();
 assert.ok(await p.evaluate(()=>S.s.gradeGraph.nodes.some(n=>n.params?.warp?.some(w=>w[0]===14))));
 await snap(phone?'mobile-warper':'warper');
 for(const t of ['hues','mixer','qualifier','lut'])await gc('tab-'+t);
 const waitFile=p.waitForEvent('filechooser');await gc('loadLut');await waitFile;
 await p.setInputFiles('#gradeLut',{name:'sample.cube',mimeType:'text/plain',buffer:Buffer.from('LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1')});
 await p.waitForFunction(()=>S.s.gradeGraph?.nodes.some(n=>n.params?.lut?.size===2));
 await ready();
 if(phone)await gc('tab-scopes');
 for(const m of [1,2,3,4,0])await p.selectOption('.gcScopeBar select',String(m));
 await gc(phone?'tab-gallery':'gallery');await gc('still');
 await p.waitForSelector('.gcStills img');
 await gc(phone?'tab-clips':'clips');
 if(phone)await snap('mobile-strip');
 else await gc('clips');
 await gc('tab-curves');await gc('full-panel');
 await snap(phone?'mobile-expanded':'expanded');
 await gc('full-panel');
 if(phone){
   await gc('tab-nodes');
   for(const [width,height] of [[320,568],[800,360],[412,915]]){
    await p.setViewportSize({width,height});await snap('mobile-'+width);
    assert.ok(await p.locator('.gradeNodes').isVisible())
   }
   await gc('full-panel');await p.evaluate(()=>window.LumenBack())
 }
 await press('#gradePage [data-do=undo]');
 await p.waitForFunction(()=>!S.s.gradeGraph.nodes.some(n=>n.params.lut));
 await press('#gradePage [data-do=redo]');await ready();
 await gc('bypass');await ready();await gc('bypass');await ready();
 await press('.gcTop [data-gc=leave]');await p.waitForSelector('#editor:visible');
 assert.equal(await p.locator('#workspace-main #stage').count(),1);
 await press('#rail [data-do=gradePage]');await ready();
 assert.ok(await p.evaluate(()=>S.s.gradeGraph.nodes.some(n=>n.params.lut)));
 await gc('next');await p.waitForFunction(()=>S.s.gradeGraph==null);await ready();
 await gc('prev');await p.waitForFunction(()=>S.s.gradeGraph?.nodes?.length===4);await ready();
 assert.deepEqual(errors,[]);
 console.log(phone?'mobile':'desktop','passed')
 }catch(e){await snap('failure');console.log(await p.evaluate(()=>[document.querySelector('#toast').textContent,document.querySelector('#photoIssue')?.innerText]));throw e}
 finally{await p.close()}
}
(async()=>{
 const b=await chromium.launch({channel:'chrome'});
 try{await run(b,false);await run(b,true)}finally{await b.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
