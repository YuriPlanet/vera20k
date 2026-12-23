// Exercise the compiled rules module with a small in-memory implementation of its host calls.
// Run with node test-bonds.mjs from tools/bullion_vault.
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
const config=JSON.parse(readFileSync('rules/vera.json','utf8'));
const module=new WebAssembly.Module(readFileSync('../../data/Mods/BullionVault/rules.wasm'));
const rules=readFileSync('../../data/Mods/BullionVault/vault-rules.ini','utf8');
const maxHealth=Number(rules.match(/^Strength=(\d+)$/m)[1]);
assert.equal(maxHealth,750);
const A=1n,B=2n,site=31n,otherSite=33n;
const balances=new Map([[A,10000n],[B,10000n]]);
const owners=new Map([[site,A],[otherSite,B]]);
const slots=new Map(),notices=[],lifts=[];
const key=(scope,name)=>scope+'-'+name;
const read=(name,scope=0n)=>slots.get(key(scope,name))??BigInt(config.vars.find(v=>v.name===name).initial);
let sim,now=0,refuse=false,construction=false;
const view=()=>new DataView(sim.memory.buffer);
const nameAt=(p,n)=>new TextDecoder().decode(new Uint8Array(sim.memory.buffer,p,n));
const put=(p,v)=>{view().setBigInt64(p,BigInt(v),true);return 0};
let risk=100,choice=0,offers=0,health=maxHealth,blockLift=false;
const rolls=[];
// Type bindings and object queries for the Trade Center's production decision.
const typeRef = id => (1n << 48n) | BigInt(id);
let decisionKey, airfields = [];
const abi={
 trigger_create(def, len, out) {
   assert.equal(view().getInt32(def + 32, true), 1031); // ProductionAllowed
   decisionKey = view().getInt32(def + 20, true);
   return put(out, 91);
 },
 trigger_bind(trigger, type) {
   assert.equal(trigger, 91n);
   assert.equal(type, typeRef(19));
   return 0;
 },
 frame(){return now},
 random(a,b,p){
   let v;
   if(a===1 && b===100){rolls.push(now);v=risk}
   else if(a===0 && b===3 && now>=Number(read('TCRenews'))) v=offers++%4;
   else {assert.equal(a,0);v=choice}
   assert.ok(a<=v&&v<=b);
   view().setInt32(p,v,true);return 0
 },
 log(p,n){console.log(nameAt(p,n))},
 lookup(k,p,n,o){
   let name=nameAt(p,n),id=-1;
   if(k===0&&name==='VTRDC')id=19;
   if(k===0&&name==='GAAIRC')id=20;
   if(k===0&&name==='AMRADR')id=21;
   if(k===4&&name==='VTLIFT')id=41;
   if(k===15)id=config.vars.findIndex(v=>v.name===name);
   if(k===16)id=config.notify.indexOf(name);
   assert.notEqual(id,-1,name);
   view().setInt32(o,id,true);
   return 0;
 },
 var_get(s,v,p){return put(p,read(config.vars[v].name,s))},
 var_set(s,v,x){slots.set(key(s,config.vars[v].name),x);return 0},
 get(obj,prop,out){
   if(prop===82)return put(out,balances.get(obj));
   if(prop===87)return put(out,0);
   if(!owners.has(obj))return 1;
   return put(out,({0:(1n<<48n)|19n,1:owners.get(obj),3:health,4:maxHealth,12:5,184:+construction,239:1})[prop]);
 },
 find(q,n,dest,cap,out){
   if (view().getInt32(q, true) === 0) { // Find.objects
     const type = view().getBigInt64(q + 24, true), owner = view().getBigInt64(q + 32, true);
     // Interpret the filter clauses used by the airfield query.
     const hit = airfields.find(a => {
       if (a.owner !== owner || typeRef(a.type) !== type) return false;
       const props = {3: 500, 12: 5, 184: 0, 239: 1, ...a.props};
       for (let pos = q + 64; pos < q + n; pos += 16) {
         const op = view().getUint8(pos + 1), field = view().getInt32(pos + 4, true);
         const want = Number(view().getBigInt64(pos + 8, true));
         const got = props[field];
         assert.ok(got !== undefined && [0, 1, 4].includes(op));
         if (!(op === 0 ? got === want : op === 1 ? got !== want : got > want)) return false;
       }
       return true;
     });
     if (hit) put(dest, 51);
     view().setInt32(out, hit ? 1 : 0, true);
     return put(out + 8, 0);
   }
   assert.ok(cap>=2);
   put(dest,A);put(dest+8,B);
   view().setInt32(out,2,true);put(out+8,0);return 0;
 },
 action(k,s,p,n,o){
   if(k===1003){
     assert.equal(view().getInt32(p,true),41);
     assert.equal(view().getBigInt64(p+24,true),0n);
     if(blockLift)return 3;
     lifts.push(s);
     return put(o,0);
   }
   assert.equal(k,1015);
   if(refuse)return 3;
   const delta=view().getBigInt64(p+16,true);
   balances.set(s,balances.get(s)+delta);
   return put(o,0);
 },
 send_notify(s,id,p,n){notices.push([s,config.notify[id],new Uint8Array(sim.memory.buffer,p,n).slice()]);return 0}
};
function restart(){
 sim=new WebAssembly.Instance(module,{'vera:sim@1.0':abi}).exports;
 sim.vera_init();
 sim.on_scenario_start();
}
function tick(until){while(now<until){now++;sim.on_frame()}}
const readEntries=(who=A)=>Array.from({length:5},(_,i)=>read('TCBond'+i,who)).filter(x=>x!==0n);
const ids=(who=A)=>readEntries(who).map(v=>Number(v>>40n)).sort((a,b)=>a-b);
const count=kind=>notices.filter(n=>n[1]===kind).length;
function fresh(){
 now=0;refuse=false;construction=false;slots.clear();notices.length=0;lifts.length=0;health=maxHealth;blockLift=false;
 balances.set(A,30000n);balances.set(B,30000n);owners.set(site,A);owners.set(otherSite,B);
 offers=0;risk=100;choice=0;rolls.length=0;restart();
}

