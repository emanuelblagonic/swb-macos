// When imports are read, and what keeps the things that they make.
window.log=[];
const st=new WebAssembly.Module(M({types:[[[],[]]],imports:[['e','h',[0,0]]],funcs:[[0,[],[0x10,0]]],start:1}));
window.go=(m,i)=>{log=[];const p=W.instantiate(m,i);log.push('returned');const q=p.then(v=>log.push('ok'),e=>log.push(String(e)));Promise.resolve().then(()=>log.push('microtask'));return q.then(()=>0).then(()=>log.join(', '))};
window.st=st;window.W=WebAssembly;
window.bytes=M({types:[[[],[]]],imports:[['e','h',[0,0]]],funcs:[[0,[],[0x10,0]]],start:1});
await A('go(st,{get e(){log.push("e");return {get h(){log.push("h");return ()=>log.push("start")}}}})');
await A('go(bytes,{get e(){log.push("e");return {get h(){log.push("h");return ()=>log.push("start")}}}})');
await A('go(st,{e:{h(){log.push("start");throw new Error("x")}}})');
await A('go(st,{get e(){log.push("e");throw new Error("g")}})');
await A('go(st,{e:{h:1}})');
await A('go(st)');
await A('go(st,5)');
// A global made for a number lives until the instance has it, also when the
// memories made a collection necessary.
window.mg=new W.Module(M({types:[[[],[I]]],imports:[['e','g',[3,I,0]]],funcs:[[0,[],[0x23,0]]],exports:[['f',0,0]]}));
T('new W.Instance(mg,{e:{g:7}}).exports.f()');
T('window.m=new W.Memory({initial:1});m.grow(5000)');
T('new W.Instance(mg,{e:{g:7}}).exports.f()');
T('m=new W.Memory({initial:5000});new W.Instance(mg,{e:{g:8}}).exports.f()');
T('m=null');
// The same with many functions after the global, each a value in the store.
window.many=new W.Module(M({types:[[[],[I]]],imports:[['e','g',[3,I,0]],['e','x',[3,XR,0]],...Array.from({length:40},(_,i)=>['e','f'+i,[0,0]])],funcs:[[0,[],[0x23,0]],[0,[],[0x10,39]]],exports:[['f',0,40],['last',0,41],['x',3,1]]}));
window.imports=n=>{const e={g:n,x:'x'+n};for(let i=0;i<40;i++)e['f'+i]=()=>n+i;return{e}};
T('window.all=Array.from({length:60},(_,n)=>new W.Instance(many,imports(n)).exports);const others=Array.from({length:300},(_,n)=>new W.Global({value:"i32"},1000+n));all.every((x,n)=>x.f()===n&&x.last()===n+39&&x.x.value==="x"+n)');
