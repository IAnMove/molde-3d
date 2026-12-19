// HTML autónomo con WebAssembly, el comparador y sus fuentes. No contiene modelos.
import {build} from "esbuild";
import {createHash} from "node:crypto";
import {readFile,mkdir,writeFile} from "node:fs/promises";
import {dirname,join,resolve} from "node:path";
import {fileURLToPath} from "node:url";
const here=dirname(fileURLToPath(import.meta.url));
const dest=resolve(here,"../../dist");
const file=async name=>readFile(join(here,name),"utf8");
async function bundle(name){
  const options={entryPoints:[join(here,name)],platform:"browser",format:"iife",target:"es2022",
      bundle:true,write:false,minify:true,legalComments:"inline",define:{"import.meta.url":"self.location.href"}};
  return (await build(options)).outputFiles[0].text;
}
const [app,worker,wasm,page,css,local,font,credits]=await Promise.all([
  bundle("app.js"),bundle("reduce.js"),readFile(join(here,"../pkg/molde_web_bg.wasm")),
  file("index.html"),file("ui.css"),Promise.all([file("local.css"),file("recovery.css")]).then(css=>css.join("\n")),
  readFile(join(here,"../node_modules/@fontsource-variable/manrope/files/manrope-latin-wght-normal.woff2")),
  readFile(join(dest,"LICENCIAS.txt"),"utf8").catch(()=>"")
]);
const source="self.__wasm="+JSON.stringify(wasm.toString("base64"))+";"+worker;
const script="window.__sceneWorker="+JSON.stringify(source)+";\n"+app;
const notices=credits?"<details class=\"credits\"><summary>Avisos de terceros</summary><pre>"+
  credits.replaceAll("&","&amp;").replaceAll("<","&lt;").replaceAll(">","&gt;")+"</pre></details>":"";
// En el HTML autónomo el único script autorizado es el paquete que acabamos de crear.
// La carga de los modelos sólo necesita bytes en memoria, también al usar https.
const inline=script.replace(/<\/script/gi,"<\\/script").replace(/\r\n?/g,"\n");
const sha=createHash("sha256").update(inline).digest("base64");
const policy="default-src 'none'; script-src 'sha256-"+sha+"' 'wasm-unsafe-eval'; worker-src blob:; style-src 'unsafe-inline'; font-src data:; img-src data: blob:; connect-src data: blob:; base-uri 'none'; form-action 'none'";
const html=page.replace('<meta charset="utf-8"/>','<meta charset="utf-8"/><meta http-equiv="Content-Security-Policy" content="'+policy+'"/>')
  .replace('<link rel="stylesheet" href="/ui.css"/>',()=>"<style>"+css.replace("/font.woff2","data:font/woff2;base64,"+font.toString("base64"))+local+"</style>")
  .replace('<script type="module" src="/app.js"></script>',"")
  .replace("</form>",()=>notices+"</form>")
  .replace("</body>",()=>"<script>"+inline+"</script>\n</body>");
await mkdir(dest,{recursive:true});
await writeFile(join(dest,"Molde-Escenas.html"),html);
console.log("Comparador de escenas y simplificador autónomo · "+(Buffer.byteLength(html)/1e6).toFixed(2)+" MB");
