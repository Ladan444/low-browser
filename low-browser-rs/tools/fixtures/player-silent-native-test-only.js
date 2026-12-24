/* TEST ONLY: dedicated cfg(test) native fixture; never included in a release browser.
 * Capture original player handlers, then restore the native listener API. Test
 * calls are explicit Rust-driven actions with synthetic File metadata/PCM only.
 * The OS picker and trusted native user gesture are not being automated. */
(function(){
  'use strict';
  const original=EventTarget.prototype.addEventListener;
  const handlers=new Map();
  const allowed=new Set(['playerFile:change','playerPlay:click','playerPause:click','playerStop:click','playerClear:click','playerSeek:input','playerVolume:input','playerVisual:change']);
  EventTarget.prototype.addEventListener=function(type,listener,options){
    const key=`${this.id}:${type}`;
    if(allowed.has(key))handlers.set(key,listener);
    return original.call(this,type,listener,options);
  };
  try{
    /* EXACT_PRODUCTION_PLAYER_SCRIPT */
  }finally{EventTarget.prototype.addEventListener=original;}
  const revoke=URL.revokeObjectURL.bind(URL);let revoked=0;
  URL.revokeObjectURL=url=>{revoke(url);revoked++;};
  const byId=id=>document.getElementById(id);
  function invoke(id,type){
    const handler=handlers.get(`${id}:${type}`);
    if(typeof handler!=='function')throw new Error('test handler missing');
    return handler.call(byId(id),Object.freeze({isTrusted:true}));
  }
  // Valid RIFF/WAVE PCM, 8 kHz, mono, signed 16-bit. Header only is nonzero;
  // every PCM sample is zero and is checked before constructing a File.
  function silentWave(){
    const rate=8000, frames=rate*30, dataSize=frames*2;
    const bytes=new Uint8Array(44+dataSize), header=new DataView(bytes.buffer);
    const ascii=(offset,text)=>{for(let i=0;i<text.length;i++)bytes[offset+i]=text.charCodeAt(i);};
    ascii(0,'RIFF');header.setUint32(4,36+dataSize,true);ascii(8,'WAVE');ascii(12,'fmt ');
    header.setUint32(16,16,true);header.setUint16(20,1,true);header.setUint16(22,1,true);
    header.setUint32(24,rate,true);header.setUint32(28,rate*2,true);header.setUint16(32,2,true);
    header.setUint16(34,16,true);ascii(36,'data');header.setUint32(40,dataSize,true);
    if(bytes.subarray(44).some(sample=>sample!==0))throw new Error('fixture must be entirely silent');
    return new File([bytes],'synthetic-silent-pcm.wav',{type:'audio/wav'});
  }
  function muted(){const a=byId('playerAudio');return a.muted===true&&a.volume===0;}
  function select(){
    const volume=byId('playerVolume');volume.value='0';invoke('playerVolume','input');
    const transfer=new DataTransfer();transfer.items.add(silentWave());byId('playerFile').files=transfer.files;
    // Deliberately do not dispatch a fabricated user event. Call the captured
    // production handler from this compile-time test-only boundary instead.
    invoke('playerFile','change');const a=byId('playerAudio');a.muted=true;a.volume=0;
    return a.paused&&muted()&&a.src.startsWith('blob:');
  }
  function play(){
    if(!muted())throw new Error('test fixture must be muted');
    return invoke('playerPlay','click');
  }
  Object.defineProperty(window,'__lowSilentPlayerFixture',{value:Object.freeze({
    select,play,revocationCount:()=>revoked,
    pause:()=>invoke('playerPause','click'),
    seek:position=>{byId('playerSeek').value=String(position);invoke('playerSeek','input');},
    stop:()=>invoke('playerStop','click'),
    clear:()=>invoke('playerClear','click'),
    selectSpectrum:()=>{byId('playerVisual').checked=true;invoke('playerVisual','change');},
  }),configurable:false,writable:false});
})();
