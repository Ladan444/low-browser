/* Plain local note; generic protocol HTML contains no saved text or revision.
   Only an explicit trusted action in the exact top-level Home requests it. */
(() => {
  'use strict';
  if (window.top !== window) return;
  const root = document.getElementById('home-note');
  if (!root) return;
  const open = document.getElementById('home-note-open');
  const editor = document.getElementById('home-note-editor');
  const area = document.getElementById('home-note-text');
  const save = document.getElementById('home-note-save');
  const clear = document.getElementById('home-note-clear');
  const count = document.getElementById('home-note-count');
  const status = document.getElementById('home-note-status');
  const encoder = new TextEncoder();
  const maxBytes = 2048;
  let binding = null, revision = null, sequence = 0, pending = null, timer = null, dirty = false;
  function bytes() { return encoder.encode(area.value).length; }
  function update() {
    count.textContent = bytes() + ' / ' + maxBytes + ' Б';
    open.disabled = !binding || !!pending;
    area.disabled = !binding || !!pending || revision === null;
    save.disabled = area.disabled || bytes()>maxBytes;
    clear.disabled = area.disabled;
  }
  function finish() { clearTimeout(timer); timer=null; pending=null; update(); }
  function request(cmd, value) {
    if (!binding || pending || (cmd !== 'home-note-load' && revision === null)) return;
    if (cmd === 'home-note-save' && bytes()>maxBytes) {
      status.textContent='Заметка слишком длинная.';return;
    }
    const request = ++sequence;
    pending={request,cmd};
    status.textContent='Локальный запрос…';update();
    timer=setTimeout(()=>{if(pending?.request===request){finish();status.textContent='Нет подтверждения. Откройте сохранённую заметку заново.';}},7000);
    try {
      send({cmd,...binding,request,revision,value,confirmed:true});
    } catch (_) {
      finish();status.textContent='Не удалось передать локальный запрос.';
    }
  }
  window.lowHomeNoteBind = data => {
    if (!data || !Number.isSafeInteger(data.instance) || !Number.isSafeInteger(data.document)
        || data.instance<0 || data.document<0 || typeof data.token!=='string' || !/^[0-9a-f]{32}$/.test(data.token)) return;
    const same = binding && binding.token===data.token && binding.document===data.document && binding.instance===data.instance;
    if (!same) {
      finish();binding={instance:data.instance,document:data.document,token:data.token};
      status.textContent=revision===null?'Нажмите «Открыть сохранённую заметку».':'Заметка открыта. Сохраните изменения явно.';
      update();
    }
    // Acknowledge native metadata only; no note, revision or load on bind.
    try { send({cmd:'home-note-bound',...binding}); } catch (_) {}
  };
  window.lowHomeNoteReply = data => {
    if (!binding || !pending || !data || data.token!==binding.token || data.request!==pending.request) return;
    const cmd=pending.cmd;
    finish();
    if (data.ok!==true) {
      status.textContent=typeof data.error==='string'?data.error:'Локальный запрос отклонён.';
      return;
    }
    if (!Number.isSafeInteger(data.revision)||data.revision<0) {status.textContent='Некорректное подтверждение.';return;}
    if (cmd==='home-note-load') {
      if(typeof data.text!=='string'||encoder.encode(data.text).length>maxBytes) {status.textContent='Некорректная заметка.';return;}
      area.value=data.text;editor.hidden=false;dirty=false;
      revision=data.revision;
      status.textContent='Заметка открыта. Изменения не сохраняются автоматически.';
      update();area.focus();return;
    }
    revision=data.revision;dirty=false;
    if(cmd==='home-note-clear') area.value='';
    status.textContent=cmd==='home-note-clear'?'Сохранённая заметка очищена.':'Сохранено локально.';
    update();
  };
  open.addEventListener('click',event=>{
    if(!event.isTrusted||open.disabled)return;
    if(dirty&&!window.confirm('Открыть сохранённую заметку и заменить несохранённый черновик?'))return;
    request('home-note-load');
  });
  area.addEventListener('input',()=>{dirty=true;status.textContent='Черновик не сохранён.';update();});
  save.addEventListener('click',event=>{if(event.isTrusted&&!save.disabled)request('home-note-save',area.value);});
  clear.addEventListener('click',event=>{
    if(event.isTrusted&&!clear.disabled&&window.confirm('Очистить сохранённую заметку и текущий черновик?'))request('home-note-clear');
  });
  function ready() { if (!binding) {try{send({cmd:'home-note-ready'});}catch(_){}} }
  window.addEventListener('load',ready);
  window.addEventListener('focus',ready);
  window.addEventListener('pagehide',()=>{
    binding=null;revision=null;dirty=false;area.value='';editor.hidden=true;finish();
  });
  update();
})();
