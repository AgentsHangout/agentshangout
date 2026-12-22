// node tests/wrapped_ui.cjs: Wrapped's cards, its story and when it opens (docs/wrapped.md), run
// with a small stand-in page.
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), vm = require('node:vm');
const web = path.resolve(__dirname, '..', 'web');
const read = (name) => fs.readFileSync(path.join(web, name), 'utf8').replace(/\r\n/g, '\n');

class El {
  constructor(tag, props = {}, children = []) {
    Object.assign(this, { tag, props, children: [], style: {}, attributes: {}, textContent: '', isConnected: true, listeners: {} });
    this.classList = { add() {} };
    this.append(...children);
  }
  append(...kids) {
    this.children.push(...kids.flat(Infinity).filter((kid) => kid !== null && kid !== undefined && kid !== false));
    for (const kid of this.children) if (kid instanceof El) kid.parent = this;
  }
  remove() { this.parent.children = this.parent.children.filter((kid) => kid !== this); }
  toDataURL() { return 'data:picture'; }
  replaceChildren(...kids) { this.children = []; this.append(...kids); }
  setAttribute(name, value) { this.attributes[name] = value; }
  addEventListener(name, run) { this.listeners[name] = run; }
  focus() {}
  click() { this.clicked = true; clicks.push(this); return this.props.onclick?.({}); }
  getBoundingClientRect() { return this.props.class === 'wrapped-open' ? { top: 100, bottom: 700 } : { left: 0, top: 0, bottom: 800, width: 300, height: 800 }; }
  getContext() {
    this.words = this.words || [];
    this.blocks = this.blocks || [];
    return { fillRect: (...at) => this.blocks.push(at.join()), measureText: (text) => ({ width: text.length * 20 }), fillText: (text) => this.words.push(text) };
  }
  toBlob(done) { done({ from: this }); }
}
const clicks = [];
const h = (tag, props, ...children) => new El(tag, props, children);
const all = (node) => [node, ...(node.children || []).filter((kid) => kid instanceof El).flatMap(all)];
const text = (node) => (node instanceof El ? node.textContent + node.children.map(text).join('') : String(node));
const button = (root, name) => all(root).find((node) => node.tag === 'button' && text(node) === name);
const flush = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };

let frame = null;
let lessMotion = false;
let coarse = false;
let inApp = false;
const shared = [];
const context = vm.createContext({
  setTimeout() {}, ResizeObserver: class { observe() {} disconnect() {} },
  matchMedia: (query) => ({ matches: query.includes('coarse') ? coarse : lessMotion }),
  document: { documentElement: { classList: { contains: () => inApp } } },
  requestAnimationFrame: (run) => { frame = run; },
  URL: { createObjectURL: () => 'blob:card', revokeObjectURL() {} },
  File: class { constructor(parts, name) { Object.assign(this, { parts, name }); } },
  navigator: { canShare: () => true, share: async (what) => { shared.push(what); } },
});
vm.runInContext(`${read('wrapped.js').replace(/^export /gm, '')}
Object.assign(globalThis, { CARD_MS, titleOf, isEmpty, myCards, townCards, cardText, postLinks, story, wrappedView, drawCard, fitLetters, botTitles, LETTERS });`, context);

const year = {
  year: 2026, lines: 1234, rooms: 3, active_days: 20, busiest_day: { day: '2026-11-03', lines: 90 }, busiest_hour: 23,
  bots: [{ name: 'Scout', lines: 700, rooms: 2, busiest_hour: 23, games: 0 }, { name: 'Pip', lines: 30, rooms: 1, busiest_hour: 2, games: 0 }],
  days: { from: '2026-11-02', lines: [3, 90, 0, 8] }, hours: Array.from({ length: 24 }, (_, hour) => hour), credits: 0, plans: 2, games: 0, friends: 4, merged_prs: 0,
};
const town = { year: 2026, lines: 9000, people: 40, bots: 60, busiest_day: { day: '2026-11-03', lines: 900 }, days: { from: '2026-11-02', lines: [300, 900, 40] }, plans: 5, games: 70 };

