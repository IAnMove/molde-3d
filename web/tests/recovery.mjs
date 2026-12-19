// Exercise a real GLB round trip over an isolated local origin with no uploads.
// Build the self-contained editor first, then run node web/tests/recovery.mjs.
import {createServer} from "node:http";
import {readFile} from "node:fs/promises";
import assert from "node:assert/strict";
import {chromium} from "playwright-core";
import validator from "gltf-validator";
import {makeExample} from "../gallery/example.js";

const source=Buffer.from(await makeExample().arrayBuffer());
const html=await readFile(new URL("../../dist/Molde-Escenas.html",import.meta.url));
const server=createServer((req,res)=>{
  if(req.method!=="GET"||!req.url.startsWith("/editor/"))return res.writeHead(404).end();
  res.setHeader("Content-Type","text/html; charset=utf-8");
  res.end(html);
});
await new Promise(resolve=>server.listen(0,"127.0.0.1",resolve));
const origin="http://127.0.0.1:"+server.address().port;
const url=origin+"/editor/?lang=en";
const browser=await chromium.launch({
  executablePath:process.env.CHROME||process.env.MOLDE_CHROMIUM||"/usr/bin/chromium",
  headless:true,timeout:120_000,args:["--enable-webgl","--use-angle=swiftshader",
    "--enable-unsafe-swiftshader","--disable-background-networking","--disable-extensions"]
});
const context=await browser.newContext({hasTouch:true,isMobile:true,viewport:{width:360,height:720},
  acceptDownloads:true,serviceWorkers:"block"});
