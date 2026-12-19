import {t} from "../language.js";
// Ejemplo original y determinista. Se genera al pulsar el botón, sin peticiones
// externas, y sigue el mismo camino que cualquier GLB elegido por el usuario.
import {BoxGeometry,Vector3,Matrix4} from "three";

export function makeExample(){
  const gltf={
    asset:{version:"2.0",generator:"Molde"},scene:0,scenes:[{nodes:[0,1]}],
    nodes:[{name:"Mimo",mesh:0,skin:0},{name:t("Cuerpo"),children:[2,3,4]},
      {name:t("Cabeza"),translation:[0,.28,0]},{name:t("Brazo A"),translation:[-.6,.04,0]},
      {name:t("Brazo B"),translation:[.6,.04,0]}],
    buffers:[],bufferViews:[],accessors:[],animations:[],skins:[],
    meshes:[{name:"Mimo",primitives:[]}],
    materials:[
      [[.83,.87,.82,1],.13,.37],[[.016,.031,.048,1],.32,.29],
      [[.045,.52,.39,1],.28,.29],[[1,.37,.056,1],.18,.34],[[.14,.91,.69,1],.04,.42]
    ].map(([baseColorFactor,metallicFactor,roughnessFactor],i)=>({
      pbrMetallicRoughness:{baseColorFactor,metallicFactor,roughnessFactor},
      ...(i===4?{emissiveFactor:[.08,.69,.47]}:{})
    }))
  };
  const chunks=[];
  let length=0;
  function data(values,type,columns,kind=Float32Array,bounds=false,target){
    const array=new kind(values);
    const bufferView=gltf.bufferViews.push({buffer:0,byteOffset:length,byteLength:array.byteLength,target})-1;
    chunks.push([new Uint8Array(array.buffer),length]);
    length+=Math.ceil(array.byteLength/4)*4;
    const accessor={bufferView,componentType:kind===Float32Array?5126:5123,count:array.length/columns,type};
    if(bounds){
      const min=Array(columns).fill(Infinity),max=Array(columns).fill(-Infinity);
      for(let i=0;i<array.length;i++){
        const a=i%columns;min[a]=Math.min(min[a],array[i]);max[a]=Math.max(max[a],array[i]);
      }
      Object.assign(accessor,{min,max});
    }
    return gltf.accessors.push(accessor)-1;
  }
  const sets=gltf.materials.map(()=>({positions:[],normals:[],joints:[],weights:[],triangles:[]}));
  // Redondea las caras de una caja subdividida y une las filas de sus aristas.
  function part(mat,joint,center,dims,radius,n){
    const set=sets[mat];
    const geo=new BoxGeometry(...dims,n,n,n);
    const lo=new Vector3(...dims).multiplyScalar(-.5).addScalar(radius);
    const hi=lo.clone().negate(),delta=new Vector3(...center);
    const shared=new Map(),lookup=[];
    for(let i=0;i<geo.attributes.position.count;i++){
      const point=new Vector3().fromBufferAttribute(geo.attributes.position,i);
      const inner=point.clone().clamp(lo,hi);
      const normal=point.sub(inner).normalize();
      const p=inner.addScaledVector(normal,radius).add(delta);
      const key=p.toArray().map(x=>Math.round(x*1e6)).join(",");
      if(!shared.has(key)){
        shared.set(key,set.positions.length/3);
        set.positions.push(...p.toArray());set.normals.push(...normal.toArray());
        set.joints.push(joint,0,0,0);set.weights.push(1,0,0,0);
      }
      lookup.push(shared.get(key));
    }
    for(const idx of geo.index.array)set.triangles.push(lookup[idx]);
    geo.dispose();
  }
  part(0,0,[0,-.08,0],[.94,.76,.62],.20,10);
  part(2,0,[0,-.407,0],[.7,.22,.52],.108,6);
  part(1,0,[0,.288,0],[.42,.25,.40],.09,4);
  part(1,0,[0,-.03,.307],[.42,.16,.06],.028,4);
  part(4,0,[0,-.03,.344],[.31,.064,.021],.01,3);
  part(0,1,[0,.72,0],[1.36,.91,.90],.235,12);
  part(1,1,[0,.713,.335],[1.20,.69,.34],.163,10);
  part(1,1,[0,1.256,-.035],[.07,.21,.07],.029,3);
  part(3,1,[0,1.40,-.035],[.187,.187,.187],.091,6);
  for(const s of [-1,1]){
    part(2,1,[.66*s,.68,0],[.17,.48,.47],.084,6);
    part(4,1,[.224*s,.732,.51],[.11,.265,.06],.029,6);
    const j=s<0?2:3;
    part(1,j,[.593*s,.04,0],[.24,.25,.23],.11,4);
    part(2,j,[.63*s,-.199,0],[.26,.44,.33],.114,7);
    part(3,j,[.63*s,-.459,0],[.30,.24,.31],.10,6);
    part(1,0,[.224*s,-.585,0],[.28,.32,.31],.12,5);
    part(2,0,[.224*s,-.72,.05],[.372,.235,.52],.112,6);
  }
  sets.forEach(({positions,normals,joints,weights,triangles},material)=>{
    const vertex=(array,type,width,kind=Float32Array,bounds=false)=>data(array,type,width,kind,bounds,34962);
    gltf.meshes[0].primitives.push({material,indices:data(triangles,"SCALAR",1,Uint16Array,false,34963),
      attributes:{POSITION:vertex(positions,"VEC3",3,Float32Array,true),NORMAL:vertex(normals,"VEC3",3),
        JOINTS_0:vertex(joints,"VEC4",4,Uint16Array),WEIGHTS_0:vertex(weights,"VEC4",4)}});
  });
  const joints=[1,2,3,4];
  const matrices=joints.flatMap(j=>new Matrix4().makeTranslation(...(gltf.nodes[j].translation??[0,0,0])).invert().toArray());
  gltf.skins.push({joints,skeleton:1,inverseBindMatrices:data(matrices,"MAT4",16)});
  const rot=(axis,d)=>[0,1,2].map(k=>axis===k?Math.sin(d*Math.PI/360):0).concat(Math.cos(d*Math.PI/360));
  function clip(name,tracks){
    const times=data([0,.4,.8,1.2,1.6,2,2.4,2.8,3.2],"SCALAR",1,Float32Array,true);
    const channels=[],samplers=[];
    for(const [node,axis,keys] of tracks){
      const pos=axis===-1;
      const output=data(keys.flatMap(k=>pos?[0,k,0]:rot(axis,k)),pos?"VEC3":"VEC4",pos?3:4);
      const sampler=samplers.push({input:times,output,interpolation:"LINEAR"})-1;
      channels.push({sampler,target:{node,path:pos?"translation":"rotation"}});
    }
    gltf.animations.push({name,channels,samplers});
  }
  clip(t("Saludo"),[[1,-1,[0,.04,.07,.04,0,.04,.07,.04,0]],[2,2,[0,-4,-9,-5,-9,-5,-9,-4,0]],
    [3,2,[-12,-17,-14,-13,-10,-15,-19,-17,-12]],[4,2,[14,72,115,91,119,92,116,68,14]]]);
  clip(t("Curiosidad"),[[1,-1,[0,.04,.07,.04,0,.04,.07,.04,0]],[2,1,[0,23,41,38,0,-36,-41,-22,0]],
    [3,2,[-14,-19,-24,-17,-14,-19,-24,-17,-14]],[4,2,[14,19,24,17,14,19,24,17,14]]]);
  gltf.buffers.push({byteLength:length});
  const json=new TextEncoder().encode(JSON.stringify(gltf)),size=Math.ceil(json.length/4)*4;
  const bytes=new Uint8Array(28+size+length);
  const words=new DataView(bytes.buffer);
  const u32=(i,v)=>words.setUint32(i,v,true);
  u32(0,0x46546c67);u32(4,2);u32(8,bytes.length);u32(12,size);u32(16,0x4e4f534a);
  bytes.fill(32,20,20+size);bytes.set(json,20);
  u32(20+size,length);u32(24+size,0x004e4942);
  for(const [chunk,offset] of chunks)bytes.set(chunk,28+size+offset);
  return new File([bytes],"Mimo.glb",{type:"model/gltf-binary"});
}
