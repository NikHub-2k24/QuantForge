import {useState,useEffect,useRef} from "react"
import {connect,type EventRow} from "./feed"
import {type Book} from "./engine"
import {seal,type Tape} from "./storage"

export function useSession(save:(t:Tape)=>Promise<void>,note:(s:string)=>void){
 const books=useRef<(Book|undefined)[]>([undefined,undefined]),status=useRef(["Offline","Offline"])
 const rows=useRef<EventRow[]>([]),active=useRef(false),[online,toggle]=useState(false)
 const [now,tick]=useState(Date.now)
 const [frozen,freeze]=useState<EventRow[]>([])
 function add(venue:number,at:number,kind:EventRow["kind"],book?:Book){
  const log=rows.current
  if(!active.current)return
  if(log.length>=12000||at<(log.at(-1)?.at??0)){active.current=false;note("Recording paused at limit or clock reversal. Save the buffer.");return}
  log.push({i:log.length,venue,at,kind,book})
 }
 function clear(){
  status.current=["Offline","Offline"]
  books.current.forEach((b,v)=>{if(b)add(v,Date.now(),"gap")})
  books.current=[undefined,undefined]
 }
 useEffect(()=>{
  if(!online)return
  const stop=[0,1].map(i=>connect(i,(v,b,s,snapshot)=>{
   const prev=books.current[v]
   status.current[v]=s;books.current[v]=b
   if(b)add(v,b.at,snapshot||!prev?"snapshot":"update",b)
   else if(prev)add(v,Date.now(),"gap")
  }))
  const timer=setInterval(()=>tick(Date.now()),200)
  function hidden(){if(document.hidden){clear();toggle(false);active.current=false;note("Tab hidden · feeds stopped. Save any pending buffer.")}}
  document.addEventListener("visibilitychange",hidden)
  return ()=>{stop.forEach(fn=>fn());clearInterval(timer);document.removeEventListener("visibilitychange",hidden);clear()}
 },[online])
 const capture=()=>{
  if(!books.current.every(Boolean))return
  freeze(books.current.map((book,i)=>({book,i,at:book!.at,kind:"snapshot" as const,venue:i})).sort((a,b)=>a.at-b.at).map((r,i)=>({...r,i})))
 }
 function begin(){
  if(rows.current.length)return
  active.current=true
  // Start at a common local boundary. Retain each venue's true receipt time.
  books.current.map((b,i)=>({b,i})).filter(x=>x.b).sort((a,b)=>a.b!.at-b.b!.at).forEach(({b,i})=>add(i,b!.at,"snapshot",b))
 }
 async function finish(){
  active.current=false
  try{const tape=await seal(rows.current,"session");await save(tape);rows.current=[];tick(Date.now())}
  catch{note("Save failed. Free storage or export the pending buffer.")}
 }
 return {online,toggle,now,status:status.current,books:books.current,recording:active.current,buffer:rows.current,begin,finish,capture,frozen,discard:()=>{active.current=false;rows.current=[];tick(Date.now())}}
}
