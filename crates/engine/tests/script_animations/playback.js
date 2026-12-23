const watch = (animation, log, name) => {
  for (const type of ['finish', 'cancel', 'remove']) {
    animation['on' + type] = event => log.push([name, event.type, event.currentTime,
      typeof event.timelineTime, event.constructor.name, event.bubbles, event.cancelable,
      event.target === animation]);
  }
  animation.ready.then(() => log.push(name + ' ready'), e => log.push(name + ' ready ' + e.name));
  animation.finished.then(() => log.push(name + ' finished'),
    e => log.push(name + ' finished ' + e.name + ' ' + e.message));
};
const fade = (options = 1000) => box().animate({opacity: [0, 1]}, options);

test('finish()', async () => {
  const log = [], a = fade();
  watch(a, log, 'a');
  a.finish();
  log.push(state(a));
  await 0;
  await 0;
  log.push('microtasks');
  await frame();
  log.push('frame');
  await frame();
  log.push(state(a));
  return log;
});

test('a seek past the end', async () => {
  const log = [], a = fade();
  await a.ready;
  watch(a, log, 'a');
  a.currentTime = 1500;
  log.push(state(a));
  await wait(100);
  log.push(state(a));
  return log;
});

test('a seek past the end and back', async () => {
  const log = [], a = fade();
  await a.ready;
  watch(a, log, 'a');
  const finished = a.finished;
  a.currentTime = 1500;
  a.currentTime = 100;
  log.push(finished === a.finished);
  await wait(100);
  a.finish();
  const settled = a.finished;
  a.currentTime = 5;
  log.push(finished === settled, settled === a.finished, a.playState);
  return log;
});

test('cancel()', async () => {
  const log = [], a = fade();
  watch(a, log, 'a');
  const {ready, finished} = a;
  a.cancel();
  log.push(state(a), ready === a.ready, finished === a.finished);
  await wait(100);
  a.cancel();
  a.play();
  log.push(state(a));
  a.pause();
  log.push([a.playState, a.pending]);
  await a.ready;
  log.push(state(a));
  return log;
});

test('ready after cancel()', async () => {
  const log = [], styled = box('animation: move 1s linear');
  const settles = async promise => {
    let result = 'pending';
    promise.then(() => { result = 'resolved' }, () => { result = 'rejected' });
    await wait(50);
    return result;
  };
  const [css] = styled.getAnimations(), a = fade(), b = fade();
  for (const animation of [css, a]) {
    const {ready} = animation;
    animation.cancel();
    log.push(ready === animation.ready, await settles(animation.ready));
  }
  b.cancel();
  log.push(await settles(b.ready));
  a.play();
  log.push(await settles(a.ready));
  return log;
});

test('the end', async () => {
  const log = [], a = fade(50);
  watch(a, log, 'a');
  await a.finished;
  log.push(state(a));
  await wait(100);
  log.push(state(a));
  a.play();
  log.push(state(a));
  return log;
});

test('the end delay', async () => {
  const a = fade({duration: 20, endDelay: 100});
  await a.finished;
  return a.currentTime;
});

test('finish events in composite order', async () => {
  const log = [], element = box();
  for (const [name, duration] of [['a', 60], ['b', 50], ['c', 40]]) {
    const animation = element.animate({opacity: 1}, duration);
    animation.onfinish = () => log.push(name);
    animation.finish();
  }
  await wait(100);
  return log;
});

test('play in onfinish', async () => {
  const log = [], a = fade(50);
  a.onfinish = () => {
    log.push(state(a));
    if (log.length < 4) a.play();
  };
  await wait(500);
  a.effect = null;
  let count = 0;
  a.onfinish = () => { if (++count < 3) a.play() };
  a.play();
  await wait(200);
  return [log, count, state(a)];
});

