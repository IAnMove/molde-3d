import { strict as assert } from 'node:assert';
import { copyFile, mkdir, writeFile } from 'node:fs/promises';

// Directorio de ensayo aislado. No se toca ninguna compilación de dist.
const dir=new URL('../../out/server-check/',import.meta.url);
await mkdir(dir,{recursive:true});
const script=new URL('serve.mjs',dir);
await copyFile(new URL('../serve.mjs',import.meta.url),script);
await writeFile(new URL('index.html',dir),'Molde');
const modulePath=new URL('molde_web_bg.wasm',dir);
await writeFile(modulePath,'v1');
const {serve}=await import(script.href);
const server=await serve(0);
try {
  const url='http://127.0.0.1:'+server.address().port+'/';
  const bytes=()=>fetch(url+'molde_web_bg.wasm').then(r=>r.text());
  assert.equal(await (await fetch(url+'?cpu=1')).text(),'Molde');
  assert.equal(await bytes(),'v1');
  await writeFile(modulePath,'v2.1');
  assert.equal(await bytes(),'v2.1');
  const head=await fetch(url+'molde_web_bg.wasm',{method:'HEAD'});
  assert.equal(head.headers.get('content-type'),'application/wasm');
  assert.equal(head.headers.get('content-length'),'4');
  assert.equal(await head.text(),'');
  for(const name of ['serve.mjs','Resultados.html','examples/local-only.glb','upload','%2e%2e%2findex.html']){
    assert.equal((await fetch(url+name)).status,404);
  }
  assert.equal((await fetch(url,{method:'POST'})).status,404);
  assert.equal((await fetch(url+'worker.js')).status,503);
  console.log('Servidor local correcto. Cambios del módulo, HEAD, lista de recursos y falta temporal de un archivo.');
} finally {
  server.closeAllConnections();
  server.close();
}
