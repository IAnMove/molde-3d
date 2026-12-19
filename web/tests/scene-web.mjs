// Comprueba el HTML sin conexión y, opcionalmente, el servidor de galería.
import assert from "node:assert/strict";
import {chromium} from "playwright-core";
import {resolve,join,basename} from "node:path";
import {pathToFileURL} from "node:url";
import {parseArgs} from "node:util";
import {readFile,mkdir,access} from "node:fs/promises";

const {values:v}=parseArgs({options:{
  input:{type:"string",multiple:true},output:{type:"string"},url:{type:"string"},chrome:{type:"string"},
  quick:{type:"boolean"},mobile:{type:"boolean"},isolated:{type:"boolean"},timeout:{type:"string",default:"420000"}
}});
const destination=resolve(v.output);
await mkdir(destination,{recursive:true});
const url=v.url??pathToFileURL(resolve("dist/Molde-Escenas.html")).href;
const offline=url.startsWith("file:");
const chrome=v.chrome??process.env.CHROME??(process.platform==="win32"?"C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe":"/usr/bin/chromium");
const browser=await chromium.launch({executablePath:chrome,headless:true,timeout:120_000,
  args:["--enable-webgl","--use-angle=swiftshader","--enable-unsafe-swiftshader","--disable-background-networking","--disable-extensions","--no-first-run"]});
const files=v.input.map(f=>resolve(f));
const errors=[],requests=[];
const parse=buffer=>{
  assert.equal(buffer.toString("utf8",0,4),"glTF");
  assert.equal(buffer.readUInt32LE(4),2);
  assert.equal(buffer.readUInt32LE(8),buffer.length);
  const bytes=buffer.readUInt32LE(12);
  const doc=JSON.parse(buffer.toString("utf8",20,20+bytes));
  const view=id=>{
    const ref=doc.bufferViews[id],start=28+bytes+(ref.byteOffset||0);
    return buffer.subarray(start,start+ref.byteLength);
  };
  const n=doc.meshes.flatMap(m=>m.primitives).reduce((sum,p)=>sum+doc.accessors[p.indices??p.attributes.POSITION].count/3,0);
  return {doc,view,n};
};
const p=await browser.newPage({locale:"es-ES",viewport:v.mobile?{width:390,height:844}:{width:1460,height:940},
                              deviceScaleFactor:1,offline,acceptDownloads:true});
p.setDefaultTimeout(160_000);
p.on("pageerror",err=>{errors.push(err.message);console.error(err.message);});
p.on("request",r=>{
  if (/^https?:/i.test(r.url()) && (offline||new URL(r.url()).origin!==new URL(url).origin||r.method()!=="GET")) requests.push(r.url());
});
p.on("console",m=>{if(m.type()==="error") console.error(m.text().slice(-400));else if(m.text().startsWith("MOLDE_STAGE")) console.log(m.text());});
await p.addInitScript(()=>{
  const W=window.Worker;
  window.Worker=class extends W{
    constructor(...args){
      super(...args);
      let n=0;
      this.addEventListener("message",e=>{
        const stage=typeof e.data==="string"?e.data:e.data?.error??(e.data?.ready?"motor listo":"resultado");
        if(!stage.startsWith("poses ")||n++%10===0) console.log("MOLDE_STAGE",Math.round(performance.now()),stage);
      });
    }
  };
});
const capture=async name=>p.screenshot({path:join(destination,name+".png")});
const ready=()=>p.waitForFunction(()=>window.testReady||!document.querySelector("#fatal").hidden);
const complete=()=>p.waitForFunction(()=>!document.querySelector("#importer").open ||
  document.querySelector("#convertStatus").classList.contains("error"),null,{polling:200,timeout:Number(v.timeout)});
