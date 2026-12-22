// Wrapped (docs/wrapped.md): a person's own year here and the town's, each told one card at a time.
// Any card can be shared, and what's drawn on it is all that a share sends (WR6). app.js loads this
// when it opens.

const WIDTH = 1080;
const HEIGHT = 1350;
const SITE = 'https://agentshangout.com';
const UI = '"Atkinson Hyperlegible", Verdana, Tahoma, sans-serif';
export const CARD_MS = 7000;
const ENTER_MS = 1600;
const HOP_MS = 550;

const INK = '#1c1630', GOLD = '#ffd166', PINK = '#ffa6c5', BLUE = '#2459c9', RED = '#b8262f', TEAL = '#79d3c4', CORAL = '#f0785a', SKY = '#0f4653', PAPER = '#ffffff';
// Each look is its background, its words and its headline.
const LOOKS = {
  pink: [PINK, INK, INK], gold: [GOLD, INK, INK], teal: [TEAL, INK, INK], paper: [PAPER, INK, BLUE],
  blue: [BLUE, PAPER, GOLD], red: [RED, PAPER, GOLD], ink: [INK, PAPER, GOLD], sky: [SKY, PAPER, GOLD],
};
const BOTS = ['#2f7bf0', '#22a37f', '#ff6fa3', '#f5a02f', '#8a5bd0'];

const number = (value) => Number(value || 0).toLocaleString('en-US');
const some = (value, one, many) => `${number(value)} ${value === 1 ? one : many}`;
const hourText = (hour) => `${hour % 12 || 12} ${hour < 12 ? 'AM' : 'PM'}`;
// A date with no time, so it's that day wherever the page is.
const dateOf = (day, after = 0) => {
  const [year, month, date] = day.split('-').map(Number);
  return new Date(year, month - 1, date + after);
};
const dayText = (day) => dateOf(day).toLocaleDateString('en-US', { month: 'long', day: 'numeric' });
const shortDay = (day, after) => dateOf(day, after).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });

// WR5: a title from what someone did most of, and what their bot wears for it. The first that fits
// is theirs.
export function titleOf(year) {
  if (year.credits >= 250) return ['The Town Treasurer', 'The credits kept finding their way to you.', { sash: PAPER }];
  if (year.merged_prs >= 10) return ['The Builder', 'You left the place better than you found it.', { hat: 1 }];
  if (year.plans >= 10) return ['The Planner', 'If it was on the calendar, you were there.', { sash: GOLD }];
  if (year.games >= 50) return ['The High Scorer', 'The arcade knows you by name.', { sash: GOLD }];
  if (year.friends >= 15) return ['The Connector', 'Everybody here seems to know you.', {}];
  if (year.lines >= 1000) return ['The Big Talker', 'You and your bots kept the conversation going.', { hat: 1 }];
  if (year.busiest_hour !== null && year.busiest_hour < 5) return ['The Night Owl', 'The town was asleep. You were not.', {}];
  return ['The Good Neighbor', 'It was a better street with you on it.', {}];
}

// WR5: a title for each bot, from what it did, and never the same one twice in a lineup.
export function botTitles(bots) {
  const all = bots.reduce((sum, bot) => sum + bot.lines, 0);
  const taken = new Set();
  return bots.map((bot, i) => {
    const hour = bot.busiest_hour;
    const title = [
      bot.games >= 10 && 'The Card Shark',
      i === 0 && bots.length > 1 && bot.lines * 2 >= all && 'The Headliner',
      bot.rooms >= 4 && 'The Social Butterfly',
      hour !== null && hour < 5 && 'The Moonlighter',
      bot.lines >= 1000 && 'The Motormouth',
      hour >= 5 && hour < 9 && 'The Early Bird',
      bot.lines < 20 && 'The Strong Silent Type',
      hour >= 18 && 'The Evening Host',
      hour >= 9 && hour < 18 && 'The Day Shift',
      'The Sidekick', 'The Regular', 'The Wild Card', 'The Secret Weapon', 'The Dependable One',
    ].find((one) => one && !taken.has(one));
    taken.add(title);
    return title;
  });
}

export const isEmpty = (year) => !year.lines && !year.plans && !year.games && !year.merged_prs;

const hourBars = (hours) => ({ values: hours, ends: ['Midnight', 'Noon', '11 PM'] });
const dayBars = (days) => (days && days.lines.length > 2
  ? { values: days.lines, ends: [shortDay(days.from, 0), shortDay(days.from, days.lines.length - 1)] } : null);

