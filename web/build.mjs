import { build } from 'esbuild';
import { readFile,writeFile,mkdir,copyFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname,join } from 'node:path';

const root=dirname(fileURLToPath(import.meta.url));
const dest=join(root,'../dist/web');
await mkdir(dest,{recursive:true});
const licenses=await Promise.all(['LICENSE','THIRD_PARTY_NOTICES.txt'].map(name=>readFile(join(root,'..',name),'utf8')));
await writeFile(join(dest,'../LICENCIAS.txt'),licenses.join('\n\n'),'utf8');
const bytes = path=>readFile(join(root,path));
const content=async path=>(await bytes(path)).toString('utf8');
const bundle=async entry=>{
  const result=await build({entryPoints:[join(root,'src/'+entry+'.js')],platform:'browser',format:'iife',target:'es2022',
    bundle:true,write:false,minify:true,legalComments:'inline',define:{'import.meta.url':'self.location.href'}});
  return result.outputFiles[0].text;
};
const [app,worker,wasm,layout,css,font]=await Promise.all([
  bundle('app'),bundle('worker'),bytes('pkg/molde_web_bg.wasm'),content('src/index.html'),content('src/style.css'),
  bytes('node_modules/@fontsource-variable/manrope/files/manrope-latin-wght-normal.woff2')
]);
const notices=await readFile(join(dest,'../LICENCIAS.txt'),'utf8').catch(()=>null);
// Los paquetes de entrega incluyen los avisos dentro del HTML autónomo.
// En desarrollo, sin el inventario generado por tools/credits.py, se omite el enlace.
const noticePanel=notices?'<details id="notices"><summary>Avisos de terceros</summary><pre>'+
  notices.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;')+'</pre></details>':'';
const shell=layout.replace('/*STYLES*/',()=>css.replace('FONT_DATA',()=>font.toString('base64')))
    .replace('<!--NOTICES-->',()=>noticePanel);
const file=(name,data)=>writeFile(join(dest,name),data);
const safe=js=>js.replace(/<\/script/gi,'<\\/script');
const inline='window.__engine='+JSON.stringify('self.__wasm="'+wasm.toString('base64')+'";'+worker)+';\n'+app;
await Promise.all([
  file('index.html',shell.replace('<!--APP-->','<script src="./app.js"></script>')),
  file('app.js',app),file('worker.js',worker),file('molde_web_bg.wasm',wasm),
  file('../Molde.html',shell.replace('<!--APP-->',()=>'<script>'+safe(inline)+'</script>')),
  copyFile(join(root,'serve.mjs'),join(dest,'serve.mjs')),
]);
console.log('Web estática y HTML autónomo listos en dist · '+(wasm.length/1e6).toFixed(2)+' MB de WebAssembly');
await import("./gallery/build.mjs");
