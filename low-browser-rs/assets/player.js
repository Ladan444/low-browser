// A local, memory-only media element. Never use fetch, IPC, or storage for audio.
(function(){
  'use strict';
  if(window !== window.top)return;
  const byId=id=>document.getElementById(id), picker=byId('playerFile'), name=byId('playerName');
  const play=byId('playerPlay'), pause=byId('playerPause'), stop=byId('playerStop'), clear=byId('playerClear');
  const seek=byId('playerSeek'), time=byId('playerTime'), volume=byId('playerVolume'), volValue=byId('playerVolumeValue');
  const status=byId('playerStatus'), visual=byId('playerVisual'), spectrum=byId('playerSpectrum'), visualStatus=byId('playerVisualStatus');
  const motion=window.matchMedia('(prefers-reduced-motion: reduce)'), cap=128*1024*1024;
  const allowed={mp3:['audio/mpeg','audio/mp3'],wav:['audio/wav','audio/x-wav','audio/wave','audio/vnd.wave'],ogg:['audio/ogg','application/ogg'],oga:['audio/ogg','application/ogg'],opus:['audio/opus','audio/ogg','application/ogg'],flac:['audio/flac','audio/x-flac'],m4a:['audio/mp4','audio/x-m4a','audio/m4a'],aac:['audio/aac','audio/x-aac','audio/mp4']};
  const neutral=['','application/octet-stream'];
  let audio=byId('playerAudio'), objectUrl=null, context=null, analyser=null, source=null;
  let frame=0, frameTime=0, generation=0, starting=false, nativeVisible=false, potato=true, playIntent=false, enginePaused=false;
  const hiddenPause='Пауза: плеер работает только в активной вкладке. Файл и позиция сохранены. Вернитесь и нажмите «Воспроизвести».';
  const returnedPause='Плеер на паузе. Нажмите «Воспроизвести», чтобы продолжить с сохранённой позиции.';
  const nativePause='Движок поставил звук на паузу. Нажмите «Воспроизвести», чтобы продолжить.';
  const blank=Array(8).fill(' '.repeat(24)).join('\n');
  const AudioContextClass=window.AudioContext||window.webkitAudioContext;
  visual.disabled=!AudioContextClass;
  const setStatus=text=>{status.textContent=text;};
  function validFile(file){
    const ext=file?.name?.split('.').pop()?.toLowerCase();
    return !!(file&&Number.isSafeInteger(file.size)&&file.size>0&&file.size<=cap&&Object.hasOwn(allowed,ext)&&
      (neutral.includes(file.type)||allowed[ext].includes(file.type)));
  }
  function seconds(n){
    if(!Number.isFinite(n)||n<0)return '—';
    const s=Math.floor(n);return `${Math.floor(s/60)}:${String(s%60).padStart(2,'0')}`;
  }
  function foreground(){return nativeVisible&&!document.hidden;}
  function controls(){
    const selected=!!objectUrl, finite=Number.isFinite(audio.duration)&&audio.duration>0;
    play.disabled=!selected||!foreground()||starting||!audio.paused;
    pause.disabled=!selected||audio.paused||starting;
    stop.disabled=!selected;clear.disabled=!selected;
    seek.disabled=!selected||!finite;
    seek.value=finite?String(Math.floor(1000*audio.currentTime/audio.duration)):'0';
    time.textContent=`${seconds(audio.currentTime)} / ${seconds(audio.duration)}`;
  }
  function canDraw(){return !!(analyser&&visual.checked&&!motion.matches&&!document.hidden&&nativeVisible&&!potato&&objectUrl&&!audio.paused&&!audio.ended);}
  function stopDraw(){if(frame){cancelAnimationFrame(frame);frame=0;} spectrum.textContent=blank;}
  const bins=new Uint8Array(64);
  function draw(now){
    frame=0;if(!canDraw()){stopDraw();return;}
    if(now-frameTime>=67){
      frameTime=now;analyser.getByteFrequencyData(bins);
      const heights=Array.from({length:24},(_,i)=>Math.min(8,Math.floor(bins[Math.floor(i*bins.length/24)]/32)));
      spectrum.textContent=Array.from({length:8},(_,row)=>heights.map(h=>h>=8-row?'#':' ').join('')).join('\n');
    }
    frame=requestAnimationFrame(draw);
  }
  function updateVisual(){
    if(canDraw()){
      visualStatus.textContent='Локальный спектр · до 15 кадров/с';
      if(!frame)frame=requestAnimationFrame(draw);
    }else{
      stopDraw();visualStatus.textContent=!AudioContextClass?'В этом движке спектр недоступен.':!visual.checked?'Визуализатор выключен.':motion.matches?'Пауза: уменьшенное движение.':potato?'Пауза: Full Potato.':!nativeVisible||document.hidden?'Пауза: фоновая вкладка.':!objectUrl||audio.paused?'Ожидает воспроизведения.':'Спектр недоступен до следующего ручного запуска.';
    }
  }
  // Native engines can pause silent/hidden media *before* delivering their
  // visibility callback. Track the explicit intent rather than trusting only
  // audio.paused. Foreground-only deliberately preserves the Blob and clock;
  // it never resumes automatically or alters volume/mute.
  function applyVisibilityPolicy(){
    if(!foreground()&&objectUrl&&!audio.ended&&!audio.error&&
       (playIntent||starting||enginePaused||!audio.paused)){
      const hadIntent=playIntent||starting||enginePaused;
      generation++;starting=false;playIntent=false;enginePaused=false;
      audio.pause();if(hadIntent)setStatus(hiddenPause);
    }else if(foreground()&&status.textContent===hiddenPause){
      setStatus(returnedPause);
    }
    controls();updateVisual();
  }
  // Called only by native browser code after checking exact player URL.
  window.lowPlayerState=state=>{
    nativeVisible=state.visible===true;potato=state.potato===true;
    document.body.dataset.playerVisible=String(nativeVisible);document.body.dataset.playerPotato=String(potato);
    if(['dark','light','custom'].includes(state.theme))document.documentElement.dataset.theme=state.theme;
    if(typeof state.palette==='string'&&state.palette.length<=4096)byId('playerDynamicPalette').textContent=state.palette;
    applyVisibilityPolicy();
  };
  function bindMedia(el){
    for(const type of ['loadedmetadata','durationchange','timeupdate','play','pause','ended'])el.addEventListener(type,()=>{if(el!==audio)return;controls();updateVisual();});
    // Reject a late media play event after visibility/stop cancelled its intent.
    // This also prevents a native media action from resuming an old source.
    el.addEventListener('play',()=>{if(el!==audio)return;if(!foreground()){applyVisibilityPolicy();if(!el.paused)el.pause();}else if(!playIntent){el.pause();controls();updateVisual();}});
    el.addEventListener('pause',()=>{
      if(el!==audio||!playIntent||starting||el.ended||el.error)return;
      if(!foreground()){applyVisibilityPolicy();return;}
      // A native pause may precede the host visibility event. Remember that
      // it interrupted an explicit play, so a later hidden state gives the
      // foreground-only explanation rather than stale "playing" text.
      playIntent=false;enginePaused=true;setStatus(nativePause);controls();updateVisual();
    });
    el.addEventListener('ended',()=>{if(el===audio){generation++;starting=false;playIntent=false;enginePaused=false;setStatus('Воспроизведение завершено.');controls();updateVisual();}});
    el.addEventListener('error',()=>{if(el===audio&&objectUrl){releaseFile();setStatus('Не удалось открыть выбранное аудио. Проверьте формат и выберите файл снова.');}});
  }
  bindMedia(audio);
  function closeGraph(){
    stopDraw();
    try{source?.disconnect();}catch{}try{analyser?.disconnect();}catch{}
    if(context){try{context.close().catch(()=>{});}catch{}}
    source=null;analyser=null;context=null;
  }
  function resetAudio(){
    const old=audio;old.pause();old.removeAttribute('src');old.load();closeGraph();
    // MediaElementSource can only be created once per element. A fresh element
    // is required to return to decoder-native playback after a graph failure.
    const replacement=document.createElement('audio');replacement.id='playerAudio';replacement.preload='metadata';
    replacement.volume=Number(volume.value)/100;old.replaceWith(replacement);audio=replacement;bindMedia(audio);
  }
  function releaseFile(){
    generation++;starting=false;playIntent=false;enginePaused=false;
    const previous=objectUrl;objectUrl=null; // ignore queued events from the old URL
    resetAudio();if(previous)URL.revokeObjectURL(previous);
    picker.value='';name.textContent='Файл не выбран';controls();updateVisual();
  }
  picker.addEventListener('change',e=>{
    if(!e.isTrusted)return;
    const file=picker.files?.[0];picker.value='';if(!file)return;
    if(!validFile(file)){setStatus('Выберите допустимый аудиофайл размером до 128 МиБ.');return;}
    releaseFile();
    try{
      objectUrl=URL.createObjectURL(file);audio.src=objectUrl;audio.load();
      name.textContent=file.name.slice(0,200);setStatus('Файл выбран. Нажмите «Воспроизвести».');
      controls();updateVisual();
    }catch{releaseFile();setStatus('Не удалось открыть локальный файл.');}
  });
  // Visualizer is opt-in. Do not route audio through a Web Audio context unless
  // the user enabled it, a visible foreground tab is allowed to animate, and
  // a trusted play action starts the decoder. If graph initialization fails,
  // leave a fresh native decoder and ask for another intentional play click.
  play.addEventListener('click',async e=>{
    if(!e.isTrusted||!objectUrl||!foreground()||starting||!audio.paused)return;
    const selected=generation;
    starting=true;playIntent=true;enginePaused=false;controls();
    try{
      if(visual.checked&&AudioContextClass&&!context&&!potato&&!motion.matches&&nativeVisible&&!document.hidden){
        context=new AudioContextClass();
        analyser=context.createAnalyser();analyser.fftSize=128;
        source=context.createMediaElementSource(audio);source.connect(analyser);analyser.connect(context.destination);
      }
      // Call resume and play in the initiating gesture. Do not wait between them.
      const resume=context&&context.state!=='running'?context.resume():Promise.resolve();
      const playing=audio.play();
      await Promise.all([resume,playing]);
      if(selected!==generation)return;
      if(!foreground()){applyVisibilityPolicy();return;}
      if(audio.paused||audio.ended){playIntent=false;enginePaused=!audio.ended;if(!audio.ended)setStatus(nativePause);return;}
      setStatus('Воспроизведение.');
    }catch{
      if(selected!==generation)return;
      if(!foreground()){applyVisibilityPolicy();return;}
      playIntent=false;enginePaused=false;
      if(context){const url=objectUrl;resetAudio();audio.src=url;audio.load();visual.checked=false;setStatus('Спектр недоступен. Нажмите «Воспроизвести» для обычного звука.');}
      else setStatus('Не удалось начать звук. Проверьте формат и нажмите «Воспроизвести» снова.');
    }finally{if(selected===generation){starting=false;controls();updateVisual();}}
  });
  pause.addEventListener('click',e=>{if(e.isTrusted&&objectUrl){generation++;starting=false;playIntent=false;enginePaused=false;audio.pause();setStatus('Пауза.');controls();updateVisual();}});
  stop.addEventListener('click',e=>{if(e.isTrusted&&objectUrl){generation++;starting=false;playIntent=false;enginePaused=false;audio.pause();try{audio.currentTime=0;}catch{}setStatus('Воспроизведение остановлено.');controls();updateVisual();}});
  clear.addEventListener('click',e=>{if(e.isTrusted){releaseFile();setStatus('Локальный файл убран.');}});
  seek.addEventListener('input',e=>{if(e.isTrusted&&objectUrl&&Number.isFinite(audio.duration)){try{audio.currentTime=audio.duration*Number(seek.value)/1000;}catch{}controls();}});
  volume.addEventListener('input',e=>{if(e.isTrusted){audio.volume=Number(volume.value)/100;volValue.textContent=`${volume.value}%`;}});
  visual.addEventListener('change',e=>{if(!e.isTrusted)return;if(visual.checked&&!analyser&&!audio.paused)setStatus('Для подключения спектра поставьте звук на паузу и снова нажмите «Воспроизвести».');updateVisual();});
  motion.addEventListener?.('change',updateVisual);if(!motion.addEventListener)motion.addListener?.(updateVisual);
  document.addEventListener('visibilitychange',applyVisibilityPolicy);
  window.addEventListener('pagehide',releaseFile);
  audio.volume=Number(volume.value)/100;controls();updateVisual();
})();
