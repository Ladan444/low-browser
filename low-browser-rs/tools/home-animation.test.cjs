const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const script = fs.readFileSync(require.resolve('../assets/home-animation.js'),'utf8');

function fixture(frames = [['YQ==',100],['Yg==',200],['Yw==',100]]) {
  const handlers = {}, mediaHandlers = {}, timers = new Map();
  const img = {src:'data:image/png;base64,'+frames[0][0]};
  let next = 0, focus = true;
  const reduced = {matches:false,addEventListener:(type,fn)=>mediaHandlers[type]=fn};
  const document = {hidden:false,hasFocus:()=>focus,getElementById:id=>id==='home-animated-frame'?img:id==='home-animation-data'?{textContent:JSON.stringify(frames)}:null,addEventListener:(type,fn)=>handlers[type]=fn};
  const window = {addEventListener:(type,fn)=>handlers[type]=fn};
  vm.runInNewContext(script,{document,window,matchMedia:()=>reduced,setTimeout:(fn,delay)=>{const id=++next;timers.set(id,{fn,delay});return id;},clearTimeout:id=>timers.delete(id)});
  function tick() {
    assert.equal(timers.size,1);
    const [id, timer]=timers.entries().next().value;
    timers.delete(id);timer.fn();
  }
  return {img,window,document,reduced,handlers,mediaHandlers,timers,tick,setFocus:v=>focus=v};
}

test('GIF starts static; only native permission schedules one bounded timer',()=>{
  const f=fixture();
  assert.equal(f.timers.size,0);
  assert.equal(f.img.src,'data:image/png;base64,YQ==');
  f.window.lowHomeMotion(true);
  assert.equal(f.timers.size,1);
  f.window.lowHomeMotion(true);
  assert.equal(f.timers.size,1,'deduplicate native updates');
  f.tick();
  assert.equal(f.img.src,'data:image/png;base64,Yg==');
  assert.equal([...f.timers.values()][0].delay,200);
  f.window.lowHomeMotion(false);
  assert.equal(f.timers.size,0);
  assert.equal(f.img.src,'data:image/png;base64,YQ==');
});

test('hidden, unfocused, reduced-motion and pagehide reset first frame',()=>{
  const f=fixture();
  f.window.lowHomeMotion(true);f.tick();
  f.document.hidden=true;f.handlers.visibilitychange();
  assert.equal(f.timers.size,0);assert.equal(f.img.src,'data:image/png;base64,YQ==');
  f.document.hidden=false;f.handlers.visibilitychange();f.tick();
  f.setFocus(false);f.handlers.blur();
  assert.equal(f.timers.size,0);assert.equal(f.img.src,'data:image/png;base64,YQ==');
  f.setFocus(true);f.handlers.focus();f.tick();
  f.reduced.matches=true;f.mediaHandlers.change();
  assert.equal(f.timers.size,0);assert.equal(f.img.src,'data:image/png;base64,YQ==');
  f.reduced.matches=false;f.mediaHandlers.change();f.tick();
  f.handlers.pagehide();
  assert.equal(f.timers.size,0);assert.equal(f.img.src,'data:image/png;base64,YQ==');
  f.handlers.focus();assert.equal(f.timers.size,0);
});

test('malformed data and one static frame do not install motion handler',()=>{
  for(const frames of [[['YQ==',100]],[['YQ==',1],['Yg==',200]],[['https://fixture.invalid',100],['Yg==',200]]]){
    const f=fixture(frames);
    assert.equal(f.timers.size,0);
    assert.equal(f.window.lowHomeMotion,undefined);
  }
});
