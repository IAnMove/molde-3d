import {t} from "../language.js";
import * as T from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";

const timeOf = (t, duration) => Math.min(Math.max(0, t), Math.max(0, duration-1e-6));
const manager = new T.LoadingManager();
manager.setURLModifier(url => {
  if (/^(blob:|data:)/i.test(url)) return url;
  throw new Error(t("Un recurso externo no está empaquetado en este GLB."));
});
const loader = new GLTFLoader(manager);
export const parseLocal=bytes=>loader.parseAsync(bytes,"");

async function read(row, which, signal) {
  if(row.local) return loader.parseAsync(row.local[which],"");
  const {id}=row;
  const response = await fetch("/"+which+"/"+id,{signal});
  if (!response.ok) throw new Error(response.status===409 ?
    t("El archivo ha cambiado desde la prueba. Se ha detenido la comparación.") : t("No se puede leer el archivo ")+which);
  return loader.parseAsync(await response.arrayBuffer(),"");
}

function stage(gltf, env, row) {
  const scene = new T.Scene();
  scene.environment=env;
  scene.environmentIntensity=0.56;
  const root = gltf.scene;
  const wrapper = new T.Group();
  scene.add(wrapper);
  wrapper.add(root);
  const items = [], grips = [], bones = [], skins = [];
  const mixer = new T.AnimationMixer(root);
  const ambient = new T.HemisphereLight(0xfff9ea,0xa0b9cf,1.08);
  const key = new T.DirectionalLight(0xfff4e3,1.78);
  const fill = new T.DirectionalLight(0xc0e2ff,1.48);
  key.position.set(3.2,5.2,4.7);
  fill.position.set(-4,3,-4.5);
  scene.add(ambient,key,fill);
  root.traverse(obj => {
    if (obj.isBone) bones.push(obj);
    if (!obj.isMesh) return;
    if (obj.isSkinnedMesh) skins.push(obj);
    const mat = obj.material;
    obj.frustumCulled=false;
    const dict=obj.morphTargetDictionary;
    if (dict) {
      for (const [name,n] of Object.entries(dict)) if (/RightGrip/i.test(name)) grips.push([obj,n]);
    }
    const solid=new T.MeshStandardMaterial({color:0xc2c9c8,metalness:0,roughness:.71,side:mat.side});
    const wire=new T.MeshBasicMaterial({wireframe:true,color:0x9fe5d6,side:T.DoubleSide});
    items.push({obj,textured:mat,solid,wire});
  });
  const actions=gltf.animations.map(clip=>mixer.clipAction(clip));
  let index=-1;
  function pose(i,t,grip=0){
    const action=actions[i];
    if (index!==i) {
      mixer.stopAllAction();
      if(action) action.reset().play();
      index=i;
    }
    if(action){
      action.time=timeOf(t,action.getClip().duration);
      mixer.update(0);
    }
    for (const [obj,n] of grips) obj.morphTargetInfluences[n]=grip;
    scene.updateMatrixWorld(true);
    for(const obj of skins) obj.skeleton.update();
  }
  pose(-1,0);
  function cleanup(){
    mixer.stopAllAction();
    mixer.uncacheRoot(root);
    const all=new Set();
    for (const {obj,textured,solid,wire} of items) {
      for (const tex of Object.values(textured)) {
        if (tex?.isTexture) all.add(tex);
      }
      for(const value of [obj.geometry,obj.skeleton,textured,solid,wire]) if(value) all.add(value);
    }
    for(const item of all){
      if(item.isTexture && item.image?.close) item.image.close();
      item.dispose();
    }
    scene.clear();
  }
  return {scene,root,wrapper,bones,skins,clips:gltf.animations,pose,cleanup,grips,
    material(mode){for(const item of items) item.obj.material=item[mode];}};
}

