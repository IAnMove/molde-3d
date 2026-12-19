// Sirve solamente los recursos de la aplicación. Sin carga ni almacenamiento de modelos.
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';
import { existsSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { join,dirname } from 'node:path';
const here=dirname(fileURLToPath(import.meta.url));
const base=existsSync(join(here,'index.html'))?here:join(here,'../dist/web');
const types={'index.html':'text/html; charset=utf-8','worker.js':'text/javascript; charset=utf-8',
  'app.js':'text/javascript; charset=utf-8','molde_web_bg.wasm':'application/wasm'};
export function serve(port=4173,host='127.0.0.1'){
  const files=new Map(Object.entries(types).map(([name,type])=>['/'+name,{type,source:join(base,name)}]));
  const server=createServer(async (req,res)=>{
    const path=req.url.split('?')[0];
    const file=files.get(path==='/'?'/index.html':path);
    if(!['GET','HEAD'].includes(req.method)||!file){res.writeHead(404);res.end();return;}
    // Servir la compilación presente en disco, también después de actualizar
    // el módulo de Rust. La ruta solo puede proceder del listado de arriba.
    let data;
    try { data=await readFile(file.source); }
    catch { res.writeHead(503,{'Cache-Control':'no-store'});res.end();return; }
    res.writeHead(200,{'Content-Type':file.type,'Content-Length':data.length,'X-Content-Type-Options':'nosniff',
      'Cache-Control':'no-cache','Referrer-Policy':'no-referrer',
      'Content-Security-Policy':"default-src 'self'; connect-src 'self' blob: data:; img-src 'self' blob: data:; font-src data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'"});
    res.end(req.method==='HEAD'?undefined:data);
  });
  return new Promise((resolve,reject)=>{
    server.once('error',reject);server.listen(port,host,()=>resolve(server));
  });
}
if (process.argv[1]===fileURLToPath(import.meta.url)){
  const server=await serve(Number(process.argv[2]||4173),process.argv[3]||'127.0.0.1');
  console.log('Molde · http://'+server.address().address+':'+server.address().port+'/');
}
