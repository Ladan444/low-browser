const test = require('node:test');
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const {localClock,nextMinuteDelay,mount} = require('../assets/home-clock.js');

test('local calendar and padded time at midnight, month/year rollover, minute scheduling', () => {
  const end = new Date(2026,11,31,23,59,59,900);
  assert.deepEqual(localClock(end), {time:'23:59',date:'2026-12-31',label:'четверг, 31 декабря 2026'});
  assert.equal(nextMinuteDelay(end),100);
  const midnight = new Date(2027,0,1,0,0,0,0);
  assert.deepEqual(localClock(midnight),{time:'00:00',date:'2027-01-01',label:'пятница, 1 января 2027'});
  assert.equal(nextMinuteDelay(midnight),60000);
  assert.equal(localClock(new Date(2028,1,29,5,7)).date,'2028-02-29');
  const modulePath = require.resolve('../assets/home-clock.js');
  const expression = `console.log(JSON.stringify(require(${JSON.stringify(modulePath)}).localClock(new Date('2027-01-01T00:30:00Z'))))`;
  const inZone = TZ => JSON.parse(execFileSync(process.execPath,['-e',expression],{env:{...process.env,TZ},encoding:'utf8'}));
  assert.equal(inZone('Asia/Tokyo').date,'2027-01-01');
  assert.equal(inZone('Asia/Tokyo').time,'09:30');
  assert.equal(inZone('America/Los_Angeles').date,'2026-12-31');
  assert.equal(inZone('America/Los_Angeles').time,'16:30');
});
function fixture(potato=false){
  const element=()=>({dataset:{},hidden:true,textContent:'',attributes:{},setAttribute(k,v){this.attributes[k]=v;},set innerHTML(_){throw Error('must use text');}});
  const row=element(),time=element(),date=element(),hint=element();row.dataset.potato=String(potato);
  const events={},mediaEvents={},winEvents={},timers=new Map();let sequence=0,now=new Date(2026,11,31,23,59,58,900);
  const nodes={'home-clock':row,'home-clock-time':time,'home-clock-date':date,'home-clock-hint':hint};
  const doc={hidden:false,getElementById:id=>nodes[id]||null,addEventListener:(name,fn)=>events[name]=fn};
  const media={matches:false,addEventListener:(name,fn)=>mediaEvents[name]=fn};
  const env={now:()=>now,matchMedia:q=>{assert.equal(q,'(prefers-reduced-motion: reduce)');return media;},
    setTimeout:(fn,delay)=>{const id=++sequence;timers.set(id,{fn,delay});return id;},clearTimeout:id=>timers.delete(id),addEventListener:(name,fn)=>winEvents[name]=fn};
  return {row,time,date,hint,doc,media,env,timers,events,mediaEvents,winEvents,setNow:v=>{now=v;},fire(){const [id,t]=timers.entries().next().value;timers.delete(id);t.fn();}};
}
test('only foreground and visible page owns one minute timer, and policy replays are idempotent',()=>{
  const f=fixture();const policy=mount(f.doc,f.env);
  assert.equal(f.time.textContent,'23:59'); assert.equal(f.row.hidden,false);assert.equal(f.timers.size,0);
  policy(true,false);assert.equal(f.timers.size,1);const id=f.timers.keys().next().value;
  assert.equal(f.timers.get(id).delay,1100);policy(true,false);assert.equal(f.timers.keys().next().value,id);
  f.setNow(new Date(2027,0,1,0,0));f.fire();assert.equal(f.time.textContent,'00:00');assert.equal(f.date.attributes.datetime,'2027-01-01');
  assert.equal(f.timers.size,1);assert.equal(f.row.dataset.updating,'true');
  f.doc.hidden=true;f.events.visibilitychange();assert.equal(f.timers.size,0);assert.equal(f.row.dataset.updating,'false');
  f.setNow(new Date(2027,0,1,1,3));f.doc.hidden=false;f.events.visibilitychange();assert.equal(f.time.textContent,'01:03');assert.equal(f.timers.size,1);
  policy(false,false);assert.equal(f.timers.size,0);policy(true,false);assert.equal(f.timers.size,1);
  f.winEvents.pagehide();assert.equal(f.timers.size,0);f.winEvents.pageshow();assert.equal(f.timers.size,1);
});
test('Full Potato and reduced motion render a static time, cancel existing timers and resume explicitly',()=>{
  const f=fixture(true);const policy=mount(f.doc,f.env);policy(true,true);
  assert.equal(f.timers.size,0);assert.equal(f.hint.textContent,'Без автообновления');
  policy(true,false);assert.equal(f.timers.size,1);f.media.matches=true;f.mediaEvents.change();assert.equal(f.timers.size,0);
  policy(true,true);f.media.matches=false;f.mediaEvents.change();assert.equal(f.timers.size,0);
  policy(true,false);assert.equal(f.timers.size,1);policy(true,true);assert.equal(f.timers.size,0);
  policy('true',false);assert.equal(f.timers.size,0);
  assert.equal(mount({getElementById:()=>null},{}),null);
});
