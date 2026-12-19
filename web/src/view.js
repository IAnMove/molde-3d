import {t as localize} from '../language.js';
import * as T from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';

const clamp=(n,lo,hi)=>Math.min(hi,Math.max(lo,n));
const camera=(yaw=.62,pitch=.57)=>({yaw,pitch,zoom:1,pan:[0,0]});
const palettes=['#3abcb1','#e8a45c','#7692ee','#84cbdb','#c87b88','#8fca83','#b38edd','#d0cc78'];
const overlayMaterial=()=>new T.ShaderMaterial({
  uniforms:{regions:{value:false},palette:{value:palettes.map(h=>new T.Color(h).convertLinearToSRGB())}},
  side:T.DoubleSide,
  vertexShader:`
    attribute vec3 field;
    varying vec3 vField;
    varying vec3 vBary;
    varying float facing;
    void main(){
      int k=gl_VertexID%3;
      vBary=vec3(k==0?1.:0.,k==1?1.:0.,k==2?1.:0.);
      vField=field;
      facing=abs(normalize(normalMatrix*normal).z);
      gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);
    }`,
  fragmentShader:`
    uniform bool regions;
    uniform vec3 palette[8];
    varying vec3 vField;
    varying vec3 vBary;
    varying float facing;
    vec3 heat(float v){
      float a=clamp(v,0.,1.25)*4.;
      vec3 c=vec3(31.,91.,175.);
      c=mix(c,vec3(29.,179.,210.),clamp(a,0.,1.));
      c=mix(c,vec3(71.,219.,161.),clamp(a-1.,0.,1.));
      c=mix(c,vec3(255.,213.,86.),clamp(a-2.,0.,1.));
      c=mix(c,vec3(255.,83.,60.),clamp(a-3.,0.,1.));
      c=mix(c,vec3(200.,46.,105.),clamp(a-4.,0.,1.));
      return c/255.;
    }
    void main(){
      float weight=3.*min(vBary.x,min(vBary.y,vBary.z));
      vec3 c=heat(vField.x+vField.y*weight);
      if(regions) c=vField.z<-.5?vec3(.34,.41,.48):palette[int(vField.z+.5)];
      gl_FragColor=vec4(c*(.76+.24*facing),1.);
    }`
});

function teardown(root) {
  const materials=new Set(),geometries=new Set(),textures=new Set();
  root.traverse(o=>{
    if(o.geometry)geometries.add(o.geometry);
    if(o.material)materials.add(o.userData.surface??o.material);
  });
  for (const mat of materials) {
    for(const t of Object.values(mat))if(t?.isTexture)textures.add(t);
    mat.dispose();
  }
  for(const t of textures){ t.source.data?.close?.(); t.dispose(); }
  for(const g of geometries)g.dispose();
  root.removeFromParent();
}

