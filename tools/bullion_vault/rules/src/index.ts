import {
  Action, Event, Every, Find, House, HouseVar, Mission, NO_HANDLE, Op, ProductionAllowedDecision,
  Prop, Rules, Status, Techno, Trigger, TypeRef, frame, get, lastStatus, onFrame, onMessage,
  onScenarioStart, random
} from "@vera20k/sdk";
import {TCMarket, TCUsed, TCRenews, TCNext, TCSerial, TCReview, TCWake, TCLiftUntil} from "./generated/vars";
import {TCInvested, TCPaid, TCDefault, TCRefused, TCIssued, TCRepaid, TCOverdue} from "./generated/notify";
import {
  MINUTE, duration, term, INTERVAL, PRINCIPAL, SLOTS, PURCHASE, ISSUE, PICK_INVEST, LIMIT, STALE, FUNDS, FULL, EMPTY,
  UNAVAILABLE, slot, flow, record, serial, due, coupon, debt, nextCredit, owedBy, transferred,
  availableMask, consume, offerAt, offerId, findOffer, eligible, price, best, epoch, roll
} from "../../terms";

// Only cache handles and scratch space. All authoritative data lives in saved game variables.
const book = new Array<HouseVar>();
const flows=new Array<HouseVar>();
for (let n=0;n<SLOTS;n++){
  book.push(new HouseVar(slot(n)));flows.push(new HouseVar(flow(n)));
}
const houses = new StaticArray<i64>(256);
const allHouses = Find.houses();
const candidates = new StaticArray<i32>(SLOTS);
const receipt = new Uint8Array(12);
const refusal = new Uint8Array(1);
function describe(entry:i64, amount:i32): void {
  store<i32>(receipt.dataStart,serial(entry));
  store<i32>(receipt.dataStart+4,coupon(entry));
  store<i32>(receipt.dataStart+8,amount);
}
function reject(me: House, reason: u8): void {
  refusal[0]=reason;
  TCRefused.send(me,refusal);
}

// RADAR also includes the Soviet radar and Yuri's Psychic Radar. Keep the
// native country, tech level and build limit checks, then narrow this one
// building to a completed Allied airfield. The US uses a separate HQ type.
const airfields = Find.objects()
  .where(Prop.OnMap, Op.Eq, 1)
  .where(Prop.Health, Op.Gt, 0)
  .where(Prop.UnderConstruction, Op.Eq, 0)
  .where(Prop.Mission, Op.Ne, Mission.Selling);
let alliedHQ: TypeRef = NO_HANDLE;
let americanHQ: TypeRef = NO_HANDLE;

function hasAirfield(me: House, kind: TypeRef): bool {
  return kind != NO_HANDLE && airfields.ownedBy(me).ofType(kind).first() != NO_HANDLE;
}

function requireAirfield(d: ProductionAllowedDecision): void {
  // Repeat a native refusal explicitly so direct orders and the sidebar agree.
  if (d.native == 0 || (!hasAirfield(d.house, alliedHQ) && !hasAirfield(d.house, americanHQ))) {
    d.setResult(0);
  }
}

onScenarioStart((): void => {
  const center = Rules.technoType("VTRDC");
  if (center == NO_HANDLE) return;
  alliedHQ = Rules.technoType("GAAIRC");
  americanHQ = Rules.technoType("AMRADR");
  Trigger.on(Event.ProductionAllowed).bind(center).decideSync(requireAirfield);
});

function validCenter(me: House, site: Techno): bool {
  if (me == NO_HANDLE || site == NO_HANDLE || House.isDefeated(me) || lastStatus() != Status.Ok) return false;
  const type = Rules.technoType("VTRDC");
  if (type == NO_HANDLE || Techno.typeRef(site) != type || Techno.owner(site) != me) return false;
  if (Techno.health(site) <= 0 || get(site, Prop.OnMap) != 1) return false;
  if (get(site, Prop.UnderConstruction) != 0 || lastStatus() != Status.Ok) return false;
  const mission = Techno.mission(site);
  return lastStatus() == Status.Ok && mission != Mission.Selling && mission != Mission.Construction;
}

