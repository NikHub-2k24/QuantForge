import {readFileSync as read, writeFileSync as write, mkdirSync,copyFileSync} from "node:fs";
import "./test.mjs";
mkdirSync("dist",{recursive:true});
for(const file of ["index.html","style.css","_headers"])copyFileSync(file,"dist/"+file);
const engine=read("engine.js","utf8").replaceAll("export function","function");
write("dist/demo.js",'"use strict";\nconst ticks='+read("ticks.json","utf8").trim()+";\n"+engine+"\n"+read("ui.js","utf8"));
