import {
  ClickEvent, HoverEvent, Client, ClientEvent, ClientVar, Find, Local, Mission, NO_HANDLE, NO_ID,
  NameKind, Node, NodeKind, NodeProps, NotifyEvent, NotifyName, Op, Prop, SelectionChangedEvent,
  Status, Techno, TypeRef, Ui, lastStatus, onClientEvent, onRender, onStart
} from "@vera20k/sdk/client";
import {
  TICKS, term, minutesFor, MINUTE, INTERVAL, PRINCIPAL, SLOTS, OFFERS, PURCHASE, ISSUE, PICK_INVEST, LIMIT, STALE, FUNDS, FULL, EMPTY,
  due, coupon, slot, flow, serial, interest, payout, debt, stillOwed, owedBy, transferred,
  availableMask, epoch, offerAt, offerId, findOffer, eligible, best, kindOf, price, rateFor
} from "../../terms";

const tape=new ClientVar("TCMarket");
const used=new ClientVar("TCUsed");
const renews=new ClientVar("TCRenews");
const review=new ClientVar("TCReview");
const loss=new NotifyName("TCDefault");
const invested=new NotifyName("TCInvested");
const issued=new NotifyName("TCIssued");
const repaid=new NotifyName("TCRepaid");
const delinquent=new NotifyName("TCOverdue");
const paid=new NotifyName("TCPaid");
const refused=new NotifyName("TCRefused");
const order=new Uint8Array(13);
const book=new Array<ClientVar>();
for (let i=0;i<SLOTS;i++) book.push(new ClientVar(slot(i)));
const flows=new Array<ClientVar>();
for(let i=0;i<SLOTS;i++)flows.push(new ClientVar(flow(i)));
const paidOut=new StaticArray<i32>(SLOTS);
const entries=new StaticArray<i64>(SLOTS);

// Reading a quote never commits cash. Only the quick keys and the
// explicit action on the inspected quote send a transaction.
const RATES=-1, SUMMARY=-2, BORROW=-3, SAVE=-4, QUOTE=-5;
const parts=new Array<Node>();
const issues=new StaticArray<i32>(SLOTS);
const certificates=new StaticArray<Node>(SLOTS);
const sweeps=new StaticArray<Node>(SLOTS);
const clocks=new StaticArray<Node>(SLOTS);
const incomeLabels=new StaticArray<Node>(SLOTS);
const previousNote=new StaticArray<i32>(SLOTS);
const previousSweep=new StaticArray<i32>(SLOTS);
const previousTime=new StaticArray<i32>(SLOTS);
const printed=new StaticArray<i32>(SLOTS);
const previousSide=new StaticArray<i32>(SLOTS);
const labels=new StaticArray<Node>(6),values=new StaticArray<Node>(6);
const lengths=new StaticArray<Node>(OFFERS+1);
const rowsOfOffers=new StaticArray<Node>(OFFERS);
const tips=new StaticArray<Node>(3);
const captions=new Map<i64,string>();
let center:Techno=NO_HANDLE, kind:TypeRef=NO_HANDLE;
let tab:Node=NO_HANDLE,nextTab:Node=NO_HANDLE,scroll:Node=NO_HANDLE;
let panel:Node=NO_HANDLE,title:Node=NO_HANDLE,risk:Node=NO_HANDLE;
let learn:Node=NO_HANDLE,learnLabel:Node=NO_HANDLE,back:Node=NO_HANDLE;
let issue:Node=NO_HANDLE,purchase:Node=NO_HANDLE,confirm:Node=NO_HANDLE;
let canChoose:bool=false, pendingId=0, pendingAt=0;
let highlighted=-1;
let quoteDebt:Node=NO_HANDLE,quoteBuy:Node=NO_HANDLE;
let borrowCost:Node=NO_HANDLE,investIncome:Node=NO_HANDLE;
let detail:Node=NO_HANDLE,border:Node=NO_HANDLE,quoteBorder:Node=NO_HANDLE;
let page=0, priorPage=-1, hovered:Node=NO_HANDLE,opened=0;
let count=-1, holdings=0, loans=0, shown=false,dirty=true;
let canIssue=false,canBuy=false,validUntil=0,previousFrame=-1;
let market=0,gen=0,mask=0,bid=-1,ask=-1,displayBid=-1,displayAsk=-1;
let bidFrame=-1,askFrame=-1,inspected=0;
let cash:i64=0;
const ranked=new StaticArray<i32>(OFFERS);
// Use the space between the production tabs and the scroll buttons.
// The active page and the number of bonds never change the footprint.
const panelW=128,gridRow=50;
let tall=false,panelH=4*gridRow,rowH=25,buttonH=26,detailPitch=26;
let style="TC",illustration:Node=NO_HANDLE,artIndex=-1;
let x0=-1,y0=-1,hintX=0,alternate=false;
let queue=NO_ID,bonus=NO_ID,warning=NO_ID,alarm=NO_ID,lastBonus=-999;
let glow=-1;

