// The preview is optional. Only mesh/primitive/vertex indices and a radius go
// to the worker. Never send a transformed point or a deformed pose to Rust.
import * as T from "three";
import {OrbitControls} from "three/addons/controls/OrbitControls.js";
import {t,onLanguage} from "../language.js";
import {parseLocal} from "./pair.js";

const $=id=>document.getElementById(id);
function release(root){
  const resources=new Set();
  root.traverse(o=>{
    if(o.geometry)resources.add(o.geometry);
    if(o.skeleton)resources.add(o.skeleton);
    if(o.material)for(const m of [o.material].flat()){
      resources.add(m);
      for(const v of Object.values(m))if(v?.isTexture)resources.add(v);
    }
  });
  for(const item of resources){
    if(item.isTexture)item.image?.close?.();
    item.dispose();
  }
}

function preview(canvas,gltf,current,choose){
  const root=gltf.scene, objects=[], uniforms=new Map();
  const bounds=new T.Box3().setFromObject(root);
  const size=bounds.getSize(new T.Vector3()).length();
  if(!Number.isFinite(size)||size<=0)throw Error("Empty scene");
  const center=bounds.getCenter(new T.Vector3());
  root.traverse(obj=>{
    if(!obj.isMesh||obj.isInstancedMesh||!obj.geometry.attributes.position)return;
    const ids=gltf.parser.associations.get(obj);
    if(!Number.isInteger(ids?.meshes)||!Number.isInteger(ids?.primitives))return;
    const mask={value:new T.Vector4(0,0,0,-1)};
    uniforms.set(obj,{mask,mesh:ids.meshes,primitive:ids.primitives});
    // Each draw uses its own uniform, even if materials are shared. Interpolate
    // undeformed source coordinates so the preview matches the rest-space ball.
    const material=obj.material.clone();
    material.onBeforeCompile=shader=>{
      shader.uniforms.focusBall=mask;
      shader.vertexShader="varying vec3 restPosition;\n"+shader.vertexShader.replace(
        "#include <begin_vertex>","#include <begin_vertex>\nrestPosition=position;");
      shader.fragmentShader="varying vec3 restPosition; uniform vec4 focusBall;\n"+shader.fragmentShader.replace(
        "#include <opaque_fragment>",`
        if(focusBall.w>0.0){
          float r=distance(restPosition,focusBall.xyz)/focusBall.w;
          float region=0.36*(1.0-smoothstep(0.5,1.0,r));
          float edge=0.95*(1.0-smoothstep(0.01,0.045,abs(r-1.0)));
          outgoingLight=mix(outgoingLight,vec3(0.03,1.0,0.64),region+edge);
        }
        #include <opaque_fragment>`);
    };
    obj.material.dispose();
    obj.material=material;
    objects.push(obj);
  });
  if(!objects.length)throw Error("No pickable meshes");
  const renderer=new T.WebGLRenderer({canvas,antialias:true,powerPreference:"low-power"});
  let controls,observer;
  function dispose(){
    observer?.disconnect();
    controls?.dispose();
    canvas.onpointerdown=canvas.onpointerup=canvas.onpointercancel=null;
    renderer.dispose();
    renderer.forceContextLoss();
  }
  try{
    const scene=new T.Scene(),camera=new T.PerspectiveCamera(36,1,size/10000,size*50);
    const light=new T.DirectionalLight(0xfff8ea,2);
    light.position.set(1,2,3);
    scene.add(root,new T.HemisphereLight(0xfff9ee,0xacc4d9,1.75),camera);
    camera.add(light);
    camera.position.copy(center).add(new T.Vector3(0,0,size*1.35));
    renderer.setPixelRatio(Math.min(window.devicePixelRatio,1.5));
    renderer.setClearColor(0x202c33);
    controls=new OrbitControls(camera,canvas);
    controls.target.copy(center);
    controls.minDistance=size*.01;
    controls.maxDistance=size*6;
    controls.update();
    controls.saveState();
    const draw=()=>renderer.render(scene,camera);
    controls.addEventListener("change",draw);
    function sizeToPanel(){
      if(!canvas.clientWidth||!canvas.clientHeight)return;
      renderer.setSize(canvas.clientWidth,canvas.clientHeight,false);
      camera.aspect=canvas.clientWidth/canvas.clientHeight;
      camera.updateProjectionMatrix();
      draw();
    }
    const show=selection=>{
      for(const [obj,{mask,mesh,primitive}] of uniforms){
        mask.value.w=-1;
        if(!selection||mesh!==selection.mesh||primitive!==selection.primitive)continue;
        const pos=obj.geometry.attributes.position;
        const c=new T.Vector3().fromBufferAttribute(pos,selection.vertex);
        const diag=new T.Box3().setFromBufferAttribute(pos).getSize(new T.Vector3()).length();
        mask.value.set(c.x,c.y,c.z,diag*selection.radius_pct/100);
      }
      draw();
    };
    const ray=new T.Raycaster();
    let down;
    canvas.onpointerdown=e=>{
      down=e.isPrimary&&e.button===0?[e.clientX,e.clientY]:null;
    };
    canvas.onpointercancel=()=>{down=null;};
    canvas.onpointerup=e=>{
      const from=down;down=null;
      if(!from||Math.hypot(e.clientX-from[0],e.clientY-from[1])>5)return;
      const box=canvas.getBoundingClientRect();
      ray.setFromCamera({x:2*(e.clientX-box.left)/box.width-1,y:1-2*(e.clientY-box.top)/box.height},camera);
      const hit=ray.intersectObjects(objects,false)[0];
      if(!hit?.face)return;
      const {object,face,point}=hit;
      const {mesh,primitive}=uniforms.get(object);
      const distance=i=>object.getVertexPosition(i,new T.Vector3()).applyMatrix4(object.matrixWorld).distanceToSquared(point);
      const vertex=[face.a,face.b,face.c].sort((a,b)=>distance(a)-distance(b))[0];
      choose({mesh,primitive,vertex,radius_pct:Number($("focusRadius").value)});
    };
    observer=new ResizeObserver(sizeToPanel);
    observer.observe(canvas);
    sizeToPanel();show(current);
    return {show,dispose,reset:()=>controls.reset()};
  }catch(error){dispose();throw error;}
}

