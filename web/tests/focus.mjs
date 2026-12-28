// Exercise selection, cancellation, input replacement, the real Rust worker
// and a downloaded animation with no external models or network requests.
import assert from "node:assert/strict";
import {chromium} from "playwright-core";
import validator from "gltf-validator";
import {readFile,mkdir} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import {makeExample} from "../gallery/example.js";
const output=fileURLToPath(new URL("../test-results/focus/",import.meta.url));
await mkdir(output,{recursive:true});
const html=await readFile(new URL("../../dist/Molde-Escenas.html",import.meta.url));
const file=makeExample();
const input={name:file.name,mimeType:file.type,buffer:Buffer.from(await file.arrayBuffer())};
const browser=await chromium.launch({
  executablePath:process.env.CHROME||"/usr/bin/chromium",headless:true,timeout:180000,
  args:["--enable-webgl","--use-angle=swiftshader","--enable-unsafe-swiftshader","--disable-background-networking"]
});
try {
  for(const mobile of [true,false]){
    const lang=mobile?"es":"en";
    const p=await browser.newPage({offline:true,viewport:{width:mobile?390:1120,height:mobile?844:840},
      hasTouch:mobile,isMobile:mobile,locale:lang,acceptDownloads:true});
    const errors=[];
    p.on("pageerror",error=>{console.error(error);errors.push(error.message);});
    p.on("console",m=>{if(m.type()==="error")console.error(m.text().slice(0,350));});
    p.setDefaultTimeout(90000);
    await p.route("https://offline.test/",route=>route.fulfill({contentType:"text/html; charset=utf-8",body:html}));
    await p.addInitScript(()=>{
      window.Worker=class extends window.Worker{
        constructor(...args){super(...args);this.addEventListener("message",e=>{
          if(e.data?.report)window.testSummary=e.data.report;
        })}
      };
    });
    await p.goto("https://offline.test/",{waitUntil:"domcontentloaded"});
    await p.waitForSelector("#importer[open]");
    assert.ok(!await p.isVisible("#focusSection"));
    await p.setInputFiles("#sceneFile",input);
    const pick=async()=>{
      await p.click("#focusSection summary");
      await p.waitForSelector("#focusPanel canvas");
      await p.waitForSelector("#focusRadius:enabled");
      const canvas=p.locator("#focusPanel canvas");
      const bounds=await canvas.boundingBox(),panel=await p.locator("#focusPanel").boundingBox();
      assert.ok(panel.height>=190 && bounds.y>=panel.y-1 && bounds.y+bounds.height<=panel.y+panel.height+1);
      if(mobile)await canvas.tap();else await canvas.click();
      await p.waitForSelector("#focusClear:visible",{timeout:12000});
    };
    await pick();
    await p.locator("#focusRadius").evaluate(el=>{el.value="14";el.dispatchEvent(new Event("input"));});
    assert.match(await p.innerText("#focusBadge"),/14%/);
    await p.click("#focusReset");
    await p.locator("#focusSection").screenshot({path:output+lang+".png"});
    await p.click("#focusClear");
    assert.ok(!await p.isVisible("#focusBadge"));
    await p.click("#focusPanel canvas");
    assert.ok(await p.isVisible("#focusBadge"));
    await p.setInputFiles("#sceneFile",{...input,name:"Second.glb"});
    assert.ok(!await p.isVisible("#focusBadge"));
    assert.equal(await p.inputValue("#focusRadius"),"8");
    await pick();
    await p.click("#focusSection summary");
    await p.waitForSelector("#focusPanel canvas",{state:"detached"});
    assert.ok(await p.isVisible("#focusBadge"));
    await p.click("#convert");
    await p.waitForFunction(()=>window.testSummary||document.querySelector("#convertStatus.error"));
    const r=await p.evaluate(()=>window.testSummary);
    assert.ok(r?.verified,await p.locator("#convertStatus").innerText());
    assert.equal(r.config.focus.radius_pct,8);
    assert.equal(r.config.focus.mesh,0);
    assert.ok(Number.isInteger(r.config.focus.vertex));
    assert.equal(r.clips.length,2);
    assert.equal(r.motion_checks.at(-1).exceeded,0);
    await p.waitForSelector("#save:not([disabled])");
    const saving=p.waitForEvent("download");
    await p.click("#save");
    const download=await saving;
    const glb=await readFile(await download.path());
    const check=await validator.validateBytes(glb,{maxIssues:0});
    assert.equal(check.issues.numErrors,0);
    assert.equal(check.info.totalTriangleCount,r.triangles_out);
    await p.click("#details");
    assert.ok((await p.innerText("#report")).includes(mobile?"Zona prioritaria":"Priority region"));
    assert.deepEqual(errors,[]);
    console.log(lang,r.config.focus,r.triangles_in,r.triangles_out,r.clips.length);
    await p.close();
  }
}finally{await browser.close()}
