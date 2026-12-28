import {lang,locale,t,setupLanguage,fixed,unitPct,onLanguage} from "../language.js";
import strings from "./en.json";
import {createElement,Columns2,LayoutGrid,X,Search,LockKeyhole,PanelLeft,ChevronLeft,ChevronRight,
  ChartNoAxesColumn,SquareSplitHorizontal,Scan,Rotate3D,Maximize,Minimize,ChevronsLeftRight,Move,Box,Pause,
  Play,Link2,PersonStanding,Clapperboard,TriangleAlert,Upload,Download} from "lucide";
import {Pair} from "./pair.js";
import {mountLocal} from "./local.js";
import {mountLatest} from "./recovery.js";
import {measure} from "./measure.js";
import {snapshots} from "./snapshots.js";

setupLanguage(strings);
const icons={Columns2,LayoutGrid,X,Search,LockKeyhole,PanelLeft,ChevronLeft,ChevronRight,
  ChartNoAxesColumn,SquareSplitHorizontal,Scan,Rotate3D,Maximize,Minimize,ChevronsLeftRight,Move,Box,Pause,
  Play,Link2,PersonStanding,Clapperboard,TriangleAlert,Upload,Download};
const $=id=>document.getElementById(id);
const icon=name=>createElement(icons[name],{width:17,height:17});
for (const el of document.querySelectorAll("[data-icon]")) el.replaceWith(icon(el.dataset.icon));
const elt=(tag,text,cls)=>{const node=document.createElement(tag); if (text!==null) node.textContent=text; if (cls) node.className=cls; return node;};
let fmt=new Intl.NumberFormat(locale,{useGrouping:"always"});
const nf=n=>fmt.format(n);
const pct=(x,d=1)=>fixed(x,d)+unitPct();
const delta=row=>row.triangles_in-row.triangles_out;
const saving=row=>100*delta(row)/row.triangles_in;
const bytes=b=>b<1e6?fixed((b/1e3),1)+" kB":fixed((b/1e6),2)+" MB";
const key=s=>s.normalize("NFD").replace(/\p{Diacritic}/gu,"").toLowerCase();
const isMain=r=>/^characters\/[^/]+\/[^/]+_animated\.glb$/i.test(r.file);
const lite=r=>r.file.includes("/lite/");
const experimental=r=>r.file.includes("/experiments/");
const character=r=>r.file.startsWith("characters/");
const family=r=>isMain(r)?0:lite(r)&&r.skins?1:r.skins?3:lite(r)?5:character(r)?6:4;
const label=r=>{
  const raw=r.file.split("/").pop().replace(/\.glb$/i,"").replace(/_animated$/i,"").replace(/_game_\d+k$/i,"");
  const segments=raw.split("_");
  if (r.skins && (isMain(r) || lite(r)) && segments.length===2) segments.reverse();
  return segments.map(w=>w.charAt(0).toUpperCase()+w.substring(1)).join(" ")+(lite(r)?" · Lite":"");
};
function problem(row){
  const review=row.review;
  return !!(review?.flag || review?.issues?.length || row.evidence?.issues?.length || row.evidence?.khronos?.errors);
}
const categories={all:()=>true,main:isMain,animated:r=>r.clips.length>0,grip:r=>r.targets>0,
  repaired:r=>!!r.repaired,
  chars:character,objects:r=>!character(r),lite,exp:experimental,changed:r=>!!delta(r),same:r=>!delta(r),review:problem};
const sorts={kind:(a,b)=>family(a)-family(b),gain:(a,b)=>delta(b)-delta(a),
  diff:(a,b)=>(b.review?.worst??0)-(a.review?.worst??0),size:(a,b)=>b.triangles_in-a.triangles_in,name:()=>0};
let manifest,rows,filtered=[],current,request=0,mode="textured",pair;
let playing=true,clip=-1,seconds=0,grip=0,last=0,dragging=false,grid=false,ready=false,dirty=true;
const params=new URLSearchParams(location.search);
const batchMode=!window.__sceneWorker&&params.has("audit");

