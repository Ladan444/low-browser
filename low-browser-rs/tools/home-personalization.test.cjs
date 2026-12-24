const test = require('node:test');
const assert = require('node:assert/strict');
const home = require('../assets/home-personalization.js');

test('local hour boundaries, generic and named greeting', () => {
  for (const [hour, expected] of [
    [0, 'Добрый вечер'], [4, 'Добрый вечер'], [5, 'Доброе утро'],
    [11, 'Доброе утро'], [12, 'Добрый день'], [17, 'Добрый день'],
    [18, 'Добрый вечер'], [23, 'Добрый вечер']
  ]) {
    assert.equal(home.greetingForHour(hour, ''), expected);
    assert.equal(home.greetingForHour(hour, 'work'), expected + ', work');
  }
});

test('developer signature changes by local calendar day, including month/year boundaries', () => {
  const prior = home.developerLine(2026, 11, 31);
  assert.notEqual(prior, home.developerLine(2027, 0, 1));
  assert.equal(prior, home.developerLine(2026, 11, 31));
  assert.notEqual(home.developerLine(2026, 1, 28), home.developerLine(2026, 2, 1));
  const week = Array.from({length: 7}, (_, i) => home.developerLine(2026, 11, 1+i));
  assert.equal(new Set(week).size, 7);
});

function fixture(profile, hasRealBookmark, signaturePresent = true) {
  function element() {
    return {
      hidden: true, textContent: '', attributes: {}, handlers: {},
      set innerHTML(_) { throw Error('Must render with textContent, not innerHTML'); },
      setAttribute(name, val) { this.attributes[name] = val; },
      addEventListener(name, fn) { this.handlers[name] = fn; }
    };
  }
  const row = element(), greeting = element(), toggle = element();
  const signature = signaturePresent ? element() : null;
  greeting.hidden = false;
  row.dataset = {profile};
  const nodes = {
    'home-greeting-row': row, 'home-greeting': greeting,
    'home-greeting-toggle': toggle, 'home-dev-signature': signature
  };
  return {
    doc: {
      getElementById(id) { return nodes[id] || null; },
      querySelector(selector) {
        assert.equal(selector, '#home-bookmarks .list a[href]');
        return hasRealBookmark ? {} : null;
      }
    },
    row, greeting, toggle, signature
  };
}

test('escaped label is treated as text, toggle is reversible and scope is page local', () => {
  const value = '"><script>alert(1)</script>';
  const f = fixture(value, true);
  home.render(f.doc, new Date(2026, 11, 24, 8));
  assert.equal(f.row.hidden, false);
  assert.equal(f.greeting.textContent, 'Доброе утро, ' + value);
  assert.equal(f.signature.hidden, false);
  assert.match(f.signature.textContent, /^LOW \/ DEV · /);
  f.toggle.handlers.click();
  assert.equal(f.greeting.hidden, true);
  assert.equal(f.toggle.attributes['aria-expanded'], 'false');
  f.toggle.handlers.click();
  assert.equal(f.greeting.hidden, false);
  assert.equal(f.toggle.attributes['aria-expanded'], 'true');
});

test('empty or invalid-only bookmarks do not obtain a developer line', () => {
  const empty = fixture('', false, false);
  home.render(empty.doc, new Date(2026, 11, 24, 12));
  assert.equal(empty.greeting.textContent, 'Добрый день');
  const invalidOnly = fixture('', false);
  home.render(invalidOnly.doc, new Date(2026, 11, 24, 18));
  assert.equal(invalidOnly.signature.hidden, true);
  assert.equal(invalidOnly.signature.textContent, '');
});
