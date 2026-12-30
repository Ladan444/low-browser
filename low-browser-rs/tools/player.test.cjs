// Exercise production JavaScript using metadata-only file and media API mocks.
// This neither creates audio bytes nor plays audio; native codecs remain a separate gate.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const script = fs.readFileSync(path.join(__dirname, '../assets/player.js'), 'utf8');
function fixture(){
  const elements = new Map(), frames = new Map(), revoked = [], urls = [], contexts = [];
  let frameId=0;
  function element(id){
    const el={id, value:'', textContent:'', disabled:false, checked:false, files:[], handlers:new Map(), paused:true, ended:false, currentTime:0, duration:NaN, volume:1, src:'',
      addEventListener(type, cb){this.handlers.set(type,(this.handlers.get(type)||[]).concat(cb));},
      async fire(type, trusted=true){for(const callback of (this.handlers.get(type)||[]))await callback({isTrusted:trusted});},
      load(){}, removeAttribute(attr){if(attr==='src')this.src='';},
      replaceWith(newEl){elements.set(this.id,newEl);},
      play(){this.paused=false; this.fire('play');return Promise.resolve();},
      pause(){this.paused=true;this.fire('pause');}
    };return el;
  }
  for(const id of ['playerFile','playerName','playerPlay','playerPause','playerStop','playerClear','playerSeek','playerTime','playerVolume','playerVolumeValue','playerStatus','playerVisual','playerSpectrum','playerVisualStatus','playerAudio','playerDynamicPalette'])elements.set(id,element(id));
  elements.get('playerVolume').value='50';
  const document={hidden:false,body:{dataset:{}},documentElement:{dataset:{}},handlers:new Map(),getElementById:id=>elements.get(id),createElement:()=>element(''),addEventListener(type,cb){this.handlers.set(type,cb);}};
  const motion={matches:false,addEventListener(type,cb){this.changed=cb;}};
  class Context {
    constructor(){this.state='suspended';this.destination={};this.closed=false;contexts.push(this);}
    createAnalyser(){return {fftSize:0,connect(){},disconnect(){},getByteFrequencyData(a){a.fill(192);}};}
    createMediaElementSource(){return {connect(){},disconnect(){}};}
    resume(){this.state='running';return Promise.resolve();}
    close(){this.closed=true;return Promise.resolve();}
  }
  const window={matchMedia:()=>motion,AudioContext:Context,handlers:new Map(),addEventListener(type,cb){this.handlers.set(type,cb);}};window.top=window;
  const sandbox={window,document,URL:{createObjectURL(file){urls.push(file);return `blob:mock/${urls.length}`;},revokeObjectURL(url){revoked.push(url);}},requestAnimationFrame(cb){frames.set(++frameId,cb);return frameId;},cancelAnimationFrame(id){frames.delete(id);},Uint8Array,Array,Promise,Number,Math,String};
  vm.runInNewContext(script,sandbox);
  const el=id=>elements.get(id);
  const select=async(file,trusted=true)=>{el('playerFile').files=[file];await el('playerFile').fire('change',trusted);};
  const step=()=>{const pending=[...frames];frames.clear();for(const [,cb] of pending)cb(1000);};
  const visible=(flag=true,potato=false)=>window.lowPlayerState({visible:flag,potato,theme:'dark',palette:''});
  return {el,select,window,document,motion,frames,revoked,urls,contexts,step,visible};
}
const mp3={name:'<synthetic>.mp3',size:1024,type:'audio/mpeg'}; // metadata only, no audio bytes

test('user selection, explicit play and bounded local file lifecycle',async()=>{
  const f=fixture(),{el}=f;f.visible();
  assert.equal(el('playerPlay').disabled,true);
  await f.select(mp3,false);assert.equal(f.urls.length,0);
  for(const file of [{...mp3,size:0},{...mp3,size:128*1024*1024+1},{...mp3,type:'text/html'},{...mp3,name:'bad.exe'}, {...mp3,name:'bad.constructor',type:''}, {...mp3,name:'bad.__proto__',type:'application/octet-stream'}, {...mp3,name:'bad.constructor',type:'audio/mpeg'}, {...mp3,name:'bad.__proto__',type:'audio/mpeg'}]){
    await f.select(file);assert.equal(f.urls.length,0);
  }
  await f.select(mp3);assert.equal(f.urls.length,1);assert.equal(el('playerAudio').paused,true);
  assert.equal(el('playerName').textContent,'<synthetic>.mp3');
  await el('playerPlay').fire('click',false);assert.equal(el('playerAudio').paused,true);
  await el('playerPlay').fire('click');assert.equal(el('playerAudio').paused,false);assert.equal(f.contexts.length,0);
  el('playerAudio').duration=120; await el('playerAudio').fire('loadedmetadata');
  el('playerSeek').value='500';await el('playerSeek').fire('input');assert.equal(el('playerAudio').currentTime,60);
  el('playerVolume').value='20';await el('playerVolume').fire('input');assert.equal(el('playerAudio').volume,0.2);
  await el('playerPause').fire('click');assert.equal(el('playerAudio').paused,true);
  await el('playerPlay').fire('click');await el('playerStop').fire('click');assert.equal(el('playerAudio').currentTime,0);
  assert.equal(el('playerAudio').paused,true);
  await f.select({...mp3,name:'replacement.mp3'});assert.deepEqual(f.revoked,['blob:mock/1']);assert.equal(el('playerAudio').paused,true);
  await el('playerClear').fire('click');assert.deepEqual(f.revoked,['blob:mock/1','blob:mock/2']);
  await f.select(mp3);f.window.handlers.get('pagehide')();assert.deepEqual(f.revoked,['blob:mock/1','blob:mock/2','blob:mock/3']);
  assert.equal(el('playerPlay').disabled,true);
});

