// The cases of M28 step 3b that the fork's cases do not repeat: the order of
// the events and the promises, the decision of `finish()` about its event,
// `AnimationPlaybackEvent`, `reverse()`, `updatePlaybackRate()`,
// `updateTiming()`, `setKeyframes()`, the setters of the effect, `persist()`,
// `overallProgress`, `DocumentTimeline` and `commitStyles()`.
const fade = (options = 1000, element = box()) => element.animate({opacity: [0, 1]}, options);
const note = (log, name) => event => log.push([name, event.type, event.currentTime,
  typeof event.timelineTime, event.constructor.name, event.target.constructor.name]);

test('events: finish() decides about its event', async () => {
  const log = [], a = fade(), b = fade(), c = fade();
  // The listener comes before finish(), after it, or as a handler.
  a.addEventListener('finish', note(log, 'a before'));
  a.finish();
  a.addEventListener('finish', note(log, 'a after'));
  b.finish();
  b.addEventListener('finish', note(log, 'b after'));
  b.onfinish = note(log, 'b handler');
  c.onfinish = note(log, 'c handler');
  c.finish();
  c.onfinish = null;
  await wait(100);
  return log;
});

test('events: the listeners of the moment of finish()', async () => {
  const log = [], tag = name => () => log.push(name);
  const run = async (name, setup, change) => {
    const a = fade();
    setup(a);
    a.finish();
    change(a);
    await wait(60);
    log.push('---' + name);
  };
  await run('handler swapped', a => { a.onfinish = tag('first') }, a => { a.onfinish = tag('second') });
  const listener = tag('listener');
  await run('listener removed', a => { a.addEventListener('finish', listener) },
    a => a.removeEventListener('finish', listener));
  await run('handler removed', a => { a.onfinish = tag('handler') }, a => { a.onfinish = null });
  await run('handler set later', () => {}, a => { a.onfinish = tag('late handler') });
  await run('other type before', a => { a.addEventListener('cancel', tag('cancel')) },
    a => { a.addEventListener('finish', tag('late finish')) });
  await run('seek past the end', a => { a.onfinish = tag('seek before') }, () => {});
  const seek = fade();
  seek.currentTime = 5000;
  seek.onfinish = tag('seek after');
  await wait(60);
  log.push('---seek');
  const cancelled = fade();
  cancelled.cancel();
  cancelled.oncancel = tag('cancel after');
  await wait(60);
  log.push('---cancel');
  const before = fade();
  before.oncancel = tag('cancel before');
  before.cancel();
  before.oncancel = tag('cancel swapped');
  await wait(60);
  log.push('---cancel before');
  const natural = fade(40);
  await wait(10);
  natural.onfinish = tag('natural');
  await wait(100);
  log.push('---natural');
  return log;
});

test('events: the order of promises, handlers and listeners', async () => {
  const log = [], a = fade(1000);
  a.onfinish = () => log.push('onfinish');
  a.addEventListener('finish', () => log.push('listener'));
  a.finished.then(() => log.push('finished'));
  a.ready.then(() => log.push('ready'));
  await 0;
  log.push('microtask');
  a.finish();
  log.push('after finish()');
  await wait(100);
  return log;
});

test('events: a finish at the end of the animation', async () => {
  const log = [], a = fade(60);
  a.onfinish = note(log, 'handler');
  a.finished.then(() => log.push('finished'));
  await wait(200);
  log.push(state(a));
  return log;
});

test('events: cancel()', async () => {
  const log = [], a = fade();
  a.oncancel = note(log, 'cancel');
  a.onfinish = note(log, 'finish');
  a.finished.then(() => log.push('finished'), e => log.push(e.name, e.code, e.message));
  await wait(30);
  a.cancel();
  a.cancel();
  await wait(50);
  const idle = new Animation();
  idle.oncancel = note(log, 'idle');
  idle.cancel();
  await wait(50);
  return log;
});

