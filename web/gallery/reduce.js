// El GLB se recibe en memoria desde el hilo principal. La única solicitud
// del worker en el servidor local es el propio motor de Rust.
import init, {reduce_scene} from "../pkg/molde_web.js";

self.onmessage=async({data:{input,options}})=>{
  try{
    const code=self.__wasm
      ? Uint8Array.from(atob(self.__wasm),c=>c.charCodeAt(0))
      : await fetch("/motor.wasm").then(r=>{if(!r.ok)throw new Error("Falta el motor local.");return r.arrayBuffer();});
    await init({module_or_path:code});
    self.postMessage({ready:true});
    const result=reduce_scene(new Uint8Array(input),JSON.stringify(options));
    const report=JSON.parse(result.report());
    const output=result.into_bytes();
    if(!report.verified||output.byteLength!==report.bytes_out||report.triangles_out>report.triangles_in){
      throw new Error("Falló la comprobación de la malla de salida.");
    }
    self.postMessage({report,output:output.buffer},[output.buffer]);
  }catch(error){
    const reason=error instanceof WebAssembly.RuntimeError ? "No ha sido posible completar esta malla en WebAssembly. Prueba la versión de escritorio de Molde." : String(error?.message??error);
    self.postMessage({error:reason});
  }
};
