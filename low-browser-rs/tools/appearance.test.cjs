const test = require('node:test');
const assert = require('node:assert/strict');
const a = require('../assets/appearance.js');

test('both themes pass and reject arbitrary values, contrast, unknown keys', () => {
  for (const light of [false,true]) assert.equal(a.paletteValid(a.defaults(light)),true);
  const base=a.defaults(false);
  for (const text of ['#fff','#gggggg','#222222','#ffffff;url(x)','<img>']) {
    assert.equal(a.paletteValid({...base,text}),false);
  }
  assert.equal(a.paletteValid({...base,border:base.background}),false);
  assert.equal(a.paletteValid({...base,accent:'#111111'}),false);
  assert.equal(a.paletteValid({...base,css:'body{}'}),false);
  assert.equal(a.paletteValid({...base,version:2}),false);
  const p={...base,accent:'#aaffcc'};assert.equal(a.paletteValid(p),true);
  assert.deepEqual(JSON.parse(JSON.stringify(p)),p);
});

test('16 neutral levels, inversion, contrast and transparency', () => {
  const width=16, rgba=new Uint8ClampedArray(width*4);
  for(let i=0;i<width;i++)rgba.set([i*17,i*17,i*17,255],i*4);
  const rows=a.convertPixels(rgba,width,1,1,false);
  assert.deepEqual(rows,[a.RAMP]);assert.equal(a.asciiValid(rows),true);
  assert.deepEqual(a.convertPixels(rgba,width,1,1,true),[[...a.RAMP].reverse().join('')]);
  const high=a.convertPixels(rgba,width,1,2,false)[0];
  assert.equal(high[0],' ');assert.equal(high[15],'@');
  rgba[63]=0;
  assert.equal(a.convertPixels(rgba,width,1,1,false)[0][15],' ');
  assert.throws(()=>a.convertPixels(rgba,width,1,3,false));
  assert.equal(a.asciiValid(['<script>1234']),false);
  assert.equal(a.asciiValid(['@'.repeat(97)]),false);
  assert.equal(a.asciiValid(['@'.repeat(16),'@'.repeat(15)]),false);
  assert.equal(a.asciiValid(Array(65).fill('@'.repeat(16))),false);
});

test('preflight recognizes local image signatures and rejects unsupported or huge dimensions', () => {
  const png=Buffer.alloc(24);png[0]=137;png.write('PNG\r\n\x1a\n',1,'binary');png.write('IHDR',12);png.writeUInt32BE(200,16);png.writeUInt32BE(100,20);
  assert.deepEqual(a.imageHeader(png),{type:'image/png',width:200,height:100});
  png.writeUInt32BE(8192,16);png.writeUInt32BE(8192,20);
  assert.throws(()=>a.imageHeader(png));
  const gif=Buffer.alloc(10);gif.write('GIF89a');gif.writeUInt16LE(120,6);gif.writeUInt16LE(80,8);
  assert.deepEqual(a.imageHeader(gif),{type:'image/gif',width:120,height:80});
  const bmp=Buffer.alloc(26);bmp.write('BM');bmp.writeUInt32LE(40,14);bmp.writeInt32LE(120,18);bmp.writeInt32LE(-80,22);
  assert.deepEqual(a.imageHeader(bmp),{type:'image/bmp',width:120,height:80});
  const webp=Buffer.alloc(30);webp.write('RIFF');webp.write('WEBP',8);webp.write('VP8X',12);webp.writeUIntLE(119,24,3);webp.writeUIntLE(79,27,3);
  assert.deepEqual(a.imageHeader(webp),{type:'image/webp',width:120,height:80});
  const jpg=Buffer.from([0xff,0xd8,0xff,0xc0,0x00,0x08,0x08,0,80,0,120,0]);
  assert.deepEqual(a.imageHeader(jpg),{type:'image/jpeg',width:120,height:80});
  assert.throws(()=>a.imageHeader(Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"></svg>')));
  assert.throws(()=>a.imageHeader(Buffer.from([0xff,0xd8,0xff,0xc0,0xff,0xff])));
});
