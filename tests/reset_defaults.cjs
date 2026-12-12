// Use a sample-only server and a fresh LUMEN_HOME: node tests/reset_defaults.cjs http://127.0.0.1:PORT
const {chromium}=require('playwright'),assert=require('node:assert/strict');
const base=new URL(process.argv[2]);
assert.equal(base.hostname,'127.0.0.1');

async function exercise(browser,phone){
 const page=await browser.newPage({viewport:phone?{width:390,height:844}:{width:1440,height:900},isMobile:phone,hasTouch:phone});
 const errors=[];
 page.on('pageerror',e=>errors.push(e.message));
 page.setDefaultTimeout(9000);
 const press=selector=>phone?page.tap(selector):page.click(selector);
 const ready=()=>page.waitForFunction(()=>currentUrl&&renderedAt===renderSeq&&writeCount===0);
 const history=()=>page.evaluate(()=>S.undo.length);
 const value=selector=>page.locator(selector).evaluate(el=>el.valueAsNumber);
 const number=key=>'#editor [data-key="'+key+'"][type=number]';
 const range=key=>'#editor [data-key="'+key+'"][type=range]';
 const caption=key=>'#editor [data-control="'+key+'"] .cap span';
 const grade=key=>'#gradePage [data-num="'+key+'"]';
 const tab=name=>press('#gradePage [data-gc="tab-'+name+'"]:visible');
 async function fill(selector,n){
  const input=page.locator(selector);
  await input.fill(String(n));await input.blur();
  assert.equal(await value(selector),n,selector+' edited');
  await ready();
 }
 // Real pointer events exercise native range clicks, focus and duplicate touch-generated clicks.
 async function twice(selector,fraction=.5){
  const el=page.locator(selector);
  await el.scrollIntoViewIfNeeded();
  const b=await el.boundingBox(),x=b.x+b.width*fraction,y=b.y+b.height*.5;
  if(phone){
   await page.touchscreen.tap(x,y);
   await page.touchscreen.tap(x,y)
  }else await page.mouse.dblclick(x,y);
 }
 async function checkReset(target,input,initial,expected,fraction){
  const before=await history();
  assert.equal(await value(input),initial);
  await twice(target,fraction);
  await ready();
  assert.equal(await value(input),expected,target+' value');
  assert.equal(await history(),before+1,target+' must create one undo entry');
  await press('[data-do=undo]:visible');await ready();
  assert.equal(await value(input),initial,target+' undo restores the pre-click value');
  await press('[data-do=redo]:visible');await ready();
  assert.equal(await value(input),expected,target+' redo restores the default')
 }
 try{
  await page.goto(base.origin+(phone?'/?phone':'/'));
  if(phone){
   await press('#collection [data-id=s01]');
   await press('#rail [data-do=tool][data-v=edit]')
  }
  await ready();
  assert.equal(await page.evaluate(()=>S.photo.source),'sample');
  await fill(number('contrast'),17);
  for(const target of [caption('exposure'),number('exposure'),range('exposure')]){
   await fill(number('exposure'),-1.25);
   await checkReset(target,number('exposure'),-1.25,0,target===range('exposure') ? .81 : .5);
   assert.equal(await value(range('exposure')),0);
   assert.equal(await page.evaluate(()=>S.s.exposure??0),0);
   assert.equal(await value(number('contrast')),17,'other adjustments preserved')
  }
  const unchanged=await history();
  await twice(range('exposure'),.21);await ready();
  assert.equal(await history(),unchanged,'already reset range must not add history');
  if(phone)await press('[data-do=phoneGroup][data-v=glow]');
  else await press('#editor [data-sec=glow] summary');
  await fill(number('radius'),82);
  await checkReset(caption('radius'),number('radius'),82,35);
  assert.equal(await value(range('radius')),35);
  await press('#rail [data-do=gradePage]');
  await page.waitForSelector('#gradePage:visible');
  if(phone)await tab('primaries');
  await fill(grade('exposure'),.42);
  await fill(grade('pivot'),.75);
  await checkReset(grade('pivot'),grade('pivot'),.75,.435);
  await fill(grade('contrast'),1.36);
  await checkReset('[data-scrub=contrast]',grade('contrast'),1.36,1);
  assert.equal(await value(grade('exposure')),.42);
  await fill(grade('lift.3'),.15);
  await fill(grade('lift.0'),.23);
  await checkReset('[data-wheel=lift]',grade('lift.0'),.23,0,.75);
  assert.equal(await value(grade('lift.3')),.15,'wheel color reset preserves master');
  await tab('mixer');
  await fill(grade('rgbMix.1'),.25);
  await fill(grade('rgbMix.0'),.15);
  await checkReset('[data-slide="rgbMix.0"]',grade('rgbMix.0'),.15,1,.3);
  assert.equal(await value(grade('rgbMix.1')),.25,'other mixer channels preserved');
  assert.equal(await page.evaluate(()=>S.s.gradeGraph.nodes[0].params.exposure),.42);
  assert.equal(await page.evaluate(()=>S.s.contrast),17);
  if(phone)await tab('nodes');
  const mix='.gcMix input';
  async function keyOutput(expected){
   assert.equal(await value(mix),expected);
   await page.locator(mix).press('ArrowLeft');await ready();
   await checkReset(mix,mix,expected-1,expected,.31)
  }
  await keyOutput(100);
  await press('.gnBar [data-gn=layer]');await ready();
  await press('.gnCard.gnMixer');await ready();
  await keyOutput(50);
  if(!phone){
   await press('.gcTop [data-gc=leave]');
   await page.evaluate(()=>choose('s20',true));
   await page.waitForFunction(()=>!!controls.tempKelvin);await ready();
   const asShot=await page.evaluate(()=>Math.round(S.photo.wb.temp));
   await fill(number('tempKelvin'),8000);
   await checkReset(caption('tempKelvin'),number('tempKelvin'),8000,asShot);
   assert.equal(await page.evaluate(()=>S.s.temp===undefined&&S.s.tempKelvin===undefined),true,'RAW temperature uses original metadata')
  }
  assert.deepEqual(errors,[]);
  console.log(phone?'mobile double tap passed':'desktop double click passed')
 }finally{await page.close()}
}
(async()=>{
 const browser=await chromium.launch({channel:'chrome'});
 try{for(const phone of [false,true])await exercise(browser,phone)}
 finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