function caption(node:Node,s:string):void {
  if (node!=NO_HANDLE && (!captions.has(node) || captions.get(node)!=s)) {
    Node.setLabel(node,s);captions.set(node,s);
  }
}

function percent(value:i32):string {
  return (value/10).toString()+"."+(value%10).toString()+"%";
}
function money(amount:i32):string {
  if (amount<1000) return "$"+amount.toString();
  return "$"+(amount/1000).toString()+","+(1000+amount%1000).toString().substring(1);
}
// Round only for the sidebar. Treasury transfers use the exact accrued total.
function minuteAmount(code:i32,loan:bool):i32 {
  const minutes=minutesFor(code);
  return (interest(rateFor(code,loan))+minutes/2)/minutes;
}
function perMinute(code:i32,loan:bool):string {
  return (loan?"-":"+")+money(minuteAmount(code,loan));
}
function termText(code:i32):string {return minutesFor(code).toString()+"m";}
function listing():bool {return page==SAVE;}
function clock(seconds:i32):string {
  return (seconds/60).toString()+":"+(seconds%60<10?"0":"")+(seconds%60).toString();
}
function left(end:i32,now:i32):i32 { return max(0,end-now+TICKS-1)/TICKS; }


function create(type:NodeKind,w:i32=0,h:i32=0):Node {
  const props=new NodeProps();
  if (w>0) props.size(w,h);
  const n=Ui.createWith(type,NO_HANDLE,props);
  if (n!=NO_HANDLE) {
    Node.setVisible(n,false);
    if (type==NodeKind.Text) Node.setBackdrop(n,false);
    parts.push(n);
  }
  return n;
}
function image(name:string,w:i32=0,h:i32=0,button:bool=false,block:bool=false):Node {
  const n=create(button?NodeKind.Button:NodeKind.Image,w,h);
  if (n!=NO_HANDLE) {
    Node.setArt(n,name);
    Node.set(n,Prop.ArtSpeed,0);
    if (button || block) Node.setClickable(n,true);
    if (button) Node.setHoverable(n,true);
  }
  return n;
}
// The first draw resolves pictures. Retry a seek until the sprite bank is loaded.
function seek(n:Node,frame:i32,prior:i32):i32 {
  if (frame==prior) return prior;
  return Node.set(n,Prop.ArtFrame,frame)==Status.Ok ? frame : -1;
}
function hideDetails():void {
  if (opened!=0) {
    Node.setVisible(detail,false);Node.setVisible(border,false);Node.setVisible(quoteBorder,false);
    for(let i=0;i<3;i++)Node.setVisible(tips[i],false);
  }
  opened=0;
}
function resetFocus():void {
  hovered=NO_HANDLE;dirty=true;hideDetails();
}
function navigate(to:i32):void {
  canChoose=false;page=to;resetFocus();
}
function close():void {
  if (shown) for(let i=0;i<parts.length;i++)Node.setVisible(parts[i],false);
  shown=false;count=-1;previousFrame=-1;priorPage=-1;page=0;
  canIssue=false;canBuy=false;canChoose=false;pendingId=0;resetFocus();
}

