// Test-only synthetic marker transport; not a password delivery API.
// Run these functions ONLY in an isolated top-level execution world.
// Marker and synthetic credential arguments only in this test fixture; never load it in production.
(() => {
  const marker = 'LOW-SYNTHETIC-MARKER-ONLY';
  let pending = null;

  function candidate(expectedOrigin, expectedUrl) {
    if (window !== window.top || !window.isSecureContext
        || location.protocol !== 'https:' || location.origin !== expectedOrigin
        || location.href !== expectedUrl || document.readyState !== 'complete') return null;
    const passwords = Array.from(document.querySelectorAll('input[type="password"]'));
    if (passwords.length !== 1) return null;
    const password = passwords[0];
    const form = password.form;
    if (!form || form.ownerDocument !== document || form.method !== 'post'
        || new URL(form.action, document.baseURI).origin !== expectedOrigin
        || (form.target && form.target.toLowerCase() !== '_self')
        || document.querySelector('base[target]')
        || form.querySelector('[formaction],[formtarget],[formmethod]')
        || Array.from(form.elements).some(e => e.hasAttribute('formaction')
          || e.hasAttribute('formtarget') || e.hasAttribute('formmethod'))) return null;
    const usernames = Array.from(form.elements).filter(e =>
      e instanceof HTMLInputElement && ['text', 'email'].includes(e.type));
    if (usernames.length !== 1) return null;
    const username = usernames[0];
    function visibleEmpty(e) {
      const style = getComputedStyle(e);
      const rect = e.getBoundingClientRect();
      return e.getRootNode() === document && e.isConnected && !e.disabled && !e.readOnly
        && !e.closest('[hidden],[inert]') && !e.value && style.display !== 'none'
        && style.visibility === 'visible' && Number(style.opacity) > 0
        && rect.width > 0 && rect.height > 0 && e.getClientRects().length > 0;
    }
    // Require explicit semantics; refuse sign-up/OTP/password-change guesses.
    if (username.autocomplete !== 'username' || password.autocomplete !== 'current-password'
        || !visibleEmpty(username) || !visibleEmpty(password)) return null;
    return {form, username, password};
  }
  // Test-only diagnostics: no DOM values, URL, nonce, credential, or marker
  // are returned. This reveals which exact gate disagrees on a native engine.
  globalThis.lowMarkerDiagnostics = (origin, href) => {
    const bool = x => Boolean(x);
    const passwords = Array.from(document.querySelectorAll('input[type="password"]'));
    const password = passwords.length === 1 ? passwords[0] : null;
    const form = password?.form ?? null;
    const usernames = form ? Array.from(form.elements).filter(e =>
      e instanceof HTMLInputElement && ['text', 'email'].includes(e.type)) : [];
    const username = usernames.length === 1 ? usernames[0] : null;
    function inspect(e) {
      if (!e) return {present:false};
      const style = getComputedStyle(e), rect = e.getBoundingClientRect();
      return {
        present:true, root:e.getRootNode() === document, connected:e.isConnected,
        enabled:!e.disabled, writable:!e.readOnly,
        notHiddenOrInert:!e.closest('[hidden],[inert]'), empty:!e.value,
        valueIsString:typeof e.value === 'string',
        display:style.display !== 'none', visible:style.visibility === 'visible',
        positiveOpacity:Number(style.opacity) > 0,
        width:rect.width > 0, height:rect.height > 0, rects:e.getClientRects().length > 0
      };
    }
    const value = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
    return {
      eligible:bool(candidate(origin, href)),
      top:window === window.top, secure:bool(window.isSecureContext),
      https:location.protocol === 'https:', originMatches:location.origin === origin,
      urlMatches:location.href === href, complete:document.readyState === 'complete',
      documentVisible:document.visibilityState === 'visible',
      viewportWidth:innerWidth > 0, viewportHeight:innerHeight > 0,
      onePassword:passwords.length === 1, form:bool(form),
      formOwner:bool(form && form.ownerDocument === document),
      post:bool(form && form.method === 'post'),
      formAction:bool(form && new URL(form.action, document.baseURI).origin === origin),
      target:bool(form && (!form.target || form.target.toLowerCase() === '_self')),
      noBaseTarget:!document.querySelector('base[target]'),
      noFormOverride:bool(form && !form.querySelector('[formaction],[formtarget],[formmethod]')),
      noExternalOverride:bool(form && !Array.from(form.elements).some(e =>
        e.hasAttribute('formaction') || e.hasAttribute('formtarget') || e.hasAttribute('formmethod'))),
      oneUsername:usernames.length === 1,
      usernameAutocomplete:bool(username && username.autocomplete === 'username'),
      passwordAutocomplete:bool(password && password.autocomplete === 'current-password'),
      getter:typeof value?.get === 'function', setter:typeof value?.set === 'function',
      username:inspect(username), password:inspect(password)
    };
  };
  addEventListener('pagehide', () => { pending = null; });
  globalThis.lowMarkerProbe = (origin, href, nonce) => {
    pending = null;
    if (typeof nonce !== 'string' || !/^[0-9a-f]{32}$/.test(nonce)) return false;
    const refs = candidate(origin, href);
    if (!refs) return false;
    pending = {origin, href, nonce, refs, expires: performance.now()+15000};
    return true;
  };
  function consume(origin, href, nonce) {
    const attempt = pending;
    pending = null;
    if (!attempt || attempt.origin !== origin || attempt.href !== href
        || attempt.nonce !== nonce || performance.now() >= attempt.expires) return null;
    const current = candidate(origin, href);
    if (!current || Object.keys(current).some(key => current[key] !== attempt.refs[key])) return null;
    return current;
  }
  function fill(current, username, password) {
    if (!current) return false;
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    setter.call(current.username, username);
    setter.call(current.password, password);
    return true;
  }
  globalThis.lowMarkerConfirm = (origin, href, nonce) =>
    fill(consume(origin, href, nonce), marker, marker);

  // Research only: values are provided as typed arguments from the native
  // test adapter (never interpolated into script source). The Rust fixture
  // is the only caller and only supplies two fixed synthetic strings.
  globalThis.lowSyntheticCredentialConfirm = (origin, href, nonce, username, password) => {
    const current = consume(origin, href, nonce);
    if (typeof username !== 'string' || typeof password !== 'string'
        || username.length > 512 || password.length === 0 || password.length > 1024) return false;
    // Do not dispatch input/change events, click, submit or return field values.
    return fill(current, username, password);
  };
})();