export class Pair {
  constructor(canvas,changed=()=>{}){
    this.canvas=canvas;
    this.renderer=new T.WebGLRenderer({canvas,alpha:true,antialias:true,powerPreference:"low-power",preserveDrawingBuffer:true});
    this.renderer.setClearColor(0,0);
    this.renderer.autoClear=false;
    const pmrem=new T.PMREMGenerator(this.renderer);
    const room=new RoomEnvironment();
    this.environment=pmrem.fromScene(room,0.04);
    room.dispose(); pmrem.dispose();
    this.cam=new T.PerspectiveCamera(33,1,.005,150);
    this.controls=new OrbitControls(this.cam,canvas);
    this.controls.autoRotateSpeed=1.5;
    this.controls.minDistance=.1;
    this.controls.maxDistance=28;
    this.controls.addEventListener("change",changed);
    this.panes=[];
    this.row=null;
    this.aspect=1;
    this.mode="side";
    this.split=.5;
  }
  dispose(){
    this.cancel?.abort();
    this.panes.forEach(s=>s.cleanup());
    this.panes=[];
    this.renderer.renderLists.dispose();
    this.row=null;
  }
  async load(row){
    this.dispose();
    this.row=row;
    const request=new AbortController();
    this.cancel=request;
    const types=row.restored?["result"]:["source","result"];
    const parts=await Promise.allSettled(types.map(k=>read(row,k,request.signal)));
    const ready=parts.map(part=>part.status==="fulfilled"?stage(part.value,this.environment.texture,row):null);
    if (request.signal.aborted || ready.some(s=>!s)) {
      ready.forEach(p=>p?.cleanup());
      if (request.signal.aborted) return false;
      throw parts.find(p=>p.status==="rejected").reason;
    }
    this.panes=ready;
    const box=new T.Box3().setFromObject(this.panes[0].root,true);
    const center=box.getCenter(new T.Vector3()), size=box.getSize(new T.Vector3());
    if(!Number.isFinite(size.length()) || size.length()===0) throw new Error(t("El modelo no tiene volumen visible."));
    const scale=2/size.length();
    this.size=size.multiplyScalar(scale);
    for(const p of this.panes){
      p.wrapper.position.copy(center).multiplyScalar(-scale);
      p.wrapper.scale.setScalar(scale);
      p.scene.updateMatrixWorld(true);
    }
    this.resize();
    this.home();
    return true;
  }
  get clips(){return this.panes[0]?.clips??[];}
  get hasGrip(){return !!this.panes[0]?.grips.length;}
  get centerAngle(){return this.row.skins || this.row.file.startsWith("characters/") ? 0 : .49;}
  get elevation(){return this.row.file.startsWith("characters/") ? .035 : .28;}
  pose(i,t,grip){for(const p of this.panes) p.pose(i,t,grip);}
  material(mode){for(const p of this.panes) p.material(mode);}
  home(){
    if(!this.panes.length) return;
    const {x,y,z}=this.size;
    const a=this.centerAngle, b=this.elevation;
    const width=Math.abs(x*Math.cos(a))+Math.abs(z*Math.sin(a));
    const depth=Math.abs(z*Math.cos(a))+Math.abs(x*Math.sin(a));
    const height=y*Math.cos(b)+depth*Math.sin(b);
    // En vistas paralelas estrechas deja sitio para un brazo extendido al reproducir.
    const extra=this.row.skins ? (this.aspect<.70 ? 1.38 : this.row.restored ? 1.28 : 1) : 1;
    const d=Math.max(width*extra/this.aspect,height)*.58 / Math.tan(this.cam.fov*Math.PI/360)+depth*.39;
    this.orient(a,b,d);
    this.controls.update();
  }
  orient(azimuth, elevation, distance){
    this.cam.position.setFromSphericalCoords(distance,Math.PI/2-elevation,azimuth);
    this.controls.target.set(0,0,0);
    this.cam.lookAt(0,0,0);
    this.cam.updateMatrixWorld();
  }
  sizeTo(w,h){
    const aspect=(this.mode==="side"&&!this.row?.restored?w/2:w)/h;
    this.aspect=aspect;
    this.cam.aspect=aspect;
    this.cam.updateProjectionMatrix();
    if (this.canvas.width!==w || this.canvas.height!==h) this.renderer.setSize(w,h,false);
  }
  resize(){
    const ratio=Math.min(2,window.devicePixelRatio || 1);
    const w=Math.max(2,2*Math.round(this.canvas.clientWidth*ratio/2));
    const h=Math.max(1,Math.round(this.canvas.clientHeight*ratio));
    this.sizeTo(w,h);
  }
  draw(){
    const r=this.renderer,w=this.canvas.width,h=this.canvas.height;
    const single=this.row?.restored;
    const separate=!single&&this.mode==="side";
    const line=single?w:separate?w/2:Math.round(w*this.split);
    r.setScissorTest(false);
    r.clear();
    r.setScissorTest(true);
    for(let i=0;i<this.panes.length;i++){
      r.setViewport(separate?i*line:0,0,separate?line:w,h);
      r.setScissor(i?line:0,0,i?w-line:line,h);
      r.render(this.panes[i].scene,this.cam);
    }
    r.setScissorTest(false);
  }
  pixels(i,side){
    const r=this.renderer,gl=r.getContext();
    r.setScissorTest(false);
    r.setViewport(0,0,side,side);
    r.clear();
    r.render(this.panes[i].scene,this.cam);
    const pixels=new Uint8Array(4*side*side);
    gl.readPixels(0,0,side,side,gl.RGBA,gl.UNSIGNED_BYTE,pixels);
    return pixels;
  }
}