class View {
  constructor(node,right,gl){
    this.node=node; this.right=right;this.canvas=node.appendChild(document.createElement('canvas'));
    this.camera=camera();this.serial=0;this.ticket=0;this.cpuPending=false;
    if(!gl){this.ctx=this.canvas.getContext('2d');return;}
    const r=this.renderer=new T.WebGLRenderer({canvas:this.canvas,antialias:true,alpha:true,powerPreference:'low-power'});
    r.setClearColor(0,0);r.setPixelRatio(Math.min(window.devicePixelRatio||1,2));
    this.scene=new T.Scene();this.eye=new T.OrthographicCamera(-1,1,1,-1,.01,40);
    const sky=new T.HemisphereLight(0xe4f0ff,0xa6b6d6,1.17);
    const key=new T.DirectionalLight(0xfff9f0,1.75);key.position.set(3,5,4);
    const edge=new T.DirectionalLight(0xbfddff,1.42);edge.position.set(-2,3,-4);
    this.scene.add(sky,key,edge);
    this.group=new T.Group();this.scene.add(this.group);
    this.grid=new T.GridHelper(12,120,0x71879f,0x617890);
    this.grid.material.transparent=true;this.grid.material.opacity=.18;this.grid.material.depthWrite=false;
    this.scene.add(this.grid);
    const surface=new T.MeshStandardMaterial({color:right?0x62baa8:0xaebed1,roughness:.5,metalness:.18,side:T.DoubleSide});
    this.solid=surface;this.wireBase=surface.clone();
    this.wireBase.polygonOffset=true;this.wireBase.polygonOffsetFactor=2;this.wireBase.polygonOffsetUnits=1;
    this.lines=new T.MeshBasicMaterial({wireframe:true,color:0x111921});
    this.overlayMaterial=overlayMaterial();
    this.loader=new GLTFLoader();
    this.loader.manager=new T.LoadingManager();
    this.loader.manager.setURLModifier(url=>{
      if(!url.startsWith('blob:')&&!url.startsWith('data:'))throw Error(localize('El visor solo acepta datos incrustados.'));
      return url;
    });
  }
  lighting(){
    if(this.scene.environment)return;
    const room=new RoomEnvironment();
    const env=new T.PMREMGenerator(this.renderer);
    this.environment=env.fromScene(room,.05);
    this.scene.environment=this.environment.texture;
    this.scene.environmentIntensity=.5;
    room.dispose();env.dispose();
  }
  resetOverlay(){
    if(this.overlay){this.group.remove(this.overlay);this.overlay.geometry.dispose();this.overlay=null;}
  }
  clear(){
    this.serial++; this.valid=false;
    if(this.ctx){this.ticket++;this.cpuPending=false;this.deferred=false;this.ctx.clearRect(0,0,this.canvas.width,this.canvas.height);return;}
    this.resetOverlay();
    if(this.model){
      for(const line of this.wires)line.removeFromParent();
      teardown(this.model); this.model=null;
    }
    this.renderer.clear();
  }
  async load(bytes,ref){
    this.clear();this.valid=true;
    if(this.ctx)return;
    const id=this.serial;
    const data=await this.loader.parseAsync(bytes.buffer,'');
    if(id!==this.serial){teardown(data.scene);return;}
    const root=this.model=data.scene;
    root.updateMatrixWorld(true);
    this.surfaces=[];this.wires=[];
    root.traverse(o=>{if(o.isMesh){o.userData.surface=o.material;this.surfaces.push(o);}});
    for(const o of this.surfaces){
      const wire=new T.Mesh(o.geometry,this.lines);wire.visible=false;wire.renderOrder=1;
      o.add(wire);this.wires.push(wire);
    }
    if(!this.right){
      const bounds=new T.Box3().setFromObject(root,true);
      ref.center=bounds.getCenter(new T.Vector3());
      ref.size=bounds.getSize(new T.Vector3());
      ref.unit=Math.max(ref.size.length(),1e-10);
      // El encuadre se mide sobre posiciones del original y se reutiliza en ambas vistas.
      ref.positions=[];
      for(const o of this.surfaces){
        const p=o.geometry.getAttribute('position');
        const step=Math.max(1,Math.floor(p.count/30000));
        for(let i=0;i<p.count;i+=step)ref.positions.push(new T.Vector3().fromBufferAttribute(p,i).sub(ref.center).divideScalar(ref.unit));
      }
    }
    this.group.scale.setScalar(1/ref.unit);
    this.group.position.copy(ref.center).multiplyScalar(-1/ref.unit);
    this.group.add(root);
    this.grid.position.y=-ref.size.y/ref.unit*.5-.004;
    this.cache=null;
  }
  field(array){
    if(!array || !this.valid || this.ctx)return;
    this.resetOverlay();
    const geometry=new T.BufferGeometry();
    const data=new T.InterleavedBuffer(array,6);
    geometry.setAttribute('position',new T.InterleavedBufferAttribute(data,3,0));
    geometry.setAttribute('field',new T.InterleavedBufferAttribute(data,3,3));
    geometry.computeVertexNormals();
    this.overlay=new T.Mesh(geometry,this.overlayMaterial);
    this.group.add(this.overlay);
  }
  draw(parent){
    const w=this.node.clientWidth,h=this.node.clientHeight;
    if(!w||!h||!this.valid)return;
    const cam=this.camera,mode=parent.mode;
    this.node.classList.toggle('focused',!!cam.focus);
    if(cam.focus){
      this.node.style.setProperty('--at-x',(w/2+cam.pan[0]*Math.min(w,h))+'px');
      this.node.style.setProperty('--at-y',(h/2+cam.pan[1]*Math.min(w,h))+'px');
    }
    if(this.ctx){
      if(this.cpuPending){this.deferred=true;return;}
      this.deferred=false;
      const scale=Math.min(parent.quick?.72:1.28,1460/Math.max(w,h));
      this.cpuPending=true;
      parent.send({type:'frame',id:++this.ticket,slot:parent.slot,right:this.right,
        view:{...cam,width:Math.max(8,Math.round(w*scale)),height:Math.max(8,Math.round(h*scale)),mode,grid:parent.grid,quick:parent.quick}});
      return;
    }
    if(!this.model)return;
    if(this.w!==w||this.h!==h){this.renderer.setSize(w,h,false);this.w=w;this.h=h;}
    this.grid.visible=parent.grid && cam.pitch>.02;
    this.model.visible=mode<3||!this.overlay;
    if(this.overlay){this.overlay.visible=mode>=3;this.overlayMaterial.uniforms.regions.value=mode===4;}
    if(mode===1)this.lighting();
    for(const o of this.surfaces)o.material=mode===1?o.userData.surface:mode===2?this.wireBase:this.solid;
    for(const l of this.wires)l.visible=mode===2;
    const {yaw,pitch,zoom,pan}=cam;
    const sy=Math.sin(yaw),cy=Math.cos(yaw),sp=Math.sin(pitch),cp=Math.cos(pitch);
    const z=new T.Vector3(sy*cp,sp,cy*cp),x=new T.Vector3(cy,0,-sy),y=new T.Vector3().crossVectors(z,x);
    const e=this.eye;
    e.up.copy(y);e.position.copy(z).multiplyScalar(5);e.lookAt(0,0,0);
    if(!this.cache||this.cache.yaw!==yaw||this.cache.pitch!==pitch){
      let l=Infinity,r=-Infinity,b=Infinity,t=-Infinity;
      for(const point of parent.ref.positions){
        const u=x.dot(point),v=y.dot(point);
        l=Math.min(l,u);r=Math.max(r,u);b=Math.min(b,v);t=Math.max(t,v);
      }
      this.cache={yaw,pitch,l,r,b,t};
    }
    const {l,r,b,t}=this.cache;
    const space=Math.min(.79,Math.max(.5,1-126/h));
    const scale=Math.max((t-b)/h/space,(r-l)/w/.79,1e-10)/zoom;
    const target=cam.focus?new T.Vector3().fromArray(cam.focus).sub(parent.ref.center).divideScalar(parent.ref.unit):null;
    const cx=(target?x.dot(target):(l+r)*.5)-pan[0]*Math.min(w,h)*scale;
    const cy2=(target?y.dot(target):(b+t)*.5)+pan[1]*Math.min(w,h)*scale;
    e.left=cx-w*.5*scale;e.right=cx+w*.5*scale;e.top=cy2+h*.5*scale;e.bottom=cy2-h*.5*scale;e.updateProjectionMatrix();
    this.renderer.render(this.scene,e);
  }
}

