// Fixed official metadata endpoint is fetched by Rust only after explicit
// consent and a trusted click. Local ZIP bytes never reach the network.
(function(){
  'use strict';
  const consent=document.getElementById('zapretConsent'), check=document.getElementById('zapretCheck');
  const status=document.getElementById('zapretStatus'), result=document.getElementById('zapretResult');
  const file=document.getElementById('zapretFile'), verify=document.getElementById('zapretVerify');
  const verifyStatus=document.getElementById('zapretVerifyStatus'), local=document.getElementById('zapretLocal');
  const localLimit=document.getElementById('zapretLocalLimit'), link=document.getElementById('zapretLink');
  const cap=4*1024*1024;
  let request=0, release=null, waiting=false, hashing=false;
  function refresh(){check.disabled=waiting||!consent.checked;}
  function clear(){
    release=null;result.hidden=true;link.removeAttribute('href');
    file.value='';file.disabled=true;verify.disabled=true;verifyStatus.textContent='';
  }
  consent.addEventListener('change',refresh);
  check.addEventListener('click',e=>{
    if(!e.isTrusted||!consent.checked||waiting)return;
    const generation=++request;
    waiting=true;hashing=false;consent.checked=false;consent.disabled=true;
    clear();refresh();status.textContent='Проверка официальных метаданных…';
    send({cmd:'zapret-check',request:generation,confirmed:true});
    setTimeout(()=>{
      if(request===generation&&waiting){request++;waiting=false;consent.disabled=false;refresh();status.textContent='Ответ не получен. Повторите проверку по желанию.';}
    },20000);
  });
  window.lowZapretMetadata=data=>{
    if(data.request!==request||!waiting)return;
    waiting=false;consent.disabled=false;refresh();clear();
    if(data.error){status.textContent=String(data.error);return;}
    const r=data.release;
    // Defensive checks in addition to the native strict validation.
    if(!r||r.repo!=='Flowseal/zapret-discord-youtube'||!/^\d+\.\d+\.\d+$/.test(r.version)
       ||r.release_url!=='https://github.com/Flowseal/zapret-discord-youtube/releases/tag/'+r.version
       ||r.zip_name!=='zapret-discord-youtube-'+r.version+'.zip'
       ||!/^[a-f0-9]{64}$/.test(r.sha256)||!Number.isSafeInteger(r.size)||r.size<1){
      status.textContent='Метаданные не прошли проверку.';return;
    }
    release=r;result.hidden=false;status.textContent='Метаданные официального релиза проверены.';
    document.getElementById('zapretVersion').textContent=r.version;
    document.getElementById('zapretName').textContent=r.zip_name;
    document.getElementById('zapretSize').textContent=String(r.size);
    document.getElementById('zapretDigest').textContent=r.sha256;
    link.href=r.release_url;
    local.hidden=r.size>cap;localLimit.hidden=r.size<=cap;
    file.disabled=r.size>cap;
  };
  file.addEventListener('change',()=>{
    verifyStatus.textContent='';
    verify.disabled=hashing||!release||!file.files[0]||file.files[0].size>cap;
    if(file.files[0]&&file.files[0].size>cap)verifyStatus.textContent='Файл превышает лимит 4 МиБ.';
  });
  verify.addEventListener('click',async e=>{
    if(!e.isTrusted||!release||hashing)return;
    const selected=file.files[0], generation=request, expected=release;
    if(!selected||selected.size>cap)return;
    if(selected.size!==expected.size){verifyStatus.textContent='Размер файла не совпадает с опубликованным ZIP.';return;}
    verify.disabled=true;file.disabled=true;hashing=true;verifyStatus.textContent='Локальная сверка…';
    try{
      const bytes=new Uint8Array(await selected.arrayBuffer());
      if(generation!==request||release!==expected)return;
      if(bytes.length!==selected.size||bytes.length>cap)throw new Error('size');
      let binary='';
      for(let offset=0;offset<bytes.length;offset+=8192)binary+=String.fromCharCode.apply(null,bytes.subarray(offset,offset+8192));
      // Base64 is bounded by the existing settings IPC cap; no file path is sent.
      const archive=btoa(binary);
      bytes.fill(0);
      send({cmd:'zapret-verify',request:generation,confirmed:true,archive});
      file.value='';
      setTimeout(()=>{
        if(request===generation&&hashing){hashing=false;file.disabled=false;verify.disabled=true;verifyStatus.textContent='Ответ не получен. Выберите файл снова.';}
      },8000);
    }catch(error){
      if(generation!==request)return;
      hashing=false;file.disabled=false;file.value='';verify.disabled=true;verifyStatus.textContent='Не удалось прочитать локальный файл.';
    }
  });
  window.lowZapretVerify=data=>{
    if(data.request!==request||!hashing||!release)return;
    hashing=false;file.disabled=false;file.value='';verify.disabled=true;
    if(data.error)verifyStatus.textContent=String(data.error);
    else verifyStatus.textContent=data.matches===true
      ? 'SHA-256 совпадает с опубликованным ZIP. Это не проверка безопасности исполнения.'
      : 'Файл не совпадает с опубликованными метаданными ZIP.';
  };
  refresh();
})();
