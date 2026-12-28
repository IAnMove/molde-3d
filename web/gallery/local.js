import {t,fixed,onLanguage,engineMessage} from "../language.js";
import {mountLatest,saveLatest,outputName} from "./recovery.js";
import {makeExample} from "./example.js";
import {mountFocus} from "./focus.js";
const $=id=>document.getElementById(id);
const balanced={ratio:4.5,error:.4,motion:.65,silhouette:1,normal:15,frames:13};
const profiles={
  balanced,
  auto:{...balanced,auto:true},
  near:{...balanced,auto:true,screen:768},
  mobile:{...balanced,auto:true,texture:1024},
  detail:{ratio:9,error:.23,motion:.48,silhouette:.45,normal:11,frames:13},
  distant:{ratio:2.5,error:.6,motion:.9,silhouette:1.5,normal:17,frames:13}
};

function settings(){
  const p=profiles[$("quality").value];
  const px=p.auto?Number($("screenSize").value):0;
  const error=Math.min($("restLimit").valueAsNumber,px?100/px:Infinity);
  return {ratio:$("percent").valueAsNumber/100,error,motion_error:$("poseLimit").valueAsNumber,
    smooth_missing:$("smoothMissing").checked,auto:!!p.auto,texture_limit:Number($("textureLimit").value)||null,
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
    generated_normals:data.parts.some(p=>p.generated_normals),levels:sum(p=>p.attempts.length),local:{source,result},worst,contacts_before:sum(p=>p.contacts_before),contacts_after:sum(p=>p.contacts_after),
    repaired:sum(p=>p.repair?.pairs??0),protected_morph:sum(p=>p.morph_vertices),
    footprint_supports:sum(p=>p.footprint_supports??0),flat_normals:data.parts.some(p=>p.flat_normals),
    pinned_vertices:sum(p=>p.pinned_vertices??0),
    shift_pct:Math.max(0,...data.parts.map(p=>p.repair?.max_shift_pct??0)),
    evidence:{motion:data.motion_checks?.at(-1)},thumb:false};
}

function download(row){
  const url=row.local ? URL.createObjectURL(new Blob([row.local.result],{type:"model/gltf-binary"})) : "/result/"+row.id;
  const a=document.createElement("a");
  a.download=outputName(row.file);
  a.href=url;
  a.click();
  if(row.local) setTimeout(()=>URL.revokeObjectURL(url),30_000);
}