const {face,spreadTenths:spread,prices,minutes,couponTenths:rates,opening}=JSON.parse(readFileSync('offers.json'))
const MIN=3600,TERM=6*MIN,REP=1800;
const putVar=(name,val,who=0n)=>slots.set(key(who,name),BigInt(val));
const available=(who=A)=>{
  const n=Number(read('TCRenews'))/REP-1, raw=Number(read('TCUsed',who))
  const age=n-Math.floor(raw/256), used=age>=5?0:(raw%256)>>age;
  const stock=Number(read('TCMarket'));
  return Array.from({length:5},(_,i)=>{
    const c=(stock>>(4*i))&15
    return {i,c,tag:16*(n+i+1)+c,p:prices[c]}
  }).filter(o=>!(used&(1<<o.i)))
}
const pct=(c,loan)=>rates[c]+(loan?spread*minutes[c]/6:0)
const coupon=(c,loan)=>face*pct(c,loan)/1000
const ret=(o,loan)=>(face+coupon(o.c,loan)-o.p)/(o.p*minutes[o.c])
function choose(loan=false,who=A){
 const cash=Number(balances.get(who))
 return available(who).filter(q=>loan?cash+q.p<=2147483647:q.p<=cash)
   .sort((l,r)=>(ret(l,loan)-ret(r,loan))*(loan?1:-1))[0]
}
function order(loan=false,who=A,where=who===A?site:otherSite,tag=choose(loan,who)?.tag??0,op=loan?5:4){
 const ptr=sim.memory.buffer.byteLength-256,d=view()
 d.setUint8(ptr,op);d.setBigInt64(ptr+1,where,true);d.setInt32(ptr+9,tag,true)
 sim.on_message(who,ptr,13)
}
const paid=(i=0,owner=A)=>{let f=Number(read('TCFlow'+i,owner));return f<0?-1-f:f}
function open(loan=false,who=A){
 const q=choose(loan,who);assert.ok(q)
 const prev=balances.get(who)
 order(loan,who)
 assert.equal(prev+(loan?1n:-1n)*BigInt(q.p),balances.get(who))
 assert.equal(notices.at(-1)[1],loan?'TCIssued':'TCInvested')
 assert(!available(who).some(o=>o.tag===q.tag))
 return q
}
fresh()
assert.deepEqual(available().map(q=>q.c),opening)
assert.equal(choose().p,5000);assert.equal(coupon(choose().c,false),4320)
assert.equal(minutes[choose().c],6);assert.equal(minutes[choose(true).c],6)
const first=choose()
order(false,B,site);construction=true;order();construction=false
order(false,A,site,first.tag,3);order(false,A,site,available()[0].tag)
refuse=true;order();refuse=false
assert.equal(balances.get(A),30000n);assert.equal(read('TCSerial',A),0n)
assert.equal(available().length,5)
balances.set(A,4899n);order();assert.equal(notices.at(-1)[2][0],2)
balances.set(A,4970n);const cheap=open()
assert.ok(cheap.p<=4970)
assert.equal(available(B).length,5)
balances.set(A,30000n);order(false,A,site,cheap.tag)
assert.equal(notices.at(-1)[2][0],3)
balances.set(B,2147483647n);order(true,B);assert.equal(notices.at(-1)[2][0],5)
assert.deepEqual(ids(),[1])

