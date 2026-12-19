import {t,fixed,onLanguage,engineMessage} from "../language.js";
// Se mantiene solo el último par importado en la memoria de esta pestaña.
import {makeExample} from "./example.js";
const $=id=>document.getElementById(id);
const profiles={
  balanced:{ratio:4.5,error:.4,motion:.65,silhouette:1,normal:15,frames:13},
  detail:{ratio:9,error:.23,motion:.48,silhouette:.45,normal:11,frames:13},
  distant:{ratio:2.5,error:.6,motion:.9,silhouette:1.5,normal:17,frames:13}
};

function settings(){
  const p=profiles[$("quality").value];
  const error=$("restLimit").valueAsNumber;
  return {ratio:$("percent").valueAsNumber/100,error,motion_error:$("poseLimit").valueAsNumber,
    resolution:448,frames:p.frames,max_silhouette:p.silhouette,max_normal:p.normal,
    refine_motion:$("checkMotion").value!=="0",motion_subdivisions:Number($("checkMotion").value)||2,
    preserve_footprint:$("footprint").checked,
    uv_seam:$("uvLimit").value===""?null:Number($("uvLimit").value),
    reproject:true,seam_gap:$("mend").checked?Math.min(error,.21):0};
}

function prepareRow(file,source,result,data){
  const reduced=data.parts.filter(p=>p.triangles_out<p.triangles_in);
  const fields=["max_pct","mean_pct","pose_pct","silhouette_pct","worst_view_pct","normal_deg"];
  const worst=Object.fromEntries(fields.map(key=>[key,Math.max(0,...reduced.map(p=>p.attempts.at(-1).metrics[key]))]));
  const sum=fn=>data.parts.reduce((n,p)=>n+fn(p),0);
  return {...data,file:file.name,primitives:data.parts.length,changed:reduced.length,
    local:{source,result},worst,contacts_before:sum(p=>p.contacts_before),contacts_after:sum(p=>p.contacts_after),
    repaired:sum(p=>p.repair?.pairs??0),protected_morph:sum(p=>p.morph_vertices),
    footprint_supports:sum(p=>p.footprint_supports??0),flat_normals:data.parts.some(p=>p.flat_normals),
    pinned_vertices:sum(p=>p.pinned_vertices??0),
    shift_pct:Math.max(0,...data.parts.map(p=>p.repair?.max_shift_pct??0)),
    evidence:{motion:data.motion_checks?.at(-1)},thumb:false};
}

function download(row){
  const url=row.local ? URL.createObjectURL(new Blob([row.local.result],{type:"model/gltf-binary"})) : "/result/"+row.id;
  const a=document.createElement("a");
  a.download=row.file.split("/").pop().replace(/\.glb$/i,"")+"-molde.glb";
  a.href=url;
  a.click();
  if(row.local) setTimeout(()=>URL.revokeObjectURL(url),30_000);
}