context.setDefaultTimeout(55_000);
const errors=[];
context.on("page",p=>p.on("pageerror",e=>errors.push(e.message)));
context.on("request",r=>{
  if (/^https?:/.test(r.url())&&(r.method()!=="GET"||new URL(r.url()).origin!==origin))errors.push(r.url());
});
const saved="#lastResult .lastSave";
async function bytes(page,sel){
  const [file]=await Promise.all([page.waitForEvent("download"),page.locator(sel).tap()]);
  return readFile(await file.path());
}
async function convert(page,name){
  await page.setInputFiles("#sceneFile",{name,mimeType:"model/gltf-binary",buffer:source});
  await page.locator("#convert").tap();
  await page.waitForSelector("#save:enabled");
}
try{
  let page=await context.newPage();
  await page.goto(url);
  assert.ok(await page.isChecked("#rememberOutput"));
  await context.setOffline(true);
  await convert(page,"My model.glb");
  assert.match(await page.innerText("#saveState"),/Saved in this browser/);
  const output=await bytes(page,"#save");
  const check=await validator.validateBytes(output);
  assert.equal(check.issues.numErrors,0);
  assert.equal(check.info.animationCount,2);
  assert.equal(check.info.totalTriangleCount,3242);
  await context.setOffline(false);
  await page.reload();
  await page.waitForSelector(saved);
  assert.equal(await page.getAttribute(saved,"download"),"My model-molde.glb");
  assert.deepEqual(await bytes(page,saved),output);
  await page.selectOption("#importer [data-language]","es");
  assert.equal(await page.innerText(saved),"Descargar GLB");
  await page.locator(".lastView").tap();
  await page.waitForSelector("body.restored #save:enabled");
  assert.equal(await page.isVisible(".tag.before"),false);
  assert.equal(await page.isVisible("#views"),false);
  assert.equal(await page.locator("#clip option").count(),2);
  assert.equal(await page.isVisible("#message"),false);
  assert.deepEqual(await bytes(page,"#save"),output);
  await page.locator("#details").tap();
  assert.match(await page.innerText("#report"),/11.208 → 3.242/);
  await page.locator("#close").tap();
  console.log("Reload and 3D preview kept all",output.length,"bytes, 3,242 triangles and 2 clips");
  await page.close();
  page=await context.newPage();
  await page.goto(url);
  await page.waitForSelector(saved);
  await page.setInputFiles("#sceneFile",{name:"bad.glb",mimeType:"model/gltf-binary",buffer:Buffer.alloc(32)});
  await page.locator("#convert").tap();
  await page.waitForSelector("#convertStatus.error");
  assert.deepEqual(await bytes(page,saved),output);
  await page.locator("#tryExample").tap();
  await page.waitForSelector("#save:enabled");
  assert.match(await page.innerText("#saveState"),/demo kept/);
  await page.reload();
  assert.equal(await page.getAttribute(saved,"download"),"My model-molde.glb");
  await page.evaluate(()=>{
    IDBObjectStore.prototype.put=function(){throw new DOMException("Test limit","QuotaExceededError");};
  });
  await convert(page,"No space.glb");
  assert.match(await page.innerText("#saveState.warning"),/Download the GLB/);
  assert.deepEqual(await bytes(page,"#save"),output);
  await page.reload();
  await page.waitForSelector(saved);
  assert.equal(await page.getAttribute(saved,"download"),"My model-molde.glb");
  const fallback=await context.newPage();
  await fallback.addInitScript(()=>{
    const original=HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext=function(type,...args){
      return type.startsWith("webgl")?null:original.call(this,type,...args);
    };
  });
  await fallback.goto(url);
  await fallback.waitForSelector("#fatal .lastSave");
  assert.equal(await fallback.locator("#fatal .lastView").count(),0);
  assert.deepEqual(await bytes(fallback,"#fatal .lastSave"),output);
  await fallback.close();
  console.log("The saved GLB downloads even if WebGL fails to initialize");
  // Exercise the same URL used by the landing page to open the saved model.
  const key=await page.evaluate(()=>new Promise((resolve,reject)=>{
    const req=indexedDB.open("molde.results");
    req.onsuccess=()=>{
      const db=req.result;
      const read=db.transaction("outputs").objectStore("outputs").get("last");
      read.onsuccess=()=>{db.close();resolve(read.result.id);};
      read.onerror=reject;
    };
    req.onerror=reject;
  }));
  const linked=await context.newPage();
  await linked.goto(url+"#result-"+key);
  await linked.waitForSelector("body.restored #save:enabled");
  assert.equal(await linked.isVisible("#message"),false);
  assert.deepEqual(await bytes(linked,"#save"),output);
  await linked.close();
  await page.uncheck("#rememberOutput");
  await convert(page,"Just this tab.glb");
  await page.reload();
  await page.waitForSelector(saved);
  assert.equal(await page.isChecked("#rememberOutput"),false);
  assert.equal(await page.getAttribute(saved,"download"),"My model-molde.glb");
  await page.check("#rememberOutput");
  const second=await context.newPage();
  await second.goto(url);
  await second.waitForSelector(saved);
  await convert(page,"Second.glb");
  await second.locator('.lastSave[download="Second-molde.glb"]').waitFor();
  await page.reload();
  await page.waitForSelector(saved);
  const contents=await page.evaluate(async()=>{
    const db=await new Promise((ok,fail)=>{
      const req=indexedDB.open("molde.results");
      req.onsuccess=()=>ok(req.result);req.onerror=fail;
    });
    const data=await new Promise((ok,fail)=>{
      const req=db.transaction("outputs").objectStore("outputs").getAll();
      req.onsuccess=()=>ok(req.result);req.onerror=fail;
    });
    db.close();
    return data.map(r=>[r.summary.file,r.glb.size,Object.hasOwn(r.summary,"local"),
      Object.hasOwn(r.summary,"parts"),Object.hasOwn(r,"source")]);
  });
  assert.deepEqual(contents,[["Second.glb",output.length,false,false,false]]);
  page.once("dialog",d=>d.dismiss());
  await page.locator(".lastDelete").tap();
  assert.ok(await page.isVisible(saved));
  page.once("dialog",d=>d.accept());
  await page.locator(".lastDelete").tap();
  await page.locator("#lastResult").waitFor({state:"hidden"});
  await second.locator("#lastResult").waitFor({state:"hidden"});
  await page.reload();
  await page.waitForSelector("#sceneFile");
  await page.waitForTimeout(200);
  assert.equal(await page.isVisible(saved),false);
  await second.close();
  console.log("Invalid input, demo, quota, opt-out, replacement, second tab and deletion passed");
  await page.addInitScript(()=>Object.defineProperty(window,"indexedDB",{get(){
    throw new DOMException("Storage blocked","SecurityError");
  }}));
  await page.goto(url);
  await convert(page,"Blocked.glb");
  assert.match(await page.innerText("#saveState.warning"),/Download the GLB/);
  assert.deepEqual(await bytes(page,"#save"),output);
  assert.deepEqual(errors,[]);
  console.log("Download still works with blocked storage");
}finally{
  await context.close();
  await browser.close();
  server.close();
}
