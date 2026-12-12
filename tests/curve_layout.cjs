// Run with Playwright and a fresh LUMEN_HOME: node tests/curve_layout.cjs http://127.0.0.1:PORT
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const base=new URL(process.argv[2]);
assert.equal(base.hostname,'127.0.0.1');

async function exercise(browser,phone){
 const sizes=phone?[[390,844],[360,800],[320,568],[568,320],[800,360],[640,320],[915,412],[1024,768],[412,915]]:
                   [[1366,768],[1920,1080],[1024,650],[701,620],[680,720],[1366,768]];
 const [width,height]=sizes[0],errors=[];
 const page=await browser.newPage({viewport:{width,height},isMobile:phone,hasTouch:phone,deviceScaleFactor:phone?2:1});
 page.on('pageerror',e=>errors.push(e.message));
 page.setDefaultTimeout(6000);
 const press=selector=>phone?page.tap(selector):page.click(selector);
 const settle=()=>page.evaluate(()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))));
 await page.goto(base.origin+(phone?'/?phone':'/'));
 if(phone){
  await press('#collection [data-id=s00]');
  await press('#rail [data-do=tool][data-v=edit]');
 }
 await page.waitForSelector('#preview[src]');
 const panel=()=>page.locator('#editor').boundingBox();
 const before=await panel();
 await press('[data-do=curve]');
 await settle();
 const check=async(w,h)=>{
  const r=await page.evaluate(()=>{
   const c=document.querySelector('#curve'),e=document.querySelector('#editor');
   const g=c.getBoundingClientRect(),p=e.getBoundingClientRect(),s=document.querySelector('#stage').getBoundingClientRect();
   const targets=[...document.querySelectorAll('.curveTools button'),c];
   const visible=targets.every(el=>{
    const b=el.getBoundingClientRect();
    return b.left>=p.left-1&&b.right<=p.right+1&&b.top>=p.top-1&&b.bottom<=p.bottom+1&&
      b.bottom<=innerHeight+1&&el.contains(document.elementFromPoint(b.left+b.width/2,b.top+b.height/2))
   });
   return {side:g.width,height:g.height,buffer:c.width,photo:[s.width,s.height],visible,
    overflow:e.scrollWidth-e.clientWidth,top:g.top,bottom:g.bottom,panelTop:p.top,panelBottom:p.bottom};
  });
  console.log((phone?'phone ':'desktop ')+w+'x'+h,Math.round(r.side)+' px',r.visible?'visible':'clipped',r.photo.map(Math.round).join('x'));
  assert.ok(r.visible&&r.overflow<=1&&Math.abs(r.side-r.height)<1&&r.photo.every(px=>px>=90),JSON.stringify(r));
  assert.ok(Math.abs(r.buffer-r.side*(phone?2:1))<=1,JSON.stringify(r));
  const minSide=phone?(w===568?230:260):(w>=1300?400:280);
  assert.ok(r.side>=minSide,JSON.stringify(r));
 };
 await check(width,height);
 await press('[data-v=redCurve]');
 const c=await page.locator('#curve').boundingBox();
 const point=(x,y)=>(phone?page.touchscreen:page.mouse)[phone?'tap':'click'](c.x+c.width*x,c.y+c.height*(1-y));
 await point(.53,.57);
 await press('[data-v=curve]');
 await point(.30,.22);
 await point(.70,.78);
 await settle();
 assert.equal(await page.evaluate(()=>S.s.curve.length),4);
 await check(width,height);
 for(const [w,h] of sizes){
  await page.setViewportSize({width:w,height:h});await settle();
  await check(w,h);
  if(process.env.CURVE_SCREENSHOTS)await page.screenshot({path:'.build/curve-'+w+'x'+h+'.png'});
 }
 await page.setViewportSize({width,height});await settle();
 if(phone){
  await press('[data-do=phoneGroup][data-v=color]');
  assert.equal((await panel()).height,before.height);
  await press('[data-do=phoneGroup][data-v=light]');
  await check(width,height);
 }
 await press('[data-do=curve]');await settle();
 assert.equal(await page.locator('#curve').count(),0);
 assert.deepEqual(await panel(),before);
 await press('[data-do=curve]');
 await check(width,height);
 if(phone)await page.evaluate(()=>window.LumenBack());
 else await page.keyboard.press('Escape');
 assert.equal(await page.locator('#curve').count(),0);
 assert.deepEqual(await panel(),before);
 assert.deepEqual(errors,[]);
 await page.close();
}
(async()=>{
 const browser=await chromium.launch({channel:'chrome',headless:true});
 try{for(const phone of [true,false])await exercise(browser,phone)}
 finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
