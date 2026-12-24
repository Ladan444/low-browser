// Test-only synthetic marker transport; not a password delivery API.
// Run these functions ONLY in an isolated top-level execution world.
// They deliberately accept no username/password argument.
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
  addEventListener('pagehide', () => { pending = null; });
  globalThis.lowMarkerProbe = (origin, href, nonce) => {
    pending = null;
    if (typeof nonce !== 'string' || !/^[0-9a-f]{32}$/.test(nonce)) return false;
    const refs = candidate(origin, href);
    if (!refs) return false;
    pending = {origin, href, nonce, refs, expires: performance.now()+15000};
    return true;
  };
  globalThis.lowMarkerConfirm = (origin, href, nonce) => {
    const attempt = pending;
    pending = null;
    if (!attempt || attempt.origin !== origin || attempt.href !== href
        || attempt.nonce !== nonce || performance.now() >= attempt.expires) return false;
    const current = candidate(origin, href);
    if (!current || Object.keys(current).some(key => current[key] !== attempt.refs[key])) return false;
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    // Fixed test marker only; no events, no click, no submit, no credential string.
    setter.call(current.username, marker);
    setter.call(current.password, marker);
    return true;
  };
})();
