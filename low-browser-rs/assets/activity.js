// Record only whether an activity was requested, never stream data or field values.
(() => {
  if (window !== window.top || !/^https?:$/.test(location.protocol)) return;
  let protectedPage = false;
  const protect = () => { protectedPage = true; };
  for (const event of ['input','change','submit','play','beforeinput']) {
    document.addEventListener(event,protect,true);
  }
  // Be conservative for the lifetime of a document, including detached capture tracks.
  const hooks = [];
  for (const [owner,keys] of [
    [window,['RTCPeerConnection','webkitRTCPeerConnection']],
    [navigator,['getUserMedia','webkitGetUserMedia']],
    [navigator.mediaDevices,['getUserMedia','getDisplayMedia']]
  ]) {
    if (!owner) continue;
    for (const key of keys) {
      const original=owner[key];
      if(typeof original!=='function')continue;
      const wrapped=new Proxy(original,{
        apply(target,receiver,args){protect();return Reflect.apply(target,receiver,args)},
        construct(target,args,ctor){protect();return Reflect.construct(target,args,ctor)}
      });
      owner[key]=wrapped;
      hooks.push(()=>owner[key]===wrapped);
    }
  }
  function simpleTree(){
    const nodes=document.getElementsByTagName('*');
    if(nodes.length>10000)return false;
    for(let i=0;i<nodes.length;i++) if(nodes[i].shadowRoot)return false;
    return true;
  }
  Object.defineProperty(window,'__lowBackgroundSafe',{value:()=>!protectedPage &&
    hooks.every(check=>check()) && document.visibilityState==='hidden' &&
    document.readyState==='complete' && !document.designMode.match(/on/i) &&
    !document.querySelector('iframe,frame,embed,object,video,audio,form,input,textarea,select,[contenteditable]') &&
    simpleTree()});
})();