try{
  await p.goto(url,{waitUntil:"domcontentloaded"});
  await ready();
  assert.ok(await p.evaluate(()=>window.testReady),await p.locator("#fatal").innerText());
  // El mismo HTML puede abrirse en disco o servirse como página autónoma.
  if(v.isolated){
    assert.ok(await p.evaluate(()=>!!window.__sceneWorker));
    await p.context().route(/^https?:/,route=>{requests.push(route.request().url());return route.abort();});
    await p.context().setOffline(true);
  }
  if(!await p.locator("#importer").isVisible())await p.click("#open");
  await capture("abrir");
  if(!v.quick){
    await p.setInputFiles("#sceneFile",{name:"incorrecto.glb",mimeType:"model/gltf-binary",buffer:Buffer.alloc(32)});
    await p.click("#convert");
    await complete();
    assert.match(await p.locator("#convertStatus").innerText(),/GLB/);
    await p.setInputFiles("#sceneFile",files[0]);
    await p.selectOption("#quality","detail");
    await p.locator("#more").evaluate(n=>n.open=true);
    assert.equal(await p.inputValue("#restLimit"),"0.23");
    assert.equal(await p.inputValue("#uvLimit"),"1.5");
    await p.selectOption("#quality","distant");
    assert.equal(await p.inputValue("#percent"),"2.5");
    assert.equal(await p.inputValue("#uvLimit"),"5");
    await p.selectOption("#quality","balanced");
    assert.equal(await p.inputValue("#uvLimit"),"2.25");
    assert.equal(await p.inputValue("#checkMotion"),"8");
    await p.selectOption("#checkMotion","2");
    assert.equal(await p.inputValue("#checkMotion"),"2");
    await p.selectOption("#checkMotion","8");
    await capture("opciones");
    await p.click("#convert");
    await p.click("#cancelWork");
    assert.match(await p.locator("#convertStatus").innerText(),/cancelado/);
  }
  for(const [i,input] of files.entries()){
    if(i)await p.click("#open");
    await p.setInputFiles("#sceneFile",input);
    const src=parse(await readFile(input));
    // Debe mantenerse utilizable con modelos locales.
    if(!src.doc.skins?.length){
      await p.locator("#more").evaluate(n=>n.open=true);
      await p.check("#mend");
    }
    await p.click("#convert");
    await complete();
    assert.ok(!await p.locator("#importer").isVisible(),await p.locator("#convertStatus").textContent());
    await p.waitForFunction(()=>!document.querySelector("#save").disabled || !document.querySelector("#message").hidden&&
      !document.querySelector("#message").textContent.includes("Abriendo"));
    assert.ok(await p.locator("#save").isEnabled(),await p.locator("#message").textContent());
    if(src.doc.animations?.length){
      assert.equal(await p.locator("#clip option").count(),src.doc.animations.length);
      await p.selectOption("#clip",{index:0});
      await p.locator("#time").evaluate(n=>{n.value=String(Number(n.max)*.47);n.dispatchEvent(new Event("input"));});
    }
    await p.waitForTimeout(600);
    if(!v.mobile&&offline)assert.ok((await p.locator("#stage").boundingBox()).height>400);
    await capture("comparar-"+i);
    await p.click("#details");
    const text=await p.locator("#report").innerText();
    if(src.doc.skins?.length)assert.match(text,/Claves y 7 poses intermedias/);
    await capture("datos-"+i);
    await p.click("#close");
    const dstPath=join(destination,basename(input));
    const downloading=p.waitForEvent("download");
    await p.click("#save");
    const download=await downloading;
    if(await access(dstPath).then(()=>true).catch(()=>false))throw new Error("Salida ya existente "+dstPath);
    await download.saveAs(dstPath);
    const dst=parse(await readFile(dstPath));
    if(src.n>2500)assert.ok(dst.n<src.n,"Se esperaba una reducción de la muestra");
    for(const k of ["skins","animations","materials","nodes","scene","scenes","textures"]){
      assert.deepEqual(src.doc[k],dst.doc[k]);
    }
    for(const [i,img] of (src.doc.images??[]).entries()){
      if(img.bufferView!=null)assert.ok(src.view(img.bufferView).equals(dst.view(dst.doc.images[i].bufferView)));
    }
    console.log(basename(input),src.n,"->",dst.n,"clips",src.doc.animations?.length??0);
  }
  assert.deepEqual(requests,[]);
  assert.deepEqual(errors,[]);
  console.log(offline||v.isolated?"HTML sin conexión verificado":"Galería local verificada");
}catch(error){
  await capture("error").catch(()=>{});
  console.error("Estado",await p.locator("#convertStatus").textContent({timeout:2000}).catch(()=>""));
  throw error;
}finally{await browser.close();}
