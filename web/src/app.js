import {t as localize,lang,setupLanguage,onLanguage} from '../language.js';
import strings from './en.json';
import common from '../../translations/common.en.json';
import {routeText,diagnostic} from './labels.js';
import { Twin } from './view.js';
import { $,all,node,icon,fmt,pct,angle,size,time,list,state,note,download,menu,hideMenu,range,verdict,report } from './ui.js';

setupLanguage({...common,...strings});
const url=window.__engine?URL.createObjectURL(new Blob([window.__engine],{type:'text/javascript'})):'./worker.js';
delete window.__engine;
const examples={flange:'Brida escalonada',rounded:'Caja redondeada',console:'Consola portátil',cabinet:'Aparador',
  washer:'Disco perforado',sphere:'Esfera',box:'Caja plana',relief:'Panel con relieve'};
let worker,info,source,pending,results=[],methods=[],busy=true,message='',selecting=0;
const viewer=new Twin(m=>worker?.postMessage(m));
const original=()=>info?.source;
const methodName=id=>localize(methods.find(m=>m[0]===id)?.[1]||id);
const current=()=>results[viewer.slot]?.report;
const stem=()=>original().name.replace(/\.glb$/i,'').replace(/[^\p{L}\p{N}_.-]+/gu,'_').replace(/^\.+/,'').slice(0,100)||'modelo';
const running=(text,cancellable=true)=>{
  busy=!!text;
  $('#busy').hidden=!busy;
  $('#busy span').textContent=text||'';
  $('#cancel').hidden=!cancellable;
  for(const id of ['#parameters','#gear','#details','#export'])$(id).disabled=busy||!info;
  for(const id of ['#open','#examples'])$(id).disabled=busy;
  if(busy)state(text);
};
const asNumber=selector=>$(selector).valueAsNumber;
function settings(){
  return {
    method:$('#method').value,budget:asNumber('#budget'),error:asNumber('#error'),
    detail:asNumber('#detail')/100,edges:asNumber('#edges')/100,
    resolution:+$('#resolution').value,samples:+$('#samples').value,
    cells:$('#bound').checked?1500000:0,atlas:+$('#atlas').value||null,
    search:$('#optimize').checked?{rounds:+$('#rounds').value,max_silhouette:asNumber('#max-silhouette'),
      max_normal:asNumber('#max-normal'),alternate:$('#alternate').checked}:null
  };
}
function methodInfo(){
  const m=$('#method').value,b=$('#against');
  if(b.value===m)b.value=m==='qem'?'update':'qem';
  for(const option of b.options)option.disabled=option.value===m;
  $('#compare-label').textContent=localize('Comparar con ')+(b.value==='qem'?'QEM':methodName(b.value));
  $('#hint').textContent=$('#method').title=localize(methods.find(x=>x[0]===m)?.[2]||'');
  const active=!['qem','update','planar'].includes(m);
  for(const input of all('#edges,#edges-range,#detail,#detail-range'))input.disabled=!active;
}
function atlasText(){
  const a=+$('#atlas').value;
  $('#atlas-info').textContent=a?'Atlas '+a+' px':info.textured?localize('UV del original'):localize('Sin atlas');
}
function describeError(){
  const d=asNumber('#error')*original().diagonal/100;
  const sub=$('#abs-error');
  sub.textContent=fmt(d,7)+' u · '+fmt(asNumber('#error')*2.56,2)+localize(' px a 256 px/diagonal');
  sub.title=localize('Objetivo de distancia espacial. Equivalencia a escala ortográfica de 256 píxeles por diagonal 3D del objeto. La silueta y el sombreado se miden por separado.');
}
function manual(id){
  if(id==='error'||id==='budget'||id==='atlas')all('#presets button').forEach(b=>b.setAttribute('aria-pressed','false'));
  describeError();atlasText();
}
function controls(){
  const n=original().topology.triangles;
  const demo=!!original().sample;
  $('#presets').replaceChildren();$('#sliders').replaceChildren();
  const budget=range('budget',localize('Triángulos máx.'),'',1,n,1,Math.min(n,1200),manual,true);
  const error=range('error',localize('Error máximo'),'%',0,10,.01,.3,manual);
  range('edges',localize('Bordes'),'%',0,100,1,70,manual);
  range('detail',localize('Detalles'),'%',0,100,1,55,manual);
  const set=p=>{
    budget(p.params.budget);error(p.params.tolerance_pct);$('#atlas').value=p.atlas||0;
    all('#presets button').forEach(b=>b.setAttribute('aria-pressed',String(b.id===p.id)));
    atlasText();describeError();
  };
  for(const p of info.presets){
    const b=node('button',localize(p.label));
    b.id=p.id;b.title=fmt(p.params.budget)+localize(' triángulos · ')+pct(p.params.tolerance_pct)+(p.atlas?' · '+p.atlas+' px':'');
    b.onclick=()=>set(p);$('#presets').append(b);
  }
  $('#method').value=info.suggested;$('#against').value='qem';
  $('#optimize').checked=false;setSearchMode();
  $('#compare').checked=demo||n<50000;
  if(demo){$('#atlas').value=0;manual('budget');}
  else set(info.presets[innerWidth<700?2:1]);
  methodInfo();
}
function showStats(){
  const s=original(),t=s.topology,f=s.features;
  $('#name').textContent=$('#name').title=s.sample?localize(s.name):s.name;
  $('#source-tris').textContent=fmt(t.triangles)+localize(' triángulos');
  $('#left small').textContent=fmt(t.vertices)+localize(' vértices');
  list([[localize('Área plana'),pct(f.planar_area_pct,1)],[localize('Regiones planas'),fmt(f.planar_regions)],
    [localize('Aristas marcadas'),fmt(f.sharp_edges)],[localize('Componentes'),fmt(t.components)],
    [localize('Topología'),info.closed?localize('Cerrada'):info.clean?localize('Abierta'):localize('Revisar')],
    [localize('Intersecciones'),fmt(t.intersections)]],$('#analysis dl'));
  $('#analysis dd:nth-last-child(3)').classList.toggle('warn',!info.clean);
}
function row(values,slot,warn){
  const tr=node('tr');
  const headers=all('#compare-panel th');
  for(const [i,v] of values.entries()){
    const td=node('td',v);td.dataset.metric=headers[i].textContent;tr.append(td);
  }
  tr.firstChild.prepend(node('i',null,'dot'));
  if(slot){
    const r=results[slot].report;
    tr.tabIndex=0;tr.dataset.slot=slot;
    tr.setAttribute('aria-selected',String(slot===viewer.slot));
    tr.classList.toggle('active',slot===viewer.slot);
    const status=icon(warn?'warn':r.verification?'shield-check':'ok');if(warn)status.classList.add('warn');
    tr.firstChild.append(status);tr.title=verdict(r)+' · '+routeText(r.steps.route);
    if(r.verification){
      const {scores,goal}=r.verification;
      tr.dataset.verified='true';tr.title=localize('Medición del GLB reimportado · ')+tr.title;
      if(scores.silhouette_loss_pct>goal.max_silhouette)tr.cells[5].className='warn';
      if(scores.normal_deg>goal.max_normal)tr.cells[6].className='warn';
    }
    if(!r.within_budget)tr.cells[1].className='warn';
    if(!(r.verification||r).scores.observed_within_tolerance)tr.cells[3].className='warn';
    tr.onclick=()=>{if(!busy&&slot!==viewer.slot)select(slot).catch(fail);};
    tr.onkeydown=e=>{if(['Enter',' '].includes(e.key)){e.preventDefault();tr.click();}};
  }
  $('#results').append(tr);
}
function table(){
  $('#results').replaceChildren();
  const src=original(),t=src.topology,r=current();
  row(['Original',fmt(t.triangles),fmt(t.vertices),'—','—','—','—',size(src.input_file_bytes??src.glb_bytes)]);
  $('#results tr td:last-child').title=src.input_file_bytes?localize('Tamaño del fichero abierto · ')+size(src.glb_bytes)+localize(' normalizado'):localize('GLB generado');
  for(const [slot,entry] of results.entries()){
    if(!entry)continue;
    const run=entry.report,s=(run.verification||run).scores;
    row([methodName(run.method),fmt(run.result.triangles),fmt(run.result.vertices),pct(s.hausdorff_pct),
      pct(s.chamfer_pct,4),pct(s.silhouette_loss_pct,2),angle(s.normal_deg),size(run.result_glb_bytes)],slot,!passes(run));
  }
  $('#matched').textContent=results[2]?(results[2].report.result.triangles===results[1].report.result.triangles?localize('Mismo número de triángulos'):localize('Distinto número final de triángulos')):'';
  const checked=results.filter(entry=>entry?.report.verification).length;
  if(checked)$('#matched').textContent=checked===2?localize('Dos GLB verificados'):results[2]?localize('Protocolos distintos · verifica el otro GLB'):localize('Medición del GLB reimportado');
  $('#result-tris').textContent=r?fmt(r.result.triangles)+localize(' triángulos'):'';
  $('#right small').textContent=r?fmt(r.result.vertices)+localize(' vértices'):'';
  $('.empty').hidden=!!r||busy;
  $('.reduction').hidden=!r;
  $('#label-right').textContent=r?methodName(r.method):'';
  const delta=r?100*(r.result.triangles/t.triangles-1):0;
  $('.reduction').textContent=(delta>0?'+':delta<0?'−':'')+pct(Math.abs(delta),1);
  $('#timing').textContent=r?(r.search?r.search.probes.length+localize(' pruebas · ')+time(r.search.elapsed_ms):localize('Malla ')+time(r.reconstruction_ms))+
    (r.bake_ms?' · Atlas '+time(r.bake_ms):'')+(r.search?'':localize(' · Validación ')+time(r.evaluation_ms)):'';
  $('#timing').title=routeText(r?.steps.route||'');
  $('#scale').hidden=viewer.mode!==3||!r;
  if(r)$('#scale span').textContent=pct(r.parameters.tolerance_pct)+localize(' · umbral');
  $('[data-mode="3"]').disabled=!r;
  if(!busy)state(message||(r?verdict(r):info.clean?localize('Listo para reconstruir'):localize('El original contiene defectos. Consulta el informe.')),!!message||(r?!passes(r):!info.clean));
}
function passes(r){return r.observed_pass&&r.scores.envelope.verdict!=='unresolved'&&r.search?.accepted!==false&&r.verification?.passed!==false;}
function setSearchMode(){
  const enabled=$('#optimize').checked;
  $('#run span').textContent=enabled?localize('Buscar y reconstruir'):localize('Reconstruir');
  $('#constraints').open=enabled;
}
function changeMode(mode){
  viewer.mode=mode;
  all('#modes button').forEach(b=>b.setAttribute('aria-pressed',String(+b.dataset.mode===mode)));
  if(info)table();
  viewer.fields();
}
async function select(slot){
  const id=++selecting;
  await viewer.select(slot,results[slot]?.bytes);
  if(id===selecting&&info)table();
}
function reset(){
  const angles={console:[.29,.94],cabinet:[.43,.32],relief:[.52,.98],flange:[.6,.57],washer:[.58,.68]};
  viewer.reset(...(angles[original()?.sample]||(info?.textured?[0,0]:[.62,.49])));
}
function clearResults(){
  results=[];message='';selecting++;
  if(viewer.mode===3)changeMode(0);
  viewer.select(0);
}
function run(){
  if(!info||busy)return;
  if($('#optimize').checked&&$('#constraints input:invalid')){
    $('#settings').showModal();$('#constraints').open=true;$('#constraints input:invalid').reportValidity();return;
  }
  if(!$('#parameters').querySelectorAll('input:invalid').length){
    const config=settings();
    running(localize('Preparando reconstrucción'));clearResults();table();
    worker.postMessage({type:'run',settings:config,against:$('#compare').checked?$('#against').value:null});
  }else note(localize('Comprueba los valores de los parámetros.'));
}
function levels(){
  if(!info||busy)return;
  running(localize('Preparando los cuatro niveles'));
  worker.postMessage({type:'levels',stem:stem(),settings:settings(),keepUV:info.textured&&!+$('#atlas').value});
}
function saveReport(){
  const report={source:original(),trials:results.filter(Boolean).map(x=>x.report)};
  download(stem()+(lang==='es'?'_informe.json':'_report.json'),JSON.stringify(report,null,2),'application/json');
}
function verify(){
  const entry=results[viewer.slot];
  if(!entry||busy||entry.report.verification)return;
  const {search}=entry.report;
  if(!search&&$('#constraints input:invalid')){
    $('#report').close();$('#settings').showModal();$('#constraints').open=true;
    $('#constraints input:invalid').reportValidity();return;
  }
  const goal=search?.goal??{max_silhouette:asNumber('#max-silhouette'),max_normal:asNumber('#max-normal')};
  // El worker recibe una copia, el usuario conserva la descarga incluso si falla la lectura.
  const bytes=entry.bytes.slice();
  $('#report').close();
  running(localize('Verificando el GLB con otra semilla y nueve vistas a 1.024 px'),false);
  worker.postMessage({type:'verify',slot:viewer.slot,bytes,goal},[bytes.buffer]);
}
function saveGlb(){
  const r=current();
  if(!r)return;
  download(stem()+'_'+r.method+'_'+r.result.triangles+'.glb',results[viewer.slot].bytes,'model/gltf-binary');
}
function fail(error){
  if(error?.stack)console.error(error);
  pending=null;running('');
  if(info)table();
  else $('#name').textContent=localize('Sin modelo');
  state(localize('No se pudo completar la operación'),true);note(diagnostic(String(error?.message||error)));
}
async function openFile(input,auto=false){
  if(input instanceof File){
    if(!/\.glb$/i.test(input.name))return fail(localize('Abre un archivo .glb con las texturas incrustadas. Para otros formatos usa Molde de escritorio.'));
    if(input.size>200*1024*1024)return fail(localize('El archivo supera los 200 MiB. Usa la versión de escritorio.'));
  }
  const task=pending={input,auto};
  running(localize('Abriendo modelo'));
  if(input instanceof File){
    const bytes=new Uint8Array(await input.arrayBuffer());
    if(pending===task)worker.postMessage({type:'load',name:input.name,bytes},[bytes.buffer]);
  }else worker.postMessage({type:'load',example:input});
}
async function receive(m,generation){
  if(worker!==generation)return;
  if(m.type==='overlay'||m.type==='frame'){viewer.respond(m);return;}
  if(m.type==='progress'){running(diagnostic(m.title));return;}
  if(m.type==='notice'){message=diagnostic(m.message);return;}
  if(m.type==='error'){
    if(m.fatal&&m.op!=='init'){
      note(diagnostic(m.message));
      restart(m.op==='load'?null:source,false);
    }else fail(diagnostic(m.message));
    return;
  }
  if(m.type==='ready'){
    methods=m.methods;
    for(const id of ['#method','#against']){
      $(id).replaceChildren();
      for(const [key,label,desc] of methods){
        const option=new Option(localize(label),key);option.title=localize(desc);$(id).append(option);
      }
    }
    const next=pending;
    if(next)await openFile(next.input,next.auto);
    else {running('');state(localize('Abre un GLB o elige un ejemplo'));$('#name').textContent=localize('Sin modelo');}
  }
  if(m.type==='source'){
    const auto=pending?.auto;
    source=pending?.input;pending=null;
    info=m.info;results=[];message='';
    for(const pane of all('.solo'))pane.classList.remove('solo');
    viewer.mode=info.textured?1:0;
    await viewer.setSource(m.bytes);
    if(worker!==generation)return;
    controls();showStats();reset();running('');changeMode(viewer.mode);
    if(auto)run();
  }
  if(m.type==='result'){
    results[m.slot]=m;
    if(m.slot===1)await select(1);
    else table();
  }
  if(m.type==='done'){running('');table();}
  if(m.type==='verified'){
    const r=results[m.slot].report;
    r.verification=m.verification;
    running('');table();report(info,r,methodName(r.method));
  }
  if(m.type==='levels'){
    running('');table();
    download(stem()+'_LOD.zip',m.bytes,'application/zip');
    const issues=m.reports.filter(t=>!passes(t)).map(r=>r.file);
    if(issues.length)note(localize('Se exportaron cuatro niveles. Revisa el informe antes de usarlos. Fuera de objetivo en ')+issues.join(', ')+'.');
    else state(localize('Cuatro niveles exportados con su informe'));
  }
}
function restart(input,auto){
  worker?.terminate();viewer.clear();
  info=null;results=[];pending=input?{input,auto}:null;
  running(localize('Iniciando motor Rust'),false);
  for(const sel of ['#source-tris','#result-tris','#results','#left small','#right small','#label-right','#timing','#analysis dl','#matched'])$(sel).replaceChildren();
  $('.reduction').hidden=$('#scale').hidden=$('.empty').hidden=true;
  const active=worker=new Worker(url);
  let chain=Promise.resolve();
  active.onmessage=({data})=>{chain=chain.then(()=>receive(data,active)).catch(fail);};
  active.onerror=e=>{if(active===worker)fail(e.message||localize('No se pudo iniciar el motor. Prueba el HTML autónomo o el servidor local.'));};
}
$('#engine').textContent='Rust · WebAssembly · '+(viewer.gl?'WebGL 2':localize('Visor CPU'));
$('#cancel').onclick=()=>restart(source,false);
$('#open').onclick=()=>$('#file').click();
$('#file').onchange=e=>{
  const file=e.target.files[0];e.target.value='';
  if(file&&!busy)openFile(file).catch(fail);
};
$('#examples').onclick=e=>menu(e.currentTarget,Object.entries(examples).map(([id,name])=>[id,localize(name),()=>openFile(id,true).catch(fail)]));
$('#export').onclick=e=>menu(e.currentTarget,[
  ...(current()?[['download',localize('Resultado GLB'),saveGlb]]:[]),
  ['archive',localize('Cuatro niveles LOD · ZIP'),levels],['json',localize('Informe JSON'),saveReport]
]);
$('#json').onclick=saveReport;
$('#verify').onclick=verify;
$('#details').onclick=()=>report(info,current(),methodName(current()?.method));
$('#method').onchange=$('#against').onchange=methodInfo;
$('#optimize').onchange=setSearchMode;
$('#gear').onclick=()=>$('#settings').showModal();
$('#atlas').onchange=()=>manual('atlas');
$('#run').onclick=run;
all('#modes button').forEach(b=>b.onclick=()=>changeMode(+b.dataset.mode));
$('#grid').onclick=e=>{viewer.grid=!viewer.grid;e.currentTarget.setAttribute('aria-pressed',viewer.grid);viewer.refresh();};
$('#sync').onclick=e=>{
  viewer.linked=!viewer.linked;e.currentTarget.setAttribute('aria-pressed',viewer.linked);
  $('#sync span').textContent=viewer.linked?localize('Sincronizadas'):localize('Libres');
  if(viewer.linked){viewer.panes[1].camera=structuredClone(viewer.panes[0].camera);viewer.refresh();}
};
$('#reset').onclick=()=>{if(info)reset();};
$('#orient').onclick=e=>menu(e.currentTarget,[
  ['orbit',localize('Vista de trabajo'),()=>viewer.reset()],['box',localize('Frente'),()=>viewer.reset(0,0)],
  ['box',localize('Perfil'),()=>viewer.reset(Math.PI/2,0)],['box',localize('Arriba'),()=>viewer.reset(0,Math.PI/2)],
  ['box',localize('Dorso'),()=>viewer.reset(Math.PI,0)],
  ...(current()?.scores.envelope.location?[['scan',localize('Mayor error'),()=>{
    viewer.locate(current().scores.envelope.location);changeMode(3);
  }]]:[])
]);
all('.expand').forEach(b=>b.onclick=()=>{
  const solo=b.parentElement.classList.toggle('solo');b.setAttribute('aria-pressed',solo);
  b.title=solo?localize('Volver a la comparación'):localize('Ampliar');viewer.refresh();
});
document.addEventListener('keydown',e=>{
  if($('dialog[open]'))return;
  if(e.key==='Escape'){
    if(!$('#menu').hidden){$('#menu').trigger?.focus();hideMenu();}
    else if($('.solo'))$('.solo .expand').click();
  }
  if(e.ctrlKey||e.metaKey){
    if(e.key.toLowerCase()==='o'){e.preventDefault();$('#open').click();}
    if(e.key.toLowerCase()==='s'&&current()){e.preventDefault();saveGlb();}
  }else if(!e.target.matches('input,select,button,tr')){
    if(e.key.toLowerCase()==='f'&&info)reset();
    if(e.key==='Enter')run();
  }
});
window.addEventListener('dragover',e=>{e.preventDefault();if(!busy&&!$('dialog[open]'))$('#drop').hidden=false;});
window.addEventListener('dragleave',e=>{if(!e.relatedTarget)$('#drop').hidden=true;});
window.addEventListener('drop',e=>{
  e.preventDefault();$('#drop').hidden=true;
  const file=e.dataTransfer?.files[0];
  if(file&&!busy&&!$('dialog[open]'))openFile(file).catch(fail);
});
onLanguage(()=>{
  hideMenu();
  for(const id of ['#method','#against']){
    for(const [key,label,desc] of methods){
      const option=Array.from($(id).options).find(o=>o.value===key);
      if(option){option.textContent=localize(label);option.title=localize(desc);}
    }
  }
  $('#sync span').textContent=localize(viewer.linked?'Sincronizadas':'Libres');
  $('#engine').textContent='Rust · WebAssembly · '+(viewer.gl?'WebGL 2':localize('Visor CPU'));
  $('#run span').textContent=localize($('#optimize').checked?'Buscar y reconstruir':'Reconstruir');
  if(!info||!$('#budget'))return;
  // Redraw text in place. Do not reload the model, camera, selected method
  // or numeric inputs when switching languages.
  for(const [id,title] of [['budget','Triángulos máx.'],['error','Error máximo'],['edges','Bordes'],['detail','Detalles']]){
    document.querySelector('label[for="'+id+'"]').textContent=localize(title);
    document.getElementById(id+'-range').setAttribute('aria-label',localize(title));
  }
  for(const p of info.presets){
    const button=document.getElementById(p.id);
    button.textContent=localize(p.label);
    button.title=fmt(p.params.budget)+localize(' triángulos · ')+pct(p.params.tolerance_pct)+(p.atlas?' · '+p.atlas+' px':'');
  }
  methodInfo();atlasText();describeError();showStats();table();
});
restart('flange',true);