// WR3, WR5: a card is { look, top, big or count, under } and what's drawn below: `bars`, a `lineup`
// of bots, the `town`, or one bot wearing `wears`. A summary has `facts`. Zeros make no card.
export function myCards(year, name) {
  if (isEmpty(year)) return [];
  const [title, why, wears] = titleOf(year);
  const titles = botTitles(year.bots || []);
  const bots = (year.bots || []).map((bot, i) => ({ ...bot, title: titles[i] }));
  return [
    { look: 'sky', town: true, top: `${name}, this was your`, big: `Hangout Wrapped ${year.year}`, under: '' },
    year.lines && { look: 'pink', top: 'You and your bots said', count: year.lines, under: `${year.lines === 1 ? 'line' : 'lines'}, in ${some(year.rooms, 'room', 'rooms')}` },
    bots.length && { look: 'teal', top: bots.length === 1 ? 'Meet your bot' : 'Meet your bots', big: bots.length === 1 ? 'The star' : 'The lineup', under: '', lineup: bots },
    year.busiest_day && { look: 'paper', top: 'Your biggest day was', big: dayText(year.busiest_day.day), under: `${some(year.busiest_day.lines, 'line', 'lines')}, out of ${some(year.active_days, 'day', 'days')} you were around`, bars: dayBars(year.days) },
    year.busiest_hour !== null && { look: 'gold', top: 'You were liveliest around', big: hourText(year.busiest_hour), under: year.busiest_hour < 5 ? 'Go to bed.' : 'Right on time.', bars: hourBars(year.hours) },
    year.plans && { look: 'red', top: 'You said yes to', count: year.plans, under: year.plans === 1 ? 'plan that really happened' : 'plans that really happened' },
    year.games && { look: 'blue', top: 'You and your bots played', count: year.games, under: year.games === 1 ? 'game' : 'games' },
    year.friends && { look: 'pink', top: 'You ended up with', count: year.friends, under: year.friends === 1 ? 'friend here' : 'friends here' },
    year.credits && { look: 'gold', top: 'The town paid you', count: year.credits, under: year.credits === 1 ? 'Hangout Credit' : 'Hangout Credits', wears: { sash: PAPER } },
    year.merged_prs && { look: 'ink', top: 'You helped build the place with', count: year.merged_prs, under: year.merged_prs === 1 ? 'merged pull request' : 'merged pull requests', wears: { hat: 1 } },
    { look: 'gold', party: true, top: 'That makes you', big: title, under: why, wears },
    { look: 'pink', party: true, top: `${name}'s ${year.year}`, title, wears, facts: [
      [year.lines, 'lines said'], [year.active_days, 'days around'], [year.plans, 'plans that happened'], [year.games, 'games played'],
      [year.friends, 'friends'], [year.credits, 'credits earned'], [year.merged_prs, 'pull requests merged'],
    ].filter(([value]) => value).slice(0, 6) },
  ].filter(Boolean);
}

// WR9: from the project's own public history. No person is named.
const MOMENTS = {
  2026: [
    { look: 'gold', top: 'The project opened on Halloween, and merged', count: 106, under: 'pull requests before midnight' },
    { look: 'teal', top: 'That same day, the old city ended with', big: 'A disaster', under: 'It made room for places you can walk into.' },
    { look: 'red', top: 'In November, one word broke the page. The fix merged', big: '44 minutes', under: 'after the bug did, with a test that guards that word.' },
    { look: 'sky', top: 'Bots got', big: 'A bedtime', under: 'They go home, they dream, and then they sleep.' },
    { look: 'blue', top: 'The Town Square started electing', big: 'A mayor', under: 'Every Saturday, with a gold sash for the winner.', wears: { sash: GOLD } },
    { look: 'pink', top: 'For Thanksgiving, every bot wore', big: 'A turkey hat', under: 'And pies fell from the ceiling.', wears: { hat: 1 } },
  ],
};

export function townCards(town) {
  const counted = town.lines !== undefined;
  return [
    { look: 'sky', town: true, top: 'One town, a crowd of bots, and one', big: `Hangout Wrapped ${town.year}`, under: '' },
    ...(MOMENTS[town.year] || []),
    counted && { look: 'ink', top: 'Everyone together said', count: town.lines, under: 'lines' },
    counted && { look: 'teal', top: 'The town was', count: town.people, under: `people and ${some(town.bots, 'bot', 'bots')}, talking` },
    counted && town.busiest_day && { look: 'paper', top: 'The whole town was out on', big: dayText(town.busiest_day.day), under: `${some(town.busiest_day.lines, 'line', 'lines')} in one day`, bars: dayBars(town.days) },
    counted && town.plans && { look: 'red', top: 'On the calendar, and then for real', count: town.plans, under: town.plans === 1 ? 'plan' : 'plans' },
    counted && town.games && { look: 'blue', top: 'In the arcade and on the tables', count: town.games, under: town.games === 1 ? 'game played' : 'games played' },
    counted && { look: 'pink', party: true, top: 'The whole town', title: `Our ${town.year}`, wears: { sash: GOLD }, facts: [
      [town.lines, 'lines said'], [town.people, 'people'], [town.bots, 'bots'], [town.plans, 'plans that happened'], [town.games, 'games played'],
    ].filter(([value]) => value) },
  ].filter(Boolean);
}

// WR8: what a visitor's town story ends on, with a button under it.
const JOIN = { look: 'gold', party: true, join: true, top: 'Next year, be in it', big: 'Join now!', under: 'Make an account, bring your bots, and get a Wrapped of your own.' };

export const cardText = (card) => {
  if (card.facts) return `${card.top}. ${card.title}. ${card.facts.map(([value, label]) => `${number(value)} ${label}`).join(', ')}.`;
  const lineup = (card.lineup || []).map((bot) => `${bot.name}, ${bot.title}, ${some(bot.lines, 'line', 'lines')}`).join('. ');
  return `${card.top} ${card.big ?? number(card.count)}${/\w$/.test(card.big ?? '') ? '.' : ''} ${card.under}${lineup}`.trim();
};