// Match every 5-of-9 quote combination, either side, against a return-based reference.
let checks=0
for(let set=0;set<512;set++){
 const list=prices.map((_,i)=>i).filter(i=>set&(1<<i))
 if(list.length!==5)continue
 for(const side of [true,false]){
   fresh()
   putVar('TCMarket',list.reduce((x,c,i)=>x|(c<<4*i),0))
   for(let i=0;i<5;i++)open(side)
   assert.equal(available().length,0)
   order(side);assert.equal(notices.at(-1)[2][0],1)
   assert.equal(readEntries().length,5);checks+=5
 }
}
console.log('PASS',checks,'best-term choices from 126 markets, price limits, unavailable site, refused order and shared slots')

// Rolling expiry, private fills, strictly new quote identity and locked contracts.
fresh()
const old=available()[0];const prev=available();tick(REP-1)
assert.deepEqual(available(),prev)
tick(REP);assert.deepEqual(available().slice(0,4).map(o=>o.tag),prev.slice(1).map(o=>o.tag))
assert(!prev.some(q=>q.c===available()[4].c))
order(false,A,site,old.tag);assert.deepEqual(ids(),[])
const won=open(),fixed=readEntries()[0]
assert.equal(Number(fixed&127n),won.c)
restart();assert(!available().some(q=>q.tag===won.tag))
tick(REP*7)
assert.equal(readEntries()[0],fixed);assert.equal(available().length,5)
assert.equal(count('TCPaid'),0)
console.log('PASS rolling expiry, consumed offers, stale-click rejection and locked terms')

// Check both sides of the wallet every tick, through an ownership change,
// module restarts and all six review boundaries. No lump-sum interest.
fresh();tick(43)
const buy=open(false,A),borrow=open(true,B)
assert.equal(coupon(buy.c,false),4320)
const initialA=Number(balances.get(A)), initialB=Number(balances.get(B))
owners.delete(site);owners.set(otherSite,A)
for(let t=1;t<=TERM;t++){
 if([4,5,4031,15432,TERM-1].includes(t))restart()
 tick(43+t)
 const principal=t===TERM?5000:0
 assert.equal(Number(balances.get(A)),initialA+Math.floor(t/5)+principal,'purchase tick '+t)
 assert.equal(Number(balances.get(B)),initialB-Math.floor(t*coupon(borrow.c,true)/TERM)-principal,'debt tick '+t)
}
assert.deepEqual(rolls,Array.from({length:6},(_,i)=>43+(i+1)*MIN))
assert.equal(count('TCPaid'),1);assert.equal(count('TCRepaid'),1)
assert.equal(read('TCReview',A),0n);assert.equal(read('TCNext'),0n);assert.equal(paid(),0)
tick(43+2*TERM);assert.equal(Number(balances.get(A)),34320)
console.log('PASS all 21,600 ticks, $4,320 at par, principal once, six reviews, sale/capture and reload')