test('events: AnimationPlaybackEvent', () => {
  const plain = new AnimationPlaybackEvent('x');
  const full = new AnimationPlaybackEvent('y', {currentTime: 5, timelineTime: 7.5,
    bubbles: true, cancelable: true, composed: true});
  const odd = new AnimationPlaybackEvent('z', {currentTime: '12', timelineTime: undefined});
  const keys = e => [e.type, e.currentTime, e.timelineTime, e.bubbles, e.cancelable,
    e.composed, e.isTrusted, e instanceof Event, e.constructor.name];
  return [keys(plain), keys(full), keys(odd),
    attempt(() => new AnimationPlaybackEvent()),
    attempt(() => AnimationPlaybackEvent('x')),
    attempt(() => new AnimationPlaybackEvent('x', {currentTime: 'a'})),
    attempt(() => new AnimationPlaybackEvent('x', null)),
    Object.getOwnPropertyNames(AnimationPlaybackEvent.prototype).sort()];
});

test('events: remove and persist()', async () => {
  const log = [], element = box();
  const add = opacity => element.animate({opacity}, {duration: 10, fill: 'forwards'});
  const a = add(.1), b = add(.2);
  a.onremove = note(log, 'a remove');
  b.onremove = note(log, 'b remove');
  a.persist();
  log.push(a.replaceState, b.replaceState);
  await wait(100);
  log.push(a.replaceState, b.replaceState, css(element));
  const c = add(.3);
  await wait(100);
  log.push(a.replaceState, b.replaceState, c.replaceState);
  a.persist();
  b.persist();
  log.push(a.replaceState, b.replaceState, element.getAnimations().length);
  log.push(attempt(() => new Animation().persist()));
  return log;
});

test('events: reverse()', async () => {
  const log = [], a = fade(1000);
  const near = (x, time) => [x.playState, x.pending, x.playbackRate, Math.abs(x.currentTime - time) < 100];
  a.pause();
  a.reverse();
  log.push(state(a));
  await a.ready;
  log.push(near(a, 1000));
  a.currentTime = 200;
  a.reverse();
  log.push(state(a));
  await a.ready;
  log.push(near(a, 200));
  const idle = new Animation();
  log.push(attempt(() => idle.reverse()), state(idle));
  const inf = box().animate({opacity: [0, 1]}, {duration: 100, iterations: Infinity});
  log.push(attempt(() => { inf.playbackRate = -1; inf.reverse(); }), state(inf));
  const zero = fade(100);
  zero.playbackRate = 0;
  log.push(attempt(() => zero.reverse()), state(zero));
  const none = new Animation(fade(100).effect, null);
  log.push(attempt(() => none.reverse()), state(none));
  return log;
});

test('events: updatePlaybackRate()', async () => {
  const log = [], a = fade(2000);
  await a.ready;
  const before = a.currentTime;
  a.updatePlaybackRate(2);
  log.push(a.playbackRate, a.pending, a.currentTime - before < 50);
  await a.ready;
  log.push(a.playbackRate, a.pending);
  a.pause();
  a.updatePlaybackRate(-1);
  log.push(a.playbackRate, a.pending, a.playState);
  await a.ready;
  log.push(a.playbackRate, a.pending, a.playState);
  const f = fade(50);
  f.finish();
  f.updatePlaybackRate(3);
  log.push(f.playbackRate, f.pending, f.playState);
  const idle = new Animation();
  idle.updatePlaybackRate(4);
  log.push(idle.playbackRate, idle.pending, idle.playState);
  log.push(attempt(() => a.updatePlaybackRate(NaN)), attempt(() => a.updatePlaybackRate()),
    attempt(() => a.updatePlaybackRate(Infinity)), a.playbackRate);
  a.updatePlaybackRate(1);
  a.playbackRate = 5;
  log.push(a.playbackRate, a.pending);
  return log;
});