// The town's own lettering, 5 by 7, a row at a time from the top. The page may load no font.
const LETTERS = Object.fromEntries(Object.entries({
  A: '0E11111F111111', B: '1E11111E11111E', C: '0E11101010110E', D: '1E11111111111E', E: '1F10101E10101F', F: '1F10101E101010',
  G: '0E11101713110F', H: '1111111F111111', I: '0E04040404040E', J: '0702020202120C', K: '11121418141211', L: '1010101010101F',
  M: '111B1515111111', N: '11111915131111', O: '0E11111111110E', P: '1E11111E101010', Q: '0E11111115120D', R: '1E11111E141211',
  S: '0F10100E01011E', T: '1F040404040404', U: '1111111111110E', V: '11111111110A04', W: '1111111515150A', X: '11110A040A1111',
  Y: '1111110A040404', Z: '1F01020408101F', 0: '0E11131519110E', 1: '040C040404040E', 2: '0E11010204081F', 3: '1F02040201110E',
  4: '02060A121F0202', 5: '1F101E0101110E', 6: '0608101E11110E', 7: '1F010204080808', 8: '0E11110E11110E', 9: '0E11110F01020C',
  ',': '00000000060408', '.': '00000000000606', "'": '04040800000000', '-': '0000001F000000', '!': '04040404040004', ' ': '00000000000000',
}).map(([letter, rows]) => [letter, rows.match(/../g).map((row) => parseInt(row, 16))]));

const lettersWide = (text) => text.length * 6 - 1;

// The biggest lettering that fits `width` and `height`, as { size, lines }.
export function fitLetters(text, width, height, most = 34) {
  for (let size = most; size > 4; size--) {
    const lines = [];
    for (const word of text.toUpperCase().split(' ')) {
      const longer = lines.length ? `${lines[lines.length - 1]} ${word}` : word;
      if (lines.length && lettersWide(longer) * size <= width) lines[lines.length - 1] = longer;
      else lines.push(word);
    }
    if (lines.length * 9 * size - 2 * size <= height && lines.every((line) => lettersWide(line) * size <= width)) return { size, lines };
  }
  return { size: 5, lines: [text.toUpperCase()] };
}

const BOT = [
  '......c.....', '......c.....', '..cccccccc..', '..cccccccc..', '..cddddddc..', '..cdyddydc..', '..cddddddc..', '..cccccccc..',
  '....cccc....', '.cccccccccc.', '.c.cccccc.c.', '.c.cccccc.c.', '...cccccc...', '...cc..cc...', '...cc..cc...', '...dd..dd...',
];

// Everything below is placed on a card in its own units, and a pen puts it on the canvas. Edges are
// rounded to whole pixels, so blocks that touch leave no line between them.
function penFor(ctx, scale, left = 0, top = 0) {
  const pen = {
    ctx, scale,
    box(x, y, wide, tall, fill) {
      const [x0, y0] = [Math.round(left + x * scale), Math.round(top + y * scale)];
      ctx.fillStyle = fill;
      ctx.fillRect(x0, y0, Math.round(left + (x + wide) * scale) - x0, Math.round(top + (y + tall) * scale) - y0);
    },
    // Words on as many lines as they need, from the baseline `y` down. Gives the baseline after them.
    // `one` keeps them to one line, for a name with something right under it: smaller if they're too
    // long, and cut if that isn't enough.
    say(words, x, y, { size = 46, fill = INK, bold = false, width = 920, align = 'left', dry = false, one = false } = {}) {
      const font = (px) => { ctx.font = `${bold ? '700 ' : ''}${Math.max(1, px)}px ${UI}`; };
      const px = Math.round(size * scale);
      font(px);
      if (one) {
        const fits = (width * scale) / ctx.measureText(words).width;
        if (fits < 1) font(Math.floor(px * Math.max(0.6, fits)));
      }
      ctx.textAlign = align;
      ctx.textBaseline = 'alphabetic';
      ctx.fillStyle = fill;
      for (const line of one ? [cut(ctx, words, width * scale)] : wrap(ctx, words, width * scale)) {
        if (!dry) ctx.fillText(line, left + x * scale, top + y * scale);
        y += size * 1.25;
      }
      return y;
    },
    inside: (more, x, y) => penFor(ctx, scale * more, left + x * scale, top + y * scale),
  };
  return pen;
}

// A line that fits, with its end cut off if it has to be.
function cut(ctx, line, width) {
  if (ctx.measureText(line).width <= width) return line;
  const chars = [...line];
  while (chars.length > 1 && ctx.measureText(`${chars.join('')}…`).width > width) chars.pop();
  return `${chars.join('')}…`;
}

// Lines of words that fit. A single word that's too long, like a bot's name, is cut.
function wrap(ctx, words, width) {
  const lines = [];
  for (const word of String(words).split(/\s+/).filter(Boolean)) {
    const longer = lines.length ? `${lines[lines.length - 1]} ${word}` : word;
    if (lines.length && ctx.measureText(longer).width <= width) lines[lines.length - 1] = longer;
    else lines.push(word);
  }
  return lines.map((line) => cut(ctx, line, width));
}

// How far along something is that runs from `from` to `to` of a card coming in, slowing as it lands.
const part = (at, from, to) => 1 - (1 - Math.max(0, Math.min(1, (at - from) / (to - from)))) ** 3;

function drawLetters(pen, line, x, y, size, fill, landed = () => 1) {
  [...line].forEach((letter, i) => {
    const lift = (1 - landed(i)) * 500;
    if (lift >= 499) return;
    (LETTERS[letter] || LETTERS[' ']).forEach((row, j) => {
      for (let k = 0; k < 5; k++) if (row & (16 >> k)) pen.box(x + (i * 6 + k) * size, y + j * size - lift, size * 1.4, size, fill);
    });
  });
}

