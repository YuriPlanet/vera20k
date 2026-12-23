import {PRINCIPAL, SPREAD, coupons, prices, maturities} from "./catalog";
export {PRINCIPAL, SPREAD} from "./catalog";

// All contracts follow the simulation, including pauses and speed changes.
// A reference second is 60 ticks regardless of graphics refresh rate.
export const TICKS:i32=60;
export const MINUTE:i32=60*TICKS;
export const STANDARD_MINUTES:i32=6;
export const INTERVAL:i32=MINUTE/2;
export const SLOTS:i32=5, OFFERS:i32=5;
export const PURCHASE:u8=4, ISSUE:u8=5;
export const PICK_INVEST:u8=6;
export const FULL:u8=1, FUNDS:u8=2, STALE:u8=3, UNAVAILABLE:u8=4, LIMIT:u8=5, EMPTY:u8=6;

export function price(code:i32):i32 {return prices[code];}
export function minutesFor(code:i32):i32 {return maturities[code];}
export function duration(code:i32):i32 {return minutesFor(code)*MINUTE;}
export function rateFor(code:i32,loan:bool):i32 {
  return coupons[code]+(loan?SPREAD*minutesFor(code)/STANDARD_MINUTES:0);
}
export function interest(rate:i32):i32 {return PRINCIPAL*rate/1000;}
export function payout(rate:i32):i32 {return PRINCIPAL+interest(rate);}

// The five low nibbles of the public market are ordered oldest first.
// The private fill mask moves with it. A player taking a quote cannot
// exhaust the other players' offers. A new quote never revives an old ID.
export function offerAt(market:i32,i:i32):i32 {return (market>>>(4*i))&15;}
export function epoch(next:i32):i32 {return next/INTERVAL-1;}
export function availableMask(consumed:i64,gen:i32):i32 {
  const age=gen-<i32>(consumed>>>8);
  const taken=age>=OFFERS?0:(<i32>consumed & 31)>>>max(0,age);
  return 31^taken;
}
export function consume(mask:i32,gen:i32,i:i32):i64 {
  return (<i64>gen<<8) | <i64>((31^mask)|(1<<i));
}
export function offerId(market:i32,gen:i32,i:i32):i32 {
  return i<0?0:((gen+i+1)<<4)|offerAt(market,i);
}
// Stable across rotations while this exact listing remains available.
// Equal prices in a future market belong to different listings.
export function findOffer(market:i32,gen:i32,mask:i32,id:i32):i32 {
  for(let i=0;i<OFFERS;i++){
    if((mask&(1<<i))!=0 && offerId(market,gen,i)==id)return i;
  }
  return -1;
}
export function eligible(code:i32,loan:bool,cash:i64):bool {
  const p=price(code);
  return loan?cash<=2147483647-p:cash>=p;
}
// Select a previously absent quote uniformly. No unbounded reroll loop.
export function roll(market:i32,pick:i32):i32 {
  let seen=0;
  for(let i=0;i<OFFERS;i++)seen|=1<<offerAt(market,i);
  for(let k=0;k<prices.length;k++){
    if((seen&(1<<k))==0 && pick--==0)return (market>>>4)|(k<<16);
  }
  return market;
}

// Compare net gain (or borrowing cost) per credit per game minute.
// This applies the price premium or discount once over the actual term.
// Equal returns favor the soonest-expiring quote.
export function best(market:i32,mask:i32,loan:bool,cash:i64):i32 {
  let winner=-1,top=0,cost=1;
  for (let i=0;i<OFFERS;i++) {
    if((mask&(1<<i))==0)continue;
    const code=offerAt(market,i), p=price(code);
    if(!eligible(code,loan,cash))continue;
    const net=payout(rateFor(code,loan))-p;
    const exposure=p*minutesFor(code);
    const a=<i64>net*cost, b=<i64>top*exposure;
    if(winner<0 || (loan?a<b:a>b)) {
      winner=i;top=net;cost=exposure;
    }
  }
  return winner;
}

// The id, maturity, side and immutable quote code fit in a single saved
// word. A second private value per slot records actual cash transferred.
export function record(id:i32,when:i32,code:i32,loan:bool):i64 {
  return (<i64>id<<40) | (<i64><u32>when<<8) | <i64>code | (loan?<i64>128:0);
}
export function serial(e:i64):i32 {return <i32>(e>>>40);}
export function due(e:i64):i32 {return <i32>(e>>>8);}
export function debt(e:i64):bool {return (e&128)!=0;}
export function kindOf(e:i64):i32 {return <i32>(e&127);}
export function term(e:i64):i32 {return duration(kindOf(e));}
export function coupon(e:i64):i32 {return rateFor(kindOf(e),debt(e));}
export function slot(i:i32):string {return "TCBond"+i.toString();}
export function flow(i:i32):string {return "TCFlow"+i.toString();}

// Fractions accumulate between ticks. By the last tick the entire locked
// coupon has been earned. Principal is a separate one-time payment.
export function accrued(e:i64,now:i32):i32 {
  const span=term(e);
  const elapsed=max(0,min(span,now-(due(e)-span)));
  return elapsed*interest(coupon(e))/span;
}
export function owedBy(e:i64,now:i32):i32 {
  return accrued(e,now)+(now>=due(e)?PRINCIPAL:0);
}
export function nextCredit(e:i64,paid:i32):i32 {
  const amount=interest(coupon(e));
  if(paid>=amount)return due(e);
  const span=term(e);
  return due(e)-span+((paid+1)*span+amount-1)/amount;
}
// Negative flow records that the one overdue-loan warning has been sent.
export function transferred(raw:i64):i32 {return <i32>(raw<0?-raw-1:raw);}
export function stillOwed(e:i64,paid:i32):i32 {return payout(coupon(e))-paid;}
