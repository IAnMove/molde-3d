// Public smoke test. Both inputs are built-in procedural examples.
// Run from web/ with CHROME or MOLDE_CHROMIUM pointing to Chromium.
import assert from "node:assert/strict";
import {chromium} from "playwright-core";
import {readFile,mkdir} from "node:fs/promises";
import {resolve,dirname,join} from "node:path";
import {pathToFileURL,fileURLToPath} from "node:url";
import validator from "gltf-validator";

const base=resolve(dirname(fileURLToPath(import.meta.url)),"../..");
const output=resolve(process.env.MOLDE_SMOKE_DIR||join(base,"web/test-results/languages"));
await mkdir(output,{recursive:true});
const browser=await chromium.launch({
  executablePath:process.env.CHROME||process.env.MOLDE_CHROMIUM||"/usr/bin/chromium",
  headless:true,timeout:120_000,args:["--enable-webgl","--use-angle=swiftshader","--enable-unsafe-swiftshader",
    "--disable-background-networking","--disable-extensions","--no-first-run"]
});
const failures=[];
async function check(scene,width,lang){
  const name=(scene?"scene-":"studio-")+width+"-"+lang;
  const page=await browser.newPage({isMobile:scene&&width<600,hasTouch:scene&&width<600,viewport:{width,height:width<600?844:940},offline:true,acceptDownloads:true,
    locale:lang==="es"?"es-ES":"en-US",serviceWorkers:"block"});
  page.setDefaultTimeout(180_000);
  page.on("pageerror",err=>failures.push(err.message));
  page.on("request",r=>{if(/^https?:/.test(r.url()))failures.push(r.url());});
  const snap=state=>page.screenshot({path:join(output,name+"-"+state+".png"),fullPage:true});
  const val=id=>page.inputValue("#"+id);
  const title=sel=>page.locator(sel).textContent();
  const url=pathToFileURL(join(base,"dist",scene?"Molde-Escenas.html":"Molde.html"));
  const language=async(code,which="header")=>{
    await page.selectOption(which+" [data-language]",code);
    assert.equal(await page.locator("html").getAttribute("lang"),code);
  };
  const overflow=async()=>{
    const overflow=await page.evaluate(()=>Math.max(document.documentElement.scrollWidth-innerWidth,
      ...["header","#sceneForm",".tools"].map(sel=>{
        const el=document.querySelector(sel);
        return el&&el.clientWidth?el.scrollWidth-el.clientWidth:0;
      })));
    assert.ok(overflow<=2,name+" overflows by "+overflow+" pixels");
  };
  try{
    await page.goto(url.href);
    if(scene){
      await page.waitForSelector("#importer[open]");
      assert.equal(await title("#openHeading"),lang==="es"?"Reducir un GLB":"Simplify a GLB");
      await language("es","#importer");
      await page.locator("#more").evaluate(n=>n.open=true);
      await page.fill("#percent","7.2");
      await language("en","#importer");
      assert.equal(await val("percent"),"7.2");
      assert.equal(await title("#convert"),"Simplify and compare");
      await snap("settings");await overflow();
      await page.locator("#more").evaluate(n=>n.open=false);
      await page.selectOption("#quality","detail");await page.selectOption("#quality","balanced");
      await page.setInputFiles("#sceneFile",{name:"broken.glb",mimeType:"model/gltf-binary",buffer:Buffer.alloc(32)});
      await page.click("#convert");
      await page.waitForSelector("#convertStatus.error");
      assert.match(await title("#convertStatus"),/complete GLB 2.0/);
      await page.click("#tryExample");
      await page.waitForSelector("#save:enabled");
      await page.locator("#time").evaluate(el=>{el.value=".63";el.dispatchEvent(new Event("input"));});
      assert.equal(await title("#tri0"),"11,208 tris");
      const time=await val("time"),clip=await val("clip");
      await language("es");
      assert.equal(await title("#tri0"),"11.208 tris");
      assert.match(await title("#metrics"),/Esqueleto y clips/);
      await snap("spanish");
      await language("en");
      assert.equal(await val("time"),time);
      assert.equal(await val("clip"),clip);
      assert.equal(await title("#tri0"),"11,208 tris");
      const stats=await title("#metrics");
      for(const field of ["Vertices","Rig and clips","4 bones","2 clips","GLB size","silhouette difference"])
        assert.ok(stats.includes(field),field+" missing");
      await snap("english");await overflow();
      await page.click("#details");
      assert.match(await title("#report"),/Maximum pose error/);
      await page.click("#close");
      // Orbit controls own the canvas touch gestures. Export must stay reachable
      // without trying to scroll over the model or leaving the comparison.
      const assertDownload = async label=>{
        const state=await page.locator("#save").evaluate(button=>{
          const rect=button.getBoundingClientRect();
          return {label:button.innerText.trim(),height:rect.height,
            inView:rect.top>=0&&rect.bottom<=innerHeight&&rect.left>=0&&rect.right<=innerWidth,
            hit:button.contains(document.elementFromPoint(rect.x+rect.width/2,rect.y+rect.height/2))};
        });
        assert.ok(state.inView&&state.hit&&state.height>=44,JSON.stringify(state));
        assert.equal(state.label,label);
      };
      await assertDownload("Download GLB");
      if(width<600){
        await page.locator("#full").tap();
        assert.equal(await page.getAttribute("#full","aria-pressed"),"true");
        await language("es");await assertDownload("Descargar GLB");
        await language("en");
        for(const [w,h] of [[320,474],[360,602],[390,740],[430,806],[844,346]]){
          await page.setViewportSize({width:w,height:h});
          await overflow();await assertDownload("Download GLB");
        }
        await page.setViewportSize({width,height:720});
        await snap("expanded");
      }
      const downloading=page.waitForEvent("download");
      if(width<600)await page.locator("#save").tap();
      else await page.click("#save");
      const file=await downloading,bytes=await readFile(await file.path());
      const report=await validator.validateBytes(new Uint8Array(bytes));
      assert.equal(report.issues.numErrors,0);
      assert.equal(report.info.animationCount,2);
      assert.ok(report.info.totalTriangleCount<11208);
      console.log(name,"11,208 ->",report.info.totalTriangleCount,"triangles");
    }else{
      await page.waitForFunction(()=>document.querySelector("#busy").hidden&&document.querySelectorAll("#results tr").length>1);
      const n=await val("method");
      const rows=await page.locator("#results tr").count();
      await page.fill("#budget","989");
      await language("es");
      assert.equal(await title("#run span"),"Reconstruir");
      await snap("spanish");
      await language("en");
      assert.equal(await title("#run span"),"Rebuild");
      assert.equal(await val("budget"),"989");
      assert.equal(await val("method"),n);
      assert.equal(await page.locator("#results tr").count(),rows);
      assert.match(await title("#results"),/Adaptive Mold/);
      assert.match(await title("#analysis"),/Planar area/);
      await snap("english");await overflow();
      await page.click("#details");
      await page.waitForSelector("#report[open]");
      await snap("report");
      assert.match(await title("#report"),/Quality against original/);
      console.log(name,"language change preserved",rows,"rows and budget");
    }
    assert.deepEqual(failures,[]);
  }catch(e){await snap("failure").catch(()=>{});throw e;}
  finally{await page.close();}
}
try{
  for(const [width,lang] of [[1440,"en"],[390,"es"]])for(const scene of [false,true])await check(scene,width,lang);
}finally{await browser.close();}