export function mountLocal({available,current,add}){
  $("save").onclick=()=>{if(current()) download(current());};
  if(!available)return;
  $("open").hidden=false;
  const dialog=$("importer"),status=$("convertStatus"),choose=$("sceneFile");
  const focus=mountFocus();
  dialog.addEventListener("close",focus.close);
  let file=null,worker=null,token=0,example=false,saving=false;
  const remember=$("rememberOutput"), notice=$("saveState");
  const preference="molde.rememberOutput";
  const storedInWeb=/^https?:$/.test(location.protocol);
  let state="";
  function showState(text,warning=false){
    state=text;
    notice.textContent=t(text);
    notice.hidden=!state;
    notice.classList.toggle("warning",warning);
  }
  // file: storage is browser-dependent. The downloaded HTML remains usable
  // offline and opts into persistence only when explicitly requested.
  remember.checked=storedInWeb;
  try{
    const choice=localStorage.getItem(preference);
    if(choice!==null)remember.checked=choice==="yes";
  }catch{/* No access to preferences. */}
  remember.onchange=()=>{
    try{localStorage.setItem(preference,remember.checked?"yes":"no");}catch{/* This tab only. */}
  };
  const last=mountLatest($("lastResult"),{
    preview:restore,
    onChange(entry){
      const id=document.body.dataset.savedResult;
      if(id&&id!==entry?.id){
        delete document.body.dataset.savedResult;
        showState("Solo en esta pestaña. Descarga el GLB antes de recargar.",true);
      }
    }
  });
  async function restore(entry){
    if(worker||saving)return;
    const id=++token;
    try{
      const result=await entry.glb.arrayBuffer();
      if(id!==token)return;
      // Only load the output. The original is intentionally absent after reload.
      const row={...entry.summary,local:{result},restored:true,thumb:false};
      file=null;example=false;focus.load(null);showFile();$("convert").disabled=true;
      document.body.dataset.savedResult=entry.id;
      showState("Vista 3D del resultado guardado");
      message("");dialog.close();
      await add(row);
    }catch{
      if(id===token)message("No se pudo abrir la copia. Puedes descargar el GLB o elegir otro archivo.",true);
    }
  }
  async function rememberResult(row,isExample){
    delete document.body.dataset.savedResult;
    if(!remember.checked){
      showState("Solo en esta pestaña. Descarga el GLB antes de recargar.",true);
      return;
    }
    // Commit before allocating the WebGL comparison. Even if the viewer
    // exhausts graphics memory, the download survives a page reload.
    saving=true;
    clearInterval(interval);
    worker.terminate();
    $("cancelWork").hidden=true;
    message("Guardando el resultado en este navegador…");
    try{
      const entry=await saveLatest(row,isExample);
      if(entry){
        last.publish(entry);
        document.body.dataset.savedResult=entry.id;
        showState("Copia guardada en este navegador");
      }else showState("La demo no ha reemplazado tu último GLB.");
    }catch{
      showState("No se pudo guardar una copia en este navegador. Descarga el GLB antes de recargar.",true);
    }finally{saving=false;}
  }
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
      stage==="textures"?t("Reduciendo texturas"):
      stage==="verify"?t("Verificando el archivo"):
      stage==="done"?t("Preparando la comparación"):t("Analizando el GLB");
    showStage();
  }

  function preset(){
    const profile=profiles[$("quality").value];
    $("percent").value=profile.ratio;
    $("targetRatio").hidden=$("manualHelp").hidden=!!profile.auto;
    $("autoHelp").hidden=$("screenRow").hidden=!profile.auto;
    $("percent").disabled=!!profile.auto;
    $("screenSize").value=String(profile.screen??0);
    $("smoothMissing").checked=!!profile.screen;
    $("textureLimit").value=String(profile.texture||"");
    $("restLimit").value=profile.error;
    $("poseLimit").value=profile.motion;
    $("uvLimit").value=({detail:"1.5",balanced:"2.25",auto:"2.25",near:"2.25",mobile:"2.25",distant:"5"})[$("quality").value];
    showTip();
  }
  function showTip(){
    $("smoothHelp").hidden=!$("smoothMissing").checked;
    $("screenHelp").hidden=$("screenRow").hidden||$("screenSize").value==="0";
    $("textureHelp").hidden=!$("textureLimit").value;
    $("presetTip").textContent={
      detail:t("Para primeros planos y detalles pequeños."),
      near:t("Para ver de cerca. Ajusta el error a una diagonal de 768 px y suaviza esculturas sin normales."),
      auto:t("Busca menos caras con los límites de Equilibrada. Puede tardar más y perder detalle de cerca."),
      mobile:t("Usa Auto y limita las texturas compatibles a 1024 px. Puede perder detalle."),
      balanced:t("Punto de partida para personajes y objetos del juego."),
      distant:t("Para vistas lejanas. Admite cambios más visibles en forma y color.")
    }[$("quality").value];
  }
  $("quality").onchange=preset;
  $("screenSize").onchange=$("smoothMissing").onchange=()=>{
    if($("quality").value==="near"&&($("screenSize").value!=="768"||!$("smoothMissing").checked))$("quality").value="auto";
    showTip();
  };
  $("textureLimit").onchange=()=>{
    if($("quality").value==="mobile"&&$("textureLimit").value!=="1024")$("quality").value="auto";
    showTip();
  };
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
  function load(selected,builtIn=false){
    if(!selected)return;
    ++token;
    example=builtIn;
    const valid=/\.glb$/i.test(selected.name)&&selected.size>=20;
    file=valid?selected:null;
    focus.load(file);
    showFile();
    $("convert").disabled=!valid;
    message(file?"":"Selecciona un archivo GLB válido.",!valid);
  }
  function showFile(){
    $("chosenName").textContent=file?file.name:t("Selecciona o arrastra un GLB");
    $("chosenSize").textContent=file?fixed(file.size/1e6)+t(" MB · Cambiar archivo"):t("GLB 2.0 con sus recursos integrados");
  }
  onLanguage(()=>{
    showTip();showFile();last.render();
    notice.textContent=t(state);
    if(worker&&!saving&&lastProgress)progress(lastProgress);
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
    if(saving)return;
    if(worker){stop();message("Proceso cancelado.");}
  });
  $("cancelWork").onclick=()=>{if(!saving){stop();message("Proceso cancelado.");}};
  choose.onchange=()=>{load(choose.files[0]);choose.value="";};
  $("tryExample").onclick=()=>{
    if(worker)return;
    try{load(makeExample(),true);$("sceneForm").requestSubmit();}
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
    const input=file,isExample=example;
    try{
      const options=settings();
      options.focus=focus.value();
      focus.close();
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
          await rememberResult(row,isExample);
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
  if(!current()&&window.__sceneWorker)open();
  const initial=last.refresh();
  if(!current()&&window.__sceneWorker){
    const url=new URL(location.href);
    const requested=url.hash.match(/^#result-([0-9-]+)$/)?.[1];
    const demo=(url.searchParams.get("example")??url.searchParams.get("ejemplo"))==="mimo";
    if((requested||demo)&&storedInWeb&&window.top===window){
      // A reload should offer the saved download without automatically
      // computing the demo again or re-entering an inaccessible viewer.
      url.hash="";
      url.searchParams.delete("example");url.searchParams.delete("ejemplo");
      history.replaceState(null,"",url);
    }
    if(requested){
      initial.then(entry=>{
        if(file||current()||worker)return;
        if(entry?.id===requested)restore(entry);
        else message("No se encontró el resultado en este navegador.",true);
      });
    }else if(demo)$("tryExample").click();
  }
}
