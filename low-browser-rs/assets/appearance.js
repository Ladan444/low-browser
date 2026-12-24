// Local image conversion and theme validation. No fetch, network or external code.
(function () {
  'use strict';
  const RAMP = ' .,:;irsXA25hM#@';
  const keys = ['background','surface','text','muted','accent','border'];
  const defaults = light => Object.fromEntries([
    ['version',1],
    ...keys.map((key,i) => [key, (light ? ['#ffffff','#eeeeee','#000000','#555555','#333333','#777777'] : ['#000000','#222222','#ffffff','#aaaaaa','#dddddd','#777777'])[i]])
  ]);
  const channel = c => (c <= .04045 ? c/12.92 : ((c+.055)/1.055)**2.4);
  function luminosity(hex) {
    if(typeof hex !== 'string' || !/^#[0-9a-f]{6}$/i.test(hex)) return NaN;
    const c=[1,3,5].map(i=>channel(parseInt(hex.slice(i,i+2),16)/255));
    return c[0]*.2126+c[1]*.7152+c[2]*.0722;
  }
  const contrast = (a,b) => (Math.max(a,b)+.05)/(Math.min(a,b)+.05);
  function paletteValid(p) {
    if (!p || typeof p !== 'object' || Array.isArray(p) || p.version!==1 ||
        Object.keys(p).length!==7 || !keys.every(k=>Object.hasOwn(p,k) && Number.isFinite(luminosity(p[k])))) return false;
    return ['background','surface'].every(bg=>['text','muted','accent'].every(fg=>contrast(luminosity(p[bg]),luminosity(p[fg]))>=4.5)
      && contrast(luminosity(p[bg]),luminosity(p.border))>=3);
  }
  function asciiValid(rows) {
    return Array.isArray(rows) && rows.length>=1 && rows.length<=64 &&
      typeof rows[0]==='string' && rows[0].length>=12 && rows[0].length<=96 &&
      rows.every(row=>typeof row==='string' && row.length===rows[0].length && [...row].every(ch=>RAMP.includes(ch)));
  }

  // Inspect bytes before decoding any image. SVG and arbitrary MIME types are rejected.
  function imageHeader(bytes) {
    const n=bytes.length, v=new DataView(bytes.buffer,bytes.byteOffset,n);
    const signature=(off,s)=>off+s.length<=n && [...s].every((c,i)=>bytes[off+i]===c.charCodeAt(0));
    const u16=(off,little=false)=>v.getUint16(off,little);
    const u24=off=>bytes[off]+256*bytes[off+1]+65536*bytes[off+2];
    let type='', width=0, height=0;
    if(n>=24 && bytes[0]===137 && signature(1,'PNG\r\n\x1a\n') && signature(12,'IHDR')) {
      type='image/png';width=v.getUint32(16);height=v.getUint32(20);
    } else if(n>=10 && (signature(0,'GIF87a') || signature(0,'GIF89a'))) {
      type='image/gif';width=u16(6,true);height=u16(8,true);
    } else if(n>=26 && signature(0,'BM')) {
      type='image/bmp';
      const dib=v.getUint32(14,true);
      if(dib===12){width=u16(18,true);height=u16(20,true)}
      else if(dib>=40){width=v.getInt32(18,true);height=Math.abs(v.getInt32(22,true))}
    } else if(n>=30 && signature(0,'RIFF') && signature(8,'WEBP')) {
      type='image/webp';
      if(signature(12,'VP8X')) {width=u24(24)+1;height=u24(27)+1}
      else if(signature(12,'VP8L') && bytes[20]===0x2f){const packed=v.getUint32(21,true);width=(packed&0x3fff)+1;height=((packed>>>14)&0x3fff)+1}
      else if(signature(12,'VP8 ') && bytes[23]===0x9d && bytes[24]===1 && bytes[25]===0x2a){width=u16(26,true)&0x3fff;height=u16(28,true)&0x3fff}
    } else if(n>=4 && bytes[0]===0xff && bytes[1]===0xd8) {
      type='image/jpeg';
      // Bounded JPEG marker scan to a supported SOF; do not enter entropy data.
      let i=2;
      while(i+4<=n){
        if(bytes[i++]!==0xff) break;
        while(i<n && bytes[i]===0xff)i++;
        if(i>=n)break;
        const marker=bytes[i++];
        if(marker===0xda || marker===0xd9)break;
        if(marker===0x01 || (marker>=0xd0 && marker<=0xd7))continue;
        if(i+2>n)break;
        const length=u16(i);
        if(length<2 || i+length>n)break;
        if([0xc0,0xc1,0xc2,0xc3,0xc5,0xc6,0xc7,0xc9,0xca,0xcb,0xcd,0xce,0xcf].includes(marker)&&length>=8){
          height=u16(i+3);width=u16(i+5);break;
        }
        i+=length;
      }
    }
    if(!type || width<1 || height<1 || width>8192 || height>8192 || width*height>16000000) {
      throw new Error('Формат повреждён или изображение слишком большое (до 8192 px и 16 млн пикселей).');
    }
    return {type,width,height};
  }
  function convertPixels(data,width,height,amount,inverted) {
    if (!Number.isInteger(width)||width<12||width>96||!Number.isInteger(height)||height<1||height>64||data.length!==width*height*4||!Number.isFinite(amount)||amount<.5||amount>2) throw new Error('Недопустимый размер.');
    const rows=[];
    for(let y=0;y<height;y++){
      let row='';
      for(let x=0;x<width;x++){
        const i=(y*width+x)*4;
        let l=(.2126*data[i]+.7152*data[i+1]+.0722*data[i+2])/255*(data[i+3]/255);
        l=Math.max(0,Math.min(1,(l-.5)*amount+.5));
        if(inverted)l=1-l;
        row+=RAMP[Math.round(l*15)];
      }
      rows.push(row);
    }
    return rows;
  }

  // The same pure implementation is tested by the repository's Node test runner.
  if(typeof module==='object' && module.exports){
    module.exports={RAMP,defaults,luminosity,contrast,paletteValid,asciiValid,imageHeader,convertPixels};
    return;
  }
  const $=id=>document.getElementById(id);
  const initial=JSON.parse($('appearanceState').textContent);
  const inputs=[...document.querySelectorAll('[data-color]')];
  let original=paletteValid(initial.palette)?initial.palette:defaults(initial.theme==='light');
  let draft={...original};
  const sendCommand=(cmd,value)=>window.lowInternalSend?window.lowInternalSend({cmd,value}):window.ipc.postMessage(JSON.stringify({cmd,value}));
  function download(name,content,type){
    const link=document.createElement('a'), url=URL.createObjectURL(new Blob([content],{type}));
    link.href=url;link.download=name;
    document.body.append(link);link.click();link.remove();
    // Give the engine time to start reading the local Blob.
    setTimeout(()=>URL.revokeObjectURL(url),30000);
  }
  function updatePalette(){
    const valid=paletteValid(draft), preview=$('palettePreview');
    for(const input of inputs){
      const key=input.dataset.color;input.value=draft[key];
      document.querySelector('[data-hex="'+key+'"]').textContent=draft[key].toUpperCase();
    }
    preview.style.backgroundColor=draft.background;
    preview.style.color=draft.text;preview.style.borderColor=draft.border;
    preview.querySelector('div').style.backgroundColor=draft.surface;
    preview.querySelector('div').style.borderColor=draft.border;
    preview.querySelector('span').style.color=draft.accent;
    preview.querySelector('small').style.color=draft.muted;
    $('paletteSave').disabled=!valid;$('paletteExport').disabled=!valid;
    $('paletteStatus').textContent=valid?'Контраст текста ≥ 4,5:1; границ ≥ 3:1.':'Контраст недостаточен. Измените фон, текст или границы.';
  }
  for(const input of inputs)input.addEventListener('input',()=>{draft[input.dataset.color]=input.value;updatePalette()});
  $('themeBaseDark').onclick=()=>{draft=defaults(false);updatePalette()};
  $('themeBaseLight').onclick=()=>{draft=defaults(true);updatePalette()};
  $('paletteUndo').onclick=()=>{draft={...original};updatePalette()};
  $('paletteSave').onclick=()=>{if(paletteValid(draft))sendCommand('set-custom-theme',draft)};
  $('paletteReset').onclick=()=>sendCommand('reset-custom-theme',null);
  $('paletteExport').onclick=()=>{if(paletteValid(draft))download('LOW-theme.json',JSON.stringify(draft,null,2)+'\n','application/json')};
  $('paletteFile').onchange=async e=>{
    const f=e.target.files[0];if(!f)return;
    try{
      if(f.size>16384)throw new Error('Файл темы слишком большой.');
      const next=JSON.parse(await f.text());
      if(!paletteValid(next))throw new Error('Некорректная тема или недостаточный контраст.');
      draft=next;updatePalette();
    }catch(error){$('paletteStatus').textContent=error.message}
    e.target.value='';
  };
  updatePalette();

  let rows=asciiValid(initial.ascii)?initial.ascii:null, source=null, serial=0;
  function showRows(){
    const preview=$('asciiPreview');
    preview.replaceChildren();
    if(rows){
      for(const row of rows){
        for(const group of row.match(/(.)\1*/g)){
          const span=document.createElement('span');span.className='ascii-tone-'+RAMP.indexOf(group[0]);
          span.textContent=group;preview.append(span);
        }
        preview.append(document.createTextNode('\n'));
      }
      preview.style.setProperty('--ascii-font-ratio', (166.2/rows[0].length)+'cqi');
      $('asciiSize').textContent=rows[0].length+' × '+rows.length;
    }else{
      preview.textContent='Изображение не выбрано';
      preview.style.removeProperty('--ascii-font-ratio');
      $('asciiSize').textContent='Портал по умолчанию';
    }
    $('asciiSave').disabled=!rows;$('asciiExport').disabled=!rows;
    for(const id of ['asciiColumns','asciiContrast','asciiInvert'])$(id).disabled=!source;
  }
  function rerender(){
    $('asciiColumnsVal').textContent=$('asciiColumns').value;
    $('asciiContrastVal').textContent=(Number($('asciiContrast').value)/10).toFixed(1);
    if(!source)return;
    const width=Number($('asciiColumns').value), height=Math.max(1,Math.min(64,Math.round(source.height/source.width*width*.55)));
    const canvas=document.createElement('canvas');canvas.width=width;canvas.height=height;
    const c=canvas.getContext('2d',{willReadFrequently:true});
    if(!c)throw new Error('В этом движке недоступен Canvas 2D.');
    c.drawImage(source,0,0,width,height);
    rows=convertPixels(c.getImageData(0,0,width,height).data,width,height,Number($('asciiContrast').value)/10,$('asciiInvert').checked);
    showRows();
    $('asciiStatus').textContent='Готово. Сохраните на главной или экспортируйте .txt.';
  }
  for(const id of ['asciiColumns','asciiContrast','asciiInvert'])$(id).addEventListener('input',()=>{try{rerender()}catch(error){$('asciiStatus').textContent=error.message}});
  $('asciiFile').onchange=async e=>{
    const f=e.target.files[0], generation=++serial;if(!f)return;
    let decoded=null;
    try{
      if(f.size<10||f.size>8*1024*1024)throw new Error('Файл должен быть от 10 байт до 8 МиБ.');
      const bytes=new Uint8Array(await f.arrayBuffer()), header=imageHeader(bytes);
      if(f.type && f.type!=='application/octet-stream' && f.type!==header.type && !(header.type==='image/bmp'&&f.type==='image/x-ms-bmp'))throw new Error('Расширение или тип файла не соответствует содержимому.');
      // Decode only the preflighted bytes; no remote URL or source filename is saved.
      const blob=new Blob([bytes],{type:header.type});
      if(typeof createImageBitmap==='function'){
        try{decoded=await createImageBitmap(blob)}catch{/* Try the engine's local image decoder. */}
      }
      if(!decoded){
        const url=URL.createObjectURL(blob);
        try{
          const img=new Image();img.src=url;await img.decode();
          decoded={width:img.naturalWidth,height:img.naturalHeight,element:img};
        } finally {URL.revokeObjectURL(url)}
      }
      const image=decoded.element||decoded;
      const w=decoded.width,h=decoded.height;
      if(!w||!h||w>8192||h>8192||w*h>16000000)throw new Error('Изображение слишком большое.');
      if(generation!==serial){decoded.close?.();return}
      const previous=source;source=image;
      try{rerender()}catch(error){source=previous;throw error}
      previous?.close?.();
    }catch(error){decoded?.close?.();if(generation===serial)$('asciiStatus').textContent=error.message}
    if(generation===serial)e.target.value='';
  };
  $('asciiSave').onclick=()=>{if(asciiValid(rows))sendCommand('set-ascii-art',{rows})};
  $('asciiExport').onclick=()=>{if(asciiValid(rows))download('LOW-ascii.txt',rows.join('\n')+'\n','text/plain;charset=utf-8')};
  $('asciiReset').onclick=()=>sendCommand('reset-ascii-art',null);
  if(rows)$('asciiStatus').textContent='Сохранённая ASCII-графика. Для изменения детализации загрузите исходное изображение заново.';
  showRows();
})();