test('events: updateTiming()', async () => {
  const log = [], a = fade({duration: 1000, delay: 10}), e = a.effect;
  const timing = () => [e.getTiming().delay, e.getTiming().duration, e.getTiming().fill,
    e.getTiming().iterations, e.getTiming().direction, e.getTiming().easing,
    e.getComputedTiming().endTime, e.getComputedTiming().activeDuration];
  e.updateTiming({duration: 500, fill: 'both'});
  log.push(timing());
  e.updateTiming();
  e.updateTiming({});
  e.updateTiming(undefined);
  e.updateTiming({delay: 5, junk: 1, iterations: 2.5, direction: 'alternate'});
  log.push(timing());
  for (const bad of [{duration: -1}, {duration: 'x'}, {iterations: -1}, {iterations: NaN},
      {iterationStart: -1}, {easing: 'nope'}, {fill: 'x'}, {direction: 'x'}, {delay: Infinity},
      {endDelay: NaN}, null, 5]) {
    log.push(attempt(() => e.updateTiming(bad)));
  }
  log.push(timing());
  e.updateTiming({duration: 'auto', easing: 'steps(3, jump-start)', fill: 'auto'});
  log.push(timing());
  const css = box('animation: move 1s linear 2 both').getAnimations()[0];
  css.effect.updateTiming({duration: 300, iterations: 1});
  log.push(css.effect.getTiming().duration, css.effect.getTiming().iterations,
    css.effect.getTiming().delay);
  return log;
});

test('events: setKeyframes() and the setters of the effect', async () => {
  const log = [], element = box(), other = box(), a = element.animate({opacity: [0, 1]}, 1000);
  const e = a.effect, keys = () => e.getKeyframes().map(k => [k.offset, k.opacity, k.left]);
  a.pause();
  a.currentTime = 500;
  log.push(css(element));
  e.setKeyframes({opacity: [1, 0]});
  log.push(keys(), css(element));
  e.setKeyframes(null);
  log.push(keys(), css(element));
  e.setKeyframes([{left: '0px', opacity: .2}, {left: '100px', opacity: .4}]);
  log.push(keys(), css(element), css(element, 'left'));
  log.push(attempt(() => e.setKeyframes({opacity: [0, 1], offset: 2})), keys().length);
  log.push(attempt(() => e.setKeyframes(5)), attempt(() => e.setKeyframes()));
  e.target = other;
  log.push(css(element), css(other), css(other, 'left'), e.target === other);
  e.target = null;
  log.push(css(other), e.target);
  e.target = element;
  e.composite = 'add';
  log.push(e.composite, css(element));
  log.push(attempt(() => { e.composite = 'x' }), e.composite);
  log.push(attempt(() => { e.target = 5 }), attempt(() => { e.target = {} }),
    attempt(() => { e.target = document }));
  log.push(e.pseudoElement);
  e.pseudoElement = '::before';
  log.push(e.pseudoElement);
  log.push(attempt(() => { e.pseudoElement = 'nope' }), e.pseudoElement);
  e.pseudoElement = null;
  log.push(e.pseudoElement, a.effect === e);
  return log;
});

test('events: the effect and the timeline of an animation', async () => {
  const log = [], a = fade(1000), b = new Animation(), e = a.effect;
  b.effect = e;
  log.push(a.effect, b.effect === e, a.playState, b.playState);
  a.effect = e;
  log.push(a.effect === e);
  const f = new KeyframeEffect(box(), {opacity: [0, 1]}, 200);
  a.effect = f;
  log.push(a.playState, a.currentTime, f.getComputedTiming().endTime);
  a.effect = null;
  log.push(a.effect, a.playState, a.currentTime, a.overallProgress);
  log.push(attempt(() => { a.effect = {} }), attempt(() => { a.effect = undefined }));
  const t = new DocumentTimeline({originTime: 100});
  b.timeline = t;
  log.push(b.timeline === t, b.timeline === document.timeline, t.currentTime !== null,
    t.duration, document.timeline.duration);
  b.timeline = null;
  log.push(b.timeline, b.playState);
  log.push(attempt(() => { b.timeline = {} }), attempt(() => { b.timeline = undefined }));
  b.timeline = document.timeline;
  log.push(b.timeline === document.timeline);
  return log;
});

