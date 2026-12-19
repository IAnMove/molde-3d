import init, { Workbench, methods } from '../pkg/molde_web.js';
import { strToU8, zipSync } from 'fflate';

const ready = (async () => {
  const wasm = self.__wasm
    ? Uint8Array.from(atob(self.__wasm), c => c.charCodeAt(0))
    : new URL('./molde_web_bg.wasm', self.location.href);
  delete self.__wasm;
  await init({ module_or_path: wasm });
  postMessage({ type: 'ready', methods: JSON.parse(methods()) });
})();
let work, source;
const progress = title => postMessage({ type: 'progress', title });

function processOne(settings) {
  const report = JSON.parse(work.process(JSON.stringify(settings)));
  return report;
}

function result(slot, settings) {
  const report = processOne(settings);
  const bytes = work.glb(slot);
  postMessage({ type: 'result', slot, bytes, report }, [bytes.buffer]);
  return report;
}

function checkLimit(bytes) {
  if (bytes.length > 200 * 1024 * 1024) throw Error('Este GLB supera los 200 MiB de la versión web. Usa el escritorio.');
  if (bytes.length < 20) throw Error('El GLB está vacío o incompleto.');
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (view.getUint32(0, true) !== 0x46546c67 || view.getUint32(4, true) !== 2)
    throw Error('Se necesita un GLB 2.0 binario.');
  if (view.getUint32(8,true) !== bytes.length) throw Error('El tamaño indicado en el GLB no coincide con los datos.');
  const length = view.getUint32(12, true);
  if (length > bytes.length - 20 || length > 32*1024*1024) throw Error('Cabecera GLB dañada o demasiado grande.');
  const doc = JSON.parse(new TextDecoder().decode(bytes.subarray(20, 20 + length)));
  if (doc.nodes?.some(n=>n.skin!=null)) throw Error('Este GLB tiene esqueleto. Exporta una copia de la pose como malla estática.');
  let count=0;
  for (const mesh of doc.meshes || []) for (const p of mesh.primitives || []) {
    const n=doc.accessors?.[p.indices ?? p.attributes?.POSITION]?.count;
    if (Number.isFinite(n)) count += p.mode===5||p.mode===6 ? n-2 : n/3;
  }
  if (count > 1500000) throw Error('La versión web admite hasta 1,5 millones de triángulos declarados. Para esta malla usa el escritorio.');
}

function levels(request) {
  const members={};
  const reports=[];
  const base=request.stem;
  for (const [i,preset] of source.presets.entries()) {
    progress('LOD '+i+' · '+preset.label+' · '+preset.params.budget.toLocaleString('es-ES')+' triángulos');
    // La malla de cada nivel se vuelve a ajustar al original.
    const settings={...request.settings, search:null, budget:preset.params.budget, error:preset.params.tolerance_pct,
      atlas:request.keepUV?null:preset.atlas};
    const report=processOne(settings);
    report.matched_to=null;
    const file=base+'_LOD'+i+'.glb';
    try { members[file]=work.glb(work.count()); } finally { work.discard_last(); }
    reports.push({ file,level:preset.id,...report });
  }
  members['informe.json']=strToU8(JSON.stringify(reports,null,2));
  const bytes=zipSync(members,{level:0});
  postMessage({ type:'levels',bytes,reports },[bytes.buffer]);
}

self.onmessage = async ({ data:r }) => {
  try {
    await ready;
    switch (r.type) {
      case 'load': {
        if (r.bytes) checkLimit(r.bytes);
        progress('Analizando geometría');
        const next=r.bytes?Workbench.from_glb(r.name,r.bytes):Workbench.example(r.example);
        const info=JSON.parse(next.info());
        const bytes=next.glb(0);
        work?.free();
        work=next; source=info;
        postMessage({ type:'source',info,bytes },[bytes.buffer]);
        break;
      }
      case 'run': {
        work.clear();
        progress(r.settings.search?'Buscando el menor recuento que cumple los límites':'Reconstruyendo y midiendo');
        const primary=result(1,r.settings);
        if (r.against && r.against!==primary.method) {
          progress('Calculando la referencia');
          try {
            result(2,{...r.settings, search:null, method:r.against, budget:Math.min(primary.result.triangles,r.settings.budget)});
          } catch (e) {
            if (e instanceof WebAssembly.RuntimeError) throw e;
            postMessage({type:'notice',message:'Sin referencia. '+String(e)});
          }
        }
        postMessage({type:'done'});
        break;
      }
      case 'verify': {
        const start=performance.now();
        const verification=JSON.parse(work.verify_glb(r.slot,r.bytes));
        verification.elapsed_ms=performance.now()-start;
        const {max_silhouette,max_normal}=r.goal;
        verification.goal={max_silhouette,max_normal};
        verification.passed=verification.geometry_ok &&
          verification.scores.silhouette_loss_pct<=max_silhouette &&
          verification.scores.normal_deg<=max_normal;
        postMessage({type:'verified',slot:r.slot,verification});
        break;
      }
      case 'overlay': {
        const a=work.overlay(r.slot,false);
        const b=r.slot ? work.overlay(r.slot,true):null;
        postMessage({type:'overlay',slot:r.slot,a,b,id:r.id}, b?[a.buffer,b.buffer]:[a.buffer]);
        break;
      }
      case 'frame': {
        const bytes=work.frame(r.slot,r.right,JSON.stringify(r.view));
        postMessage({type:'frame',right:r.right,view:r.view,id:r.id,bytes},[bytes.buffer]);
        break;
      }
      case 'levels':
        progress('Preparando los niveles de detalle');
        work.prepare_levels(JSON.stringify({...r.settings,search:null}));
        try { levels(r); } finally { work.end_levels(); }
        break;
      default: throw Error('Operación desconocida');
    }
  } catch(e) {
    const fatal=e instanceof WebAssembly.RuntimeError;
    postMessage({type:'error',op:r.type,fatal,message:fatal?'Se detuvo el cálculo. Prueba una malla más pequeña o la versión de escritorio.':String(e?.message||e)});
  }
};
ready.catch(e=>postMessage({type:'error',fatal:true,op:'init',message:'No se pudo iniciar WebAssembly. '+String(e)}));
