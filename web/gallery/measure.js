// Auditoría visual del mismo par que ve el usuario. Todas las medidas usan
// renderizados reales de ambos GLB. Los umbrales de revisión son heurísticos.
import { Box3, Vector3 } from "three";

function compareMatrices(a,b){
  if (a.skins.length!==b.skins.length || a.bones.length!==b.bones.length ||
      a.grips.length!==b.grips.length) throw new Error("Ha cambiado el esqueleto o el gesto");
  let max=0;
  for(let i=0;i<a.skins.length;i++){
    const am=a.skins[i].skeleton.boneMatrices,bm=b.skins[i].skeleton.boneMatrices;
    if(am.length!==bm.length) throw new Error("Otro número de matrices");
    for(let n=0;n<am.length;n++) max=Math.max(max,Math.abs(am[n]-bm[n]));
  }
  if(!Number.isFinite(max)) throw new Error("Hay matrices no finitas");
  return max;
}

function difference(a,b){
  let overlap=0,union=0,sum=0,total=0;
  for(let i=0;i<a.length;i+=4){
    const x=a[i+3]>=128,y=b[i+3]>=128;
    if(x||y) union++;
    if(x&&y) overlap++;
    total+=Math.max(a[i+3],b[i+3]);
    sum+=Math.abs(a[i]-b[i])+Math.abs(a[i+1]-b[i+1])+Math.abs(a[i+2]-b[i+2]);
  }
  return {pixels:union,iou:union?100*overlap/union:0,color:total?sum/(3*total)*100:0};
}

function frame(pair,a,b){
  const box=new Box3();
  for(const p of pair.panes) box.expandByObject(p.root,true);
  const center=box.getCenter(new Vector3());
  const size=box.getSize(new Vector3());
  const width=Math.abs(size.x*Math.cos(a))+Math.abs(size.z*Math.sin(a));
  const depth=Math.abs(size.x*Math.sin(a))+Math.abs(size.z*Math.cos(a));
  const height=size.y*Math.abs(Math.cos(b))+depth*Math.abs(Math.sin(b));
  const d=Math.max(width,height)*.555/Math.tan(pair.cam.fov*Math.PI/360)
      +.5*(depth*Math.abs(Math.cos(b))+size.y*Math.abs(Math.sin(b)));
  pair.orient(a,b,d);
  pair.cam.position.add(center);
  pair.cam.lookAt(center);pair.cam.updateMatrixWorld();
}

export async function measure(pair,row,{side=256,frames=9,onlyThumb=false}={}){
  await pair.load(row);
  const [a,b]=pair.panes;
  const samples=[];
  let matrices=0,maximum=0;
  if(a.clips.length!==b.clips.length || a.clips.length!==row.clips.length) throw new Error("Faltan clips");
  for(let i=0;i<a.clips.length;i++){
    const c=a.clips[i],d=b.clips[i];
    if(c.name!==d.name || c.duration!==d.duration || c.tracks.length!==d.tracks.length) throw new Error("Clip alterado "+c.name);
    for(let k=0;k<frames;k++){
      const time=c.duration*(k/(frames-1))*.99999;
      pair.pose(i,time,pair.hasGrip&&k%2?1:0);
      maximum=Math.max(maximum,compareMatrices(a,b));
      matrices++;
    }
  }
  pair.mode="wipe";
  pair.sizeTo(side,side);
  function render(i,phase,angle,elevation,grip=0){
    const time=(a.clips[i]?.duration||0)*phase;
    pair.pose(i,time,grip);
    frame(pair,angle,elevation);
    const src=pair.pixels(0,side),dst=pair.pixels(1,side);
    samples.push({clip:a.clips[i]?.name??"",time,angle,elevation,grip,...difference(src,dst)});
  }
  // Vista neutral y tres vistas complementarias. Cada clip se comprueba
  // además en dos instantes que no coinciden con las muestras de Rust.
  const idle=a.clips.findIndex(c=>/^idle$/i.test(c.name));
  render(idle,.12,pair.centerAngle,pair.elevation);
  const image=pair.canvas.toDataURL("image/webp",.89);
  if(!onlyThumb) {
    for(const angle of [1.32,2.88,4.87]) render(-1,0,angle,pair.elevation+.12);
    for(let i=0;i<a.clips.length;i++){
      render(i,.283,.43,.09,pair.hasGrip?1:0);
      render(i,.721,-1.03,.15);
    }
  }
  const visible=samples.filter(s=>s.pixels>0);
  const avg=key=>visible.reduce((sum,s)=>sum+s[key],0)/Math.max(1,visible.length);
  const worst=100-Math.min(100,...visible.map(s=>s.iou));
  const empty=samples.length-visible.length;
  const color=avg("color"),iou=avg("iou");
  const issues=[];
  if(empty) issues.push("Sin píxeles visibles en "+empty+" vistas. Requiere inspección manual.");
  if(maximum>1e-6) issues.push("Se ha detectado una diferencia en matrices del esqueleto.");
  if (worst>3 || color>3.5 || iou<98.7) issues.push("Revisar el encuadre con mayor cambio de silueta o de color.");
  const flag=issues.length>0;
  pair.dispose();
  return {sha:row.result_sha256,side,views:visible.length,samples,matrices,maximum,image,empty,iou,color,worst,issues,flag};
}
