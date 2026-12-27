for (const f of process.argv.slice(2)) {
  const rows=require("fs").readFileSync(f,"utf8").trim().split("\n").map(JSON.parse);
  const g={};for(const r of rows){if(r.round==0)continue;(g[r.product]??=[]).push(r)}
  const med=a=>{a=[...a].sort((x,y)=>x-y);return a.length%2?a[a.length>>1]:(a[a.length/2-1]+a[a.length/2])/2};
  console.log(f);const idm=g.idm?med(g.idm.filter(r=>r.verified).map(r=>r.mbps)):0;
  for(const[k,v] of Object.entries(g)){const ok=v.filter(r=>r.verified),m=ok.map(r=>r.mbps);console.log(" ",k.padEnd(14),`n=${v.length} ok=${ok.length}`,`MB/s ${med(m).toFixed(1)} [${Math.min(...m).toFixed(0)}..${Math.max(...m).toFixed(0)}]`, idm?`= ${(100*med(m)/idm).toFixed(0)}% IDM`:"")}
}