function selected():void {
  const me=Client.viewer();
  center=me==NO_HANDLE || kind==NO_HANDLE ? NO_HANDLE :
    Client.findFirst(Find.objects().ofType(kind).ownedBy(me).where(Prop.Selected,Op.Eq,1));
  resetFocus();
  if (center==NO_HANDLE) close();
}
function sound(id:i32):void {
  if (id!=NO_ID) Local.playSound(id,NO_HANDLE);
}
onStart(():void=>{
  const id=Client.lookup(NameKind.TechnoType,"VTRDC");
  if (id==NO_ID) return;
  kind=TypeRef.make(NameKind.TechnoType,id);
  queue=Client.lookup(NameKind.Sound,"MenuBuild");
  bonus=Client.lookup(NameKind.Sound,"Bonus");
  warning=Client.lookup(NameKind.Sound,"GenericBeep");
  alarm=Client.lookup(NameKind.Sound,"WarningAlarm");
  tab=Ui.find("Buildings");nextTab=Ui.find("Defenses");scroll=Ui.find("ScrollDown");
  panel=image("T5A.png",panelW,panelH,false,true);
  illustration=image("TXART.png",120,92);
  title=create(NodeKind.Text,72,16);risk=create(NodeKind.Text,26,16);
  Node.setClickable(title,true);Node.setHoverable(title,true);
  Node.setClickable(risk,true);Node.setHoverable(risk,true);
  learn=image("TCINFO.png",120,25,true);
  learnLabel=create(NodeKind.Text);caption(learnLabel,"Live offers");
  quoteDebt=image("TCDRATE.png",66,26,true);
  quoteBuy=image("TCPRATE.png",66,26,true);
  borrowCost=create(NodeKind.Text);investIncome=create(NodeKind.Text);
  issue=image("TCDKEY.png",54,26,true);
  purchase=image("TCPKEY.png",54,26,true);
  for(let i=0;i<SLOTS;i++){
    certificates[i]=image("TCHOLD.png",120,25,true);
    sweeps[i]=image("TCPTIME.png");
    clocks[i]=create(NodeKind.Text);incomeLabels[i]=create(NodeKind.Text);
    previousTime[i]=-1;previousNote[i]=-1;previousSweep[i]=-1;printed[i]=-1;previousSide[i]=-1;
  }
  back=image("TCBACKA.png",120,20,true);
  confirm=image("TCINVEST.png",59,20,true);
  for(let j=0;j<6;j++){
    labels[j]=create(NodeKind.Text,70,16);values[j]=create(NodeKind.Text,45,16);
    lengths[j]=create(NodeKind.Text,28,16);
  }
  for(let i=0;i<OFFERS;i++)rowsOfOffers[i]=image("TCROW.png",120,detailPitch,true);
  border=image("TCBOXA.png");quoteBorder=image("TCLITA.png");
  detail=image("TCHINT.png",179,55,false,true);
  for(let i=0;i<3;i++)tips[i]=create(NodeKind.Text);
  selected();
});

