import { chromium } from 'playwright-core';
import { strict as assert } from 'node:assert';
import { pathToFileURL,fileURLToPath } from 'node:url';
import { dirname,join,resolve,basename } from 'node:path';
import { mkdir,readFile,writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { unzipSync,strFromU8 } from 'fflate';
import { serve } from '../serve.mjs';

const root=resolve(dirname(fileURLToPath(import.meta.url)),'../..');
const out=join(root,'out/browser');
await mkdir(out,{recursive:true});
const browserFile=process.env.MOLDE_CHROMIUM||[
  '/usr/bin/chromium','/usr/bin/chromium-browser','/usr/bin/google-chrome',
].find(existsSync);
const timeBudget=Number(process.env.MOLDE_TEST_TIMEOUT_MS||0);
if(!Number.isFinite(timeBudget)||timeBudget<0) throw new Error("MOLDE_TEST_TIMEOUT_MS no válido");
const browser=await chromium.launch({executablePath:browserFile,headless:true,timeout:timeBudget||30000,
  args:['--use-angle=swiftshader','--enable-unsafe-swiftshader','--enable-webgl','--font-render-hinting=none']});
const server=await serve(0);
const address='http://127.0.0.1:'+server.address().port;
const standalone=pathToFileURL(join(root,'dist/Molde.html')).href;
const errors=[],requests=[];
const checkGlb=b=>{
  const v=new DataView(b.buffer,b.byteOffset,b.byteLength);
  assert.equal(v.getUint32(0,true),0x46546c67);
  assert.equal(v.getUint32(8,true),b.byteLength);
  const doc=JSON.parse(strFromU8(b.subarray(20,20+v.getUint32(12,true))));
  assert.ok(doc.meshes.length&&doc.buffers.every(x=>!x.uri));return doc;
};
async function setup(url,width=1440,height=940){
  const page=await browser.newPage({locale:"es-ES",viewport:{width,height},acceptDownloads:true});
  page.setDefaultTimeout(timeBudget||200000);
  page.on('console',e=>{if(e.type()==='error'){errors.push(e.text().slice(0,2000));console.error('console',errors.at(-1));}});
  page.on('pageerror',e=>{errors.push(e.message);console.error('runtime',e);});
  page.on('request',req=>{
    const loc=req.url();
    if(!['data:','blob:','file:'].some(p=>loc.startsWith(p))){
      requests.push(loc);
      if(!loc.startsWith(address+'/')||req.method()!=='GET')errors.push('Solicitud no permitida '+loc);
    }
  });
  await page.goto(url);
  return page;
}
const idle=async page=>{
  await page.waitForFunction(()=>document.querySelector('#busy').hidden||document.querySelector('#message').open,null,{timeout:timeBudget||210000});
  if(await page.isVisible('#message'))throw Error(await page.textContent('#message-text'));
  await page.waitForFunction(()=>document.querySelector('#left canvas').width>8);
};
const shot=async (page,file)=>{
  await page.evaluate(async()=>{await document.fonts.ready;await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));});
  await page.screenshot({path:join(out,file+'.png'),fullPage:true});
};
const save=async (page,label)=>{
  await page.click('#export');
  const promise=page.waitForEvent('download');
  await page.locator('#menu button',{hasText:label}).click();
  const dl=await promise;
  const path=join(out,dl.suggestedFilename());await dl.saveAs(path);
  return readFile(path);
};
const report=async page=>JSON.parse((await save(page,'Informe JSON')).toString());
const verifyFile=async(page,slot,expected,label)=>{
  await page.click('#details');
  await page.click('#verify');
  await idle(page);await page.waitForSelector('#report .audit');
  assert.equal(await page.isVisible('#report .audit.failed'),!expected);
  assert.equal(await page.isVisible('#verify'),false);
  assert.equal(await page.locator('#results tr[data-verified=true].active').count(),1);
  await shot(page,'verify-'+label);
  if(label==='demo'){
    await page.setViewportSize({width:320,height:680});
    assert.ok(await page.locator('#report .audit').evaluate(e=>e.scrollWidth<=e.clientWidth));
    await shot(page,'verify-mobile');
    await page.setViewportSize({width:1440,height:940});
  }
  await page.keyboard.press('Escape');
  const data=await report(page),r=data.trials[slot-1],v=r.verification;
  assert.equal(v.passed,expected);
  assert.equal(v.result.triangles,r.result.triangles);
  assert.equal(v.bytes,r.result_glb_bytes);
  assert.deepEqual(v.protocol,{samples:185317,seed:3265271,resolution:1024,bound_cells:6000000});
  assert.notEqual(v.protocol.seed,r.protocol.seed);
  assert.ok(v.elapsed_ms>0);
  const angle=v.scores.normal_deg.toLocaleString('es-ES',{maximumFractionDigits:2})+'°';
  assert.equal(await page.locator('#results tr.active td').nth(6).textContent(),angle);
  return r;
};
const rows=page=>page.locator('#results tr').count();
async function loadAsset(page,file){
  await page.setInputFiles('#file',file);
  await page.waitForFunction(name=>document.querySelector('#name').textContent===name||document.querySelector('#message').open,basename(file));
  await idle(page);assert.equal(await rows(page),1);
}
async function drag(page,sel){
  const b=await page.locator(sel).boundingBox();
  await page.mouse.move(b.x+b.width*.5,b.y+b.height*.5);await page.mouse.down();
  await page.mouse.move(b.x+b.width*.75,b.y+b.height*.42,{steps:5});await page.mouse.up();
}
try{
  const page=await setup(address);
  await idle(page);
  assert.equal(await rows(page),3);
  assert.match(await page.textContent('#engine'),/WebGL 2/);
  const first=await report(page);
  assert.equal(first.trials[0].result.triangles,576);
  assert.equal(first.trials[1].parameters.budget,576);
  console.log('Demo',first.source.name,first.trials.map(t=>[t.method,t.result.triangles,t.scores.hausdorff_pct]));
  await shot(page,'desktop');
  const input=await save(page,'Resultado GLB');
  checkGlb(input);
  const demoVerified=await verifyFile(page,1,true,'demo');
  assert.deepEqual(demoVerified.scores,first.trials[0].scores);
  assert.equal(demoVerified.verification.scores.envelope.verdict,'within');
  assert.deepEqual(await save(page,'Resultado GLB'),input);
  await page.click('#results [data-slot="2"]');
  await page.waitForSelector('#results [data-slot="2"].active');
  const bad=await verifyFile(page,2,false,'reference');
  assert.equal(bad.verification.geometry_ok,false);
  assert.equal(bad.verification.scores.envelope.verdict,'exceeded');
  await page.click('#results [data-slot="1"]');
  await page.waitForSelector('#results [data-slot="1"].active');
  await page.check('#optimize');
  await page.click('#run');await idle(page);
  const search=(await report(page)).trials[0].search;
  assert.ok(search.accepted&&search.probes.length>=2);
  assert.equal(search.ceiling,1200);
  console.log('Búsqueda en WebAssembly',search.probes.map(q=>[q.budget,q.triangles,q.accepted]));
  await page.click('#details');await shot(page,'search');await page.keyboard.press('Escape');
  await page.uncheck('#optimize');
  await page.click('[data-mode="2"]');
  await drag(page,'#right .lens');
  await shot(page,'wire');
  await page.click('#sync');
  await page.click('#results tr[data-slot="2"]');
  await page.waitForSelector('tr.active[data-slot="2"]');
  await drag(page,'#left .lens');await page.click('#sync');
  await page.click('#reset');
  await page.click('[data-mode="3"]');await page.waitForSelector('#scale');
  await page.waitForTimeout(500);
  await shot(page,'heat');
  await page.click('#orient');await page.locator('#menu button',{hasText:'Mayor error'}).click();
  await page.waitForSelector('.lens.focused');await page.waitForTimeout(300);
  assert.equal(await page.locator('.lens.focused').count(),2);
  await shot(page,'peak');await page.click('#reset');await page.waitForSelector('.lens.focused',{state:'detached'});
  await page.click('#details');await page.waitForSelector('#report[open]');
  await shot(page,'report');await page.keyboard.press('Escape');
  await page.click('#examples');await page.locator('#menu button',{hasText:'Consola'}).click();await idle(page);
  await page.click('[data-mode="1"]');await shot(page,'console');
  await page.click('[data-mode="4"]');await page.waitForTimeout(450);await shot(page,'regions');
  const zip=unzipSync(await save(page,'Cuatro niveles'));
  const all=JSON.parse(strFromU8(zip['informe.json']));
  assert.equal(all.length,4);
  for(const entry of all){checkGlb(zip[entry.file]);assert.equal(entry.matched_to,null);}
  console.log('ZIP',all.map(x=>[x.file,x.result.triangles,x.observed_pass]));
  await page.setInputFiles('#file',{name:'vacio.glb',mimeType:'model/gltf-binary',buffer:Buffer.alloc(10)});
  await page.waitForSelector('#message[open]');assert.match(await page.textContent('#message-text'),/vacío/);
  await page.keyboard.press('Escape');assert.equal(await rows(page),3);
  await page.setInputFiles('#file',{name:'prueba.glb',mimeType:'model/gltf-binary',buffer:input});
  await page.waitForFunction(()=>document.querySelector('#name').textContent==='prueba.glb');
  await idle(page);assert.equal(await rows(page),1);
  await page.selectOption('#method','qem');
  await page.click('#mobile');await page.uncheck('#compare');
  await page.click('#run');await idle(page);assert.equal(await rows(page),2);
  assert.equal((await report(page)).trials[0].method,'qem');
  if(process.env.MOLDE_TEST_GLB){
    const file=resolve(process.env.MOLDE_TEST_GLB);
    await loadAsset(page,file);
    await page.selectOption('#method',process.env.MOLDE_METHOD||'polish');
    await page.click('#mobile');await page.uncheck('#compare');
    const strict=process.env.MOLDE_STRICT==='1';
    if(strict){
      await page.fill('#error','0.3');await page.locator('#error').blur();
      if(process.env.MOLDE_BUDGET){
        await page.fill('#budget',process.env.MOLDE_BUDGET);
        await page.locator('#budget').blur();
      }
      if(process.env.MOLDE_DETAIL) {
        await page.fill('#detail',process.env.MOLDE_DETAIL);
        await page.locator('#detail').blur();
      }
      await page.click('#gear');await page.check('#bound');
      await page.selectOption('#resolution','512');
      await page.keyboard.press('Escape');
    }
    await page.click('#run');await idle(page);
    const r=(await report(page)).trials[0];
    const glb=await save(page,'Resultado GLB');checkGlb(glb);assert.equal(glb.length,r.result_glb_bytes);
    console.log('Real',r.source.name,r.result.triangles,r.observed_pass,r.scores.hausdorff_pct,
      r.scores.silhouette_loss_pct,r.scores.normal_deg,r.reconstruction_ms,r.bake_ms);
    if(strict){
      assert.equal(r.parameters.tolerance_pct,0.3);
      if(process.env.MOLDE_BUDGET)assert.equal(r.parameters.budget,Number(process.env.MOLDE_BUDGET));
      if(process.env.MOLDE_METHOD)assert.equal(r.method,process.env.MOLDE_METHOD);
      if(['orient','align'].includes(r.method))assert.match(r.steps.route,/normales geométricas/);
      if(process.env.MOLDE_DETAIL)assert.equal(r.parameters.detail,Number(process.env.MOLDE_DETAIL)/100);
      assert.equal(r.scores.envelope.verdict,'within');
      assert.equal(r.protocol.resolution,512);
      assert.ok(r.observed_pass);
      const checked=await verifyFile(page,1,true,r.method);
      assert.deepEqual(checked.scores,r.scores);
      assert.deepEqual(await save(page,'Resultado GLB'),glb);
      const v=checked.verification;
      assert.ok(v.geometry_ok&&v.scores.silhouette_loss_pct<=1&&v.scores.normal_deg<=15);
      console.log('GLB reimportado',v.scores.hausdorff_pct,v.scores.silhouette_loss_pct,v.scores.normal_deg);
      await shot(page,'character-'+r.method);
    }
    await shot(page,'character');
    await page.click('[data-mode="3"]');await page.waitForTimeout(800);await shot(page,'character-error');
    await page.click('[data-mode="1"]');
    await page.setViewportSize({width:390,height:844});await shot(page,'character-mobile');
    await page.setViewportSize({width:1440,height:940});
    if(process.env.MOLDE_TEST_LEVELS==='1'&&!strict){
      const pack=unzipSync(await save(page,'Cuatro niveles'));
      const traces=JSON.parse(strFromU8(pack['informe.json']));
      assert.equal(traces.length,4);
      for (const t of traces){
        assert.ok(t.shared_ms>0&&t.observed_pass);
        checkGlb(pack[t.file]);
        if(t.level==='mobile')assert.deepEqual(Buffer.from(pack[t.file]),glb);
      }
      console.log('LOD con colapsos comunes',traces.map(t=>[t.result.triangles,t.shared_ms,t.reconstruction_ms,t.bake_ms]));
    }
  }
  await page.close();
  const mobile=await setup(standalone,390,844);
  await idle(mobile);assert.equal(await rows(mobile),3);
  await shot(mobile,'mobile');
  for(const width of [320,375,430,700,880,930,992,1280]){
    await mobile.setViewportSize({width,height:795});
    const overflow=await mobile.evaluate(()=>document.documentElement.scrollWidth>innerWidth);
    assert.ok(!overflow,'Pantalla desbordada '+width);
    if([320,700,992].includes(width))await shot(mobile,'size-'+width);
  }
  await mobile.close();
  const cpu=await setup(address+'/?cpu=1',1100,800);
  await idle(cpu);assert.equal(await rows(cpu),3);
  assert.match(await cpu.textContent('#engine'),/CPU/);
  await cpu.waitForFunction(()=>document.querySelector('#right canvas').width>300);
  await shot(cpu,'cpu');
  await cpu.click('#run');await cpu.click('#cancel');await idle(cpu);
  assert.equal(await rows(cpu),1);
  await cpu.close();
  assert.deepEqual(errors,[]);
  await writeFile(join(out,'requests.json'),JSON.stringify(requests,null,2));
  console.log('OK · local, autónomo, sin WebGL y tamaños móviles. Peticiones',requests);
} finally{
  await browser.close();server.closeAllConnections();server.close();
}