function tile(row,card=false){
  const node=elt("button",null,card?"card":"item");
  node.dataset.id=row.id;
  node.title=row.file;
  const thumb=elt("div",null,"thumb");
  if (row.thumb){
    const pic=elt("img",null);
    pic.loading="lazy"; pic.alt=""; pic.src="/thumb/"+row.id;
    pic.addEventListener("error",()=>pic.replaceWith(icon("Box")));
    thumb.append(pic);
  }else thumb.append(icon(row.skins?"PersonStanding":"Box"));
  const body=elt("div",null);
  const title=elt("b",row.label);
  const meta=elt("small",null);
  if(problem(row)) meta.append(icon("TriangleAlert"));
  if(row.clips.length) meta.append(icon("Clapperboard"));
  meta.append(document.createTextNode(nf(row.triangles_in)+(card?" → "+nf(row.triangles_out):" tris")));
  meta.append(elt("strong",delta(row)?"−"+Math.round(saving(row))+unitPct():t("Igual")));
  body.append(title,meta);
  node.append(thumb,body);
  node.onclick=()=>{showGallery(false); select(row);};
  return node;
}

function filter(){
  const terms=key($("query").value).split(/\s+/).filter(Boolean);
  const order=sorts[$("sort").value];
  filtered=rows.filter(categories[$("group").value])
    .filter(r=>terms.every(t=>r.search.includes(t)))
    .sort((a,b)=>order(a,b)||a.label.localeCompare(b.label,lang)||a.id-b.id);
  $("count").textContent=filtered.length+t(" de ")+rows.length;
  const empty=()=>elt("p",t("No hay modelos con este filtro."),"empty");
  $("catalog").replaceChildren(...(filtered.length?filtered.map(r=>tile(r)):[empty()]));
  $("catalog").scrollTop=0;
  if (grid){
    const n=filtered.reduce((sum,r)=>sum+r.triangles_in,0);
    const m=filtered.reduce((sum,r)=>sum+r.triangles_out,0);
    $("summary").replaceChildren(elt("h1",t("Galería · ")+filtered.length+t(" modelos")),
      elt("p",n?nf(n)+" → "+nf(m)+t(" triángulos · ")+pct(100*(1-m/n))+t(" menos en esta selección. Selecciona una pareja para verla en 3D."):t("Prueba con otro grupo.")));
    $("cards").replaceChildren(...(filtered.length?filtered.map(r=>tile(r,true)):[empty()]));
    $("cards").scrollTop=0;
  }
  highlight(false);
}
function highlight(scroll){
  const active=$("catalog").querySelector("button.selected");
  active?.classList.remove("selected");
  const target=$("catalog").querySelector('[data-id="'+current?.id+'"]');
  target?.classList.add("selected");
  if (scroll) target?.scrollIntoView({block:"nearest"});
  $("prev").disabled=$("next").disabled=!filtered.length;
}
function showGallery(on){
  grid=on;
  $("summary").hidden=$("cards").hidden=!on;
  for (const id of ["workspace","metrics","top"]) $(id).hidden=on;
  $("gallery").classList.toggle("selected",on);
  $("solo").classList.toggle("selected",!on);
  document.body.classList.remove("catalog");
  if (grid) {
    filter();
    if (matchMedia("(max-width:980px)").matches){
      const button=elt("button",t("Filtrar"));
      button.onclick=() => document.body.classList.add("catalog");
      $("summary").prepend(button);
    }
  } else {
    $("cards").replaceChildren();
    highlight(true); pair.resize(); pair.home(); dirty=true;
  }
}
function next(direction){
  if (!filtered.length) return;
  const at=filtered.indexOf(current);
  select(filtered[at<0?0:(at+direction+filtered.length)%filtered.length]);
}
function stat(label,value,next){
  const block=elt("div",null), n=elt("div",value,"value");
  if (next!=null) n.append(elt("i","→"),elt("em",next));
  block.append(elt("small",label),n);
  return block;
}
function header(row){
  heading(row.local?row:manifest.totals,row.local?t("Archivo local"):t("Lote completo"));
  $("name").textContent=row.label;
  $("path").textContent=row.file;
  $("path").title=row.file;
  $("gain").replaceChildren(elt("b",delta(row)?"−"+pct(saving(row)):row.resized_images?.length?t("Solo texturas"):t("Sin cambios")));
  $("gain").classList.toggle("same",!delta(row));
  $("tri0").textContent=nf(row.triangles_in)+" tris";
  $("tri1").textContent=nf(row.triangles_out)+" tris";
  const motion=row.skins?stat(t("Esqueleto y clips"),row.bones+t(" huesos · ")+row.clips.length+" clips"):stat(t("Superficies"),row.primitives+" · "+row.materials+t(" materiales"));
  const quality=row.review?.iou!=null?stat(t("Coincidencia de silueta · media"),pct(row.review.iou,2)):stat(t("Diferencia de silueta · reposo"),delta(row)?pct(row.worst.silhouette_pct,2):t("Idéntica"));
  $("metrics").replaceChildren(stat(t("Vértices"),nf(row.vertices_in),nf(row.vertices_out)),stat(t("Tamaño GLB"),bytes(row.bytes_in),bytes(row.bytes_out)),motion,quality);
}
function report(){
  const r=current,box=$("report"),v=r.review;
  const add=title=>box.append(elt("h3",title));
  const note=text=>box.append(elt("p",text));
  const entry=(name,val)=>{const row=elt("div",null,"row");row.append(elt("span",name),elt("b",val));box.append(row);};
  box.replaceChildren();
  note(r.file);
  if(!r.local&&r.other){
    const url=new URL("http://127.0.0.1:"+r.other.port+"/");
    url.hash=encodeURIComponent(r.file);
    if(clip>=0){
      url.searchParams.set("clip",String(clip));
      url.searchParams.set("at",String(seconds));
      url.searchParams.set("grip",String(grip));
    }
    const link=elt("a",t("Abrir ")+r.other.label+" · "+nf(r.other.triangles)+t(" triángulos ↗"),"alternative");
    link.href=url.href;
    link.target="_blank";
    link.rel="noopener noreferrer";
    box.append(link);
    if(r.other.identical)note(t("Ambas selecciones conservan el mismo GLB."));
    else if(clip>=0)note(t("La otra selección se abrirá en pausa en el mismo instante del clip."));
  }
  add(t("Geometría"));
  entry(t("Triángulos"),nf(r.triangles_in)+" → "+nf(r.triangles_out));
  entry(t("Eliminados"),nf(delta(r))+" · "+pct(saving(r)));
  entry(t("Superficies modificadas"),r.changed+t(" de ")+r.primitives);
  if(r.duration_ms>0)entry(t("Tiempo del intento seleccionado"),fixed((r.duration_ms/1000),2)+" s");
  if(r.config?.auto){
    entry(t("Búsqueda automática"),t("Niveles comprobados")+" · "+nf(r.levels??0));
    entry(t("Error en reposo aplicado"),pct(r.config.error,3));
  }
  if(r.generated_normals)entry(t("Normales suaves"),t("Desde el original"));
  if(r.config?.focus)entry(t("Zona prioritaria"),t("Radio")+" "+r.config.focus.radius_pct+unitPct());
  if(r.pruned_accessors)entry(t("Bloques sin uso eliminados"),nf(r.pruned_accessors));
  if(r.config?.texture_limit){
    const changes=r.resized_images??[];
    entry(t("Texturas reducidas"),nf(changes.length));
    if(changes.length){
      entry(t("Ahorro en texturas"),bytes(changes.reduce((s,img)=>s+img.bytes_in-img.bytes_out,0)));
      note(t("Se han reducido texturas. Revisa los detalles de cerca."));
    }
  }
  if(r.flat_normals)entry(t("Sombreado plano"),t("Normales por cara reconstruidas"));
  const seam=r.config?.uv_seam??r.evidence?.constraints?.uv_seam;
  if(seam!=null)entry(t("Margen en costuras UV"),seam.toLocaleString(locale)+t(" px a 1024"));
  const coverage=r.evidence?.uv;
  if(coverage?.covered){
    entry(t("Cobertura UV nueva"),fixed(coverage.added_pct,3)+unitPct());
    entry(t("Fuera del margen de ")+coverage.pad+" px",fixed(coverage.outside_pct,3)+unitPct());
    note(t("Se mide sobre la unión de las caras UV en una cuadrícula de ")+coverage.side+" × "+coverage.side+t(". Este dato no mide el color final en pantalla."));
  }
  if(r.footprint_supports)entry(t("Apoyos protegidos en XZ"),nf(r.footprint_supports));
  if(r.pinned_vertices)entry(t("Índices externos protegidos"),nf(r.pinned_vertices));
  if(r.repaired){
    entry(t("Pares de bordes unidos"),nf(r.repaired));
    entry(t("Desplazamiento máximo al unir"),pct(r.shift_pct,3));
    note(t("Se han unido bordes muy próximos en la malla rígida. Comprueba las ranuras y las costuras de la textura."));
  }
  if(r.contacts_before||r.contacts_after){
    entry(t("Contactos en reposo"),nf(r.contacts_before)+" → "+nf(r.contacts_after));
    note(t("Son pares de caras en contacto dentro de cada superficie. Pueden incluir capas de ropa o solapamientos del archivo de partida."));
  }
  if(delta(r)){
    entry(t("Error máximo muestreado"),pct(r.worst.max_pct,3));
    entry(t("Diferencia de silueta · peor vista"),pct(r.worst.worst_view_pct,3));
    entry(t("Desviación media de normales"),fixed(r.worst.normal_deg)+"°");
    note(t("Se informa del peor resultado entre las superficies modificadas. El error se mide respecto a la diagonal de cada superficie."));
  }else note(r.resized_images?.length?t("Se conserva la geometría original."):t("Se conserva el GLB original, sin alterar sus datos."));
  if(r.skins){
    add(t("Movimiento"));
    entry(t("Esqueletos · huesos"),r.skins+" · "+r.bones);
    entry(t("Clips · canales"),r.clips.length+" · "+nf(r.animation_channels));
    entry(t("Formas de mezcla"),r.targets);
    if(r.protected_morph) entry(t("Vértices del gesto protegidos"),nf(r.protected_morph));
    if(delta(r)){
      entry(t("Poses preparadas en Rust"),r.pose_count);
      entry(t("Desviación al animar"),pct(r.worst.pose_pct,3));
    }
    const audit=r.evidence?.motion;
    if(audit){
      const sampling=audit.subdivisions>2?t("Claves y ")+(audit.subdivisions-1)+t(" poses intermedias"):
        audit.midpoints?t("Claves, puntos medios y reposo"):t("Claves y reposo");
      entry(sampling,nf(audit.frames)+" poses");
      entry(t("Error máximo de las poses"),pct(audit.max_pct,4));
      entry(t("Poses fuera del margen"),nf(audit.exceeded));
      if(audit.points)entry(t("Puntos comprobados"),nf(audit.points));
      const passes=r.motion_checks?.length??r.motionPasses;
      if(passes>1)entry(t("Pasadas desde el original"),nf(passes));
    }else if(r.local)note(t("Solo se han usado las poses de control. Activa la verificación de claves para ampliar el muestreo."));
    note(r.clips.map(c=>c.name).join(" · "));
  }
  if(v){
    add(t("Verificación independiente"));
    if (r.evidence?.engine) entry(t("Importación en Godot"),t("Verificada"));
    if (r.evidence?.khronos?.errors) note(t("El original ya tenía ")+r.evidence.khronos.errors+t(" errores de validación glTF que siguen presentes. Conviene revisar las normales."));
    if (r.evidence?.issues?.length)note(t("Revisar ")+r.evidence.issues.join(", "));
    if (v.matrices!=null && r.skins) entry(t("Poses comparadas en el visor"),v.matrices);
    if (v.views) {
      entry(t("Vistas renderizadas"),v.views);
      entry(t("Silueta · coincidencia media"),pct(v.iou,3));
      entry(t("Diferencia máxima de silueta"),pct(v.worst,3));
      entry(t("Diferencia media de color"),pct(v.color,3));
    }
    for (const message of v.issues??[]) note(message);
  }
  note(t("Los valores proceden de muestras. El rendimiento final depende de las instancias, los niveles de detalle, los materiales y el dispositivo."));
  if(!$("dialog").open)$("dialog").showModal();
}
function updatePlay(){
  $("play").replaceChildren(icon(playing?"Pause":"Play"));
  $("play").title=playing?t("Pausar (espacio)"):t("Reproducir (espacio)");
  last=performance.now();
  dirty=true;
}
function setClip(i){
  clip=i; seconds=0;
  const duration=pair.clips[i]?.duration||1;
  $("time").max=String(duration); $("time").value="0"; $("clip").value=String(i);
  dirty=true;
}
async function select(row){
  current=row;
  const restored=!!row.restored;
  document.body.classList.toggle("restored",restored);
  $("screen").setAttribute("aria-label",t(restored?"Vista 3D del resultado guardado":"Comparador tridimensional con cámaras sincronizadas"));
  $("save").disabled=true;
  const token=++request;
  document.body.classList.remove("catalog");
  highlight(true);
  header(row);
  if(!row.local)history.replaceState(null,"","#"+encodeURIComponent(row.file));
  ready=false;
  $("message").textContent=t("Abriendo la pareja de modelos…");
  $("message").hidden=false;
  $("timeline").hidden=$("static").hidden=$("gesture").hidden=true;
  try{
    const previous=$("clip").selectedOptions[0]?.textContent;
    if (!await pair.load(row) || token!==request) return;
    if (pair.clips.length!==row.clips.length) throw new Error(t("No se han cargado todos los clips."));
    $("clip").replaceChildren(...pair.clips.map((c,i)=>new Option(c.name||"Clip "+(i+1),String(i))));
    let i=pair.clips.findIndex(c=>c.name===previous);
    if (i<0) i=pair.clips.findIndex(c=>/^idle$/i.test(c.name));
    if (i<0) i=pair.clips.findIndex(c=>/idle/i.test(c.name));
    if (i<0 && pair.clips.length) i=0;
    setClip(i);
    pair.material(mode);
    grip=0; $("grip").value="0";
    $("gesture").hidden=!pair.hasGrip;
    $("static").hidden=i>=0;
    $("timeline").hidden=i<0;
    $("message").hidden=true;
    ready=true;
    $("save").disabled=false;
    updatePlay();
    pair.resize();pair.home();
    dirty=true;
  }catch(e){
    if (token!==request) return;
    // Failure to display a valid export must not block its download.
    $("save").disabled=!row.local?.result;
    $("message").textContent=e.message;
    $("message").hidden=false;
    console.error(e);
  }
}
let visible=true;
function tick(now){
  if (batchMode) return;
  requestAnimationFrame(tick);
  const elapsed=Math.max(0,Math.min(.1,(now-last)/1000));
  last=now;
  if (!ready || grid || document.hidden || !visible) return;
  if (pair.controls.autoRotate) pair.controls.update(elapsed);
  if (clip>=0 && playing && !dragging){
    seconds=(seconds+elapsed*Number($("speed").value))%(pair.clips[clip].duration||1);
    dirty=true;
  }
  if(dirty) {
    pair.pose(clip,seconds,grip);
    pair.draw();
    if(clip>=0) {
      $("time").value=String(seconds);
      $("seconds").textContent=fixed(seconds)+" / "+fixed(pair.clips[clip].duration)+" s";
    }
    dirty=false;
  }
}
function reflectSize(){
  const expanded=document.body.classList.contains("wide");
  const button=$("full");
  button.title=expanded?t("Restaurar vista"):t("Ampliar comparación");
  button.setAttribute("aria-label",button.title);
  button.setAttribute("aria-pressed",String(expanded));
  button.replaceChildren(icon(expanded?"Minimize":"Maximize"));
}
function expand(on){
  document.body.classList.toggle("wide",on);
  $("main").scrollTop=0;
  reflectSize();
  pair.resize();pair.home();dirty=true;
}
function bind(){
  $("catalog").onclick=e=>e.stopPropagation();
  $("showCatalog").onclick=()=>document.body.classList.add("catalog");
  $("closeCatalog").onclick=()=>document.body.classList.remove("catalog");
  $("query").oninput=$("group").onchange=$("sort").onchange=filter;
  $("gallery").onclick=()=>showGallery(true);
  $("solo").onclick=()=>showGallery(false);
  $("next").onclick=()=>next(1); $("prev").onclick=()=>next(-1);
  $("details").onclick=report; $("close").onclick=()=>$("dialog").close();
  $("play").onclick=()=>{playing=!playing;updatePlay();};
  $("clip").onchange=()=>setClip(Number($("clip").value));
  $("time").onpointerdown=()=>{dragging=true;};
  $("time").oninput=()=>{seconds=Number($("time").value);playing=false;updatePlay();};
  window.addEventListener("pointerup",()=>dragging=false);
  window.addEventListener("pointercancel",()=>dragging=false);
  $("grip").oninput=()=>{grip=Number($("grip").value);dirty=true;};
  $("auto").onclick=()=>{
    pair.controls.autoRotate=!pair.controls.autoRotate;
    $("auto").classList.toggle("selected",pair.controls.autoRotate);dirty=true;
  };
  $("home").onclick=()=>{pair.home();dirty=true;};
  // A standalone editor owns its history. When embedded, the host handles Back.
  const ownHistory=window.top===window&&!!window.__sceneWorker&&/^https?:$/.test(location.protocol);
  $("full").onclick=()=>{
    const on=!document.body.classList.contains("wide");
    if(ownHistory&&on)history.pushState({moldeExpanded:true},"");
    if(ownHistory&&!on&&history.state?.moldeExpanded)history.back();
    expand(on);
  };
  if(ownHistory)window.addEventListener("popstate",()=>{
    if(current)expand(!!history.state?.moldeExpanded);
  });
  const visibility=new IntersectionObserver(([entry])=>{
    visible=entry.isIntersecting;
    if(visible){last=performance.now();dirty=true;}
  });
  visibility.observe($("screen"));
  document.addEventListener("keydown",event=>{
    if($("dialog").open || $("importer").open || event.ctrlKey || event.metaKey || event.altKey) return;
    if(event.key==="Escape"){
      document.body.classList.remove("catalog");
      if(document.body.classList.contains("wide"))$("full").click();
    }
    if(grid || ["INPUT","SELECT","TEXTAREA"].includes(event.target.tagName)) return;
    if(event.defaultPrevented)return;
    if(!window.__sceneWorker&&event.key==="ArrowLeft") next(-1);
    if(!window.__sceneWorker&&event.key==="ArrowRight") next(1);
    if(event.key==="r"||event.key==="R") $("home").click();
    if(event.code==="Space" && clip>=0){event.preventDefault();$("play").click();}
  });
  for (const el of document.querySelectorAll("[data-mat]")) el.onclick=()=>{
    mode=el.dataset.mat;
    pair.material(mode);dirty=true;
    for(const other of $("materials").children) other.classList.toggle("selected",other===el);
  };
  for (const el of document.querySelectorAll("[data-view]")) el.onclick=()=>{
    const wipe=el.dataset.view==="wipe";
    pair.mode=el.dataset.view;
    moveSplit(.5);
    $("stage").classList.toggle("wipe",wipe);
    pair.resize();pair.home();dirty=true;
    for(const other of $("views").children) other.classList.toggle("selected",other===el);
  };
  function moveSplit(value){
    pair.split=Math.max(.02,Math.min(.98,value));
    $("divider").style.left=(100*pair.split)+"%";
    $("handle").setAttribute("aria-valuenow",String(Math.round(100*pair.split)));
    dirty=true;
  }
  $("handle").onkeydown=e=>{
    const v={ArrowLeft:pair.split-.025,ArrowRight:pair.split+.025,Home:.02,End:.98}[e.key];
    if(v!=null){e.preventDefault();moveSplit(v);}
  };
  $("handle").onpointerdown=e=>$("handle").setPointerCapture(e.pointerId);
  $("handle").onpointermove=e=>{
    if (!$("handle").hasPointerCapture(e.pointerId)) return;
    const rect=$("stage").getBoundingClientRect();
    moveSplit((e.clientX-rect.x)/rect.width);
  };
  const observer=new ResizeObserver(()=>{if(!grid){pair.resize();dirty=true;}});
  observer.observe($("stage"));
  $("screen").addEventListener("pointerdown",()=>$("help").style.opacity="0");
  $("screen").addEventListener("webglcontextlost",()=>{$("message").textContent=t("Se ha perdido el contexto 3D. Recarga la vista."); $("message").hidden=false;ready=false;});
}
function heading(totals,title){
  if(totals)$("sum").replaceChildren(document.createTextNode(title),elt("b",nf(totals.triangles_in)+" → "+nf(totals.triangles_out)),elt("em","−"+pct(saving(totals))));
}
async function add(row){
  document.body.classList.remove("emptyScene");
  $("main").scrollTop=0;
  const previous=rows.findIndex(r=>r.local);
  row.id=previous<0?rows.length:previous;
  row.label=label(row);
  row.search=key(row.file+" "+row.label+" "+row.clips.map(c=>c.name).join(" "));
  rows[row.id]=row;
  $("group").value="all";$("query").value="";
  if(grid)showGallery(false);
  filter();
  await select(row);
}
async function start(){
  const offline=!!window.__sceneWorker;
  document.body.classList.toggle("standalone",offline);
  if(offline)document.querySelector("header nav").append($("save"));
  document.body.classList.toggle("emptyScene",offline);
  manifest=offline?{title:t("Escenas"),rows:[],local:true}:await (await fetch("/manifest.json")).json();
  rows=manifest.rows;
  for(const row of rows){row.label=label(row);row.search=key(row.file+" "+row.label+" "+row.clips.map(c=>c.name).join(" "));}
  if(!window.WebAssembly||!window.Worker)throw new Error(t("Se necesita un navegador reciente con WebAssembly y trabajadores web."));
  try{pair=new Pair($("screen"),()=>{dirty=true;});}
  catch(e){throw new Error(t("No se pudo iniciar el visor 3D. Comprueba que WebGL 2 esté disponible o prueba otro navegador."),{cause:e});}
  if(batchMode){
    window.auditPair=async(id,options)=>measure(pair,rows[id],options);
    window.capturePair=async(id,options)=>snapshots(pair,rows[id],options);
    window.testReady=true;
    return;
  }
  $("project").textContent=manifest.title;
  document.title=manifest.title+" · Molde";
  heading(manifest.totals,t("Lote completo"));
  mountLocal({available:manifest.local,current:()=>current,add});
  bind();
  onLanguage(()=>{
    reflectSize();
    fmt=new Intl.NumberFormat(locale,{useGrouping:"always"});
    if(offline)manifest.title=t("Escenas");
    $("project").textContent=manifest.title;
    document.title=manifest.title+" · Molde";
    filter();
    if(current){
      if(current.restored)$("screen").setAttribute("aria-label",t("Vista 3D del resultado guardado"));
      header(current);
      updatePlay();
      if($("dialog").open)report();
    }else{
      heading(manifest.totals,t("Lote completo"));
      $("name").textContent=t("Vista comparada");
      $("message").textContent=t("Abre un GLB para empezar.");
    }
  });
  filter();
  let requested;
  try{requested=decodeURIComponent(location.hash.slice(1));}catch{/* Un ancla incompleta no impide abrir el visor. */}
  const first=rows.find(r=>r.file===requested) ??
    rows.find(isMain) ?? filtered[0];
  requestAnimationFrame(tick);
  if(first){
    await select(first);
    const index=Number(params.get("clip"));
    const at=Number(params.get("at"));
    const hand=Number(params.get("grip"));
    if(ready&&first.other&&params.has("clip")&&params.has("at")&&Number.isInteger(index)
      &&pair.clips[index]&&Number.isFinite(at)&&Number.isFinite(hand)){
      playing=false;
      setClip(index);
      seconds=Math.max(0,Math.min(pair.clips[index].duration,at));
      grip=Math.max(0,Math.min(hand,1));
      $("grip").value=String(grip);
      updatePlay();
      // Evita que el enlace de otro personaje herede la posición previa.
      history.replaceState(null,"",location.pathname+location.hash);
    }
  }
  else {
    $("name").textContent=t("Vista comparada");
    $("message").textContent=t("Abre un GLB para empezar.");
    $("timeline").hidden=$("gesture").hidden=true;
  }
  if (!offline&&params.get("vista")==="galeria") showGallery(true);
  window.testReady=true;
}
start().catch(e=>{
  console.error(e);
  const fatal=$("fatal");
  fatal.hidden=false;
  fatal.textContent=t("No se ha podido abrir el comparador. ")+e.message;
  // A device can lose graphics support after the reduction. Keep a direct
  // download available on the editor URL even when WebGL will not start.
  if(window.__sceneWorker&&!$("importer").open){
    const recovery=$("lastResult");
    fatal.append(recovery);
    mountLatest(recovery).refresh();
  }
});