// Rejected coupons and redemption must retry, without duplicated money.
fresh();open();tick(4);refuse=true;tick(5);assert.equal(paid(),0)
restart();refuse=false;tick(6);assert.equal(paid(),1)
tick(TERM-1);refuse=true;tick(TERM);assert.equal(paid(),4319)
refuse=false;restart();tick(TERM+1);assert.equal(balances.get(A),34320n)
assert.equal(count('TCPaid'),1);assert.equal(rolls.length,6)
fresh();open();tick(TERM-1);risk=1;tick(TERM)
assert.equal(count('TCDefault'),1);assert.equal(count('TCPaid'),0)
assert.equal(balances.get(A),29319n);assert.equal(paid(),0)
assert.equal(read('TCNext'),0n)
console.log('PASS failed credits, final-tick default, previously paid interest retained')

// To sweep each possible roll we jump directly to the first deadline.
// The accrual calculation also catches up when a scheduled callback is late.
for(let held=1;held<=5;held++){
 let failures=0
 for(let roll=1;roll<=100;roll++){
  fresh();now=10;for(let i=0;i<held;i++)open()
  risk=roll;choice=held-1
  now+=REP;sim.on_frame();now+=REP;sim.on_frame()
  assert.equal(rolls.length,1);assert.equal(count('TCDefault'),+(roll<=held))
  assert.equal(readEntries().length,held-Number(roll<=held))
  failures+=count('TCDefault')
 }
 assert.equal(failures,held)
}
fresh();open(true);open(true);open();open(true);open(true)
risk=1;tick(MIN);assert.deepEqual(ids(),[1,2,4,5]);assert.equal(count('TCDefault'),1)
assert.equal(read('TCReview',A),0n);open();assert.deepEqual(ids(),[1,2,4,5,6])
assert.equal(paid(2),0);assert.equal(read('TCReview',A),BigInt(MIN*2))
console.log('PASS all 500 default rolls, loans protected, slot reuse and fresh coupon balance')

// Treasury arrears accrue before maturity. The outstanding debt stays in
// its slot until income has covered every whole credit, even across a load.
fresh();balances.set(A,0n);const q=open(true)
balances.set(A,0n);tick(100);assert.equal(paid(),0)
balances.set(A,100n);tick(101);assert.equal(paid(),Math.floor(101*coupon(q.c,true)/TERM))
tick(TERM);const remainder=5000+coupon(q.c,true)-100
assert.equal(balances.get(A),0n);assert.equal(count('TCOverdue'),1);assert.equal(paid(),100)
restart();balances.set(A,310n);tick(TERM+1);assert.equal(paid(),410)
balances.set(A,BigInt(remainder-310+88));refuse=true;tick(TERM+2)
assert.equal(paid(),410);refuse=false;tick(TERM+3)
assert.equal(balances.get(A),88n);assert.equal(readEntries().length,0)
assert.equal(count('TCRepaid'),1);assert.equal(read('TCNext'),0n)
console.log('PASS missed coupons, partial repayment, overdue retry and exact clearance')


// Mixed deadlines in a five-slot portfolio. Count the exact coupons and
// each separate principal payment. The earliest maturity frees its slots.
fresh()
const sides=[true,false,true,true,false]
const mixed=sides.map(side=>open(side))
const openingCash=Number(balances.get(A))
assert.deepEqual([...new Set(mixed.map(q=>minutes[q.c]))].sort(),[3,6,9])
for (const t of [1,3*MIN-1,3*MIN,3*MIN+1,TERM-1,TERM,9*MIN-1,9*MIN]){
 tick(t)
 let expected=openingCash,active=[]
 for (const [i,q] of mixed.entries()){
   const span=minutes[q.c]*MIN
   const accrued=Math.floor(coupon(q.c,sides[i])*Math.min(t,span)/span)
   expected+=(sides[i]?-1:1)*(accrued+(t>=span?face:0))
   if(t<span)active.push(i+1)
   assert.equal(paid(i),t<span?accrued:0)
 }
 assert.deepEqual(ids(),active)
 assert.equal(Number(balances.get(A)),expected)
 restart()
}
assert.equal(count('TCPaid'),2);assert.equal(count('TCRepaid'),3)
assert.equal(read('TCNext'),0n)
console.log('PASS three distinct deadlines, principal once per contract, restarts and final slot released')

