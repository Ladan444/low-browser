/* Optional local home clock. No permissions, network, storage or IPC. */
(function () {
  'use strict';
  const months = ['января','февраля','марта','апреля','мая','июня','июля','августа','сентября','октября','ноября','декабря'];
  const days = ['воскресенье','понедельник','вторник','среда','четверг','пятница','суббота'];
  const pad = n => String(n).padStart(2, '0');
  function localClock(now) {
    const time = pad(now.getHours()) + ':' + pad(now.getMinutes());
    const date = String(now.getFullYear()).padStart(4,'0') + '-' + pad(now.getMonth()+1) + '-' + pad(now.getDate());
    return { time, date, label: days[now.getDay()] + ', ' + now.getDate() + ' ' + months[now.getMonth()] + ' ' + now.getFullYear() };
  }
  function nextMinuteDelay(now) {
    return 60000 - now.getSeconds()*1000 - now.getMilliseconds();
  }
  function mount(doc, env) {
    const row=doc.getElementById('home-clock');
    if (!row) return null;
    const time=doc.getElementById('home-clock-time'), date=doc.getElementById('home-clock-date');
    const hint=doc.getElementById('home-clock-hint');
    const media=env.matchMedia('(prefers-reduced-motion: reduce)');
    // Native chrome must explicitly attest that this is the foreground home
    // view. Page visibility remains a second guard when the OS hides it.
    let foreground=false, potato=row.dataset.potato==='true', suspended=false, timer=null;
    function stop(){ if(timer!==null){env.clearTimeout(timer);timer=null;} row.dataset.updating='false'; }
    function render(now){
      const value=localClock(now);
      time.textContent=value.time;time.setAttribute('datetime',value.time);
      date.textContent=value.label;date.setAttribute('datetime',value.date);
      row.hidden=false;
    }
    function refresh(){
      stop();
      if(!foreground || doc.hidden || suspended){hint.textContent='Обновляется при возвращении';return;}
      const now=env.now();render(now);
      if(potato || media.matches){hint.textContent='Без автообновления';return;}
      hint.textContent='Локальное время';
      row.dataset.updating='true';
      timer=env.setTimeout(()=>{timer=null;refresh();},nextMinuteDelay(now));
    }
    // Display a single local snapshot on load even if the native view is
    // initially hidden. Schedule nothing until the host activates this view.
    render(env.now());hint.textContent='Обновляется при возвращении';row.dataset.updating='false';
    doc.addEventListener('visibilitychange',refresh);
    if(media.addEventListener)media.addEventListener('change',refresh);
    else if(media.addListener)media.addListener(refresh);
    env.addEventListener('pagehide',()=>{suspended=true;stop();});
    env.addEventListener('pageshow',()=>{suspended=false;refresh();});
    return function setPolicy(active,fullPotato){
      if(typeof active!=='boolean'||typeof fullPotato!=='boolean')return;
      if(active===foreground && fullPotato===potato)return;
      foreground=active;potato=fullPotato;refresh();
    };
  }
  if(typeof module!=='undefined'&&module.exports)module.exports={localClock,nextMinuteDelay,mount};
  else window.lowHomeClockPolicy=mount(document,{
    now:()=>new Date(),setTimeout:(fn,delay)=>window.setTimeout(fn,delay),clearTimeout:id=>window.clearTimeout(id),
    matchMedia:query=>window.matchMedia(query),addEventListener:(name,fn)=>window.addEventListener(name,fn)
  });
})();
