// Build one price list for the rules and sidebar.
import {readFileSync,writeFileSync} from 'node:fs'
import assert from 'node:assert/strict'
const spec=JSON.parse(readFileSync('offers.json'))
const {face,spreadTenths:spread,opening,prices,minutes,couponTenths:coupons}=spec
assert.equal(face,5000)
assert.equal(prices.length,9)
assert.equal(coupons.length,9)
assert.equal(opening.length,5)
assert.equal(new Set(opening).size,5)
assert(opening.every(i=>Number.isInteger(i)&&i>=0&&i<prices.length))
assert(prices.every(p=>Number.isInteger(p)&&p>0&&p<10000))
assert.equal(minutes.length,prices.length)
assert(minutes.every(n=>[3,6,9].includes(n)))
assert(coupons.every((r,i)=>Number.isInteger(r)&&r>0&&r+spread*minutes[i]/6<1500))
assert(minutes.every(n=>Number.isInteger(spread*n/6)))
const yieldAt=(i,loan)=>{
  const interest=face*(coupons[i]+(loan?spread*minutes[i]/6:0))/1000
  return (face+interest-prices[i])/(prices[i]*minutes[i])
}
assert(Math.max(...prices.map((_,i)=>yieldAt(i,false))) < Math.min(...prices.map((_,i)=>yieldAt(i,true))))
const openingBook=opening.reduce((bits,id,i)=>bits|(id<<(4*i)),0)
writeFileSync('catalog.ts',[
  '// Generated from offers.json with node offers.mjs.',
  'export const PRINCIPAL:i32='+face+';',
  'export const SPREAD:i32='+spread+';',
  'export const maturities:StaticArray<i32>='+JSON.stringify(minutes)+';',
  'export const prices:StaticArray<i32>='+JSON.stringify(prices)+';',
  'export const coupons:StaticArray<i32>='+JSON.stringify(coupons)+';',''
].join('\n'))
const file='rules/vera.json'
const meta=JSON.parse(readFileSync(file))
meta.vars.find(x=>x.name==='TCMarket').initial=openingBook
writeFileSync(file,JSON.stringify(meta,null,2)+'\n')
