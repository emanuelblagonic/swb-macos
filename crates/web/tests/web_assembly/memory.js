// Memories, tables and globals seen from both sides, calls that nest.
window.W=WebAssembly;window.log=[];
// 0 js(i32), 1 load8(a), 2 store8(a,v), 3 grow(n), 4 loadCallLoad(a): load8(a)*1000 then js(a) then load8(a), 5 get global, 6 set global, 7 call table(i), 8 size
window.x=inst({types:[[[I],[]],[[I],[I]],[[I,I],[]],[[],[I]],[[],[]]],imports:[['m','js',[0,0]]],
funcs:[[1,[],[0x20,0,0x2d,0,0]],[2,[],[0x20,0,0x20,1,0x3a,0,0]],[1,[],[0x20,0,0x40,0]],[1,[],[0x20,0,0x2d,0,0,0x41,...[0xe8,0x07],0x6c,0x20,0,0x10,0,0x20,0,0x2d,0,0,0x6a]],[3,[],[0x23,0]],[0,[],[0x20,0,0x24,0]],[0,[],[0x20,0,0x11,4,0]],[3,[],[0x3f,0]]],
tables:[[0x70,1,3,5]],mems:[[1,1,4]],globals:[[I,1,0x41,7,0x0b]],
exports:[['load',0,1],['store',0,2],['grow',0,3],['around',0,4],['getg',0,5],['setg',0,6],['callt',0,7],['size',0,8],['m',2,0],['t',1,0],['g',3,0]]},{m:{js:a=>window.js(a)}}).exports;
window.a=()=>new Uint8Array(x.m.buffer);
T('x.store(5,300);a()[5]');
T('a()[6]=9;x.load(6)');
T('window.js=p=>{log.push(a()[p]);a()[p]=77};a()[8]=5;x.around(8)+" "+log');
T('window.js=p=>{x.store(p,66)};x.around(8)');
T('window.js=p=>{x.around=0;window.js=q=>{a()[q]++};a()[9]=x.load(8)};x.around(8)+" "+a()[9]');
T('window.b=x.m.buffer;window.v=new Uint8Array(b);x.grow(1)+" "+b.byteLength+" "+v.length+" "+x.m.buffer.byteLength+" "+x.size()');
T('a()[8]+" "+a()[131071]');
T('window.b=x.m.buffer;window.js=p=>{x.m.grow(1);a()[p]=200};x.around(8)+" "+b.detached+" "+x.size()');
T('window.b=x.m.buffer;x.grow(9)+" "+b.detached+" "+(b===x.m.buffer)');
T('window.b=x.m.buffer;x.grow(0)+" "+b.detached+" "+(b===x.m.buffer)');
T('window.js=p=>{throw new TypeError("from js "+p)};x.around(3)');
T('window.js=p=>{throw undefined};x.around(3)');
T('window.js=p=>{throw null};try{x.around(3)}catch(e){show(e)}');
T('window.js=p=>{x.load(1e9)};x.around(3)');
T('window.js=p=>{if(p)x.around(p-1);a()[0]++};a()[0]=0;x.around(100)+" "+a()[0]');
T('x.g.value+" "+x.getg()');
T('x.g.value=11;x.getg()');
T('x.setg(-5);x.g.value');
T('x.t.length+" "+x.t.get(0)');
T('window.hit=0;window.y=inst({types:[[[],[]]],imports:[["m","f",[0,0]]],exports:[["f",0,0]]},{m:{f(){hit++;return 5}}}).exports;x.t.set(1,y.f);x.callt(1);hit');
T('x.t.get(1)===y.f');
T('x.callt(0)');
T('x.t.set(2,x.size);x.callt(2)');
T('window.js=p=>{x.callt(1)};x.around(0);hit');
T('Object.keys(x).join()');
T('x.load.call(1,6)+" "+Reflect.apply(x.load,null,[6])+" "+[6].map(x.load)');
T('x.load.bind(null,6)()');
// Values: floats keep their bits, integers wrap.
window.id=inst({types:[[[I],[I]],[[L],[L]],[[F],[F]],[[D],[D]],[[XR],[XR]],[[FR],[FR]]],funcs:[0,1,2,3,4,5].map(t=>[t,[],[0x20,0]]),exports:['i','l','f','d','x','r'].map((n,i)=>[n,0,i])}).exports;
T('[id.i(2**32+5),id.i(-1),id.i(NaN),id.i(1.9),id.i(-1.9),id.i(2**31),id.i("0x10"),id.i(null),id.i(true),id.i({})]');
T('[id.l(2n**64n+5n),id.l(-1n),id.l(2n**63n),id.l(true),id.l("-3")]');
T('[id.f(0.1),id.f(1e40),id.f(NaN),Object.is(id.f(-0),-0),id.f(16777217)]');
T('[id.d(0.1),id.d(-Infinity),Object.is(id.d(-0),-0),id.d("1e3"),id.d()]');
T('[id.x(),id.x(null),id.x(5),id.x("s"),id.x(id)===id,id.x(Symbol.iterator)===Symbol.iterator,id.x(5n)]');
T('[id.r(null),id.r(id.i)===id.i]');
T('id.r()');
T('id.r(()=>1)');
T('id.l(1.5)');
T('id.l(null)');
// Exceptions with a tag: thrown here, caught there.
window.tag=new W.Tag({parameters:["i32"]});
// 0 js, 1 catches tag: js(1) with catch tag -> value, 2 throws tag with the argument, 3 catches all, throws again
window.ex=inst({types:[[[I],[]],[[I],[I]]],imports:[['m','js',[0,0]],['m','tag',[4,0,0]]],
funcs:[[1,[],[0x06,I,0x20,0,0x10,0,0x41,0x7f,0x07,0,0x0b]],[0,[],[0x20,0,0x08,0]],[0,[],[0x06,0x40,0x20,0,0x10,0,0x19,0x09,0,0x0b]]],
exports:[['catches',0,1],['throws',0,2],['again',0,3]]},{m:{js:p=>window.js(p),tag}}).exports;
// The same with try_table: Chrome refuses a module that has both forms.
window.ex2=inst({types:[[[I],[]],[[I],[I]]],imports:[['m','js',[0,0]],['m','tag',[4,0,0]]],
funcs:[[1,[],[0x02,I,0x1f,0x40,1,0,0,0,0x20,0,0x10,0,0x0b,0x41,0x7e,0x0b]]],exports:[['tt',0,1]]},{m:{js:p=>window.js(p),tag}}).exports;
T('window.js=p=>{throw new W.Exception(tag,[p*2])};ex.catches(21)+" "+ex2.tt(4)');
T('window.js=p=>{};ex.catches(21)+" "+ex2.tt(4)');
T('window.js=p=>{ex.throws(p+1)};ex.catches(21)+" "+ex2.tt(4)');
T('try{ex.throws(3)}catch(e){[e.is(tag),e.getArg(tag,0),e instanceof W.Exception]}');
T('window.err=new Error("e");window.js=p=>{throw err};try{ex.again(1)}catch(e){e===err}');
T('window.err=new W.Exception(tag,[1]);err.p=1;try{ex.again(1)}catch(e){e===err}');
T('window.js=p=>{throw new W.Exception(new W.Tag({parameters:["i32"]}),[p])};ex.catches(1)');
T('window.js=p=>{x.load(1e9)};try{ex.again(1)}catch(e){show(e)}');