test('events: DocumentTimeline', () => {
  const now = document.timeline.currentTime;
  const t = new DocumentTimeline({originTime: 1000});
  const u = new DocumentTimeline();
  const v = new DocumentTimeline({originTime: -500});
  return [Math.abs(now - t.currentTime - 1000) < 100, Math.abs(now - u.currentTime) < 100,
    Math.abs(now - v.currentTime + 500) < 100, t instanceof AnimationTimeline,
    attempt(() => new DocumentTimeline({originTime: 'x'})),
    attempt(() => new DocumentTimeline({originTime: Infinity})),
    attempt(() => new DocumentTimeline(5)),
    attempt(() => DocumentTimeline()), String(t), t.duration,
    Object.getOwnPropertyNames(DocumentTimeline.prototype),
    Object.getOwnPropertyNames(AnimationTimeline.prototype).sort()];
});

test('events: overallProgress', async () => {
  const log = [], a = fade(1000);
  a.pause();
  const at = time => { a.currentTime = time; return a.overallProgress };
  log.push(at(0), at(250), at(1000), at(1500), at(-100));
  a.cancel();
  log.push(a.overallProgress);
  const delayed = fade({duration: 1000, delay: 500, endDelay: 500, iterations: 2});
  delayed.pause();
  log.push([0, 400, 500, 1500, 2500, 3000, 4000].map(time => {
    delayed.currentTime = time; return delayed.overallProgress;
  }));
  const infinite = fade({duration: 100, iterations: Infinity});
  infinite.pause();
  infinite.currentTime = 50;
  log.push(infinite.overallProgress);
  const zero = fade({duration: 0, fill: 'both'});
  log.push(zero.overallProgress);
  log.push(new Animation().overallProgress, new Animation(fade(10).effect).overallProgress);
  const idle = fade(1000);
  idle.cancel();
  log.push(idle.overallProgress);
  return log;
});

test('events: commitStyles()', async () => {
  const log = [], element = box('opacity: .9; width: 10px');
  const a = element.animate({opacity: [0, 1], width: ['0px', '100px'], left: '5px'},
    {duration: 1000, fill: 'both'});
  a.pause();
  a.currentTime = 500;
  a.commitStyles();
  log.push(element.getAttribute('style'));
  a.currentTime = 1000;
  a.commitStyles();
  log.push(element.getAttribute('style'));
  a.cancel();
  a.commitStyles();
  log.push(element.getAttribute('style'));
  const detached = document.createElement('div');
  const d = detached.animate({opacity: [0, 1]}, 100);
  log.push(attempt(() => d.commitStyles()));
  const hidden = box('display: none');
  const h = hidden.animate({opacity: [0, 1]}, 100);
  log.push(attempt(() => h.commitStyles()));
  const none = new Animation(new KeyframeEffect(null, {opacity: [0, 1]}, 100));
  log.push(attempt(() => none.commitStyles()));
  log.push(attempt(() => new Animation().commitStyles()));
  const pseudo = box().animate({opacity: [0, 1]}, {duration: 100, pseudoElement: '::before'});
  log.push(attempt(() => pseudo.commitStyles()));
  const svg = document.body.appendChild(document.createElementNS('http://www.w3.org/2000/svg', 'svg'));
  const rect = svg.appendChild(document.createElementNS('http://www.w3.org/2000/svg', 'rect'));
  const r = rect.animate({opacity: [.5, .5]}, {duration: 100, fill: 'forwards'});
  r.finish();
  r.commitStyles();
  log.push(rect.getAttribute('style'));
  const t = box('transform: none');
  const m = t.animate({transform: ['translateX(10px)', 'translateX(20px)'],
    color: ['red', 'blue']}, {duration: 100, fill: 'forwards'});
  m.pause();
  m.currentTime = 50;
  m.commitStyles();
  log.push(t.getAttribute('style'));
  return log;
});