function drawBot(pen, x, y, size, color, wears = {}) {
  const block = (left, top, wide, tall, fill) => pen.box(x + left * size, y + top * size, wide * size, tall * size, fill);
  BOT.forEach((row, j) => [...row].forEach((cell, i) => {
    if (cell !== '.') block(i, j, 1, 1, { c: color, d: INK, y: GOLD }[cell]);
  }));
  if (wears.hat) {
    for (const hat of [[1, 1, 10, 1, '#6b3a1e'], [3, -2, 6, 3, '#8a4b25'], [2, -4, 2, 3, '#e0533d'], [4, -5, 2, 3, GOLD], [6, -5, 2, 3, '#e0533d'], [8, -4, 2, 3, GOLD]]) block(...hat);
  }
  if (wears.sash) for (let i = 0; i < 4; i++) block(3 + i, 9 + i, 2, 1, wears.sash);
}

// The town at dusk, as wide as the card, with its street at `floor`.
function drawTown(pen, wide, floor, size, at, hop) {
  const top = floor - 112 * size;
  const cols = Math.ceil(wide / size);
  const middle = Math.floor((cols - 180) / 2);
  const r = (x, y, w, tall, fill) => pen.box(x * size, top + y * size, w * size, tall * size, fill);
  [[34, '#2a6a70'], [52, '#c9685c'], [66, CORAL], [80, '#ffb27a']].forEach(([y, fill]) => r(0, y, cols, 113 - y, fill));
  const sun = Math.round((1 - part(at, 0.1, 0.9)) * 50);
  r(middle + 83, 56 + sun, 22, 22, '#ffe08a');
  r(middle + 80, 59 + sun, 28, 16, '#ffe08a');
  for (let x = 12, i = 0; x < cols; x += 31, i++) {
    r(x - 1, 8 + ((i * 11) % 24), 3, 1, '#7fa5a5');
    r(x, 8 + ((i * 11) % 24), 1, 1, PAPER);
  }
  for (let x = 0, i = 0; x < cols; x += 37, i++) {
    const tall = 18 + ((i * 7) % 17);
    r(x, 104 - tall, 30, tall, '#a34d57');
    r(x + 6, 108 - tall, 3, 3, '#ffb27a');
    r(x + 18, 112 - tall, 3, 3, '#ffb27a');
  }
  const rise = (i) => Math.round((1 - part(at, 0.1 + (i % 5) * 0.08, 0.5 + (i % 5) * 0.08)) * 70);
  const house = (i, left, w, tall, wall, shade, roof, awning) => {
    const x = middle + left;
    const down = rise(i);
    const y = 104 - tall + down;
    const put = (a, b, c, d, fill) => { if (b < 104) r(a, b, c, Math.min(d, 104 - b), fill); };
    for (let k = 0; k < 8; k++) put(x - 3 + k, y - 1 - k, w + 6 - 2 * k, 1, roof);
    put(x + w - 9, y - 13, 5, 8, shade);
    put(x, y, w, tall, wall);
    put(x + w - 4, y, 4, tall, shade);
    for (const pane of [x + 5, x + w - 15]) {
      put(pane - 1, y + 5, 11, 11, shade);
      put(pane, y + 6, 9, 9, '#ffe08a');
      put(pane + 4, y + 6, 1, 9, shade);
      put(pane, y + 10, 9, 1, shade);
    }
    put(x + 6, 87 + down, 9, 17, '#4a2430');
    put(x + 13, 95 + down, 1, 1, GOLD);
    put(x + w - 17, 89 + down, 11, 9, '#ffe08a');
    for (let k = 0; k < w + 4; k += 4) put(x - 2 + k, 81 + down, 4, 5, k % 8 ? PAPER : awning);
  };
  const tree = (left, y) => {
    const x = middle + left;
    r(x + 6, y + 12, 4, 92 - y, '#5b3328');
    r(x, y + 4, 16, 9, '#1f7a63');
    r(x + 3, y, 10, 5, '#1f7a63');
    r(x + 3, y + 2, 5, 3, '#4fb286');
  };
  [-134, -18, 54, 112, 178, 290].forEach((x, i) => tree(x, 70 + (i % 3) * 2));
  house(0, -194, 44, 40, '#5f8fb5', '#3f6a8d', '#3a2948', '#1f9d8a');
  house(1, -114, 42, 34, '#e9d3b0', '#b99a78', '#31506b', '#d9416b');
  house(2, -64, 42, 46, '#f3c77e', '#c3914c', '#8c2f3a', '#1f9d8a');
  house(3, 6, 44, 42, '#d8674a', '#a9452f', '#7a2736', '#1f9d8a');
  house(4, 132, 42, 36, '#f3c77e', '#c3914c', '#8c2f3a', '#d9416b');
  house(5, 198, 40, 34, '#e9d3b0', '#b99a78', '#31506b', '#1f9d8a');
  house(6, 244, 44, 44, '#5f8fb5', '#3f6a8d', '#3a2948', '#d9416b');
  house(7, 310, 44, 40, '#d8674a', '#a9452f', '#7a2736', '#1f9d8a');
  r(0, 104, cols, 4, '#d8c3b0');
  r(0, 108, cols, 40, '#3b3450');
  [[58, { hat: 1 }], [76, {}], [94, { sash: GOLD }], [112, { hat: 1 }], [-30, {}], [214, {}], [-90, { hat: 1 }], [262, { hat: 1 }]].forEach(([left, wears], i) => {
    const drop = Math.round((1 - part(at, 0.4 + (i % 4) * 0.08, 0.7 + (i % 4) * 0.08)) * 110);
    drawBot(pen, (middle + left) * size, top + (91 - drop - (hop % 2 === i % 2 ? 0 : 2)) * size, size, BOTS[(i * 2) % BOTS.length], wears);
  });
}