test('foreground-only playback preserves source and time; Potato and reduced motion stop drawing only while visible',async()=>{
  const f=fixture(),{el}=f;f.visible();await f.select(mp3);el('playerVisual').checked=true;await el('playerVisual').fire('change');
  await el('playerPlay').fire('click');assert.equal(f.contexts.length,1);assert.equal(f.frames.size,1);
  f.step();assert.ok(el('playerSpectrum').textContent.includes('#'));
  el('playerAudio').currentTime=12;el('playerAudio').duration=120;el('playerAudio').muted=true;el('playerAudio').volume=0;
  const src=el('playerAudio').src;
  // Native engines may already have paused the media before visibility arrives.
  el('playerAudio').pause();await el('playerAudio').fire('pause');
  assert.match(el('playerStatus').textContent,/Движок поставил звук на паузу/);assert.equal(el('playerPlay').disabled,false);
  f.visible(false);
  assert.equal(f.frames.size,0);assert.equal(el('playerAudio').paused,true);
  assert.equal(el('playerAudio').currentTime,12);assert.equal(el('playerAudio').src,src);assert.deepEqual(f.revoked,[]);
  assert.equal(el('playerAudio').muted,true);assert.equal(el('playerAudio').volume,0);
  assert.match(el('playerStatus').textContent,/только в активной вкладке/);assert.equal(el('playerPlay').disabled,true);
  await el('playerPlay').fire('click');assert.equal(el('playerAudio').paused,true);
  f.visible(true,true);assert.equal(f.frames.size,0);assert.equal(el('playerAudio').paused,true);
  assert.match(el('playerStatus').textContent,/продолжить с сохранённой позиции/);assert.equal(el('playerPlay').disabled,false);
  await el('playerPlay').fire('click');assert.equal(el('playerAudio').paused,false);assert.equal(el('playerAudio').currentTime,12);assert.equal(f.frames.size,0);
  f.visible(true,false);assert.equal(f.frames.size,1);assert.equal(el('playerAudio').paused,false);
  f.motion.matches=true;f.motion.changed();assert.equal(f.frames.size,0);assert.equal(el('playerAudio').paused,false);
  f.motion.matches=false;f.motion.changed();assert.equal(f.frames.size,1);
  f.document.hidden=true;f.document.handlers.get('visibilitychange')();assert.equal(f.frames.size,0);
  assert.equal(el('playerAudio').paused,true);assert.equal(el('playerPlay').disabled,true);assert.equal(el('playerAudio').src,src);
  f.document.hidden=false;f.document.handlers.get('visibilitychange')();assert.equal(el('playerAudio').paused,true);assert.equal(f.frames.size,0);
  await el('playerPlay').fire('click');assert.equal(el('playerAudio').paused,false);assert.equal(f.frames.size,1);
  await el('playerClear').fire('click');assert.equal(f.contexts[0].closed,true);assert.equal(f.frames.size,0);
});

test('visibility cancels pending play and does not overwrite explicit pause, stop, end or error',async()=>{
  const f=fixture(),{el}=f;f.visible();await f.select(mp3);
  let finish;const media=el('playerAudio'),originalPlay=media.play;
  media.play=function(){this.paused=false;this.fire('play');return new Promise(resolve=>{finish=resolve;});};
  const pending=el('playerPlay').fire('click');assert.equal(el('playerPlay').disabled,true);
  f.visible(false);assert.equal(media.paused,true);finish();await pending;
  assert.match(el('playerStatus').textContent,/только в активной вкладке/);
  f.visible();assert.equal(media.paused,true);assert.match(el('playerStatus').textContent,/продолжить с сохранённой позиции/);
  // A stale native play event after visibility cancellation is not authorized.
  media.paused=false;await media.fire('play');assert.equal(media.paused,true);
  media.play=originalPlay;
  await el('playerPlay').fire('click');await el('playerPause').fire('click');
  assert.equal(el('playerStatus').textContent,'Пауза.');f.visible(false);media.paused=false;await media.fire('play');assert.equal(media.paused,true);f.visible();assert.equal(el('playerStatus').textContent,'Пауза.');
  await el('playerStop').fire('click');f.visible(false);f.visible();assert.equal(el('playerStatus').textContent,'Воспроизведение остановлено.');
  await el('playerPlay').fire('click');media.ended=true;media.paused=true;await media.fire('ended');
  f.visible(false);f.visible();assert.equal(el('playerStatus').textContent,'Воспроизведение завершено.');
  media.error={code:4};await media.fire('error');const error=el('playerStatus').textContent;assert.match(error,/Не удалось открыть/);
  f.visible(false);f.visible();assert.equal(el('playerStatus').textContent,error);assert.equal(el('playerPlay').disabled,true);
});
