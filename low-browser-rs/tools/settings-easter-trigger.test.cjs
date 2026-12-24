const test = require('node:test');
const assert = require('node:assert/strict');
const {createCounter, REQUIRED, WINDOW_MS} = require('../assets/settings-easter-trigger.js');
function clicks(counter, count, start=0, step=100) {
  return Array.from({length:count},(_,i)=>counter.record(true,true,start+i*step));
}

test('only the tenth trusted Settings click triggers, and next sequence starts from zero',()=>{
  const c=createCounter();assert.equal(REQUIRED,10);assert.equal(WINDOW_MS,15000);
  assert.ok(clicks(c,9).every(x=>!x));assert.equal(c.record(true,true,999),true);
  assert.ok(clicks(c,9,1000).every(x=>!x));assert.equal(c.record(true,true,1999),true);
});
test('15 seconds inclusive measured from first click, not a sliding inactivity window',()=>{
  let c=createCounter();assert.ok(clicks(c,9,100,1500).every(x=>!x));assert.equal(c.record(true,true,15100),true);
  c=createCounter();assert.ok(clicks(c,9,100,1500).every(x=>!x));assert.equal(c.record(true,true,15101),false);
  // The expired click became number one of a new window.
  assert.ok(clicks(c,8,15200).every(x=>!x));assert.equal(c.record(true,true,16100),true);
});
test('untrusted clicks, other buttons, invalid/non-monotone time and explicit reset never count',()=>{
  for(const [trusted,target,time] of [[false,true,950],[true,false,950],[true,true,NaN],[true,true,Infinity],[true,true,-1]]) {
    const c=createCounter();clicks(c,9);assert.equal(c.record(trusted,target,time),false);
    assert.ok(clicks(c,9,1000).every(x=>!x));assert.equal(c.record(true,true,2000),true);
  }
  let c=createCounter();clicks(c,9,100,100);assert.equal(c.record(true,true,20),false);
  assert.ok(clicks(c,8,21,10).every(x=>!x));assert.equal(c.record(true,true,101),true);
  c=createCounter();clicks(c,9);c.reset();assert.equal(c.record(true,true,900),false);
});