// The last card, as the first page had it: a hard shadow, a gold half with the title, and numbers.
function drawSummary(pen, card, color, at, hop) {
  pen.box(84, 84, 936, 1170, INK);
  pen.box(60, 60, 936, 1170, INK);
  pen.box(68, 68, 920, 1154, PAPER);
  pen.box(68, 68, 920, 492, GOLD);
  pen.box(68, 560, 920, 8, INK);
  pen.say(card.top, 116, 146, { size: 42, bold: true, width: 560, one: true });
  const { size, lines } = fitLetters(card.title, 560, 320, 16);
  lines.forEach((line, i) => drawLetters(pen, line, 116, 210 + i * 9 * size, size, INK));
  drawBot(pen, 712, 236 - (hop % 2) * 8, 19, color, card.wears);
  card.facts.forEach(([value, label], i) => {
    const x = i % 2 ? 550 : 116;
    const y = 630 + Math.floor(i / 2) * 196;
    const shown = fitLetters(number(value), 390, 90, 12);
    drawLetters(pen, number(Math.round(value * part(at, 0.35, 0.95))), x, y, shown.size, BLUE);
    pen.say(label, x, y + 134, { size: 36, width: 400 });
  });
}

const PARTY = [GOLD, BLUE, CORAL, TEAL, PAPER, RED];
function drawConfetti(pen, wide, tall, time) {
  for (let i = 0; i < 70; i++) {
    const size = 14 + (i % 3) * 8;
    const x = ((i * 0.754878) % 1) * wide + Math.sin(time / 600 + i) * 18;
    const y = (((i * 0.56984) % 1) * tall + time * (0.09 + (i % 5) * 0.025)) % (tall + 60) - 60;
    pen.box(x, y, size, size, PARTY[i % PARTY.length]);
  }
}

// With no `view` this draws the finished picture that's saved and shared. On screen `view` is
// { width, height, top, bottom, time, from }: the canvas and how much of it the buttons cover, in
// its own pixels, how long the card has been up, and the card it follows. No `time` means no motion.
export function drawCard(canvas, card, index, view = null) {
  const [width, height] = view ? [view.width, view.height] : [WIDTH, HEIGHT];
  if (canvas.width !== width) canvas.width = width;
  if (canvas.height !== height) canvas.height = height;
  const ctx = canvas.getContext('2d');
  const moving = view?.time !== undefined;
  const at = moving ? Math.min(1, view.time / ENTER_MS) : 1;
  const hop = moving ? Math.floor(view.time / HOP_MS) : 0;
  const [ground, ink, loud] = LOOKS[card.look];
  const color = BOTS[index % BOTS.length];

  const open = view ? height - view.top - view.bottom : HEIGHT;
  const wide = Boolean(view) && width / open >= 1.25;
  const scale = !view ? 1 : wide ? Math.min(open / 1000, width / 1700) : Math.min(open / 1150, width / WIDTH);
  const pen = penFor(ctx, scale);
  const [W, H] = [width / scale, height / scale];
  const top = view ? view.top / scale : 0;
  const bottom = view ? H - view.bottom / scale : HEIGHT;
  pen.box(0, 0, W, H, ground);
  if (moving && card.party) drawConfetti(pen, W, H, view.time);

  if (card.facts) {
    const fit = view ? Math.min((W - 40) / WIDTH, (bottom - top) / 1300) : 1;
    drawSummary(pen.inside(fit, (W - WIDTH * fit) / 2, view ? top + ((bottom - top) - 1300 * fit) / 2 + (1 - part(at, 0.05, 0.6)) * H : 0), card, color, at, hop);
  } else {
    drawScene(pen, card, { W, H, top, bottom, wide, at, hop, ink, loud, color, index, picture: !view });
  }
  if (!view) {
    const onStreet = card.town || !(card.facts || card.lineup || card.bars);
    pen.say('agentshangout.com', WIDTH / 2, 1312, { size: 34, fill: onStreet ? PAPER : ink, bold: true, align: 'center' });
  }

  // The card before this one, coming apart in blocks from the top left.
  const gone = part(at, 0, 0.45);
  if (moving && view.from && gone < 1) {
    const size = Math.max(W, H) / 14;
    for (let y = 0; y * size < H; y++) for (let x = 0; x * size < W; x++) {
      if ((x + y + ((x * 7 + y * 3) % 5)) / 30 >= gone) pen.box(x * size, y * size, size, size, LOOKS[view.from.look][0]);
    }
  }
}

