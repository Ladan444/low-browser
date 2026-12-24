// Test-only explicit account selection component. Not loaded by production
// Chrome; no password input or credential data in the payload.
(() => {
  const dialog=document.createElement('dialog');
  dialog.id='lowVaultSelectionResearch';
  dialog.setAttribute('aria-labelledby','lowVaultSelectionResearchTitle');
  const title=document.createElement('h2');
  title.id='lowVaultSelectionResearchTitle';
  title.textContent='Выбор сохранённого аккаунта';
  const origin=document.createElement('p'),profile=document.createElement('p');
  const rows=document.createElement('div');
  rows.id='lowVaultSelectionResearchRows';
  const confirm=document.createElement('button');
  confirm.type='button';confirm.id='lowVaultSelectionResearchConfirm';
  confirm.textContent='Подтвердить аккаунт';
  const cancel=document.createElement('button');
  cancel.type='button';cancel.textContent='Отмена';
  dialog.append(title,origin,profile,rows,confirm,cancel);
  document.body.append(dialog);
  let token=null,selected=null;
  function clear(){
    token=null; selected=null; confirm.disabled=true;
    origin.textContent='';profile.textContent='';rows.replaceChildren();
    if(dialog.open)dialog.close();
  }
  function send(action,fields={}){
    window.ipc?.postMessage(JSON.stringify({cmd:'vault-selection-research',action,...fields}));
  }
  window.lowVaultSelectionResearchOffer=payload=>{
    clear();
    try{
      const url=new URL(payload.origin);
      if(url.protocol!=='https:'||url.origin!==payload.origin||
          typeof payload.profile!=='string'||typeof payload.token!=='string'||
          !/^[0-9a-f]{32}$/.test(payload.token)||!Array.isArray(payload.accounts)||
          payload.accounts.length===0||payload.accounts.length>1000)return;
      token=payload.token;origin.textContent=url.origin;profile.textContent=payload.profile;
      for(const row of payload.accounts){
        if(typeof row.id!=='string'||!/^[0-9a-f]{32}$/.test(row.id)||
            typeof row.username!=='string'||row.username.length>512){clear();return;}
        const button=document.createElement('button');
        button.type='button';button.textContent=row.username;
        button.setAttribute('aria-pressed','false');
        button.onclick=e=>{
          if(!e.isTrusted||!token)return;
          selected=row.id;
          for(const other of rows.children)other.setAttribute('aria-pressed',String(other===button));
          confirm.disabled=false;
        };
        rows.append(button);
      }
      dialog.showModal();
    }catch(_){clear();}
  };
  confirm.onclick=e=>{
    if(!e.isTrusted||!token||!selected)return;
    const selection={token,id:selected,confirmed:true};
    clear();send('select',selection);
  };
  function dismiss(e){
    if(!e.isTrusted)return;
    e.preventDefault();clear();send('cancel');
  }
  cancel.onclick=dismiss;dialog.addEventListener('cancel',dismiss);
  window.lowVaultSelectionResearchClear=clear;
  clear();
})();
