import {t as localize,locale,unitPct} from '../language.js';
import {routeText} from './labels.js';
import {createElement, Box, Globe, Boxes, Thermometer, Blocks, ShieldCheck, Layers, FolderOpen,
  Download, ChevronDown, Link2, Grid2x2, Scan, Camera, Maximize, SlidersHorizontal, Settings2, Play, X,
  ChartColumn, Info, Check, TriangleAlert, FileJson, Archive, Orbit, Cylinder, Cuboid, Circle, Gamepad2,
  SquareStack, Component, Disc, Mountain} from 'lucide';

const icons={box:Box,globe:Globe,boxes:Boxes,thermometer:Thermometer,blocks:Blocks,'shield-check':ShieldCheck,
  layers:Layers,'folder-open':FolderOpen,download:Download,'chevron-down':ChevronDown,link:Link2,grid:Grid2x2,
  scan:Scan,camera:Camera,maximize:Maximize,sliders:SlidersHorizontal,settings:Settings2,play:Play,x:X,
  chart:ChartColumn,info:Info,ok:Check,warn:TriangleAlert,json:FileJson,archive:Archive,orbit:Orbit,
  flange:Cylinder,rounded:Cuboid,console:Gamepad2,cabinet:SquareStack,washer:Disc,sphere:Circle,relief:Mountain,other:Component};
export const $=s=>document.querySelector(s);
export const all=s=>Array.from(document.querySelectorAll(s));
export function icon(name){
  const node=createElement(icons[name]||icons.other);node.setAttribute('aria-hidden','true');return node;
}
all('[data-icon]').forEach(el=>el.replaceWith(icon(el.dataset.icon)));
export function node(tag,text,cls){
  const el=document.createElement(tag);
  if(text!=null)el.textContent=text;
  if(cls)el.className=cls;
  return el;
}
export function fmt(n,dec=0){
  return n==null?'—':n.toLocaleString(locale,{maximumFractionDigits:dec,useGrouping:'always'});
}
export const pct=(n,d=3)=>n==null?'—':fmt(n,d)+unitPct();
export const angle=n=>n==null?'—':fmt(n,2)+'°';
export const size=n=>n>=1e6?fmt(n/1e6,2)+' MB':fmt(n/1e3,1)+' kB';
export const time=n=>n>=1e3?fmt(n/1e3,2)+' s':fmt(n,1)+' ms';
export function list(fields,dl=node('dl')){
  dl.replaceChildren();
  for(const [label,value] of fields)dl.append(node('dt',label),node('dd',value));
  return dl;
}
export function note(message){
  $('#message-text').textContent=message;
  if(!$('#message').open)$('#message').showModal();
}
export function state(message,warn=false){
  $('#state').textContent=message;$('#state').classList.toggle('warn',warn);
  $('#state').title=message;
}
export function download(name,bytes,type){
  const a=node('a');
  a.download=name;a.href=URL.createObjectURL(new Blob([bytes],{type}));
  document.body.append(a);a.click();a.remove();
  setTimeout(()=>URL.revokeObjectURL(a.href),30000);
}
export function hideMenu(){
  const m=$('#menu');m.hidden=true;
  m.trigger?.setAttribute('aria-expanded','false');m.trigger=null;
}
export function menu(button,actions){
  const m=$('#menu'),wasOpen=m.trigger===button;
  hideMenu();
  if(wasOpen)return;
  m.replaceChildren();
  for (const [img,label,action] of actions){
    const b=node('button');b.setAttribute('role','menuitem');
    b.append(icon(img),node('span',label));
    b.onclick=()=>{hideMenu();button.focus();action();};m.append(b);
  }
  m.trigger=button;button.setAttribute('aria-expanded','true');
  m.hidden=false;
  const r=button.getBoundingClientRect();
  m.style.left=Math.max(6,Math.min(innerWidth-m.offsetWidth-6,r.right-m.offsetWidth))+'px';
  m.style.top=Math.max(6,Math.min(innerHeight-m.offsetHeight-6,r.bottom+6))+'px';
  m.firstChild.focus();
}
document.addEventListener('pointerdown',e=>{
  if(!$('#menu').contains(e.target)&&!$('#menu').trigger?.contains(e.target))hideMenu();
});
$('#menu').onkeydown=e=>{
  const active=document.activeElement;
  if(e.key==='ArrowDown'||e.key==='ArrowUp'){
    e.preventDefault();
    (e.key==='ArrowDown'?active.nextSibling||$('#menu').firstChild:active.previousSibling||$('#menu').lastChild)?.focus();
  }
};
for (const el of all('dialog .close'))el.onclick=()=>el.closest('dialog').close();
for (const el of all('dialog'))el.onclick=e=>{
  if(e.target!==el)return;
  const r=el.getBoundingClientRect();
  if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)el.close();
};

