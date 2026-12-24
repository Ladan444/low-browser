/* TEST ONLY. No personal image, no product asset, no production reference. */
(function () {
  const dialog=document.createElement('dialog');
  dialog.id='test-easter-dialog';dialog.setAttribute('aria-labelledby','test-easter-title');
  const title=document.createElement('h2');title.id='test-easter-title';title.textContent='Synthetic test only';dialog.append(title);
  const image=document.createElement('img');image.alt='Synthetic color block; not the planned image';image.width=96;image.height=48;
  image.src='data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="96" height="48"%3E%3Crect width="96" height="48" fill="%23808080"/%3E%3C/svg%3E';dialog.append(image);
  const close=document.createElement('button');close.id='test-easter-close';close.type='button';close.textContent='Close test dialog';dialog.append(close);
  dialog.style.cssText='max-width:90vw;background:#111;color:#fff;border:1px solid #fff;padding:16px;';close.style.cssText='display:block;color:white;margin-top:12px;';
  document.body.append(dialog);
  window.testEasterTime=0;window.testEasterOpens=0;
  const original=dialog.showModal.bind(dialog);
  dialog.showModal=()=>{window.testEasterOpens++;original();};
  window.testEasterBinding=LowSettingsEasterTrigger.attach({document,button:document.getElementById('settings'),dialog,closeButton:close,now:()=>window.testEasterTime});
})();
