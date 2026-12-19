import {t,lang,locale} from '../language.js';

import translations from '../../translations/routes.en.json';
import {engineMessage} from '../language.js';
const routes=Object.entries(translations).sort(([a],[b])=>b.length-a.length);
export function routeText(route){
  if(lang!=='en'||!route)return route;
  return routes.reduce((message,[key,value])=>message.replaceAll(key,value),route);
}
export function diagnostic(text){
  if(lang!=='en'||!text)return text;
  if(text.startsWith('LOD ')){
    const [order,label,faces]=text.split(' · ');
    const count=Number(faces?.replace(/\D/g,''));
    if(label&&Number.isFinite(count))return order+' · '+t(label)+' · '+count.toLocaleString(locale)+' triangles';
  }
  for(const key of ['Sin referencia. ','No se pudo iniciar WebAssembly. ']){
    if(text.startsWith(key))return t(key)+text.slice(key.length);
  }
  return engineMessage(text);
}