// One arrival displaces the oldest listing, even if several players
// have already used it. Refresh before matching an order on a boundary.
function refresh(now:i32):void {
  const renew=<i32>TCRenews.get();
  if (now<renew) return;
  TCMarket.set(roll(<i32>TCMarket.get(),random(0,3)));
  TCRenews.set(renew+INTERVAL);
}
function earlier(a:i32,b:i32):i32 {
  if(a==0)return b;
  return b==0?a:min(a,b);
}

// Quick orders must still be the best available deal. A chosen investment
// can name any live listing. Both require the exact quoted identity.
onMessage((me:House,data:Uint8Array):void=>{
  if(data.length!=13 || me==NO_HANDLE)return;
  const mode=data[0],manual=mode==PICK_INVEST;
  if(!manual && mode!=PURCHASE && mode!=ISSUE)return;
  const now=frame(),loan=mode==ISSUE;
  const site = load<i64>(data.dataStart+1);
  if(!validCenter(me,site)){reject(me,UNAVAILABLE);return;}
  refresh(now);
  let free=-1;
  for(let i=0;i<SLOTS;i++){
    const existing=book[i].get(me);
    if(lastStatus()!=Status.Ok){reject(me,UNAVAILABLE);return;}
    if(existing==0 && free<0)free=i;
  }
  if(free<0){reject(me,FULL);return;}
  const cash=House.money(me);
  if(lastStatus()!=Status.Ok){reject(me,UNAVAILABLE);return;}
  const market=<i32>TCMarket.get(), gen=epoch(<i32>TCRenews.get());
  const used=TCUsed.get(me), mask=availableMask(used,gen);
  if(mask==0){reject(me,EMPTY);return;}
  const id=load<i32>(data.dataStart+9);
  const i=manual?findOffer(market,gen,mask,id):best(market,mask,loan,cash);
  if(i<0){reject(me,manual?STALE:loan?LIMIT:FUNDS);return;}
  if(id!=offerId(market,gen,i)){reject(me,STALE);return;}
  const code=offerAt(market,i),cost=price(code);
  if(!eligible(code,loan,cash)){reject(me,loan?LIMIT:FUNDS);return;}
  const prior=<i32>TCSerial.get(me);
  const entry=record(prior+1,now+duration(code),code,loan);
  if(book[free].set(me,entry)!=Status.Ok){reject(me,UNAVAILABLE);return;}
  if(TCSerial.set(me,prior+1)!=Status.Ok || TCUsed.set(me,consume(mask,gen,i))!=Status.Ok ||
      Action.addMoney(me,loan?cost:-cost)!=Status.Ok){
    TCUsed.set(me,used);TCSerial.set(me,prior);book[free].set(me,0);
    reject(me,UNAVAILABLE);return;
  }
  let review=<i32>TCReview.get(me);
  if(!loan && review==0){
    review=now+MINUTE;
    TCReview.set(me,review);
  }
  const wake=earlier(<i32>TCWake.get(me),earlier(review,nextCredit(entry,0)));
  TCWake.set(me,wake);TCNext.set(earlier(<i32>TCNext.get(),wake));
  // Each bank keeps its own trip, even across a capture. Damaged banks
  // keep trading with the cage parked. Neither case changes the transaction.
  if (now >= TCLiftUntil.get(site) && 2 * Techno.health(site) > get(site, Prop.Strength)) {
    const lift = Rules.anim("VTLIFT");
    if (lift >= 0 && Action.attachAnim(site, lift) == Status.Ok) {
      TCLiftUntil.set(site, now + 90);
    }
  }
  describe(entry,cost);
  if(loan)TCIssued.send(me,receipt);
  else TCInvested.send(me,receipt);
});