export function range(id,label,suffix,min,max,step,value,changed,log=false){
  const box=node('div',null,'range'),caption=node('label',label),wrap=node('div',null,'value');
  caption.htmlFor=id;
  const input=node('input');Object.assign(input,{id,type:'number',min,max,step,value});
  const slider=node('input');Object.assign(slider,{id:id+'-range',type:'range',min:log?0:min,max:log?1000:max,step:log?1:step});
  slider.setAttribute('aria-label',label);
  const base=Math.log(Math.max(1.0001,max/min));
  function set(v){
    v=Math.max(min,Math.min(max,Number(v)));
    input.value=+v.toFixed(5);
    slider.value=log?1000*Math.log(v/min)/base:v;
    slider.setAttribute('aria-valuetext',fmt(v,4)+' '+suffix);
    const portion=(+slider.value-slider.min)/(slider.max-slider.min);
    slider.style.setProperty('--value',100*portion+'%');
  }
  slider.oninput=()=>{set(log?Math.round(min*Math.exp(+slider.value*base/1000)):+slider.value);changed(id);};
  input.onchange=()=>{set(Number.isFinite(input.valueAsNumber)?(step===1?Math.round(+input.value):+input.value):value);changed(id);};
  wrap.append(input,suffix);box.append(caption,wrap,slider);
  if(id==='error'){
    const sub=node('div');sub.id='abs-error';box.append(sub);
  }
  $('#sliders').append(box);set(value);return set;
}

