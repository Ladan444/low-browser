// Only the explicit file chooser supplies data. Never render HTML from a file.
(function(){
  'use strict';
  const file=document.getElementById('bookmarkFile'), preview=document.getElementById('bookmarkPreview');
  const summary=document.getElementById('bookmarkSummary'), examples=document.getElementById('bookmarkExamples');
  const confirm=document.getElementById('bookmarkConfirm'), cancel=document.getElementById('bookmarkCancel');
  const status=document.getElementById('bookmarkImportStatus');
  let generation=0, token=null;
  function clear(){
    token=null;preview.hidden=true;confirm.disabled=true;examples.replaceChildren();summary.textContent='';
  }
  file.addEventListener('change',async()=>{
    const current=++generation;
    send({cmd:'bookmarks-import-cancel'});
    clear();status.textContent='';
    const selected=file.files[0];file.value='';
    if(!selected)return;
    if(selected.size>2*1024*1024){status.textContent='Файл превышает лимит 2 МиБ.';return;}
    status.textContent='Локальный разбор…';
    try{
      const data=new TextDecoder('utf-8',{fatal:true}).decode(await selected.arrayBuffer());
      if(current!==generation)return;
      send({cmd:'bookmarks-import-preview',request:current,value:data});
      setTimeout(()=>{if(current===generation&&status.textContent==='Локальный разбор…'){clear();status.textContent='Не получен предпросмотр. Выберите файл снова.';}},12000);
    }catch(error){
      if(current===generation)status.textContent='Не удалось прочитать UTF-8 HTML-файл.';
    }
  });
  window.lowBookmarkPreview=data=>{
    if(data.request!==generation)return;
    clear();
    if(data.error){status.textContent=String(data.error);return;}
    const v=data.preview;
    token=data.token;preview.hidden=false;status.textContent='';
    summary.textContent='Профиль: '+data.profile+' · Новых: '+v.additions+' · Дубликатов: '+v.duplicates+' · Пропущено: '+v.skipped;
    for(const entry of v.examples){
      const li=document.createElement('li'), title=document.createElement('b');
      title.textContent=entry.title;
      const br=document.createElement('br'), url=document.createElement('small');url.textContent=entry.url;
      li.append(title,br,url);examples.append(li);
    }
    confirm.disabled=!token||v.additions===0;
  };
  window.lowBookmarkResult=data=>{
    if(data.request!==generation)return;
    clear();status.textContent=String(data.message);
  };
  confirm.addEventListener('click',e=>{
    if(!e.isTrusted||!token)return;
    confirm.disabled=true;
    send({cmd:'bookmarks-import-confirm',request:generation,token,confirmed:true});
  });
  cancel.addEventListener('click',()=>{
    generation++;clear();file.value='';status.textContent='Импорт отменён.';
    send({cmd:'bookmarks-import-cancel'});
  });
})();