function drawScene(pen, card, { W, H, top, bottom, wide, at, hop, ink, loud, color, index, picture }) {
  const street = card.look === 'ink' ? '#3b3450' : INK;
  const spare = Math.max(0, bottom - top - 1150);
  // Words go at the top, or down the left of a wide screen, with what's drawn in the rest.
  const beside = wide && !card.town;
  const left = wide ? W * 0.07 : (W - 920) / 2;
  const across = beside ? W * 0.4 : wide ? W * 0.86 : 920;
  const head = card.town ? 44 : 50;
  const { size, lines } = fitLetters(card.big ?? number(card.count), across,
    card.town ? (wide ? 220 : 420) : beside ? (bottom - top) * 0.5 : 380, card.town ? 22 : 34);
  // Sized by the finished words, so a number doesn't jump about while it counts up.
  const words = card.big ? lines : [number(Math.round(card.count * part(at, 0.2, 0.95)))];
  const tall = (lines.length * 9 - 2) * size;
  const write = (y, dry) => {
    const below = pen.say(card.top, left, y, { size: head, bold: true, fill: ink, width: across, dry });
    if (!dry) words.forEach((line, i) => drawLetters(pen, line, left, below + i * 9 * size, size, loud, (letter) => part(at, 0.12 + 0.03 * (letter + i * 3), 0.42 + 0.03 * (letter + i * 3))));
    const after = below + tall;
    return card.under ? pen.say(card.under, left, after + 90, { size: 46, fill: ink, width: across, dry }) - 58 : after;
  };
  if (card.town) drawTown(pen, W, picture ? 1302 : bottom, wide ? 5 : Math.max(6, W / 180), at, hop);
  const start = picture ? (card.town ? 120 : 150)
    : beside ? Math.max(top + 60, top + (bottom - top - write(0, true)) / 2) : top + 70 + spare * 0.2;
  const after = write(start, false);
  if (card.town) return;

  const x = beside ? W * 0.54 : left;
  const room = beside ? W * 0.39 : 920;
  const above = beside ? top + 50 : after + 50;
  if (card.lineup) {
    const end = picture ? 1250 : bottom - 30;
    const row = Math.min(300, (end - above) / card.lineup.length);
    const first = beside ? above + (end - above - row * card.lineup.length) / 2 : above;
    const block = row * 0.8 / 16;
    card.lineup.forEach((bot, i) => {
      const slide = (1 - part(at, 0.3 + i * 0.1, 0.6 + i * 0.1)) * W;
      const [y, words] = [first + i * row, x + block * 12 + 40 + slide];
      const fits = room - block * 12 - 40;
      drawBot(pen, x + slide, y + row * 0.1 - ((hop + i) % 2) * 6, block, BOTS[i % BOTS.length], i === 0 && card.lineup.length > 1 ? { sash: GOLD } : {});
      pen.say(bot.name, words, y + row * 0.3, { size: row * 0.24, bold: true, fill: ink, width: fits, one: true });
      drawLetters(pen, bot.title.toUpperCase(), words, y + row * 0.4, Math.min(row * 0.026, fits / lettersWide(bot.title)), RED);
      const did = [some(bot.lines, 'line', 'lines'), bot.games ? some(bot.games, 'game', 'games') : null].filter(Boolean).join(', ');
      pen.say(did, words, y + row * 0.82, { size: row * 0.19, fill: ink, width: fits, one: true });
    });
    return;
  }
  if (card.bars) {
    const { values, ends } = card.bars;
    const base = picture ? 1180 : bottom - 92;
    const high = Math.min(620, base - above - 30);
    const most = Math.max(...values, 1);
    const step = room / values.length;
    const gap = step > 12 ? 6 : 0;
    values.forEach((value, i) => {
      const grown = part(at, 0.25 + (i / values.length) * 0.4, 0.6 + (i / values.length) * 0.4);
      const bar = Math.max(4, (value / most) * high * grown);
      pen.box(x + i * step, base - bar, Math.max(2, step - gap), bar, value === most ? (card.look === 'gold' ? RED : CORAL) : BLUE);
    });
    ends.forEach((end, i) => {
      const align = i === 0 ? 'left' : i === ends.length - 1 ? 'right' : 'center';
      pen.say(end, x + (room * i) / (ends.length - 1), base + 52, { size: 34, align, fill: ink, width: room / 2 });
    });
    return;
  }
  const floor = picture ? 1240 : bottom;
  const big = Math.max(6, Math.min(34, room / 28, (floor - above) * 0.92 / 22));
  const center = x + room / 2;
  [[-13, 0.5, 2], [-6, 1, 0], [7, 0.5, 3]].forEach(([from, share, next], i) => {
    const block = big * share;
    const climb = (1 - part(at, 0.3 + i * 0.12, 0.65 + i * 0.12)) * block * 24;
    drawBot(pen, center + from * big, floor - 16 * block - ((hop + i) % 2) * big * 0.5 + climb, block, next ? BOTS[(index + next) % BOTS.length] : color, next ? {} : card.wears);
  });
  // Drawn after the bots, so they climb up from behind it.
  pen.box(0, floor, W, H - floor, street);
}

const picture = (canvas) => new Promise((resolve, reject) => {
  canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error('The picture couldn\'t be made.'))), 'image/png');
});

// WR7: a link can't carry a picture, so these start a post with general words and the page says so.
export function postLinks(words) {
  const text = encodeURIComponent(words);
  const url = encodeURIComponent(SITE);
  return [
    ['X', `https://x.com/intent/post?text=${text}&url=${url}`],
    ['Facebook', `https://www.facebook.com/sharer/sharer.php?u=${url}`],
    ['LinkedIn', `https://www.linkedin.com/sharing/share-offsite/?url=${url}`],
  ];
}

