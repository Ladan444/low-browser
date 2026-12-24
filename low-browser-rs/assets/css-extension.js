(() => {
  const input=document.getElementById('lowCssFiles');
  const status=document.getElementById('lowCssStatus');
  const preview=document.getElementById('lowCssPreview');
  const name=document.getElementById('lowCssName');
  const origins=document.getElementById('lowCssOrigins');
  const install=document.getElementById('lowCssConfirm');
  let token=null, sequence=0;
  const clear=()=>{token=null; preview.hidden=true; install.disabled=true; origins.replaceChildren();};
  const command=(cmd,fields={})=>send({cmd,...fields});
  window.lowCssPreview=result=>{
    if(result.request!==sequence)return;
    clear();
    if(result.error){status.textContent=result.error;return;}
    if(!result.token||!Array.isArray(result.origins))return;
    token=result.token;
    name.textContent=result.name+' · '+result.version;
    for(const origin of result.origins){const li=document.createElement('li');li.textContent=origin;origins.appendChild(li);}
    status.textContent='Предпросмотр. Проверьте сайты и подтвердите установку.';
    preview.hidden=false;install.disabled=false;
  };
  window.lowCssSaved=result=>{
    clear();status.textContent=result.saved?'Пакет сохранён':'Не удалось сохранить пакет';
  };
  input.onchange=async()=>{
    const current=++sequence;
    command('css-extension-cancel');clear();
    status.textContent='Проверяем файлы…';
    try{
      const files=[...input.files];input.value='';
      if(files.length<2||files.length>9||files.reduce((sum,f)=>sum+f.size,0)>72*1024)throw Error('Выберите манифест и CSS (не более 72 КиБ суммарно)');
      let manifest=null;const css=Object.create(null), decoder=new TextDecoder('utf-8',{fatal:true});
      for(const file of files){
        const text=decoder.decode(await file.arrayBuffer());if(current!==sequence)return;
        if(file.name==='manifest.json'){if(manifest!==null||file.size>8192)throw Error('Некорректный манифест');manifest=text;}
        else if(file.name.endsWith('.css')){if(Object.hasOwn(css,file.name))throw Error('Имена CSS должны быть уникальны');css[file.name]=text;}
        else throw Error('Разрешены только manifest.json и CSS');
      }
      if(manifest===null)throw Error('Не выбран manifest.json');
      command('css-extension-preview',{request:current,manifest,files:css});
      setTimeout(()=>{if(current===sequence&&status.textContent==='Проверяем файлы…'){clear();status.textContent='Предпросмотр не получен; выберите файлы снова.';command('css-extension-cancel');}},20000);
    }catch(error){if(current===sequence)status.textContent=String(error.message||'Ошибка чтения файла');}
  };
  install.onclick=e=>{if(e.isTrusted&&token){const selected=token;clear();command('css-extension-confirm',{request:sequence,token:selected,confirmed:true});}};
  document.getElementById('lowCssCancel').onclick=e=>{if(e.isTrusted){sequence++;clear();command('css-extension-cancel');status.textContent='Отменено';}};
  document.getElementById('lowCssRemove').onclick=e=>{
    if(e.isTrusted&&window.confirm('Удалить установленный CSS-пакет из этого профиля?')){sequence++;clear();command('css-extension-remove',{confirmed:true});}
  };
})();