export class Twin {
  constructor(send){
    this.send=send;
    const probe=document.createElement('canvas');
    const test=location.search.includes('cpu=1')?null:probe.getContext('webgl2');
    this.gl=!!test;
    test?.getExtension('WEBGL_lose_context')?.loseContext();
    this.ref={};this.mode=0;this.grid=true;this.linked=true;this.slot=0;this.generation=0;this.quick=false;
    this.panes=Array.from(document.querySelectorAll('.lens'),(el,i)=>new View(el,!!i,this.gl));
    this.observer=new ResizeObserver(()=>this.refresh());
    this.panes.forEach((v,i)=>{
      this.observer.observe(v.node);
      const points=new Map();
      const zoom=factor=>v.camera.zoom=clamp(v.camera.zoom*factor,.08,30);
      const pinch=()=>{const [a,b]=Array.from(points.values());return Math.hypot(a.x-b.x,a.y-b.y);};
      const move=(dx,dy)=>{const s=Math.min(v.node.clientWidth,v.node.clientHeight);v.camera.pan[0]+=dx/s;v.camera.pan[1]+=dy/s;};
      v.node.onpointerdown=e=>{
        v.node.setPointerCapture(e.pointerId);points.set(e.pointerId,{x:e.clientX,y:e.clientY});
      };
      v.node.onpointermove=e=>{
        const old=points.get(e.pointerId);if(!old)return;
        const before=points.size===2?pinch():0;
        const dx=e.clientX-old.x,dy=e.clientY-old.y;
        points.set(e.pointerId,{x:e.clientX,y:e.clientY});
        if(points.size===2){if(before>1)zoom(pinch()/before);move(dx*.5,dy*.5);}
        else if(e.shiftKey||(e.buttons&6))move(dx,dy);
        else{v.camera.yaw-=dx*.009;v.camera.pitch=clamp(v.camera.pitch+dy*.009,-1.57075,1.57075);}
        this.motion(i);
      };
      v.node.onlostpointercapture=e=>points.delete(e.pointerId);
      v.node.onpointerup=v.node.onpointercancel=e=>points.delete(e.pointerId);
      v.node.oncontextmenu=e=>e.preventDefault();
      v.node.addEventListener('wheel',e=>{
        e.preventDefault();zoom(Math.exp(-e.deltaY*(e.deltaMode===1?.035:.0017)));this.motion(i);
      },{passive:false});
      v.node.ondblclick=()=>this.reset();
    });
  }
  motion(i){
    if(this.linked)this.panes[1-i].camera=structuredClone(this.panes[i].camera);
    this.quick=true;this.refresh();clearTimeout(this.stopTimer);
    this.stopTimer=setTimeout(()=>{this.quick=false;if(!this.gl)this.refresh();},110);
  }
  reset(yaw=.62,pitch=.57){for(const p of this.panes)p.camera=camera(yaw,pitch);this.refresh();}
  locate(hit){
    const [x,y,z]=hit.normal;
    for(const p of this.panes){
      p.camera={...camera(Math.atan2(x,z),Math.asin(clamp(y,-1,1))),zoom:5,focus:hit.point};
    }
    this.refresh();
  }
  refresh(){
    if(!this.pending)this.pending=requestAnimationFrame(()=>{
      this.pending=0;this.panes.forEach(p=>p.draw(this));
    });
  }
  fields(){
    const id=++this.generation;
    this.panes.forEach(p=>p.resetOverlay());
    if(this.gl && this.mode>=3 && this.panes[0].valid)this.send({type:'overlay',slot:this.slot,id});
    this.refresh();
  }
  respond(m){
    if(m.type==='overlay' && m.id===this.generation){
      this.panes[0].field(m.a);this.panes[1].field(m.b);this.refresh();
    }
    if(m.type==='frame'){
      const v=this.panes[+m.right];
      if(v.ticket!==m.id)return;
      v.cpuPending=false;
      if(v.valid){
        const {width:w,height:h}=m.view;
        v.canvas.width=w;v.canvas.height=h;
        v.ctx.putImageData(new ImageData(new Uint8ClampedArray(m.bytes.buffer),w,h),0,0);
        if(v.deferred)v.draw(this);
      }
    }
  }
  clear(){
    this.generation++;this.slot=0;
    for(const v of this.panes){v.clear();v.ticket++;v.cpuPending=false;}
  }
  async setSource(bytes){this.clear();await this.panes[0].load(bytes,this.ref);this.fields();}
  async select(slot,bytes){
    this.slot=slot;
    if(bytes)await this.panes[1].load(bytes,this.ref);else this.panes[1].clear();
    this.fields();
  }
}
