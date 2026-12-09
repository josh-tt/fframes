import {useState} from "react";
import {Button} from "@/components/ui/button";
import {Input} from "@/components/ui/input";
import {NativeSelect,NativeSelectOption} from "@/components/ui/native-select";

const round=n=>Number(n.toFixed(4));
const modes=["step","linear","smooth"];
export function AutomationEditor({field,controls,focus,beats,onSubmit,nativeError}){
  const [kind,id,initial]=field;
  const stage=kind==="plugin_fx_auto"?Number(id)+1:0;
  const params=controls.filter(c=>c.param&&c.kind===(stage?"plugin_fx_param":"plugin_param"));
  const [points,setPoints]=useState(()=>JSON.parse(initial)||[]);
  const names=[...new Set([...params.map(c=>c.param.key),...points.map(p=>p.parameter)])];
  const [key,setKey]=useState(()=>focus?.[0]===stage&&names.includes(focus[1])?focus[1]:names[0]);
  const [selected,select]=useState(null),[error,setError]=useState('');
  const name=k=>params.find(c=>c.param.key===k)?.param.descriptor?.name||k;
  const lane=points.map((p,i)=>({...p,i})).filter(p=>p.parameter===key).sort((a,b)=>a.beat-b.beat);
  const end=Math.max(0.001,Number(beats)||4,...lane.map(p=>p.beat));
  const point=points[selected];
  const change=(i,data)=>{setPoints(ps=>ps.map((p,n)=>n===i?{...p,...data}:p));setError('')};
  const add=(beat,value)=>{if(!key)return;const i=lane.find(p=>p.beat===beat)?.i;if(i!=null){select(i);return}
    select(points.length);setPoints([...points,{parameter:key,beat,value,interpolation:"linear"}]);setError('')};
  const remove=()=>{setPoints(points.filter((_,i)=>i!==selected));select(null);setError('')};
  const base=params.find(c=>c.param.key===key)?.param.raw??lane[0]?.value??0;
  const save=()=>{const seen=new Set();for(const p of points){
    const k=JSON.stringify([p.parameter,p.beat]);
    if(!Number.isFinite(p.beat)||p.beat<0||p.beat>2048||!Number.isFinite(p.value)||p.value<0||p.value>1||seen.has(k)){setError("Use one point per beat per parameter, with beats from 0 to 2048 and values from 0 to 100%.");return}seen.add(k)}
    onSubmit(JSON.stringify(points))};
  return <section className="processing-dock automation-editor" aria-label="Edit automation">
    <div className="automation-bar"><strong>Point values</strong><NativeSelect size="sm" aria-label="Automation parameter" value={key||''} onChange={e=>{setKey(e.target.value);select(null);setError('')}}>{names.map(k=><NativeSelectOption key={k} value={k}>{name(k)}</NativeSelectOption>)}</NativeSelect>
      <Button size="sm" variant="outline" disabled={!key} onClick={()=>add(lane.length?round(Math.min(2048,Math.floor(lane.at(-1).beat)+1,Math.max(0,end-0.001))):0,lane.at(-1)?.value??base)}>Add point</Button>
      <span className="automation-spacer"/><Button size="sm" variant="ghost" onClick={()=>onSubmit()}>Cancel</Button><Button size="sm" onClick={save}>Save automation</Button></div>
    <div className="automation-scroll">
    <div className="automation-bar"><NativeSelect size="sm" aria-label="Select point" value={selected??''} onChange={e=>select(+e.target.value)}><NativeSelectOption value="" disabled>{lane.length?'Select point':'No points yet'}</NativeSelectOption>{lane.map((p,n)=><NativeSelectOption key={p.i} value={p.i}>Point {n+1} · beat {p.beat}</NativeSelectOption>)}</NativeSelect>
    {point&&<><label>Beat <Input type="number" min="0" max="2048" step="any" aria-label="Point beat" value={point.beat??''} onChange={e=>change(selected,{beat:e.target.value===''?null:+e.target.value})}/></label>
    <label>Value % <Input type="number" min="0" max="100" step="any" aria-label="Point value percent" value={point.value==null?'':round(point.value*100)} onChange={e=>change(selected,{value:e.target.value===''?null:+e.target.value/100})}/></label>
    <NativeSelect size="sm" aria-label="Curve to next point" value={point.interpolation||'step'} onChange={e=>change(selected,{interpolation:e.target.value})}>{modes.map(m=><NativeSelectOption key={m} value={m}>{m[0].toUpperCase()+m.slice(1)}</NativeSelectOption>)}</NativeSelect>
    <Button size="sm" variant="ghost" onClick={remove}>Delete point</Button></>}</div>{(error||nativeError)&&<p role="alert">{error||nativeError}</p>}</div></section>
}
