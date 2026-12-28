// Offline test of the actual worker and the downloaded GLB. No external fixtures.
import assert from "node:assert/strict";
import {chromium} from "playwright-core";
import validator from "gltf-validator";
import {readFile,mkdir} from "node:fs/promises";
import {fileURLToPath,pathToFileURL} from "node:url";
import {resolve,dirname,join} from "node:path";
const base=resolve(dirname(fileURLToPath(import.meta.url)),"../..");
const editor=pathToFileURL(join(base,"dist/Molde-Escenas.html")).href;
const out=join(base,"web/test-results/auto");
await mkdir(out,{recursive:true});
const browser=await chromium.launch({
  executablePath:process.env.CHROME||"/usr/bin/chromium",headless:true,timeout:180000,
  args:["--enable-webgl","--use-angle=swiftshader","--enable-unsafe-swiftshader","--disable-background-networking"]
});
try {
  for(const lang of ["en","es"]){
    const mobile=lang==="en";
    const p=await browser.newPage({offline:true,viewport:{width:mobile?390:1280,height:mobile?844:800},
      hasTouch:mobile,isMobile:mobile,locale:mobile?"en-GB":"es-MX",acceptDownloads:true});
    const errors=[];
    p.on("pageerror",err=>errors.push(err.message));
    p.on("request",r=>{if(/^https?:/.test(r.url()))errors.push(r.url())});
    p.setDefaultTimeout(180000);
    await p.addInitScript(()=>{
      window.Worker=class extends window.Worker{
        constructor(...args){super(...args);this.addEventListener("message",e=>{
          if(e.data?.report)window.testSummary=e.data.report;
        })}
      };
    });
    await p.goto(editor);
    await p.waitForSelector("#importer[open]");
    assert.equal(await p.locator("html").getAttribute("lang"),lang);
    const val=id=>p.inputValue("#"+id);
    const quality=key=>p.selectOption("#quality",key);
    assert.equal(await val("quality"),"balanced");
    await p.locator("#more").evaluate(el=>el.open=true);
    await quality("auto");
    assert.equal(await val("uvLimit"),"2.25");
    assert.equal(await val("textureLimit"),"");
    assert.ok(!await p.isVisible("#percent"));
    await quality("near");
    assert.equal(await val("screenSize"),"768");
    assert.ok(await p.isChecked("#smoothMissing"));
    await quality("mobile");
    assert.equal(await val("textureLimit"),"1024");
    assert.equal(await val("uvLimit"),"2.25");
    await quality("balanced");
    assert.ok(await p.isVisible("#percent"));
    assert.equal(await val("textureLimit"),"");
    assert.ok(!await p.isChecked("#smoothMissing"));
    await quality(mobile?"mobile":"near");
    await p.locator("#more").evaluate(el=>el.open=false);
    await p.screenshot({path:join(out,lang+"-setup.png")});
    const input=process.env.MOLDE_TEST_GLB;
    if(input){
      await p.setInputFiles("#sceneFile",input);
      await p.click("#convert");
    }else await p.click("#tryExample");
    await p.waitForFunction(()=>window.testSummary||document.querySelector("#convertStatus.error"),null,{timeout:480000});
    const r=await p.evaluate(()=>window.testSummary);
    assert.ok(r?.verified,await p.locator("#convertStatus").innerText());
    assert.equal(r.config.auto,true);
    assert.equal(r.config.uv_seam,2.25);
    assert.equal(r.config.texture_limit,mobile?1024:null);
    assert.equal(r.config.smooth_missing,!mobile);
    assert.ok(Math.abs(r.config.error-(mobile?0.4:100/768))<1e-10);
    if(!input){assert.equal(r.clips.length,2);assert.equal(r.motion_checks.at(-1).exceeded,0)}
    await p.waitForSelector("#save:not([disabled])");
    const box=await p.locator("#save").boundingBox();
    assert.ok(box.y>=0&&box.y+box.height<=p.viewportSize().height);
    const saving=p.waitForEvent("download");
    await p.click("#save");
    const download=await saving;
    const glb=await readFile(await download.path());
    assert.equal(glb.length,r.bytes_out);
    const check=await validator.validateBytes(glb,{maxIssues:0});
    assert.equal(check.issues.numErrors,0);
    assert.equal(check.info.totalTriangleCount,r.triangles_out);
    await p.screenshot({path:join(out,lang+"-result.png")});
    await p.click("#details");
    const text=await p.innerText("#report");
    assert.ok(text.includes(mobile?"Automatic search":"Búsqueda automática"));
    assert.deepEqual(errors,[]);
    console.log(lang,r.triangles_in,r.triangles_out,r.bytes_out,r.resized_images.length,r.pruned_accessors);
    await p.close();
  }
}finally{await browser.close()}
