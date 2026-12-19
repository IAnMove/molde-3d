import diagnostics from "../translations/diagnostics.en.json" with {type:"json"};
// UI text only. Never pass model names, material names or the contents of
// an imported file through the dictionary. No network or storage is required.
const dictionary=new Map(), listeners=new Set();
export let lang="en";
export let locale="en-US";
const key="molde.language";
const valid=s=>s==="es"||s==="en";
function startup(){
  const requested=new URLSearchParams(location.search).get("lang");
  if(valid(requested))return requested;
  try{
    const saved=localStorage.getItem(key);
    if(valid(saved))return saved;
  }catch{/* Standalone files and private tabs can disable localStorage. */}
  return /^es\b/i.test(navigator.language)?"es":"en";
}
export function t(source){
  if(lang!=="en"||typeof source!=="string")return source;
  const name=source.trim();
  const translation=dictionary.get(name);
  return translation===undefined?source:source.replace(name,()=>translation);
}
export const fixed=(n,d=2)=>n.toFixed(d).replace(".",lang==="es"?",":".");
export const unitPct=()=>lang==="es"?" %":"%";
export function onLanguage(fn){listeners.add(fn);}
export function setupLanguage(strings){
  for(const [es,en] of Object.entries(strings))dictionary.set(es,en);
  const fields=[];
  // Index the static template once, before models are opened. Dynamic text
  // is rendered from data by the appropriate view on each language change.
  const walker=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);
  for(let n=walker.nextNode();n;n=walker.nextNode()){
    if(!n.parentElement||n.parentElement.closest("script,style,pre,svg,[data-language]"))continue;
    const es=n.data;
    if(dictionary.has(es.trim()))fields.push(()=>{if(n.isConnected)n.data=t(es);});
  }
  for(const el of document.querySelectorAll("[title],[aria-label],[placeholder],[alt]")){
    for(const attr of ["title","aria-label","placeholder","alt"]){
      const es=el.getAttribute(attr);
      if(es&&dictionary.has(es))fields.push(()=>el.setAttribute(attr,t(es)));
    }
  }
  const esTitle=document.title;
  const controls=[...document.querySelectorAll("select[data-language]")];
  const apply=(value,save)=>{
    lang=value;locale=value==="es"?"es-ES":"en-US";
    document.documentElement.lang=lang;
    document.title=t(esTitle);
    for(const node of controls)node.value=lang;
    for(const render of fields)render();
    if(save){
      try{localStorage.setItem(key,lang);}catch{/* Session only. */}
      for(const listener of listeners)listener();
    }
  };
  for(const select of controls)select.addEventListener("change",()=>apply(select.value,true));
  apply(startup(),false);
}

// Format engine messages separately from interface labels. Only the known
// placeholders are substituted. The result is displayed as plain text.
const patterns=Object.entries(diagnostics).filter(([es])=>es.includes("{")).map(([es,en])=>{
  const tokens=es.split(/(\{\w+\})/g);
  const names=tokens.filter(token=>token.startsWith("{"));
  const regex=tokens.map((part,i)=>i%2?"(.+?)":part.replace(/[.*+?^\x24{}()|[\]\\]/g,"\\$&")).join("");
  return [new RegExp("^"+regex+"$"),names,en];
});
function translateDiagnostic(es){
  if(Object.hasOwn(diagnostics,es))return diagnostics[es];
  for(const [re,keys,en] of patterns){
    const match=es.match(re);
    if(match)return en.replace(/\{\w+\}/g,key=>match[keys.indexOf(key)+1]);
  }
  return t(es);
}
export function engineMessage(message){
  if(lang!=="en"||!message)return message;
  const full=translateDiagnostic(message);
  if(full!==message)return full;
  return message.split(": ").map(translateDiagnostic).join(": ");
}
