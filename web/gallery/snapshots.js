import {Box3, Vector3} from "three";

// Las dos superficies comparten orientación, centro, tiempo, iluminación y escala.
// Los WebP se obtienen directamente del visor para una revisión sin cargar el GLB.
export async function snapshots(pair,row,{side=480,clip="",time=.12,angle,elevation,grip=0}={}){
  if(!Number.isInteger(side)||side<64||side>1600) throw new RangeError("Resolución inválida");
  await pair.load(row);
  try{
    const options=pair.clips;
    let index=clip?options.findIndex(c=>c.name.toLowerCase().includes(clip.toLowerCase())):-1;
    if(index<0)index=options.findIndex(c=>/^idle$/i.test(c.name));
    if(index<0&&options.length)index=0;
    const seconds=(options[index]?.duration??0)*time;
    const label=options[index]?.name??"";
    pair.pose(index,seconds,grip);
    const a=angle??(row.skins ? -.25 : .53);
    const b=elevation??(row.skins ? .027 : .30);
    pair.mode="wipe";
    pair.sizeTo(side,side);

    const box=new Box3();
    for(const pane of pair.panes) box.expandByObject(pane.root,true);
    const center=box.getCenter(new Vector3());
    // Ajusta la distancia usando los vértices realmente visibles en esta pose.
    // La caja de una T-pose suele dejar mucho margen vacío en personajes.
    pair.orient(a,b,1);
    const inverse=pair.cam.quaternion.clone().invert();
    const half=Math.tan(pair.cam.fov*Math.PI/360);
    const v=new Vector3();
    let distance=.03;
    for(const pane of pair.panes) pane.root.traverse(obj=>{
      if(!obj.isMesh)return;
      const used=obj.geometry.index?.array;
      const size=obj.geometry.attributes.position.count;
      const seen=new Uint8Array(size);
      for(let j=0;j<(used?.length??size);j++){
        const i=used?used[j]:j;
        if(seen[i])continue;
        seen[i]=1;
        obj.getVertexPosition(i,v);
        v.applyMatrix4(obj.matrixWorld).sub(center).applyQuaternion(inverse);
        distance=Math.max(distance,v.z+Math.max(Math.abs(v.x),Math.abs(v.y))/(.90*half));
      }
    });
    pair.orient(a,b,distance);
    pair.cam.position.add(center);
    pair.cam.lookAt(center);pair.cam.updateMatrixWorld();
    const views={};
    for(const mode of ["textured","wire"]){
      pair.material(mode);
      for(const i of [0,1]){
        const pixels=pair.pixels(i,side);
        if(!pixels.some((n,k)=>k%4===3&&n>127))throw new Error("Vista sin píxeles visibles");
        views[mode+"-"+i]=pair.canvas.toDataURL("image/webp",mode==="textured" ? .94 : .87);
      }
    }
    return {views,clip:label,time:seconds,angle:a,elevation:b,grip,side};
  }finally{pair.dispose();}
}