export function mountLocal({available,current,add}){
  $("save").onclick=()=>{if(current()) download(current());};
  if(!available)return;
  $("open").hidden=false;
  const dialog=$("importer"),status=$("convertStatus"),choose=$("sceneFile");
  let file=null,worker=null,token=0;
  let interval=null,started=0,attempt=1,phase="",lastProgress="",lastStatus="";
  function showStage(){
    const time=Math.floor((performance.now()-started)/1000);
    const duration=time>=60?Math.floor(time/60)+" min "+time%60+" s":time+" s";
    message(phase+(attempt>1?t(" · Intento ")+attempt:"")+" · "+duration);
  }
  function progress(data){
    lastProgress=data;
    const [stage,x,n]=data.split(" ");
    if(stage==="reduce")attempt=Number(x);
    phase=stage==="poses"?t("Comprobando poses ")+x+t(" de ")+n:
      stage==="surface"?t("Reduciendo superficie ")+x+t(" de ")+n:
      stage==="verify"?t("Verificando el archivo"):
      stage==="done"?t("Preparando la comparación"):t("Analizando el GLB");
    showStage();
  }

  function preset(){
    const profile=profiles[$("quality").value];
    $("percent").value=profile.ratio;
    $("restLimit").value=profile.error;
    $("poseLimit").value=profile.motion;
    $("uvLimit").value=({detail:"1.5",balanced:"2.25",distant:"5"})[$("quality").value];
    showTip();
  }
  function showTip(){
    $("presetTip").textContent={
      detail:t("Para primeros planos y detalles pequeños."),
      balanced:t("Punto de partida para personajes y objetos del juego."),
      distant:t("Para vistas lejanas. Admite cambios más visibles en forma y color.")
    }[$("quality").value];
  }
  $("quality").onchange=preset;
  preset();

  function stop(){
    ++token;
    clearInterval(interval);
    worker?.terminate();
    worker=null;
    dialog.classList.remove("busy");
    $("fields").disabled=false;
    $("convert").disabled=!file;
    $("cancelWork").hidden=true;
  }
  function message(text,error=false){
    lastStatus=text;
    status.textContent=engineMessage(text);
    status.classList.toggle("error",error);
  }
  function load(selected){
    if(!selected)return;
    const valid=/\.glb$/i.test(selected.name)&&selected.size>=20;
    file=valid?selected:null;
    showFile();
    $("convert").disabled=!valid;
    message(file?"":"Selecciona un archivo GLB válido.",!valid);
  }
  function showFile(){
    $("chosenName").textContent=file?file.name:t("Selecciona o arrastra un GLB");
    $("chosenSize").textContent=file?fixed(file.size/1e6)+t(" MB · Cambiar archivo"):t("GLB 2.0 con sus recursos integrados");
  }
  onLanguage(()=>{
    showTip();showFile();
    if(worker&&lastProgress)progress(lastProgress);
    else status.textContent=engineMessage(lastStatus);
  });
  function open(){
    $("dismiss").hidden=!current();
    if(!dialog.open) dialog.showModal();
  }
  $("open").onclick=open;
  $("dismiss").onclick=()=>dialog.close();
  dialog.addEventListener("cancel",e=>{
    if(worker||!current())e.preventDefault();
    if(worker){stop();message("Proceso cancelado.");}
  });
  $("cancelWork").onclick=()=>{stop();message("Proceso cancelado.");};
  choose.onchange=()=>{load(choose.files[0]);choose.value="";};
  $("tryExample").onclick=()=>{
    if(worker)return;
    try{load(makeExample());$("sceneForm").requestSubmit();}
    catch(error){fail(error);}
  };
  window.addEventListener("dragover",e=>{
    if(e.dataTransfer?.types.includes("Files")){e.preventDefault();e.dataTransfer.dropEffect="copy";}
  });
  window.addEventListener("drop",e=>{
    if(!e.dataTransfer?.files.length)return;
    e.preventDefault();
    if(worker||$("dialog").open)return;
    open();
    load(e.dataTransfer.files[0]);
  });
  function fail(err){
    stop();message(err?.message||String(err),true);
  }
  $("sceneForm").onsubmit=async e=>{
    e.preventDefault();
    if(!file||worker)return;
    const id=++token;
    const input=file;
    try{
      const options=settings();
      started=performance.now();attempt=1;lastProgress="";
      $("fields").disabled=true;
      $("convert").disabled=true;
      $("cancelWork").hidden=false;
      dialog.classList.add("busy");
      message("Preparando el motor de Rust…");
      $("convertStatus").scrollIntoView({block:"nearest"});
      const source=await input.arrayBuffer();
      if(id!==token)return;
      const view=new DataView(source);
      if(view.getUint32(0,true)!==0x46546c67||view.getUint32(4,true)!==2||view.getUint32(8,true)!==source.byteLength)
        throw new Error(t("Se necesita un GLB 2.0 completo."));
      if(window.__sceneWorker){
        const url=URL.createObjectURL(new Blob([window.__sceneWorker],{type:"text/javascript"}));
        try{worker=new Worker(url);}finally{URL.revokeObjectURL(url);}
      }else worker=new Worker("/motor.js");
      worker.onerror=event=>{
        if(id===token)fail(event.message||t("No se pudo ejecutar el motor local."));
      };
      worker.onmessage=async({data})=>{
        if(id!==token)return;
        if(typeof data==="string"){progress(data);return;}
        if(data.error){fail(data.error);return;}
        if(data.ready){
          progress("start");
          interval=setInterval(showStage,1000);
          return;
        }
        try{
          const row=prepareRow(input,source,data.output,data.report);
          stop();message("");dialog.close();
          await add(row);
        }catch(error){fail(error);}
      };
      const copy=source.slice(0);
      worker.postMessage({input:copy,options},[copy]);
    }catch(err){
      if(id===token) fail(err);
    }
  };
  if(!current()&&window.__sceneWorker){
    open();
    const params=new URLSearchParams(location.search);
    if((params.get("example")??params.get("ejemplo"))==="mimo")$("tryExample").click();
  }
}