function place(n:Node,x:i32,y:i32):void {Node.setPosition(n,x0+x,y0+y);}
function wellY(i:i32):i32 {return 20+i*rowH;}
function marketY():i32 {return tall?271:wellY(SLOTS-1);}
function keyY(loan:bool):i32 {return panelH-3-buttonH*(loan?2:1);}
function resize(n:Node,name:string,w:i32,h:i32,x:i32,y:i32):void {
  Node.setArt(n,name+".png");Node.setSize(n,w,h);place(n,x,y);
}
function controls(loan:bool):void {
  const y=keyY(loan),q=tall?60:66,b=120-q;
  const code=style+(loan?"D":"P");
  resize(loan?quoteDebt:quoteBuy,code+"RATE",q,buttonH,4,y);
  resize(loan?issue:purchase,code+"KEY",b,buttonH,4+q,y);
  place(loan?borrowCost:investIncome,tall?7:q-30,y+(tall?31:0));
}
function arrange(full:bool):void {
  const tx=tab==NO_HANDLE?0:<i32>Node.get(tab,Prop.X);
  const ty=tab==NO_HANDLE?0:<i32>Node.get(tab,Prop.Y);
  const th=tab==NO_HANDLE?0:<i32>Node.get(tab,Prop.Height);
  const dx=nextTab==NO_HANDLE?0:abs(<i32>Node.get(nextTab,Prop.X)-tx);
  const end=scroll==NO_HANDLE?0:<i32>Node.get(scroll,Prop.Y);
  const alt=dx*27>th*30;
  const nativeH=alt?28:27;
  const side=tx-((alt?20:26)*th+nativeH/2)/nativeH;
  const top=ty+(30*th+nativeH/2)/nativeH;
  const bottom=end-(7*th+nativeH/2)/nativeH;
  const high=th>0 && bottom-top>=8*gridRow;
  const width=panelW,height=(high?8:4)*gridRow;
  const x=max(0,side+(168*th/nativeH-width)/2);
  const y=max(0,bottom-height);
  if(!full && page==priorPage && x0==x && y0==y && alt==alternate && high==tall)return;
  x0=x;y0=y;priorPage=page;alternate=alt;tall=high;
  panelH=height;rowH=tall?50:25;buttonH=tall?50:26;detailPitch=tall?42:26;
  style=tall?"TX":"TC";
  const sideCode=alt?"N":"A";
  const frame=page!=0?style+"VIEW":tall?"T8":"T5";
  // Every page replaces the previous controls within the existing sidebar.
  resetFocus();
  for(let j=0;j<parts.length;j++)Node.setVisible(parts[j],false);
  resize(panel,frame+sideCode,width,height,0,0);
  place(title,23,2);place(risk,width-29,2);
  Node.setVisible(panel,true);Node.setVisible(title,true);Node.setVisible(risk,true);
  hintX=side>160?-201:150;
  shown=true;
  if(page!=0){
    const split=page==QUOTE;
    const footerH=tall?32:20,footerY=height-3-footerH;
    if(tall){
      place(illustration,4,19);Node.setVisible(illustration,true);artIndex=-1;
    }
    resize(back,style+(split?"SHORT":"BACK")+sideCode,split?width/2-5:width-8,footerH,4,footerY);
    Node.setVisible(back,true);
    if(split){
      resize(confirm,style+"INVEST",width/2-5,footerH,width/2+1,footerY);
      Node.setVisible(confirm,true);Node.setEnabled(confirm,false);canChoose=false;
    }
    highlighted=-1;
    const offers=listing();
    for(let j=0;j<6;j++){
      // Price, term and income headings occupy the first line on the
      // market page. A button covers each whole offer row underneath.
      const row=offers?(j==OFFERS?0:j+1):j;
      const lineY=(tall?111:19)+row*detailPitch, at=lineY+(detailPitch-16)/2;
      if(offers){
        if(j<OFFERS){
          resize(rowsOfOffers[j],style+"ROW",width-8,detailPitch,4,lineY);
          Node.setVisible(rowsOfOffers[j],true);
        }
        place(lengths[j],j==OFFERS?52:59,at);
        Node.setVisible(lengths[j],true);
      }
      place(labels[j],offers && j==OFFERS?16:7,at);
      Node.setSize(values[j],offers?40:45,16);
      place(values[j],offers?86:width-49,at);
      Node.setVisible(labels[j],true);Node.setVisible(values[j],true);
    }
    return;
  }
  caption(title,"WAR BONDS");caption(risk,count.toString()+"/"+SLOTS.toString());
  Node.setArt(detail,alt?"TCHINT2.png":"TCHINT.png");
  resize(border,style+"BOX"+sideCode,120,rowH,4,0);
  resize(quoteBorder,style+"LIT"+sideCode,tall?60:66,buttonH,4,0);
  // The tall layout has room for the shortcut and all five certificates.
  if(tall || count<SLOTS){
    const y=marketY();
    resize(learn,"TCINFO",width-8,25,4,y);glow=-1;
    place(learnLabel,34,y+4);
    Node.setVisible(learn,true);Node.setVisible(learnLabel,true);
  }
  controls(true);controls(false);bidFrame=-1;askFrame=-1;
  Node.setVisible(issue,true);Node.setVisible(purchase,true);
  Node.setVisible(quoteDebt,true);Node.setVisible(quoteBuy,true);
  Node.setVisible(borrowCost,true);Node.setVisible(investIncome,true);
  for(let i=0;i<count;i++){
    const l=4,t=wellY(i);
    resize(certificates[i],style+"HOLD",120,rowH,l,t);
    Node.setSize(sweeps[i],120,rowH);place(sweeps[i],l,t);
    place(clocks[i],l+(tall?83:90),t+(tall?24:3));
    place(incomeLabels[i],l+(tall?63:30),t+3);
    Node.setVisible(certificates[i],true);Node.setVisible(sweeps[i],true);
    Node.setVisible(clocks[i],true);Node.setVisible(incomeLabels[i],true);
    previousNote[i]=-1;previousSweep[i]=-1;previousSide[i]=-1;previousTime[i]=-1;printed[i]=0;
  }
}


// Slots are reusable. Display bonds in issue order and keep their original IDs.
function readBook(me:i64):i32 {
  let count=0;
  for (let i=0;i<SLOTS;i++) {
    const entry=book[i].get(me);
    if (lastStatus()!=Status.Ok) return -1;
    if (entry==0) continue;
    let at=count;
    while (at>0 && serial(entries[at-1])>serial(entry)) {
      entries[at]=entries[at-1];issues[at]=issues[at-1];
      at--;
    }
    entries[at]=entry;issues[at]=i;
    count++;
  }
  for (let i=count;i<SLOTS;i++) entries[i]=0;
  for(let j=0;j<count;j++){
    paidOut[j]=transferred(flows[issues[j]].get(me));
    if(lastStatus()!=Status.Ok)return -1;
  }
  return count;
}