// Three six-minute listings mature together. The investment must fund
// the oldest loan first even if the player has emptied their treasury.
fresh()
putVar('TCMarket',[4,7,8,5,6].reduce((bits,c,j)=>bits|(c<<(4*j)),0))
const earliest=open(true)
assert.equal(earliest.c,8)
order(false,A,site,available().find(q=>q.c===4).tag,6)
const youngest=open(true)
assert.equal(youngest.c,7)
tick(TERM-1);balances.set(A,0n);restart();tick(TERM)
assert.deepEqual(ids(),[3]);assert.equal(paid(2),coupon(youngest.c,true)-1)
assert.equal(count('TCPaid'),1);assert.equal(count('TCRepaid'),1)
assert.equal(count('TCOverdue'),1);assert.equal(balances.get(A),0n)
balances.set(A,5100n);tick(TERM+1)
assert.equal(balances.get(A),99n);assert.equal(count('TCRepaid'),2)
assert.deepEqual(ids(),[]);assert.equal(read('TCNext'),0n)
console.log('PASS simultaneous maturities, investment proceeds first, oldest debt first')

// Real opening debt example. Keep the borrowed credits and then add
// enough income to clear the outstanding face value in two steps.
fresh();balances.set(A,0n)
const loan=open(true)
assert.equal(loan.p,5100);assert.equal(coupon(loan.c,true),4575)
tick(TERM);assert.equal(paid(),5100);assert.equal(count('TCOverdue'),1)
balances.set(A,250n);tick(TERM+1);assert.equal(paid(),5350)
assert.equal(coupon(loan.c,true)+face-paid(),4225)
balances.set(A,4800n);tick(TERM+2)
assert.equal(balances.get(A),575n);assert.equal(count('TCRepaid'),1)
assert.equal(readEntries().length,0)
console.log('PASS opening loan, $4,225 after partial collection, $575 left after clearance')


// A selected investment can use any live row, including non-optimal
// offers, but cannot be replayed, applied to a loan, or silently repriced.
function selectInvestment(q,who=A,where=who===A?site:otherSite){
 order(false,who,where,q.tag,6)
}
for(let set=0;set<512;set++){
 const codes=prices.map((_,i)=>i).filter(i=>set&(1<<i))
 if(codes.length!==5)continue
 const boards=codes.reduce((bits,c,j)=>bits|(c<<(4*j)),0)
 for(let index=0;index<5;index++){
  fresh();putVar('TCMarket',boards);tick(12)
  const q=available()[index]
  selectInvestment(q)
  assert.equal(count('TCInvested'),1)
  const [entry]=readEntries()
  assert.equal(Number(entry&127n),q.c)
  assert.equal(Number((entry>>8n)&0xffffffffn),now+minutes[q.c]*MIN)
  assert.equal(balances.get(A),BigInt(30000-q.p))
  assert.equal(available().length,4);assert.equal(available(B).length,5)
  selectInvestment(q);order(true,A,site,q.tag,7)
  assert.equal(count('TCInvested'),1);assert.equal(count('TCIssued'),0)
  assert.equal(balances.get(A),BigInt(30000-q.p))
 }
}
console.log('PASS 630 explicit selections including non-best investments, private consumption, duplicate protection and no manual loans')

fresh()
const expired=available()[0], sliding=available()[1]
tick(REP)
selectInvestment(expired);assert.equal(notices.at(-1)[2][0],3)
assert.equal(balances.get(A),30000n);assert.equal(readEntries().length,0)
selectInvestment(sliding)
assert.equal(Number(readEntries()[0]&127n),sliding.c)
assert.equal(balances.get(A),BigInt(30000-sliding.p))
restart();tick(REP*5)
selectInvestment(expired);assert.equal(notices.at(-1)[2][0],3)
assert.equal(count('TCInvested'),1)
fresh()
const quote=available()[3]
balances.set(A,BigInt(quote.p-1))
selectInvestment(quote);assert.equal(notices.at(-1)[2][0],2)
assert.deepEqual(ids(),[]);assert.equal(available().length,5)
balances.set(A,30000n);selectInvestment(quote,B,site);assert.deepEqual(ids(B),[])
refuse=true;selectInvestment(quote);refuse=false
assert.equal(available().length,5);assert.equal(balances.get(A),30000n)
for(const row of available())selectInvestment(row)
tick(REP)
const refreshed=available()[0];assert.ok(refreshed)
selectInvestment(refreshed);assert.equal(notices.at(-1)[2][0],1)
assert.equal(count('TCInvested'),5);assert.equal(available().length,1)
console.log('PASS exact identity through rotation, expired/refused orders, no funds, ownership and five-slot limit')