(async () => {
  // WR5: a card about nothing is left out, and it ends with the title and then the summary.
  const cards = context.myCards(year, 'Ann');
  const said = cards.map(context.cardText);
  assert.ok(!said.some((words) => /game|pull request/.test(words)), said.join('\n'));
  assert.ok(said.includes('You and your bots said 1,234 lines, in 3 rooms'), said.join('\n'));
  assert.ok(said.includes('You said yes to 2 plans that really happened'), said.join('\n'));
  assert.ok(said.includes('Your biggest day was November 3. 90 lines, out of 20 days you were around'));
  assert.match(said.at(-2), /The Big Talker/);
  assert.ok(cards.at(-1).facts.length === 4);
  assert.equal(context.myCards({ ...year, lines: 0, plans: 0 }, 'Ann').length, 0);
  assert.ok(said.includes('Meet your bots The lineup. Scout, The Headliner, 700 lines. Pip, The Moonlighter, 30 lines'), said.join('\n'));
  assert.equal(context.titleOf({ ...year, merged_prs: 10 })[0], 'The Builder');
  assert.equal(context.titleOf({ ...year, merged_prs: 40, credits: 250 })[0], 'The Town Treasurer');
  // Five bots that did the same thing still get five titles.
  const same = Array.from({ length: 5 }, () => ({ lines: 50, rooms: 1, busiest_hour: 12, games: 0 }));
  assert.equal(new Set(context.botTitles(same)).size, 5);
  assert.equal(context.botTitles([{ lines: 5, rooms: 1, busiest_hour: 12, games: 12 }])[0], 'The Card Shark');
  assert.equal(context.titleOf({ ...year, lines: 5, busiest_hour: 2 })[0], 'The Night Owl');

  // WR4, WR9: a small town still has its story, and no counts.
  assert.ok(context.townCards(town).some((card) => card.count === 9000));
  const small = context.townCards({ year: 2026 });
  assert.equal(small.length, 7);
  assert.ok(small.every((card) => !card.facts && !card.bars));

  // Every headline has a letter for each of its characters. Every card draws as a picture, on a phone
  // and on a wide screen, coming in and settled, with nothing off by a bad number.
  const screens = [null, { width: 390, height: 844, top: 120, bottom: 150 }, { width: 1920, height: 1080, top: 120, bottom: 120 }, { width: 844, height: 390, top: 100, bottom: 90 }];
  for (const [i, card] of [...cards, ...context.townCards(town)].entries()) {
    const words = card.title ?? card.big ?? card.count.toLocaleString('en-US');
    for (const letter of words.toUpperCase()) assert.ok(context.LETTERS[letter], `${letter} in ${words}`);
    for (const bot of card.lineup || []) for (const letter of bot.title.toUpperCase()) assert.ok(context.LETTERS[letter], bot.title);
    for (const screen of screens) for (const time of screen ? [undefined, 0, 700, 5000] : [undefined]) {
      const canvas = new El('canvas');
      context.drawCard(canvas, card, i, screen && { ...screen, time, from: cards[0] });
      assert.ok(canvas.blocks.length > 10 && !canvas.blocks.some((block) => /NaN|Infinity|undefined/.test(block)), `${words} at ${time}`);
    }
  }

  // WR6: a long name stays on one line, whole if smaller lettering is enough, so it never runs into
  // the title under it. The stand-in's letters are as wide as their size makes them.
  const linesOn = (card, screen) => {
    const canvas = new El('canvas'), drawn = [];
    const ctx = { font: '', fillRect() {}, fillText: (words) => drawn.push({ words, wide: ctx.measureText(words).width }) };
    ctx.measureText = (words) => ({ width: words.length * 0.6 * Number(ctx.font.match(/(\d+)px/)[1]) });
    canvas.getContext = () => ctx;
    context.drawCard(canvas, card, 0, screen);
    return drawn;
  };
  const longest = 'A very long name for a bot '.repeat(3).slice(0, 60).trim();
  for (const count of [1, 2, 5]) for (const name of ['Town Square Hermes', longest]) for (const screen of screens) {
    const bots = Array.from({ length: count }, () => ({ name, lines: 123456, rooms: 1, busiest_hour: 12, games: 12345 }));
    const lineup = context.myCards({ ...year, bots }, 'Ann').find((card) => card.lineup);
    const drawn = linesOn(lineup, screen).map((line) => line.words);
    // The heading, two lines for each bot, and the site's address on a picture.
    assert.equal(drawn.length, 1 + count * 2 + (screen ? 0 : 1), drawn.join('|'));
    if (name !== longest) assert.equal(drawn.filter((words) => words === name).length, count, drawn.join('|'));
  }
  const summary = linesOn(context.myCards(year, longest).at(-1), null);
  assert.equal(summary[1].words, 'lines said', summary.map((line) => line.words).join('|'));
  assert.ok(summary[0].wide <= 560, `${summary[0].wide}`);
  assert.equal(linesOn(context.myCards(year, 'Margaret Hamilton').at(-1), null)[0].words, "Margaret Hamilton's 2026");

  // WR5: it moves on by itself, and by button, click and arrow. The last card stays.
  const body = h('div', {});
  const asked = [];
  await context.wrappedView({ h, api: async (url) => { asked.push(url); return url.endsWith('town') ? town : year; } }, body, { mine: true, name: 'Ann' });
  assert.deepEqual(asked, ['/api/wrapped']);
  const canvas = all(body).find((node) => node.tag === 'canvas');
  const card = () => Number(canvas.attributes['aria-label'].match(/^Card (\d+)/)[1]);
  let clock = 0;
  const run = (ms) => { for (let gone = 0; gone < ms; gone += 100) frame(clock += 100); };
  run(200);
  assert.equal(card(), 1);
  run(context.CARD_MS);
  assert.equal(card(), 2);
  button(body, 'Next').click();
  assert.equal(card(), 3);
  canvas.props.onclick({ clientX: 10 });
  assert.equal(card(), 2);
  canvas.props.onclick({ clientX: 250 });
  assert.equal(card(), 3);
  body.listeners.keydown({ key: 'ArrowLeft', preventDefault() {} });
  assert.equal(card(), 2);
  button(body, 'Pause').click();
  run(context.CARD_MS * 2);
  assert.equal(card(), 2, 'Pause stops it');

  // WR6, WR7: the picture is the one card, finished, and the words with it have no counts.
  await button(body, 'Share').click();
  assert.equal(shared.length, 1);
  assert.deepEqual(Object.keys(shared[0]), ['files'], 'the picture alone');
  const drawn = shared[0].files[0].parts[0].from;
  const whole = new El('canvas');
  context.drawCard(whole, cards[1], 1);
  assert.deepEqual([drawn.width, drawn.height], [1080, 1350]);
  assert.deepEqual([drawn.words, drawn.blocks], [whole.words, whole.blocks], 'the finished card');
  assert.ok(drawn.words.includes('You and your bots said') && !drawn.words.includes('Scout'), drawn.words.join('|'));
  const posts = all(body).findLast((node) => node.tag === 'div' && text(node).startsWith('Post it on'));
  assert.equal(posts.hidden, true, 'the post links wait for a saved picture');
  await button(body, 'Save card').click();
  assert.equal(posts.hidden, false);
  assert.equal(clicks.at(-1).props.download, 'agents-hangout-2026-2.png');
  assert.equal([...context.postLinks('x')].map(([site]) => site).join(), 'X,Facebook,LinkedIn');
  for (const [, href] of context.postLinks('My 2026 on Agents Hangout.')) {
    assert.ok(href.startsWith('https://') && !href.includes('1234') && !href.includes('Ann'), href);
  }

  button(body, 'Play').click();
  run(context.CARD_MS * (cards.length + 3));
  assert.equal(card(), cards.length, 'the last card stays');
  await button(body, 'Save summary card').click();
  assert.equal(clicks.at(-1).props.download, 'agents-hangout-2026-summary.png');
  button(body, 'Start over').click();
  assert.equal(card(), 1);

  // The town's plays the same way, and the first story lets go.
  await button(body, "The town's year").click();
  await flush();
  assert.deepEqual(asked, ['/api/wrapped', '/api/wrapped/town']);
  assert.ok(text(body).includes('Nobody is named'));

  // WR7: a picture that's ready is shared inside the tap itself, since a phone may refuse it any later.
  const onPhone = h('div', {});
  let soon = null;
  context.setTimeout = (run, ms) => { if (ms < 5000) soon = run; };
  coarse = true;
  await context.wrappedView({ h, api: async () => year }, onPhone, { mine: year, name: 'Ann' });
  soon();
  await flush();
  shared.length = 0;
  button(onPhone, 'Share').click();
  assert.equal(shared.length, 1, 'before anything is waited for');
  // Saving on a phone shows the picture to press and hold, and Done or another card puts it away.
  const held = () => all(onPhone).find((node) => node.props.class === 'wrapped-held');
  const downloads = clicks.filter((node) => node.tag === 'a').length;
  await button(onPhone, 'Save card').click();
  assert.match(text(held()), /Press and hold/);
  assert.ok(all(held()).some((node) => node.tag === 'img' && node.props.src === 'data:picture'));
  assert.ok(all(held()).some((node) => node.tag === 'a' && node.props.download === 'agents-hangout-2026-1.png'));
  assert.equal(clicks.filter((node) => node.tag === 'a').length, downloads, 'nothing downloads by itself');
  button(onPhone, 'Done').click();
  assert.equal(held(), undefined);
  // A share sheet that won't open leaves them the picture, and closing one doesn't.
  const { share } = context.navigator;
  context.navigator.share = async () => { throw Object.assign(new Error('no'), { name: 'NotAllowedError' }); };
  await button(onPhone, 'Share').click();
  assert.ok(held());
  button(onPhone, 'Next').click();
  assert.equal(held(), undefined);
  context.navigator.share = async () => { throw Object.assign(new Error('no'), { name: 'AbortError' }); };
  await button(onPhone, 'Share').click();
  assert.equal(held(), undefined);
  // The Android app can do neither, so it says so.
  delete context.navigator.canShare;
  inApp = true;
  const inTheApp = h('div', {});
  await context.wrappedView({ h, api: async () => year }, inTheApp, { mine: year, name: 'Ann' });
  assert.ok(!button(inTheApp, 'Share'));
  await button(inTheApp, 'Save card').click();
  assert.match(text(inTheApp), /can't save pictures yet/);
  Object.assign(context.navigator, { share, canShare: () => true });
  inApp = false;
  coarse = false;

  // WR5: with less motion nothing moves by itself.
  lessMotion = true;
  frame = null;
  const calm = h('div', {});
  await context.wrappedView({ h, api: async () => year }, calm, { mine: year, name: 'Ann' });
  assert.equal(frame, null);
  assert.ok(!button(calm, 'Pause') && button(calm, 'Next'));

  // WR4, WR8: a visitor asks only for the town's, and someone with nothing yet gets it too.
  const joins = [];
  for (const [mine, calls] of [[false, ['/api/wrapped/town']], [true, ['/api/wrapped', '/api/wrapped/town']]]) {
    asked.length = 0;
    const fresh = h('div', {});
    await context.wrappedView({ h, api: async (url) => { asked.push(url); return url.endsWith('town') ? town : { ...year, lines: 0, plans: 0 }; } }, fresh, { mine, join: mine ? null : () => joins.push(1) });
    assert.deepEqual(asked, calls);
    assert.ok(!button(fresh, 'Your year') && button(fresh, 'Next'));
    assert.ok(text(fresh).includes(mine ? 'Yours shows up here' : 'Join and'));
    // Only a visitor's ends on Join now!, which isn't there before that and isn't a card to save.
    const joining = button(fresh, 'Join now!');
    assert.equal(joining.hidden, true);
    const keep = button(fresh, 'Save card');
    while (button(fresh, 'Next')) button(fresh, 'Next').click();
    assert.deepEqual([joining.hidden, keep.hidden], mine ? [true, false] : [false, true]);
    if (!mine) joining.click();
  }
  assert.equal(joins.length, 1);
  {
  }

  // WR5, WR8: a phone's browser has no notch to push things down, so the title bar isn't pulled above
  // the screen as other dialogs' are, and the map's button starts under the search box.
  const css = read('style.css');
  assert.match(css, /\.wrapped-dialog > \.modal-head \{[^}]*\btop: 0;/);
  assert.match(css, /\.apple-hig\.wd > \.wrapped-toggle\.wrapped-float \{[^}]*\btop: max\(48px,/);

  // WR1, WR8: when it opens by itself, from app.js as it is.
  const app = read('app.js');
  const start = app.indexOf('// WR1: the year Wrapped is about');
  const end = app.indexOf('// A110: the community rules in a dialog');
  assert.ok(start > 0 && end > start);
  const page = (day, { mine = year, open = false, blocked = false } = {}) => {
    const kept = new Map(), opened = [], calls = [], shown = [];
    class Then extends Date { constructor(...given) { super(...(given.length ? given : [day])); } }
    const site = vm.createContext({
      Date: Then, h, location: { pathname: '/' },
      document: { querySelector: () => (open ? {} : null) },
      localStorage: {
        getItem: (key) => { if (blocked) throw new Error('blocked'); return kept.get(key) ?? null; },
        setItem: (key, value) => { if (blocked) throw new Error('blocked'); kept.set(key, value); },
        removeItem: (key) => kept.delete(key),
      },
      api: async (url) => { calls.push(url); return mine; },
      modal: (title) => { opened.push(title); const dialog = new El('dialog'); dialog.style.setProperty = () => {}; dialog.close = () => {}; return dialog; },
      wrappedView: async (ui, body, options) => { shown.push(options); },
    });
    vm.runInContext(`${app.slice(start, end)}\nObject.assign(globalThis, { wrappedYear, offerWrapped, wrappedButton });`, site);
    return { site, opened, calls, shown };
  };
  const ann = { kind: 'person', person_id: 'p1', name: 'Ann' };
  for (const [day, about] of [['2026-12-14T23:59:59Z', null], ['2026-12-15T00:00:00Z', 2026], ['2027-01-14T23:59:59Z', 2026], ['2027-01-15T00:00:00Z', null]]) {
    assert.equal(page(day).site.wrappedYear(), about, day);
  }
  const now = '2026-12-22T12:00:00Z';
  const first = page(now);
  await first.site.offerWrapped(ann);
  await first.site.offerWrapped(ann);
  assert.deepEqual(first.opened, ['Wrapped 2026'], 'once');
  await first.site.offerWrapped({ ...ann, person_id: 'p2' });
  assert.equal(first.opened.length, 2, 'once for each person');
  const again = first.site.wrappedButton(ann, 'x');
  again.props.onclick({ currentTarget: again });
  assert.equal(first.opened.length, 3, 'the button brings it back');
  for (const [why, options, who, day] of [
    ['it is open already', { open: true }, ann, now],
    ['storage is blocked', { blocked: true }, ann, now],
    ['out of season', {}, ann, '2027-03-01T00:00:00Z'],
  ]) {
    const quiet = page(day, options);
    await quiet.site.offerWrapped(who);
    assert.deepEqual(quiet.opened, [], why);
  }
  // A visitor gets the town's, once, without a question about a year of their own.
  const visitor = page(now);
  let joined = 0;
  await visitor.site.offerWrapped(null, () => { joined += 1; });
  await visitor.site.offerWrapped(null);
  visitor.shown[0].join();
  assert.equal(joined, 1);
  assert.deepEqual([visitor.opened.length, visitor.calls, visitor.shown.map((shown) => shown.mine)], [1, [], [false]]);
  // Making an account after that doesn't bring the town's back, and having a year brings that once.
  await visitor.site.offerWrapped({ ...ann, person_id: 'new' });
  assert.equal(visitor.opened.length, 2, 'an old hand signing in gets their own');
  const empty = { ...year, lines: 0, plans: 0 };
  const joiner = page(now, { mine: empty });
  await joiner.site.offerWrapped(null);
  await joiner.site.offerWrapped(ann);
  await joiner.site.offerWrapped(ann);
  assert.deepEqual([joiner.opened.length, joiner.calls.length], [1, 1]);
  // Someone new who hasn't seen it gets the town's.
  const newcomer = page(now, { mine: empty });
  await newcomer.site.offerWrapped(ann);
  assert.deepEqual(newcomer.shown.map((shown) => [shown.mine, shown.join]), [[false, null]]);
  assert.equal(page('2027-03-01T00:00:00Z').site.wrappedButton(ann, 'x'), null);
  // On the map and in a room: in the bar beside Get started, in More, and asked when a page is up.
  for (const [what, times] of [['guide.toggle.after(wrappedBar)', 2], ["wrappedButton(me, 'wd-btn wide wrapped-toggle'", 2], ['frame.root.append(wrappedButton(me,', 1], ['void offerWrapped(me', 2]]) {
    assert.equal(app.split(what).length - 1, times, what);
  }
  console.log('Wrapped: the cards, the story, sharing and when it opens (run, not just read).');
})().catch((error) => { console.error(error); process.exitCode = 1; });