// Defaults forfeit the principal and future interest. Money already
// credited on previous ticks stays in the treasury.
function reviewRisk(me:House,now:i32):void {
  let n=0;
  for(let i=0;i<SLOTS;i++){
    const e=book[i].get(me);
    if(e!=0 && !debt(e) && due(e)-term(e)<now && due(e)>=now)candidates[n++]=i;
  }
  if(n==0 || random(1,100)>n)return;
  const index=candidates[n==1?0:random(0,n-1)];
  const entry=book[index].get(me),prior=flows[index].get(me);
  if(flows[index].set(me,0)!=Status.Ok)return;
  if(book[index].set(me,0)!=Status.Ok){flows[index].set(me,prior);return;}
  describe(entry,PRINCIPAL);TCDefault.send(me,receipt);
}

// Transfer only whole credits earned by this tick, recording the actual
// amount first so a failed payment and a save/reload are both safe.
// Return the next tick that can change this contract, or zero if closed.
function service(me:House,i:i32,e:i64,now:i32):i32 {
  const raw=flows[i].get(me), paid=transferred(raw);
  const delta=owedBy(e,now)-paid;
  if(delta<=0)return nextCredit(e,paid);
  const mature=now>=due(e), loan=debt(e);
  const cash=House.money(me);
  if(lastStatus()!=Status.Ok || (!loan && cash>2147483647-delta))return now+1;
  const amount=loan?<i32>max<i64>(0,min<i64>(cash,delta)):delta;
  const close=mature && amount==delta;
  const warn=mature && loan && !close && raw>=0;
  if(amount==0 && !warn)return now+1;
  const total=paid+amount;
  const next=close?0:(warn || raw<0?-total-1:total);
  if(flows[i].set(me,next)!=Status.Ok)return now+1;
  if(close && book[i].set(me,0)!=Status.Ok){flows[i].set(me,raw);return now+1;}
  if(amount>0 && Action.addMoney(me,loan?-amount:amount)!=Status.Ok){
    if(close)book[i].set(me,e);
    flows[i].set(me,raw);
    return now+1;
  }
  if(close){
    describe(e,amount);
    if(loan)TCRepaid.send(me,receipt);
    else TCPaid.send(me,receipt);
    return 0;
  }
  if(warn){describe(e,delta-amount);TCOverdue.send(me,receipt);}
  return amount<delta?now+1:nextCredit(e,total);
}

// Pay surviving investments before collecting debt, oldest loan first.
// Scheduling the exact next whole credit avoids polling every contract
// on ticks between payments.
function settle(me:House,now:i32):i32 {
  const scheduled=<i32>TCWake.get(me);
  if(scheduled==0 || scheduled>now)return scheduled;
  const priorReview=<i32>TCReview.get(me);
  let review=priorReview;
  if(review!=0 && now>=review){
    reviewRisk(me,now);review=now+MINUTE;
  }
  let wake=0,debts=0;
  let active=false;
  for(let i=0;i<SLOTS;i++){
    const e=book[i].get(me);
    if(e==0)continue;
    if(!debt(e)){
      if(due(e)>now)active=true;
      wake=earlier(wake,service(me,i,e,now));
    } else {
      let j=debts;
      while(j>0 && serial(book[candidates[j-1]].get(me))>serial(e)){
        candidates[j]=candidates[j-1];j--;
      }
      candidates[j]=i;debts++;
    }
  }
  for(let j=0;j<debts;j++){
    const i=candidates[j];
    wake=earlier(wake,service(me,i,book[i].get(me),now));
  }
  if(!active)review=0;
  if(priorReview!=review)TCReview.set(me,review);
  wake=earlier(wake,review);TCWake.set(me,wake);
  return wake;
}

onFrame(new Every(1),():void=>{
  const now=frame();
  refresh(now);
  const next=TCNext.get();
  if (next==0 || now<next) return;
  let wake=0;
  let after:i64=0;
  do {
    const page=allHouses.page(houses,after);
    if (lastStatus()!=Status.Ok) {TCNext.set(now+1);return;}
    after=page.next;
    const count=page.count;
    for (let i=0;i<count;i++) wake=earlier(wake,settle(houses[i],now));
  } while(after!=0);
  TCNext.set(wake);
});