test('events: commitStyles() with several effects', async () => {
  const log = [], element = box('opacity: .5');
  const a = element.animate({opacity: [.2, .2]}, {duration: 100, fill: 'both'});
  const b = element.animate({opacity: [.1, .1]}, {duration: 100, fill: 'both', composite: 'add'});
  const c = element.animate({opacity: [.6, .6]}, {duration: 100, fill: 'both'});
  a.commitStyles();
  log.push(element.style.opacity);
  b.commitStyles();
  log.push(element.style.opacity);
  c.commitStyles();
  log.push(element.style.opacity);
  const done = element.animate({width: ['10px', '20px']}, 20);
  await done.finished;
  done.commitStyles();
  log.push(element.style.width);
  return log;
});

test('events: animations that finish in one update', async () => {
  const log = [], element = box();
  const items = [60, 20, 40].map((duration, i) => {
    const a = element.animate({opacity: 1}, duration);
    a.id = 'a' + i;
    a.onfinish = () => log.push(a.id);
    a.finished.then(() => log.push(a.id + ' finished'));
    return a;
  });
  await wait(300);
  return log;
});

test('events: handlers', () => {
  const a = new Animation(), log = [];
  const h = () => {};
  a.onfinish = h;
  a.oncancel = 5;
  a.onremove = {};
  log.push(a.onfinish === h, a.oncancel, a.onremove, typeof a.onremove);
  a.onfinish = null;
  log.push(a.onfinish, a.getAttribute, 'onfinish' in a, 'onplay' in a, 'onchange' in a);
  const d = Object.getOwnPropertyDescriptor(Animation.prototype, 'onfinish');
  log.push(typeof d.get, typeof d.set, d.enumerable, d.configurable);
  return log;
});

test('events: a CSS effect that a script changed', async () => {
  const log = [], element = box('animation: move 1s linear 5 both');
  const a = element.getAnimations()[0];
  const flush = () => getComputedStyle(element).left;
  const timing = () => [a.effect.getTiming().duration, a.effect.getTiming().iterations,
    a.effect.getTiming().delay];
  log.push(timing());
  element.style.animationDuration = '2s';
  flush();
  log.push(timing());
  a.effect.updateTiming({iterations: 3});
  element.style.animationDuration = '3s';
  element.style.animationDelay = '100ms';
  flush();
  log.push(timing());
  a.effect.setKeyframes({left: ['0px', '50px']});
  element.style.animationDuration = '4s';
  element.style.animationDelay = '200ms';
  element.style.animationIterationCount = '7';
  flush();
  log.push(timing(), a.effect.getKeyframes().length, a.animationName);
  element.style.animationName = 'none';
  flush();
  log.push(a.playState, a.effect === null);
  return log;
});

test('events: a style change and getTiming() without a flush', () => {
  const element = box('animation: move 1s linear 5 both');
  const a = element.getAnimations()[0];
  element.style.animationDuration = '2s';
  return [a.effect.getTiming().duration, a.effect.getComputedTiming().duration];
});

test('events: the start time while a pause is pending', async () => {
  const log = [], a = fade(1000);
  await a.ready;
  a.pause();
  log.push([a.pending, a.playState, a.startTime !== null, a.currentTime !== null]);
  await a.ready;
  log.push([a.pending, a.playState, a.startTime !== null]);
  const seeked = new Animation(new KeyframeEffect(box(), {opacity: [0, 1]}, 100), document.timeline);
  seeked.currentTime = 500;
  let ready = 'pending';
  seeked.ready.then(() => { ready = 'resolved' });
  let finished = 'pending';
  seeked.finished.then(() => { finished = 'resolved' });
  await 0;
  log.push([seeked.playState, seeked.pending, ready, finished]);
  await wait(50);
  log.push([ready, finished]);
  return log;
});