export function mountFocus(){
  const section=$("focusSection"),panel=$("focusPanel"),slider=$("focusRadius"),hint=$("focusHint");
  let file=null,selected=null,view=null,version=0,scene=null,state="";
  function update(){
    $("focusValue").textContent=slider.value+"%";
    $("focusClear").hidden=!selected;
    $("focusBadge").hidden=!selected;
    $("focusBadge").textContent=selected?" · "+t("Activa")+" "+slider.value+"%":"";
    $("focusReset").disabled=slider.disabled=!view;
    hint.textContent=t(state||(selected?"La zona verde tiene prioridad. Puede quedar menos detalle en el resto del modelo.":"Toca una zona para priorizarla. Arrastra para girar y amplía con dos dedos o la rueda."));
  }
  function change(selection){
    selected=selection;
    view?.show(selected);
    update();
  }
  function stop(){
    ++version;
    view?.dispose();view=null;
    if(scene)release(scene);
    scene=null;panel.replaceChildren();state="";
    update();
  }
  async function start(){
    stop();
    if(!file||!section.open)return;
    const id=version;
    state="Cargando vista previa…";update();
    try{
      const data=await file.arrayBuffer();
      if(id!==version)return;
      const gltf=await parseLocal(data);
      if(id!==version){release(gltf.scene);return;}
      scene=gltf.scene;
      const canvas=document.createElement("canvas");
      panel.append(canvas);
      view=preview(canvas,gltf,selected,change);
      state="";update();
    }catch{
      if(id!==version)return;
      stop();
      state="Vista previa no disponible. Puedes continuar sin marcar una zona.";
      update();
    }
  }
  section.ontoggle=()=>{if(section.open)start();else stop();};
  slider.oninput=()=>change(selected?{...selected,radius_pct:Number(slider.value)}:null);
  $("focusClear").onclick=()=>change(null);
  $("focusReset").onclick=()=>view?.reset();
  onLanguage(update);
  function close(){section.open=false;stop();}
  return {
    load(input){close();file=input;selected=null;slider.value="8";section.hidden=!file;update();},
    close,
    value:()=>selected,
  };
}