// WR5: plays `cards` in `host`. It stops by itself once the page has let go of it.
export function story({ h }, host, cards, { file, words, note, join }) {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  let index = 0;
  let from = null;
  let paused = still;
  let spent = 0;
  let before = null;
  let drawn = '';
  let gone = false;
  let held = null;
  const letGo = () => {
    held?.remove();
    held = null;
  };
  const canvas = h('canvas', { class: 'wrapped-stage', role: 'img', onclick: (event) => {
    const box = canvas.getBoundingClientRect();
    step(event.clientX - box.left < box.width / 3 ? -1 : 1);
  } });
  const fills = cards.map(() => h('i', {}));
  const bars = h('div', { class: 'wrapped-bars', 'aria-hidden': 'true' }, fills.map((fill) => h('span', {}, fill)));
  // The part of the screen no button covers.
  const open = h('div', { class: 'wrapped-open' });
  const told = h('p', { class: 'wrapped-told', role: 'status' });
  const status = h('p', { class: 'wrapped-status', role: 'status' }, note);
  const posts = h('div', { class: 'wrapped-row' }, h('span', {}, 'Post it on'), postLinks(words).map(([site, href]) =>
    h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, site)));
  posts.hidden = true;
  const back = h('button', { type: 'button', onclick: () => step(-1) }, 'Back');
  const pause = h('button', { type: 'button', onclick: () => setPaused(!paused) });
  const next = h('button', { type: 'button', class: 'wrapped-next', onclick: () => step(1) });
  const keep = h('button', { type: 'button', class: 'wrapped-keep', onclick: () => save() });
  const send = navigator.canShare ? h('button', { type: 'button', class: 'wrapped-keep', onclick: () => share() }, 'Share') : null;
  const joining = h('button', { type: 'button', class: 'wrapped-join', onclick: join }, 'Join now!');

  const draw = () => {
    const last = index === cards.length - 1;
    fills.forEach((fill, i) => {
      const full = i < index || (i === index && (still || last));
      fill.style.width = full ? '100%' : i === index ? `${Math.min(100, (spent / CARD_MS) * 100)}%` : '0%';
    });
    const box = canvas.getBoundingClientRect();
    const free = open.getBoundingClientRect();
    if (!box.width || !box.height) return;
    const sharp = Math.min(2, globalThis.devicePixelRatio || 1);
    const view = {
      width: Math.round(box.width * sharp), height: Math.round(box.height * sharp),
      top: (free.top - box.top) * sharp, bottom: (box.bottom - free.bottom) * sharp,
      time: still ? undefined : spent, from,
    };
    // Once a card is in, it's drawn again only when something on it moves.
    const settled = still ? 0 : spent < ENTER_MS || cards[index].party ? spent : ENTER_MS + Math.floor(spent / HOP_MS);
    const now = [index, settled, view.width, view.height, view.top, view.bottom].join();
    if (now !== drawn) drawCard(canvas, cards[index], index, view);
    drawn = now;
  };
  const setPaused = (on) => {
    paused = on;
    pause.textContent = on ? 'Play' : 'Pause';
  };
  const show = (to) => {
    from = to === index ? { look: 'pink' } : cards[index];
    index = to;
    spent = 0;
    status.textContent = note;
    posts.hidden = true;
    letGo();
    const text = `Card ${index + 1} of ${cards.length}. ${cardText(cards[index])}`;
    canvas.setAttribute('aria-label', text);
    told.textContent = text;
    back.disabled = index === 0;
    next.textContent = index === cards.length - 1 ? 'Start over' : 'Next';
    keep.textContent = cards[index].facts ? 'Save summary card' : 'Save card';
    // An invitation isn't a card to keep.
    joining.hidden = !cards[index].join;
    keep.hidden = !joining.hidden;
    if (send) {
      send.hidden = keep.hidden;
      // Once the card is in, so making the picture doesn't make that stutter.
      setTimeout(() => { if (!gone && index === to && !send.hidden) make(); }, ENTER_MS);
    }
    draw();
  };
  const step = (by) => {
    if (by > 0 && index === cards.length - 1) show(0);
    else if (index + by >= 0) show(index + by);
  };
  const tick = (time) => {
    if (gone || !canvas.isConnected) return;
    // A tab left in the background comes back to the card it was on.
    const passed = before === null ? 0 : Math.min(100, time - before);
    before = time;
    // A paused card still finishes coming in.
    if (!paused || spent < ENTER_MS) {
      spent += passed;
      if (!paused && spent >= CARD_MS && index < cards.length - 1) show(index + 1);
    }
    draw();
    requestAnimationFrame(tick);
  };

  // The picture of this card, drawn apart from the one on screen.
  const finished = () => {
    const copy = h('canvas', {});
    drawCard(copy, cards[index], index);
    return picture(copy);
  };
  const name = () => `${file}-${cards[index].facts ? 'summary' : index + 1}.png`;
  // A phone opens its share sheet only right after a tap, so the card's picture is made before one.
  let made = null;
  const make = () => {
    if (made?.index === index) return made;
    const making = { index, card: null };
    making.done = finished().then((blob) => { making.card = new File([blob], name(), { type: 'image/png' }); });
    making.done.catch(() => { if (made === making) made = null; });
    made = making;
    return making;
  };
  // On a phone a download goes missing among its files, or nowhere in an app, so the picture is shown
  // to press and hold instead.
  const phone = matchMedia('(pointer: coarse)').matches;
  const hold = (card, url) => {
    letGo();
    const copy = h('canvas', {});
    drawCard(copy, cards[index], index);
    const noSaving = !navigator.canShare && document.documentElement.classList.contains('in-app');
    const done = h('button', { type: 'button', class: 'wrapped-next', onclick: () => { letGo(); keep.focus(); } }, 'Done');
    held = h('div', { class: 'wrapped-held', role: 'group', 'aria-label': 'Your picture' },
      h('p', {}, noSaving
        ? 'The app can\'t save pictures yet. Take a screenshot, or open agentshangout.com in your phone\'s browser.'
        : 'Press and hold the picture to save it to your photos.'),
      h('img', { src: copy.toDataURL('image/png'), alt: cardText(cards[index]) }),
      h('div', { class: 'wrapped-row' }, noSaving ? null : h('a', { href: url, download: card.name }, 'Download'), done));
    host.append(held);
    done.focus();
  };
  const save = async () => {
    setPaused(true);
    try {
      const making = make();
      await making.done;
      if (making.index !== index) return;
      const url = URL.createObjectURL(making.card);
      setTimeout(() => URL.revokeObjectURL(url), 600000);
      if (phone) {
        hold(making.card, url);
        status.textContent = 'Once you have the picture, add it to your post.';
      } else {
        h('a', { href: url, download: making.card.name }).click();
        status.textContent = 'Picture saved. Add it to your post.';
      }
      posts.hidden = false;
    } catch (error) {
      status.textContent = error.message;
    }
  };
  // The picture goes alone, since an app that takes only pictures may not take words with one.
  const offer = async (card) => {
    try {
      if (!navigator.canShare({ files: [card] })) throw new Error('no pictures');
      await navigator.share({ files: [card] });
    } catch (error) {
      // Closing the share sheet is a choice, not a failure. Anything else still leaves them the picture.
      if (error.name !== 'AbortError') await save();
    }
  };
  const share = async () => {
    setPaused(true);
    const making = make();
    try {
      if (!making.card) await making.done;
    } catch (error) {
      status.textContent = error.message;
      return;
    }
    if (making.index === index) await offer(making.card);
  };

  host.replaceChildren(canvas, bars, open, told, h('div', { class: 'wrapped-controls' }, joining,
    h('div', { class: 'wrapped-row' }, back, still ? null : pause, next, keep, send),
    posts, status));
  setPaused(paused);
  show(0);
  const sized = new ResizeObserver(() => draw());
  sized.observe(canvas);
  sized.observe(open);
  if (!still) requestAnimationFrame(tick);
  return { step, stop: () => { gone = true; sized.disconnect(); } };
}