function target(node:Node):i32 {
  if (node==title) return RATES;
  if (node==learn) return SAVE;
  if (node==risk) return SUMMARY;
  if (node==quoteDebt || node==issue) return BORROW;
  if (node==quoteBuy || node==purchase) return SAVE;
  for(let i=0;i<count;i++)if(node==certificates[i])return serial(entries[i]);
  return 0;
}
onClientEvent(ClientEvent.SelectionChanged,(_:SelectionChangedEvent):void=>{selected();});
onClientEvent(ClientEvent.Hover,(e:HoverEvent):void=>{
  if(!shown)return;
  if(listing()){
    for(let j=0;j<OFFERS;j++){
      if(e.node!=rowsOfOffers[j])continue;
      if(e.entered && ranked[j]>=0)highlighted=j;
      else if(highlighted==j)highlighted=-1;
      Node.setArt(e.node,style+(highlighted==j?"HOT.png":"ROW.png"));
      break;
    }
    return;
  }
  if(page!=0)return;
  if (e.entered && target(e.node)!=0) hovered=e.node;
  else if (hovered==e.node) hovered=NO_HANDLE;
  dirty=true;
});
onClientEvent(ClientEvent.Click,(e:ClickEvent):void=>{activate(e.node);});
function sendOrder(mode:u8,id:i32):bool {
  order[0]=mode;
  store<i64>(order.dataStart+1,center);
  store<i32>(order.dataStart+9,id);
  if(Client.sendMessage(order)==Status.Ok)return true;
  Local.showMessage("Order declined.",0xffbc6c);
  return false;
}
function activate(node:Node):void {
  if(!shown || center==NO_HANDLE)return;
  if(page!=0){
    if(node==back || node==title || node==risk){
      navigate(page==QUOTE?SAVE:0);
    } else if(listing()){
      for(let j=0;j<OFFERS;j++){
        if(node==rowsOfOffers[j] && ranked[j]>=0){
          inspected=offerId(market,gen,ranked[j]);
          navigate(QUOTE);break;
        }
      }
    } else if(page==QUOTE && node==confirm && canChoose){
      if(sendOrder(PICK_INVEST,inspected)){
        pendingId=inspected;pendingAt=Client.frame();canChoose=false;
        Node.setEnabled(confirm,false);dirty=true;
      }
    }
    return;
  }
  if (node!=issue && node!=purchase) {
    const id=target(node);
    if(node==panel)navigate(RATES);
    else if(id!=0)navigate(id);
    return;
  }
  const loan=node==issue;
  if(loan?!canIssue:!canBuy)return;
  resetFocus();
  sendOrder(loan?ISSUE:PURCHASE,offerId(market,gen,loan?bid:ask));
}

onClientEvent(ClientEvent.Notify,(e:NotifyEvent):void=>{
  if (e.fromMap) return;
  if (refused.is(e)) {
    pendingId=0;dirty=true;
    const why=e.dataAt(0);
    Local.showMessage(why==STALE?"Quote changed. Check the new terms.":
      why==FUNDS?"Insufficient credits.":why==EMPTY?"Wait for the next offer.":why==FULL?"All five slots are full.":
      why==LIMIT?"Credit limit reached.":"Trade Center unavailable.",0xffbd60);
  } else if (e.dataLen==12) {
    const number=load<i32>(e.dataPtr), amount=load<i32>(e.dataPtr+8);
    if (invested.is(e) || issued.is(e)) {
      if(pendingId!=0 && page==QUOTE && inspected==pendingId)navigate(number);
      pendingId=0;sound(queue);
    } else if (paid.is(e)) {
      const now=Client.frame();
      if (now-lastBonus>=TICKS) {sound(bonus);lastBonus=now;}
      Local.showMessage("Bond #"+number.toString()+" matured. $5,000 face value returned.",0x91efa1);
    } else if (repaid.is(e)) {
      Local.showMessage("Loan #"+number.toString()+" settled   -"+money(amount),0xffcb8d);
    } else if (delinquent.is(e)) {
      sound(warning);
      Local.showMessage("Loan #"+number.toString()+"   "+money(amount)+" due from income.",0xff936d);
    } else if (loss.is(e)) {
      sound(alarm==NO_ID?warning:alarm);
      Local.showMessage("Bond #"+number.toString()+" defaulted. $5,000 lost.",0xff7855);
    }
    dirty=true;
  }
});