export function verdict(t){
  if(t.verification?.passed===false)return localize('Revisar el GLB verificado · Ver informe');
  if(t.verification?.passed&&t.search?.accepted!==false&&t.observed_pass&&t.scores.envelope.verdict!=='unresolved')
    return localize('GLB verificado · Geometría, silueta y normales dentro de los límites');
  return firstVerdict(t);
}
function firstVerdict(t){
  if(t.search)return t.search.accepted?localize('Menor recuento conforme entre ')+t.search.probes.length+localize(' pruebas'):localize('Ninguna reducción ensayada cumplió los objetivos');
  if(!t.within_budget)return localize('Excede el presupuesto');
  if(!t.scores.topology_compatible)return localize('Cambio topológico');
  if(!t.scores.observed_within_tolerance)return localize('Excede el error permitido');
  if(!t.observed_pass)return localize('Revisar geometría de entrada y salida');
  switch(t.scores.envelope.verdict){
    case 'within':return localize('Cota geométrica verificada');
    case 'unresolved':return localize('Muestreo conforme · cota sin resolver');
    default:return localize('Margen geométrico observado');
  }
}
function topology(t){
  return [
    [localize('Triángulos'),fmt(t.triangles)],[localize('Vértices geométricos'),fmt(t.vertices)],
    [localize('Componentes'),fmt(t.components)],[localize('Contornos abiertos'),fmt(t.boundary_loops)],
    [localize('Aristas de borde'),fmt(t.boundary_edges)],[localize('Género total'),fmt(t.genus)],
    [localize('Aristas no manifold'),fmt(t.nonmanifold_edges)],[localize('Vértices no manifold'),fmt(t.nonmanifold_vertices)],
    [localize('Orientaciones incoherentes'),fmt(t.flipped_edges)],[localize('Pares en intersección'),fmt(t.intersections)],
    [localize('Caras degeneradas descartadas'),fmt(t.degenerate_removed)],[localize('Volumen'),fmt(t.volume,8)],
  ];
}
const boundLabel=verdict=>({sampled:localize('Sin solicitar'),within:localize('Dentro de la cota'),exceeded:localize('Excede el margen'),unresolved:localize('Sin resolver')})[verdict];
function validation(r,body){
  const v=r?.verification;
  $('#verify-panel').hidden=!r||!!v;
  if(!r)return;
  if(!v){
    const goal=r.search?.goal??{max_silhouette:$('#max-silhouette').valueAsNumber,max_normal:$('#max-normal').valueAsNumber};
    const limits=Number.isFinite(goal.max_silhouette)&&Number.isFinite(goal.max_normal)?
      localize('Objetivos de ')+(r.search?localize('la búsqueda'):localize('Ajustes'))+localize(' · silueta ≤ ')+pct(goal.max_silhouette)+localize(' y normales ≤ ')+angle(goal.max_normal)+'.':
      localize('Revisa los objetivos en Ajustes.');
    $('#verify-note').textContent=localize('Abre la descarga en memoria y repite la medición sin reconstruir. Usa otra semilla, 185.317 muestras por sentido, nueve vistas a 1.024 px y hasta seis millones de celdas. ')+limits;
    return;
  }
  const {scores:s,protocol:p,goal:g}=v;
  const box=node('section',null,'audit'+(v.passed?'':' failed'));
  const title=v.passed?localize('GLB verificado · Dentro de los límites'):
    s.envelope.verdict==='unresolved'?localize('Revisar GLB · Cota sin resolver'):localize('Revisar GLB · Fuera de objetivo');
  box.append(node('h3',title,v.passed?'':'warn'));
  box.append(node('p',localize('Se volvió a abrir el archivo de ')+size(v.bytes)+localize(' con ')+fmt(p.samples)+localize(' muestras por sentido, semilla ')+p.seed+localize(' y nueve vistas a ')+fmt(p.resolution)+localize(' px. Tiempo de comprobación de ')+time(v.elapsed_ms)+'.'));
  box.append(list([
    [localize('Triángulos / techo'),fmt(v.result.triangles)+' / '+fmt(r.parameters.budget)],
    [localize('Hausdorff observado / límite'),pct(s.hausdorff_pct,5)+' / '+pct(r.parameters.tolerance_pct)],
    [localize('Cota en ambos sentidos'),boundLabel(s.envelope.verdict)],
    [localize('Chamfer simétrica'),pct(s.chamfer_pct,5)],
    [localize('Silueta / objetivo'),pct(s.silhouette_loss_pct,4)+' / '+pct(g.max_silhouette)],
    [localize('Normales / objetivo'),angle(s.normal_deg)+' / '+angle(g.max_normal)],
    [localize('Normal de sombreado'),angle(s.shading_normal_deg)],
    [localize('Pares en intersección'),fmt(v.result.intersections)],
    [localize('Topología compatible'),s.topology_compatible?localize('Sí'):'No'],
  ]));
  if(!r.within_budget)box.append(node('p',localize('El resultado supera el techo de triángulos.'),'warn'));
  if(s.envelope.verdict==='exceeded')box.append(node('p',localize('Algún punto de la superficie excede el margen de distancia.'),'warn'));
  if(!v.geometry_ok&&r.within_budget&&s.envelope.verdict==='within')box.append(node('p',localize('Revisa en el informe la topología y los defectos de la entrada y del GLB.'),'warn'));
  if(s.silhouette_loss_pct>g.max_silhouette)box.append(node('p',localize('La pérdida media de silueta supera el objetivo.'),'warn'));
  if(s.normal_deg>g.max_normal)box.append(node('p',localize('El error medio de normales supera el objetivo.'),'warn'));
  for(const text of v.warnings)box.append(node('p',text,'warn'));
  box.append(node('p',localize('La tabla principal muestra esta medición. El mapa de calor conserva la inicial. La silueta y las normales se estiman por muestreo.')));
  body.append(box);
}
export function report(info,r,label){
  const body=$('#report-body'),src=info.source,f=src.features;
  const section=(title,rows)=>body.append(node('h3',title),list(rows));
  body.replaceChildren();
  validation(r,body);
  if(r){
    const s=r.scores,p=r.parameters;
    body.append(node('h3',(r.verification?localize('Medición inicial · '):'')+label+' · '+firstVerdict(r),r.observed_pass&&r.scores.envelope.verdict!=='unresolved'&&r.search?.accepted!==false?'':'warn'),node('p',routeText(r.steps.route)));
    if(r.search){
      const {goal,probes,ceiling,elapsed_ms}=r.search;
      section(localize('Búsqueda de presupuesto'),[
        [localize('Techo inicial'),fmt(ceiling)],[localize('Máxima pérdida de silueta'),pct(goal.max_silhouette)],
        [localize('Error medio de normales permitido'),angle(goal.max_normal)],[localize('Tiempo de búsqueda'),time(elapsed_ms)]]);
      const wrap=node('div',null,'table-wrap'),table=node('table');
      const header=node('tr');
      for(const field of [localize('Método'),localize('Caras'),localize('Máximo'),localize('Silueta'),localize('Normales'),localize('Pasa')])header.append(node('th',field));
      table.append(header);
      for (const q of probes){
        const row=node('tr');
        for(const v of [q.method,fmt(q.triangles),pct(q.hausdorff_pct),pct(q.silhouette_loss_pct),angle(q.normal_deg),q.accepted?localize('Sí'):'No'])row.append(node('td',v));
        table.append(row);
      }
      wrap.append(table);body.append(wrap);
    }
    section(localize('Calidad frente al original'),[
      [localize('Techo de triángulos'),fmt(p.budget)],[localize('Margen geométrico'),pct(p.tolerance_pct)],
      [localize('Máximo observado de Hausdorff'),pct(s.hausdorff_pct,5)],
      [localize('Original → resultado'),pct(100*s.original_to_result/src.diagonal,5)],
      [localize('Resultado → original'),pct(100*s.result_to_original/src.diagonal,5)],
      [localize('Chamfer simétrica'),pct(s.chamfer_pct,5)],
      [localize('Verificación continua'),boundLabel(s.envelope.verdict)],
      [localize('Pérdida media de silueta'),pct(s.silhouette_loss_pct,4)],
      [localize('Peor de las nueve vistas'),pct(Math.max(...s.silhouette_per_view_pct))],
      [localize('Error de normales · medio / P95'),angle(s.normal_deg)+' / '+angle(s.normal_p95_deg)],
      [localize('Error de normales de sombreado'),angle(s.shading_normal_deg)],
      [localize('Desviación media del color base'),pct(s.albedo_mae_pct)],
      [localize('Cambio de volumen'),pct(s.volume_change_pct,4)],
      [localize('Topología compatible'),s.topology_compatible?localize('Sí'):'No'],
    ]);
    body.append(node('p',localize('Las distancias se expresan como porcentaje de la diagonal original. El muestreo puede omitir picos locales. La cota usa subdivisión y aritmética de coma flotante. Las siluetas comparan el área no coincidente con la unión.')));
    section(localize('Resultado'),[...topology(r.result),[localize('Vértices en GLB'),fmt(r.render_vertices)],['GLB',size(r.result_glb_bytes)],
      ['Atlas',r.atlas_size?fmt(r.atlas_size)+' px':localize('Sin hornear')]]);
    if(r.draw){
      const d=r.draw;
      const pair=f=>f(src.draw)+' → '+f(d);
      section(localize('Coste de dibujo estimado'),[
        [localize('Primitivas GLB'),pair(x=>fmt(x.primitives))],
        [localize('Vértices de render'),pair(x=>fmt(x.render_vertices))],
        [localize('Atributos e índices'),pair(x=>size(x.vertex_bytes+x.index_bytes))],
        [localize('Texturas RGBA8 sin mipmaps'),pair(x=>fmt(x.rgba8_bytes/1048576,2)+' MiB')],
        [localize('Transformaciones antes / después de reordenar'),fmt(d.fifo16_before)+' / '+fmt(d.fifo16_after)]
      ]);
      body.append(node('p',localize('Se comparan el original normalizado y la salida. El último dato modela la caché de índices de la salida con 16 entradas FIFO. El coste real depende del motor y del dispositivo.')));
    }
    for(const text of r.steps.notes)body.append(node('p',text));
    section(localize('Procesamiento'),[
      [localize('Reconstrucción'),time(r.reconstruction_ms)],[localize('Horneado'),time(r.bake_ms)],[localize('Validación'),time(r.evaluation_ms)],[localize('Codificación GLB'),time(r.glb_ms)],
      [localize('Muestras por sentido'),fmt(r.protocol.samples)],[localize('Resolución por vista'),r.protocol.resolution+' px'],
      [localize('Semilla de medición'),r.protocol.seed],[localize('Motor'),'Molde '+r.version+' · WebAssembly'],
    ]);
  }
  section('Original · '+(src.sample?localize(src.name):src.name),[
    ...topology(src.topology),[localize('Vértices al exportar'),fmt(src.render_vertices)],[localize('GLB normalizado'),size(src.glb_bytes)],
    ...(src.input_file_bytes==null?[]:[[localize('Archivo recibido'),size(src.input_file_bytes)]]),
    ['Diagonal',fmt(src.diagonal,8)],[localize('Regiones planas'),fmt(f.planar_regions)],[localize('Área plana'),pct(f.planar_area_pct,2)],
    [localize('Aristas marcadas'),fmt(f.sharp_edges)],[localize('Costuras de atributos'),fmt(f.attribute_seams)],
    [localize('Cilindros / esferas'),fmt(f.cylinders)+' / '+fmt(f.spheres)],[localize('Lectura y análisis'),time(src.load_ms+src.analysis_ms)],[localize('Huella'),src.fingerprint],
  ]);
  for(const msg of src.warnings)body.append(node('p',msg,'warn'));
  $('#report').showModal();$('#report').scrollTop=0;
}
