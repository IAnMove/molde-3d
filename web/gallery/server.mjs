// Galería GLB de solo lectura y solo en loopback. No expone directorios.
import { createServer } from "node:http";
import { readFile, realpath, stat } from "node:fs/promises";
import { resolve, join, relative, isAbsolute, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { createHash } from "node:crypto";
import { build } from "esbuild";

const { values }=parseArgs({options:{
  source:{type:"string"}, batch:{type:"string"},port:{type:"string",default:"4174"},
  review:{type:"string"},title:{type:"string",default:"Sala de modelos"},
  alternate:{type:"string"},alternatePort:{type:"string"},alternateTitle:{type:"string"}
}});
const port=Number(values.port);
if (!values.source || !values.batch || !Number.isInteger(port) || port<1024 || port>65535)
  throw new Error("Indica --source dir --batch dir [--review dir] [--port 4174]");
const here=dirname(fileURLToPath(import.meta.url));
const [source,batch]=await Promise.all([realpath(values.source),realpath(values.batch)]);
const review=resolve(values.review??join(batch,"review"));
const assets=await realpath(join(batch,"assets"));
const report=JSON.parse(await readFile(join(batch,"manifest.json"),"utf8"));
if (report.errors || !report.done || report.n!==report.done || report.rows.some(r=>!r.verified))
  throw new Error("Este lote está incompleto. Corrige los errores antes de compararlo.");
const optional=async path=>readFile(path,"utf8").then(JSON.parse).catch(()=>null);
const evaluation=await optional(join(review,"review.json"));
const info=await optional(join(review,"evidence.json"));
const wasm=await readFile(join(here,"../pkg/molde_web_bg.wasm")).catch(()=>null);
let alternate=null;
if(values.alternate||values.alternatePort||values.alternateTitle){
  const peer=Number(values.alternatePort);
  if(!values.alternate||!values.alternateTitle?.trim()||!Number.isInteger(peer)||peer===port||peer<1024||peer>65535)
    throw new Error("Indica --alternate lote --alternatePort puerto --alternateTitle nombre.");
  const data=JSON.parse(await readFile(join(await realpath(values.alternate),"manifest.json"),"utf8"));
  const verified=new Map(data.rows.map(row=>[row.file,row]));
  if(data.errors||data.done!==report.n||data.done!==data.n||verified.size!==report.n||
      !report.rows.every(r=>verified.get(r.file)?.verified&&verified.get(r.file).original_sha256===r.original_sha256))
    throw new Error("La otra selección debe usar los mismos originales y estar verificada.");
  alternate={title:values.alternateTitle,port:peer,rows:verified};
}
const rows=report.rows.map((row,id)=>{
  const prior=evaluation?.[row.file];
  const checked=prior?.sha===row.result_sha256 && prior.original===row.original_sha256 ? prior : null;
  const e=info?.[row.file];
  const evidence=e?.sha===row.result_sha256 && e.original===row.original_sha256 ? e : null;
  const peer=alternate?.rows.get(row.file);
  const other=peer?{port:alternate.port,label:alternate.title,triangles:peer.triangles_out,
    identical:peer.result_sha256===row.result_sha256}:null;
  return {...row,id,review:checked,evidence,other,thumb:!!checked?.image,
    flat_normals:!!evidence?.constraints?.flat_normals,
    footprint_supports:evidence?.constraints?.footprint_supports??0,
    pinned_vertices:evidence?.constraints?.pinned_vertices??0};
});
const manifest=Buffer.from(JSON.stringify({title:values.title,options:report.options,rows,totals:report.totals,local:!!wasm}));
const pub=new Map();
const add=(url,type,data)=>pub.set(url,[type,data]);
const js=await build({entryPoints:[join(here,"app.js")],platform:"browser",format:"esm",target:"es2022",
  bundle:true,write:false,minify:true,legalComments:"inline"});
add("/app.js","application/javascript; charset=utf-8",js.outputFiles[0].contents);
add("/","text/html; charset=utf-8",await readFile(join(here,"index.html")));
add("/ui.css","text/css",Buffer.concat(await Promise.all(["ui.css","local.css","recovery.css"].map(name=>readFile(join(here,name))))));
add("/font.woff2","font/woff2",await readFile(join(here,"../node_modules/@fontsource-variable/manrope/files/manrope-latin-wght-normal.woff2")));
add("/manifest.json","application/json",manifest);
if(wasm){
  const worker=await build({entryPoints:[join(here,"reduce.js")],platform:"browser",format:"iife",target:"es2022",
    bundle:true,write:false,minify:true,legalComments:"inline",define:{"import.meta.url":"self.location.href"}});
  add("/motor.js","application/javascript; charset=utf-8",worker.outputFiles[0].contents);
  add("/motor.wasm","application/wasm",wasm);
}
const digest=buf=>createHash("sha256").update(buf).digest("hex");
async function safeFile(folder,name,sha){
  const file=await realpath(join(folder,name));
  const rel=relative(folder,file);
  if (!rel || rel.startsWith("..") || isAbsolute(rel) || !(await stat(file)).isFile()) throw new Error("ruta");
  const content=await readFile(file);
  if (sha && digest(content)!==sha) throw new Error("huella");
  return content;
}
const allowedHosts=["127.0.0.1:"+port,"localhost:"+port];
const server=createServer(async (req,res)=>{
  res.setHeader("X-Content-Type-Options","nosniff");
  res.setHeader("Cross-Origin-Resource-Policy","same-origin");
  res.setHeader("Cache-Control","private, no-store");
  res.setHeader("Content-Security-Policy","default-src 'self'; connect-src 'self' blob: data:; img-src 'self' blob: data:; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; style-src 'self' 'unsafe-inline'");
  const rejected=(code=404)=>{res.statusCode=code;res.end();};
  if (!allowedHosts.includes(req.headers.host) || (req.headers.origin && req.headers.origin!=="http://"+req.headers.host) ||
      req.headers["sec-fetch-site"]==="cross-site" && req.headers["sec-fetch-mode"]!=="navigate") return rejected(403);
  if (req.method!=="GET" && req.method!=="HEAD") return rejected(405);
  const path=req.url.split("?")[0];
  let [type,body]=pub.get(path)??[];
  try{
    if (!body) {
      const match=/^\/(source|result|thumb)\/(0|[1-9]\d*)$/.exec(path);
      if(!match) return rejected();
      const [,kind,id]=match, row=rows[Number(id)];
      if(!row) return rejected();
      if(kind==="thumb"){
        if (!row.thumb) return rejected();
        body=await safeFile(review,join("thumbs",row.result_sha256+".webp"),row.review?.thumbSha);
        type="image/webp";
        res.setHeader("Cache-Control","private, max-age=120");
      }else{
        const before=kind==="source";
        body=await safeFile(before?source:assets,row.file,before?row.original_sha256:row.result_sha256);
        type="model/gltf-binary";
      }
    }
    res.writeHead(200,{"Content-Type":type,"Content-Length":body.length});
    res.end(req.method==="HEAD"?undefined:body);
  }catch(error){
    if (error.message==="huella") return rejected(409);
    rejected();
  }
});
server.listen(port,"127.0.0.1",()=>console.log("Galería local http://127.0.0.1:"+port+"/  ·  "+rows.length+" archivos"));
