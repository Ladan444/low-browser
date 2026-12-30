// Optional real Chromium test. Run with installed Playwright and
// LOW_TEST_CHROMIUM=/absolute/path/to/chromium node --test tools/settings-easter-browser.test.cjs
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {pathToFileURL} = require('node:url');
const root = path.join(__dirname,'..');
const read = p => fs.readFileSync(path.join(root,p),'utf8');

test('actual chrome Settings button and modal: test-only trigger wiring',async()=>{
  const {chromium}=require('playwright');
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),'low-easter-synthetic-'));
  let browser;
  try {
    const production=read('assets/chrome.html').replace('/*LOW_THEME*/',read('assets/theme.css'));
    // Prove production remains unwired: no module, fixture or dialog IDs.
    assert.doesNotMatch(production,/LowSettingsEasterTrigger|test-easter-dialog|settings-easter-trigger\.js/);
    const html=production.replace('</body>',`<script>${read('assets/settings-easter-trigger.js')}</script><script>${read('tools/fixtures/settings-easter-test-only.js')}</script></body>`);
    const file=path.join(temp,'fixture.html');fs.writeFileSync(file,html);
    browser=await chromium.launch({executablePath:process.env.LOW_TEST_CHROMIUM||undefined,headless:true,args:['--no-sandbox','--disable-gpu','--disable-dev-shm-usage']});
    const page=await browser.newPage({viewport:{width:1100,height:760}});
    const errors=[],requests=[];
    page.on('pageerror',e=>errors.push(String(e)));page.on('request',r=>{if(!r.url().startsWith('file:')&&!r.url().startsWith('data:'))requests.push(r.url());});
    await page.addInitScript(()=>{window.sent=[];window.ipc={postMessage:s=>window.sent.push(JSON.parse(s))};});
    await page.goto(pathToFileURL(file).href);await page.waitForFunction(()=>!!window.testEasterBinding);
    const settings=page.locator('#settings'), dialog=page.locator('#test-easter-dialog');
    const click=async(time)=>{await page.evaluate(t=>{window.testEasterTime=t;},time);await settings.click();};
    const opened=()=>page.evaluate(()=>window.testEasterOpens);
    const normalOpens=()=>page.evaluate(()=>window.sent.filter(m=>m.cmd==='open'&&m.value==='low://settings').length);
    const reset=()=>page.evaluate(()=>window.testEasterBinding.reset());
    for(let i=0;i<9;i++)await click(i*1000);
    assert.equal(await dialog.isVisible(),false);assert.equal(await normalOpens(),9);
    await click(15000);assert.equal(await dialog.isVisible(),true);assert.equal(await opened(),1);assert.equal(await normalOpens(),9);
    assert.equal(await page.locator('#test-easter-close').evaluate(e=>e===document.activeElement),true);
    assert.equal(await dialog.locator('img').evaluate(e=>e.complete&&e.naturalWidth===96),true);
    // Underlying programmatic activation cannot open another modal.
    await settings.evaluate(e=>e.click());assert.equal(await opened(),1);
    await page.keyboard.press('Escape');await dialog.waitFor({state:'hidden'});
    await page.waitForFunction(()=>document.activeElement.id==='settings');
    // Other shell controls interrupt the sequence; untrusted synthetic click does too.
    for(let i=0;i<9;i++)await click(20000+i*100);await page.locator('#home').click();await click(21000);assert.equal(await opened(),1);
    await reset();for(let i=0;i<9;i++)await click(22000+i*100);await settings.evaluate(e=>e.click());await click(23000);assert.equal(await opened(),1);
    // The tenth click one millisecond after expiry begins a fresh attempt, not a modal.
    await reset();for(let i=0;i<9;i++)await click(30000+i*1000);await click(45001);assert.equal(await opened(),1);
    for(let i=0;i<9;i++)await click(45100+i*100);assert.equal(await opened(),2);assert.equal(await dialog.isVisible(),true);
    await page.locator('#test-easter-close').click();await dialog.waitFor({state:'hidden'});await page.waitForFunction(()=>document.activeElement.id==='settings');
    await reset();for(let i=0;i<10;i++)await settings.evaluate(e=>e.click());assert.equal(await opened(),2);
    assert.deepEqual(errors,[]);assert.deepEqual(requests,[]);
  } finally {if(browser)await browser.close();fs.rmSync(temp,{recursive:true,force:true});}
});