function pair(j:i32,k:string,v:string):void {
  caption(labels[j],k);caption(values[j],v);
}
function riskText():string {return holdings.toString()+"%";}
function quotedRate(pos:i32,loan:bool):string {
  return pos<0?"--":percent(rateFor(offerAt(market,pos),loan));
}
function quotedPrice(pos:i32):string {
  return pos<0?"--":money(price(offerAt(market,pos)));
}
function showOffers(now:i32):void {
  caption(title,"INVEST");caption(risk,clock(left(validUntil,now)));
  let remain=mask;
  pair(OFFERS,"Price","$/min");caption(lengths[OFFERS],"Term");
  for(let j=0;j<OFFERS;j++){
    let p=best(market,remain,false,cash);
    if(p<0)p=best(market,remain,false,999999);
    ranked[j]=p;
    if(p<0){
      pair(j,j==0?"No offers":"","");caption(lengths[j],"");
      if(highlighted==j){
        Node.setArt(rowsOfOffers[j],style+"ROW.png");highlighted=-1;
      }
      continue;
    }
    remain&=~(1<<p);
    const code=offerAt(market,p);
    const marker=p==ask?"> ":eligible(code,false,cash)?"  ":"x ";
    pair(j,marker+money(price(code)),perMinute(code,false));
    caption(lengths[j],termText(code));
  }
}
function chosenOffer(now:i32):void {
  const loan=page==BORROW;
  if(loan && displayBid<0){
    caption(title,"BORROW");caption(risk,"");
    pair(0,"No offers","");pair(1,"Next offer",clock(left(validUntil,now)));
    for(let j=2;j<6;j++)pair(j,"","");
    return;
  }
  // Keep the chosen identity even as its row slides up the market.
  // An expiry never changes the quote underneath the order button.
  const pos=loan?displayBid:findOffer(market,gen,mask,inspected);
  const code=loan?offerAt(market,pos):(inspected&15), r=rateFor(code,loan), p=price(code);
  const ends=validUntil+pos*INTERVAL;
  const expired=pos<0 || ends<=now;
  const full=count>=SLOTS;
  const enough=eligible(code,loan,cash);
  const ready=!loan && !expired && !full && enough && pendingId==0;
  const head=expired?"EXPIRED":full?"FULL":!enough?(loan?"LIMIT":"LOW CASH"):
    pendingId!=0?"PENDING":loan?"BORROW":"INVEST";
  caption(title,head);caption(risk,termText(code));
  pair(0,loan?"Cash now":"Price",money(p));
  pair(1,"Fixed rate",percent(r));
  pair(2,loan?"Cost / min":"Earn / min",money(minuteAmount(code,loan)));
  pair(3,loan?"Net cost":"Net gain",money(payout(r)-p));
  pair(4,"Offer ends",expired?"Closed":clock(left(ends,now)));
  pair(5,loan?"Repay":"Redeem",money(PRINCIPAL));
  if(ready!=canChoose){Node.setEnabled(confirm,ready);canChoose=ready;}
}
function viewPage(now:i32,checkAt:i32):void {
  if(tall){
    // The same illustration follows a certificate from the main list.
    let pic=page==BORROW?2:page==SAVE || page==QUOTE?1:0;
    if(page>0)for(let j=0;j<count;j++){
      if(serial(entries[j])==page){pic=3+issues[j];break;}
    }
    artIndex=seek(illustration,pic,artIndex);
    if(artIndex<0)dirty=true;
  }
  if(listing()){
    showOffers(now);
  } else if(page==QUOTE || page==BORROW){
    chosenOffer(now);
  } else if (page==RATES) {
    caption(title,"RATES");caption(risk,"");
    pair(0,"Borrow"+(displayBid<0?"":" "+termText(offerAt(market,displayBid))),quotedRate(displayBid,true));
    pair(1,"Cash now",quotedPrice(displayBid));
    pair(2,"Invest"+(displayAsk<0?"":" "+termText(offerAt(market,displayAsk))),quotedRate(displayAsk,false));
    pair(3,"Price",quotedPrice(displayAsk));
    pair(4,"Next offer",clock(left(validUntil,now)));
    pair(5,"Face",money(PRINCIPAL));
  } else if(page==SUMMARY) {
    let owes=0,gains=0;
    for(let i=0;i<count;i++){
      const e=entries[i], balance=stillOwed(e,paidOut[i]);
      if(debt(e))owes+=balance;else gains+=balance;
    }
    caption(title,"BALANCE");caption(risk,count.toString()+"/5");
    pair(0,"Debt",money(owes));pair(1,"To collect",money(gains));
    pair(2,"Invested",holdings.toString());pair(3,"Risk / min",riskText());
    pair(4,"Next check",holdings==0?"None":clock(left(checkAt,now)));
    pair(5,"Loans",loans.toString());
  } else {
    for(let i=0;i<count;i++){
      const e=entries[i];
      if(serial(e)!=page)continue;
      const loan=debt(e),locked=coupon(e),paid=paidOut[i];
      const late=loan && due(e)<=now;
      const behind=max(0,owedBy(e,now)-paid);
      caption(title,loan?"LOAN":"BOND");caption(risk,"#"+page.toString());
      pair(0,loan?"Borrowed":"Invested",money(price(kindOf(e))));
      pair(1,"Fixed rate",percent(locked));
      pair(2,"Interest",money(interest(locked)));
      pair(3,loan?"Paid so far":"Collected",money(paid));
      pair(4,late?"Still due":"Time left",late?money(stillOwed(e,paid)):clock(left(due(e),now)));
      if(late)pair(5,"Paid from","Income");
      else if(loan && behind>0)pair(5,"Unpaid",money(behind));
      else pair(5,loan?"Repay":"Redeem",money(PRINCIPAL));
      return;
    }
    navigate(SUMMARY);
  }
}