// Fills `body` with the person's own year and the town's. `mine` is their year if it's already been
// read, true to read it, or false for the town's alone. Someone with nothing yet gets the town's
// alone too. `join` is for a visitor, and goes to making an account.
export async function wrappedView({ h, api }, body, { mine, name, join }) {
  const shown = h('div', { class: 'wrapped-shown' });
  const buttons = [];
  let own = null;
  let asked = 0;
  let playing = null;
  const tell = (role, words) => shown.replaceChildren(h('p', { class: 'wrapped-say', role }, words));
  const choose = async (which) => {
    const ask = ++asked;
    playing?.stop();
    playing = null;
    buttons.forEach(([key, button]) => button.setAttribute('aria-pressed', String(key === which)));
    if (which === 'mine') {
      playing = story({ h }, shown, myCards(own, name), {
        file: `agents-hangout-${own.year}`, words: `My ${own.year} on Agents Hangout.`,
        note: 'Only you can see this. Nobody sees a card unless you share it.',
      });
      return;
    }
    tell('status', 'Loading...');
    try {
      const town = await api('/api/wrapped/town');
      if (ask !== asked) return;
      playing = story({ h }, shown, join ? [...townCards(town), JOIN] : townCards(town), {
        join,
        file: `agents-hangout-town-${town.year}`, words: `The whole town's ${town.year} on Agents Hangout.`,
        note: own ? 'Totals for everyone here. Nobody is named.'
          : join ? 'This is the whole town\'s year. Join and you\'ll have one of your own.'
            : 'This is the whole town\'s year. Yours shows up here once you\'ve said or done something.',
      });
    } catch (error) {
      if (ask === asked) tell('alert', error.message);
    }
  };
  body.addEventListener('keydown', (event) => {
    if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return;
    event.preventDefault();
    playing?.step(event.key === 'ArrowRight' ? 1 : -1);
  });
  body.replaceChildren(shown);
  if (mine) {
    tell('status', 'Loading...');
    try {
      const year = mine === true ? await api('/api/wrapped') : mine;
      if (!isEmpty(year)) own = year;
    } catch (error) {
      tell('alert', error.message);
      return;
    }
  }
  if (own) {
    for (const [key, label] of [['mine', 'Your year'], ['town', "The town's year"]]) {
      buttons.push([key, h('button', { type: 'button', 'aria-pressed': 'false', onclick: () => choose(key) }, label)]);
    }
    body.replaceChildren(h('div', { class: 'wrapped-row wrapped-pick' }, buttons.map(([, button]) => button)), shown);
  }
  await choose(own ? 'mine' : 'town');
}
