const el=id=>document.getElementById(id);
const options=["capital","allocation","fast","slow","fee","slip"];
const config=()=>Object.fromEntries(options.map(k=>[k,el(k).valueAsNumber]));
const names={trend:"SMA crossover",revert:"Mean reversion",hold:"Buy & hold"};
const colors=["#ac9aff","#29d2b5","#ffbf69"],red="#ff7089";
const money=v=>"$"+(Number(v)/1e8).toFixed(2);
const pct=r=>((Number(r.final)/Number(r.initial)-1)*100).toFixed(4)+"%";
const clock=t=>new Date(t*1000).toISOString().slice(11,19);
let cfg=config(),selected="trend",rows=[],timer=null,hover=null;

function plot(id,low,high,n,precision){
  const c=el(id),d=devicePixelRatio||1,w=c.clientWidth,h=c.clientHeight;
  c.width=w*d;c.height=h*d;
  const g=c.getContext("2d");
  g.scale(d,d);g.font="11px system-ui";
  const width=w-75,height=h-40,step=width/n;
  const x=i=>step*(i+.5),y=v=>14+height*(high-v)/(high-low||1);
  function line(points,color,weight=1){
    g.strokeStyle=color;g.lineWidth=weight;g.beginPath();
    points.forEach(([a,b])=>g.lineTo(a,b));g.stroke();
  }
  function path(values,color){
    line(values.flatMap((v,i)=>v==null?[]:[[x(i),y(v)]]),color,1.6);
  }
  g.fillStyle="#9ca6ba";
  for(let i=0;i<=4;i++){
    const v=high-(high-low)*i/4;
    line([[0,y(v)],[width,y(v)]],"#272b36");
    g.fillText(v.toFixed(precision),width+6,y(v)+4);
  }
  return {g,x,y,width,height,step,line,path};
}
function market(xs,r){
  const last=xs.at(-1),delta=last.c-xs[0].o;
  el("quote").innerHTML="$"+(last.c/10).toFixed(2)+' <span class="'+(delta>=0?"up":"down")+'">'+(delta>=0?"+":"")+(delta/10).toFixed(2)+" USD</span>";
  const lo=Math.min(...xs.map(x=>x.l)),hi=Math.max(...xs.map(x=>x.h));
  const {g,x,y,line,path,width,height,step}=plot("chart",(lo-3)/10,(hi+3)/10,xs.length,1);
  const maxV=Math.max(...xs.map(b=>b.v));
  xs.forEach((b,i)=>{
    const color=b.c>=b.o?colors[1]:red;
    const w=Math.max(1,step*.65);
    if(el("vol").checked){
      g.fillStyle=color+"32";
      g.fillRect(x(i)-w/2,height+14,w,-b.v/maxV*42);
    }
    line([[x(i),y(b.h/10)],[x(i),y(b.l/10)]],color);
    g.fillStyle=color;
    g.fillRect(x(i)-w/2,y(Math.max(b.c,b.o)/10),w,Math.max(1,Math.abs(y(b.c/10)-y(b.o/10))));
  });
  if(el("sma").checked)[cfg.fast,cfg.slow].forEach((n,i)=>path(means(xs,n).map(v=>v==null?null:v/10),colors[i*2]));
  if(el("ema").checked){
    let avg=xs[0].c;
    path(xs.map(({c})=>(avg=avg*.8+c*.2)/10),"#64b5ff");
  }
  r.fills.forEach(({i,buy})=>{
    g.fillStyle=buy?colors[1]:red;
    g.fillText(buy?"▲":"▼",x(i)-4,buy?y(xs[i].l/10)+11:y(xs[i].h/10)-3);
  });
  g.fillStyle="#9ca6ba";
  const labels=Math.min(xs.length,Math.max(2,Math.floor(width/80)));
  for(let j=0;j<labels;j++){
    const i=Math.round(j*(xs.length-1)/Math.max(1,labels-1));
    g.fillText(clock(xs[i].t),Math.max(0,x(i)-25),height+32);
  }
  const k=hover==null?xs.length-1:Math.min(xs.length-1,Math.max(0,Math.floor(hover/step)));
  if(hover!=null)line([[x(k),0],[x(k),height+14]],"#ffffff77");
  const b=xs[k];
  el("ohlc").textContent=clock(b.t)+" UTC  ·  "+["o","h","l","c"].map(p=>p.toUpperCase()+" "+(b[p]/10).toFixed(1)).join("  ");
}
function draw(){
  const xs=rows.slice(0,+el("cursor").value);
  const runs=Object.keys(names).map(k=>simulate(xs,cfg,k)),r=runs.find(x=>x.kind===selected);
  el("count").textContent=xs.length+"/"+rows.length;
  market(xs,r);
  el("active").textContent=names[selected]+" · "+cfg.fast+"/"+cfg.slow;
  el("stats").innerHTML=[["Equity",money(r.final)],["Net return",pct(r)],["Max drawdown",(Number(r.dd)/1e6).toFixed(4)+"%"],["Fees",money(r.fees)]].map(([k,v])=>'<div><div class="muted">'+k+'</div>'+v+'</div>').join("");
  const key=el("metric").value;
  const lines=runs.map(a=>a[key].map(v=>Number(v)/(key==="curve"?1e8:-1e6)));
  const values=lines.flat(),low=Math.min(...values),high=Math.max(...values);
  const pad=Math.max(.0001,(high-low)*.07);
  const {path}=plot("equity",low-pad,high+pad,xs.length,key==="curve"?2:4);
  lines.forEach((a,i)=>path(a,colors[i]));
  el("legend").innerHTML=runs.map((a,i)=>'<span class="line'+i+'">━ '+names[a.kind]+'</span>').join("");
  const tr=cells=>"<tr>"+cells.map(c=>"<td>"+c+"</td>").join("")+"</tr>";
  el("results").innerHTML=runs.map(a=>tr([names[a.kind],money(a.final),pct(a),(Number(a.dd)/1e6).toFixed(4)+"%",money(a.fees),a.fills.length])).join("");
  el("ledger").innerHTML=r.fills.map(f=>tr([clock(xs[f.i].t),f.buy?"Buy":"Sell",(Number(f.size)/1e8).toFixed(8),f.price.toFixed(5),(Number(f.charge)/1e8).toFixed(8),(Number(f.cash)/1e8).toFixed(8)])).join("")||'<tr><td colspan="6">No fills through this candle.</td></tr>';
}
function stop(){clearInterval(timer);timer=null;el("play").textContent="▶ Play"}
function loadBars(){
  stop();rows=bars(ticks,+el("period").value);
  el("cursor").max=rows.length;el("cursor").value=rows.length;draw();
}
function play(){
  const c=el("cursor");
  if(+c.value===rows.length)c.value=1;
  el("play").textContent="Ⅱ Pause";
  draw();
  timer=setInterval(()=>{
    c.value=+c.value+1;draw();
    if(+c.value>=rows.length)stop();
  },1000/+el("speed").value);
}
el("play").onclick=()=>timer?stop():play();
el("speed").onchange=()=>{if(timer){stop();play()}};
el("reset").onclick=()=>{stop();el("cursor").value=1;draw()};
el("cursor").oninput=()=>{stop();draw()};
el("period").onchange=loadBars;
for(const key of ["vol","ema","sma","metric"])el(key).onchange=draw;
el("chart").onpointermove=e=>{hover=e.offsetX;draw()};
el("chart").onpointerleave=()=>{hover=null;draw()};
el("settings").oninput=()=>el("notice").textContent="Run to apply changes.";
el("settings").onsubmit=e=>{
  e.preventDefault();
  const next=config();
  if(next.fast>=next.slow){el("notice").textContent="Fast SMA must be shorter than slow SMA.";return}
  cfg=next;selected=el("strategy").value;draw();
  el("notice").textContent="Applied to all three strategies.";
};
window.addEventListener("resize",draw);
loadBars();