test('playback rates', async () => {
  const log = [], a = fade();
  await a.ready;
  const {ready} = a;
  a.updatePlaybackRate(3);
  log.push([a.playbackRate, a.pending, ready === a.ready]);
  await a.ready;
  log.push([a.playbackRate, a.pending]);
  const b = fade();
  b.reverse();
  log.push(state(b));
  b.cancel();
  b.updatePlaybackRate(5);
  log.push(state(b));
  const c = fade();
  c.pause();
  c.currentTime = 200;
  c.updatePlaybackRate(-1);
  log.push(state(c));
  const d = fade();
  d.playbackRate = 0;
  log.push(state(d));
  const e = fade();
  e.playbackRate = -1;
  log.push(state(e));
  return log;
});

test('start times', async () => {
  const log = [], a = fade();
  a.startTime = null;
  log.push(state(a));
  await a.ready;
  const now = document.timeline.currentTime;
  const at = x => [x.playState, x.pending, Math.round(x.currentTime)];
  a.startTime = now - 200;
  log.push(at(a));
  a.startTime = null;
  log.push(at(a));
  a.startTime = now - 2000;
  log.push(at(a), a.currentTime === document.timeline.currentTime - a.startTime);
  const b = fade();
  b.startTime = now - 500;
  log.push(at(b));
  b.currentTime = 100;
  log.push(at(b));
  b.pause();
  b.currentTime = 100;
  log.push(at(b), b.startTime);
  b.pause();
  b.startTime = now;
  log.push(at(b));
  return log;
});

test('timelines', async () => {
  const log = [], element = box();
  const a = element.animate({opacity: [0, 1]}, {duration: 1000, timeline: null});
  log.push(a.timeline, state(a));
  a.currentTime = 500;
  log.push(state(a), css(element));
  a.timeline = document.timeline;
  log.push(state(a), a.timeline === document.timeline);
  a.timeline = null;
  log.push(state(a), css(element));
  const b = new Animation(new KeyframeEffect(element, {opacity: [0, 1]}, 1000), null);
  b.play();
  log.push(state(b));
  b.currentTime = 200;
  log.push(state(b));
  b.startTime = 5;
  log.push(state(b));
  const shifted = new DocumentTimeline({originTime: 100});
  log.push(document.timeline.currentTime - shifted.currentTime);
  const c = new Animation(new KeyframeEffect(null, null, 1000), shifted);
  c.play();
  await c.ready;
  log.push(Math.abs(c.startTime + c.currentTime - shifted.currentTime) < 1e-6,
    c.timeline === shifted);
  return log;
});

test('new Animation()', async () => {
  const log = [], a = new Animation();
  log.push(state(a), a.effect, a.timeline === document.timeline, a.id, a.replaceState,
    a.overallProgress);
  let ready = false;
  a.ready.then(() => { ready = true });
  await 0;
  log.push(ready);
  a.play();
  log.push(state(a));
  a.effect = new KeyframeEffect(null, null, 100);
  log.push(state(a));
  a.id = 5;
  log.push(a.id);
  return log;
});

test('replaced animations', async () => {
  const log = [], element = box();
  const add = opacity => element.animate({opacity}, {duration: 10, fill: 'forwards'});
  const a = add(.1), b = add(.2), c = add(.3);
  [a, b, c].forEach((x, i) => {
    x.onfinish = () => log.push('finish ' + i);
    x.onremove = event => log.push('remove ' + i + ' ' + event.currentTime);
  });
  await wait(200);
  const all = () => [[a, b, c].map(x => x.replaceState), css(element),
    element.getAnimations().map(x => [a, b, c].indexOf(x))];
  log.push(all());
  c.cancel();
  log.push(all());
  b.persist();
  log.push(all());
  a.play();
  log.push(state(a));
  await wait(50);
  log.push(all());
  return log;
});

test('subclasses', () => {
  class Mine extends Animation {
    constructor() { super(new KeyframeEffect(null, null, 5)); this.mine = 1 }
  }
  const a = new Mine();
  a.play();
  return [a instanceof Mine, a.mine, state(a)];
});