function tip(id:i32,at:i32,a:string,b:string,c:string):void {
  if (opened==0) {
    Node.setVisible(detail,true);
    for (let i=0;i<3;i++)Node.setVisible(tips[i],true);
  }
  const y=max(0,min(panelH-55,at-9));
  place(detail,hintX,y);
  for(let i=0;i<3;i++)place(tips[i],hintX+5,y+2+17*i);
  caption(tips[0],a);caption(tips[1],b);caption(tips[2],c);
  Node.setVisible(border,id>0);
  const quote=hovered==quoteDebt || hovered==quoteBuy;
  Node.setVisible(quoteBorder,quote);
  if (quote) place(quoteBorder,4,at);
  opened=id;
}
function showContext(now:i32,checkAt:i32):void {
  const id=hovered==NO_HANDLE?0:target(hovered);
  if(id==SUMMARY){
    tip(id,0,"Loans "+loans.toString()+"   Bonds "+holdings.toString(),
      riskText()+" default risk per min",holdings==0?"Only investments can fail.":"Next check in "+clock(left(checkAt,now)));
  } else if(id==RATES || hovered==learn){
    tip(id,hovered==learn?marketY():0,"War bond market","New offer in "+clock(left(validUntil,now)),
      hovered==learn?"Pick an investment.":"Click to compare rates.");
  } else if(id==BORROW || id==SAVE){
    const loan=id==BORROW,p=loan?displayBid:displayAsk;
    if(p<0){
      tip(id,keyY(loan),"No offers left.","New offer in "+clock(left(validUntil,now)),"Face value $5,000");return;
    }
    const c=offerAt(market,p), r=rateFor(c,loan);
    const info=hovered==quoteBuy || hovered==quoteDebt;
    const note=info?(loan?"Click for loan details.":"Click to pick a bond."):count>=SLOTS?"All five slots are full.":
      loan?"Repay $5,000 at the end.":!canBuy?"Insufficient credits.":
      "Risk after order "+(holdings+1).toString()+"% / min";
    tip(id,keyY(loan),(loan?"Borrow ":"Invest ")+money(price(c))+" for "+termText(c),
      (loan?"Net cost ":"Net gain ")+money(payout(r)-price(c)),note);
  } else if(id>0){
    for(let i=0;i<count;i++){
      const e=entries[i];if(serial(e)!=id)continue;
      place(border,4,wellY(i));
      const loan=debt(e),late=loan && now>=due(e);
      tip(id,wellY(i),(loan?"Loan #":"Bond #")+id.toString()+"   "+percent(coupon(e))+" fixed",
        late?money(stillOwed(e,paidOut[i]))+" still due":(loan?"Paid ":"Collected ")+money(paidOut[i])+" so far",
        late?"Paid from future income.":loan?"Auto-debit at maturity.":riskText()+" default risk per min");
      return;
    }
    hideDetails();
  } else hideDetails();
}