// Walk all three terms with independently calculated cash at every tick.
for(const ix of [1,2,3]){
 fresh();tick(99)
 const q=available()[ix], span=minutes[q.c]*MIN, income=coupon(q.c,false)
 selectInvestment(q)
 for(let t=1;t<=span;t++){
  if(t===Math.floor(span/2))restart()
  tick(t+99)
  const expected=30000-q.p+Math.floor(t*income/span)+(t===span?face:0)
  assert.equal(balances.get(A),BigInt(expected))
 }
 assert.equal(rolls.length,minutes[q.c])
 assert.equal(count('TCPaid'),1);assert.equal(read('TCNext'),0n)
}
console.log('PASS 3, 6 and 9 minute manual investments at every tick, exact interest, review count and $5,000 maturity')

fresh();
order(false,A,otherSite);
assert.deepEqual(lifts,[]);
open();
assert.deepEqual(lifts,[site]);
open(true);
assert.deepEqual(lifts,[site]);
restart();
tick(89);open();
assert.deepEqual(lifts,[site]);
tick(90);open();
assert.deepEqual(lifts,[site,site]);
open(false,B);
assert.deepEqual(lifts,[site,site,otherSite]);
fresh();
health=maxHealth/2;open();
assert.deepEqual(lifts,[]);
health=maxHealth/2+1;blockLift=true;open();
assert.deepEqual(lifts,[]);
blockLift=false;open();
assert.deepEqual(lifts,[site]);
console.log('PASS lift on accepted orders, shared trips, saved cooldown and damaged or blocked lifts');

// Capturing a second bank does not stop its own lift. Capturing a moving
// bank does not let the new owner start a second trip over the first.
fresh();
open();
owners.set(otherSite, A);
tick(1);
order(false, A, otherSite);
assert.deepEqual(lifts, [site, otherSite]);
owners.set(site, B);
tick(2);
order(false, B, site);
assert.deepEqual(lifts, [site, otherSite]);
assert.deepEqual(ids(A), [1, 2]);
assert.deepEqual(ids(B), [1]);
restart();
tick(90);
order(false, B, site);
assert.deepEqual(lifts, [site, otherSite, site]);
assert.equal(config.vars.find(v => v.name === 'TCLiftUntil').scope, 'object');
assert.equal(read('TCLiftUntil', site), 180n);
assert.equal(read('TCLiftUntil', otherSite), 91n);
console.log('PASS separate banks under one owner, capture mid-trip and independent contract balances');

// A native veto cannot be lifted. The additional check rejects other radar
// types, a different owner's HQ and the loss of a previously qualifying HQ.
function productionDecision(house, native = 1) {
  const ptr = sim.memory.buffer.byteLength - 256, data = view();
  new Uint8Array(sim.memory.buffer, ptr, 160).fill(0);
  data.setInt32(ptr, decisionKey, true);
  put(ptr + 40, house);
  data.setInt32(ptr + 88, 19, true);
  put(ptr + 120, native);
  put(ptr + 128, native);
  sim.on_decide(ptr, 1);
  return data.getInt32(ptr + 144, true) ? Number(data.getBigInt64(ptr + 136, true)) : undefined;
}
fresh();
assert.equal(productionDecision(A), 0);
airfields = [{owner: A, type: 20}, {owner: B, type: 21}];
assert.equal(productionDecision(A), undefined);
assert.equal(productionDecision(B), undefined);
assert.equal(productionDecision(B, 0), 0);
for (const props of [{3: 0}, {12: 19}, {184: 1}, {239: 0}]) {
  airfields[0].props = props;
  assert.equal(productionDecision(A), 0);
}
airfields[0].props = {};
airfields[0].owner = B;
assert.equal(productionDecision(A), 0);
airfields = [{owner: A, type: 22}];
assert.equal(productionDecision(A), 0);
console.log('PASS both Allied airfields, other radar, ownership transfer and native veto');
