const f=process.argv[2];const rows=require("fs").readFileSync(f,"utf8").trim().split("\n").map(JSON.parse);
const g={};for(const r of rows){if(r.round==0)continue;const k=`${r.variant??""} ${r.scenario} ${r.mode}`;(g[k]??=[]).push(r)}
const med=a=>{a=[...a].sort((x,y)=>x-y);return a.length%2?a[a.length>>1]:(a[a.length/2-1]+a[a.length/2])/2};
for(const[k,v] of Object.entries(g)){const m=v.map(r=>r.avg_throughput_mbps);console.log(k.padEnd(34),`n=${v.length} ok=${v.filter(r=>r.verified).length}`,`MB/s ${med(m).toFixed(1)} [${Math.min(...m).toFixed(0)}..${Math.max(...m).toFixed(0)}]`,`write ${med(v.map(r=>r.write_ms))} verify ${med(v.map(r=>r.verify_ms))} ram ${med(v.map(r=>r.peak_ram_mib)).toFixed(1)} cpu ${med(v.map(r=>r.cpu_pct)).toFixed(1)}`)}