function drawBond(i:i32,now:i32):void {
  const e=entries[i], loan=debt(e), late=loan && due(e)<=now;
  const seconds=late?0:left(due(e),now);
  const soon=loan && !late && due(e)-now<=MINUTE/2;
  const flash=soon && (now/TICKS)%2==0;
  const stage=flash?61:late?60:min(60,max(0,60-(due(e)-now)*60/term(e)));
  // A loan past maturity stops accruing interest. Show its remaining
  // balance instead of an ongoing cost, including partial collections.
  const valueKey=late?-20000-stillOwed(e,paidOut[i]):(loan?100:1)+kindOf(e);
  if(printed[i]!=valueKey){
    printed[i]=valueKey;
    caption(incomeLabels[i],late?money(stillOwed(e,paidOut[i])):perMinute(kindOf(e),loan)+"/min");
  }
  const picture=issues[i]+(loan?SLOTS:0);
  if(previousSide[i]!=(loan?1:0)){
    previousSide[i]=loan?1:0;
    Node.setArt(sweeps[i],style+(loan?"DTIME.png":"PTIME.png"));
    previousSweep[i]=-1;
  }
  previousNote[i]=seek(certificates[i],picture,previousNote[i]);
  previousSweep[i]=seek(sweeps[i],stage,previousSweep[i]);
  const value=late?-2:seconds;
  if(previousTime[i]!=value){
    caption(clocks[i],late?"DUE":clock(seconds));previousTime[i]=value;
  }
  if(previousNote[i]<0 || previousSweep[i]<0)dirty=true;
}
onRender((_dt:f32,_alpha:f32):void=>{
  if (center==NO_HANDLE) {if(shown)close();return;}
  const me=Client.viewer();
  if (me==NO_HANDLE || Client.get(center,Prop.Owner)!=me || Client.get(center,Prop.Selected)!=1 ||
      Client.get(center,Prop.Health)<=0 || Client.get(center,Prop.OnMap)!=1 ||
      Client.get(center,Prop.Mission)==Mission.Selling || Client.get(center,Prop.UnderConstruction)!=0) {
    close();return;
  }
  const now=Client.frame();
  if(shown && !dirty && previousFrame==now)return;
  market=<i32>tape.get();validUntil=<i32>renews.get();gen=epoch(validUntil);
  mask=availableMask(used.get(me),gen);
  const checkAt=<i32>review.get(me);
  const n=readBook(me);
  if(market<=0 || validUntil<=0 || n<0){close();return;}
  cash=Client.get(me,Prop.Money);
  if(lastStatus()!=Status.Ok){close();return;}
  bid=best(market,mask,true,cash);ask=best(market,mask,false,cash);
  displayBid=bid<0?best(market,mask,true,0):bid;
  displayAsk=ask<0?best(market,mask,false,999999):ask;
  const full=!shown || n!=count;
  count=n;loans=0;
  for(let i=0;i<count;i++)if(debt(entries[i]))loans++;
  holdings=count-loans;
  arrange(full);dirty=false;previousFrame=now;
  if(pendingId!=0 && now-pendingAt>=TICKS*5)pendingId=0;
  if(page!=0){viewPage(now,checkAt);return;}
  bidFrame=seek(issue,displayBid<0?9:offerAt(market,displayBid),bidFrame);
  askFrame=seek(purchase,displayAsk<0?9:offerAt(market,displayAsk),askFrame);
  const open=count<SLOTS && now<validUntil;
  const lend=open && ask>=0 && askFrame>=0, borrow=open && bid>=0 && bidFrame>=0;
  if(full || canBuy!=lend || canIssue!=borrow){
    canBuy=lend;canIssue=borrow;
    Node.setEnabled(purchase,lend);Node.setEnabled(issue,borrow);
  }
  const units=tall?"/min":"";
  caption(borrowCost,displayBid<0?"--":perMinute(offerAt(market,displayBid),true)+units);
  caption(investIncome,displayAsk<0?"--":perMinute(offerAt(market,displayAsk),false)+units);
  if(tall || count<SLOTS)glow=seek(learn,(now/(TICKS/2))%8,glow);
  showContext(now,checkAt);
  dirty=bidFrame<0 || askFrame<0;
  for(let i=0;i<count;i++)drawBond(i,now);
});
