// The cases of M28 step 3a that need no member of step 3b: the keyframes,
// the timing and the stack through `Element.animate()` (the fork's cases
// read them through the constructors and the setters).
const effectOf = (keyframes, options = 100) => box().animate(keyframes, options).effect;
const read = keyframes => {
  try {
    return effectOf(keyframes).getKeyframes().map(k => {
      // Chrome lists the properties of a keyframe in no fixed order.
      const {offset, easing, composite, computedOffset, ...values} = k;
      return [offset, computedOffset, easing, composite,
        Object.entries(values).sort(([a], [b]) => a < b ? -1 : 1)];
    });
  } catch (error) {
    return String(error);
  }
};
const pausedAt = (element, keyframes, options, time = 50) => {
  const animation = element.animate(keyframes, options);
  animation.pause();
  animation.currentTime = time;
  return animation;
};

test('animate: the animation', () => {
  const element = box();
  const a = element.animate({opacity: [0, 1]}, {duration: 1000, id: 'x'});
  return [a instanceof Animation, a.constructor.name, a.id, a.playState, a.pending,
    a.startTime, a.currentTime, a.playbackRate, a.replaceState,
    a.effect instanceof KeyframeEffect, a.effect.target === element,
    a.timeline === document.timeline, a.effect.composite, a.effect.pseudoElement,
    a.effect === a.effect, element.getAnimations()[0] === a,
    document.getAnimations().includes(a)];
});

test('animate: list of keyframes', () => [
  read([{opacity: 1}]),
  read([{opacity: 0}, {opacity: .5}, {opacity: .7}, {opacity: 1}]),
  read([{opacity: 0}, {opacity: .5, offset: .8}, {opacity: .7}, {opacity: 1}]),
  read([{opacity: 0, offset: .2}, {opacity: 1, offset: .2}, {offset: null}]),
  read([null, undefined, {}]),
  read(new Set([{left: '1px'}, {left: '2px'}])),
  read([{opacity: 0, easing: 'ease-in', composite: 'add'}, {opacity: 1, composite: 'auto'}]),
]);

test('animate: lists of property values', () => [
  read({opacity: 1}),
  read({opacity: [0, 1], width: ['1px', '2px', '3px']}),
  read({opacity: [0, 1, 0], offset: [0, .2]}),
  read({opacity: [0, 1], offset: [.1, .2, .3]}),
  read({opacity: [0, 1, 0], easing: ['ease-in', 'ease-out'], composite: ['add', 'auto']}),
  read({opacity: [], left: '5px'}),
  read({offset: [0, 1], easing: 'ease'}),
]);

test('animate: names', () => [
  read({backgroundColor: 'red', 'background-color': 'blue'}),
  read({cssFloat: 'left', float: 'right'}),
  read({cssOffset: '10px', offset: 0.5}),
  read({'--My-x': [' 1', '2px']}),
  read({webkitTransform: 'none', WebkitTransform: 'none', all: 'initial'}),
  read({animationName: 'x', transitionDuration: '1s', direction: 'rtl', writingMode: 'vertical-rl'}),
  read(Object.create({opacity: 1})),
]);

test('animate: values', () => [
  read({left: ['calc(1px + 2px)', '5'], opacity: [0, 'x']}),
  read({color: ['red', 'rgb(0 255 0)', '#00f8'], width: ['1px !important', '2px']}),
  read({margin: ['1px', '1px 2px'], inset: '0'}),
  read({width: ['var(--w)', 'calc(1em + var(--w))']}),
  read({transform: ['translateX(10px) rotate(1turn)', 'none'], filter: 'blur(2px)'}),
  read({opacity: [null, undefined, '.5']}),
]);

test('animate: easings', () => [
  'steps(2)', 'steps(2, start)', 'step-end', 'linear(0, .5, 1)', 'cubic-bezier(.1,.2,.3,.4)',
  'EASE-IN', ' ease ',
].map(easing => {
  const effect = effectOf([{easing}, {}], {duration: 100, easing});
  return [effect.getKeyframes()[0].easing, effect.getTiming().easing];
}));

test('animate: timing', () => {
  const first = effectOf(null, {});
  const many = effectOf(null, {duration: 100, iterations: 2.5, delay: 10, endDelay: -5,
    fill: 'both', direction: 'alternate', iterationStart: .5, easing: 'ease-in'});
  const number = effectOf(null, 250);
  return [first.getTiming(), many.getTiming(), number.getTiming(),
    effectOf(null, {duration: Infinity, iterations: Infinity}).getTiming()];
});

test('animate: progress at times', () => {
  const at = (timing, times) => {
    const a = box().animate(null, timing);
    a.pause();
    return times.map(time => {
      a.currentTime = time;
      const {progress, currentIteration, localTime, activeDuration, endTime} =
        a.effect.getComputedTiming();
      return [time, progress, currentIteration, localTime, activeDuration, endTime];
    });
  };
  const many = {duration: 100, delay: 10, endDelay: 20, iterations: 2.5, iterationStart: .5,
    direction: 'alternate', easing: 'ease-in', fill: 'both'};
  return [
    at(many, [-5, 0, 10, 60, 150, 260, 270, 280, 500]),
    at({duration: 100, endDelay: -50}, [0, 49, 50, 80, 100]),
    at({duration: 100, iterations: 3, direction: 'reverse', fill: 'forwards'}, [0, 100, 250, 300]),
    at({duration: 0, iterations: 3, fill: 'both'}, [-1, 0, 1]),
    at({duration: 100, iterations: 0, fill: 'both'}, [0, 1]),
    at({duration: Infinity}, [0, 1e9]),
    at({duration: 100, easing: 'steps(4, jump-both)'}, [0, 30, 99]),
  ];
});

test('animate: values at times', () => {
  const at = (keyframes, options, times, property = 'opacity') => {
    const element = box('position: absolute; opacity: .5; width: 10px');
    const a = element.animate(keyframes, options);
    a.pause();
    return times.map(time => {
      a.currentTime = time;
      return css(element, property);
    });
  };
  return [
    at({opacity: [0, 1]}, {duration: 100, delay: 20, fill: 'backwards'}, [0, 20, 70, 120]),
    at({opacity: [0, 1]}, {duration: 100, direction: 'alternate', iterations: 2}, [50, 150, 199]),
    at({opacity: 1}, 100, [0, 50]),
    at([{opacity: 0, offset: .5}], 100, [0, 25, 50, 75]),
    at({width: ['0px', '100px']}, {duration: 100, easing: 'ease-in-out'}, [25, 50], 'width'),
    at({width: ['0px', '100px']}, {duration: 100, iterationStart: .5, iterations: 1}, [0, 49],
      'width'),
  ];
});

test('animate: two CSS animations with an implicit keyframe', () => {
  const element = box('opacity: .8; animation: low 1s linear paused, high 1s linear paused');
  const all = element.getAnimations();
  return [0, 250, 500, 1000].map(time => {
    for (const a of all) a.currentTime = time;
    return css(element);
  }).concat([all.map(a => a.animationName)]);
});

test('animate: the stack', () => {
  const element = box('opacity: .5');
  const values = [];
  const a = pausedAt(element, {opacity: [.1, .1]}, 1000);
  values.push(css(element));
  const b = pausedAt(element, {opacity: [.2, .2]}, {duration: 1000, composite: 'add'});
  values.push(css(element));
  const c = pausedAt(element, {opacity: [.3, .7]}, {duration: 100, composite: 'accumulate'});
  values.push(css(element));
  c.cancel();
  b.cancel();
  values.push(css(element));
  a.cancel();
  values.push(css(element));
  const important = box();
  important.style.setProperty('opacity', '.3', 'important');
  pausedAt(important, {opacity: [0, 0]}, 1000);
  values.push(css(important));
  const moving = box('position: absolute; animation: move 1s linear -500ms paused');
  values.push(css(moving, 'left'));
  pausedAt(moving, {left: ['7px', '7px']}, 1000);
  values.push(css(moving, 'left'), moving.getAnimations().map(x => x.constructor.name));
  // An implicit keyframe takes the value of the CSS animation below.
  const under = box('position: absolute; animation: move 1s linear -500ms paused');
  css(under, 'left');
  pausedAt(under, [{left: '20px'}], 100);
  values.push(css(under, 'left'));
  return values;
});

test('animate: a CSS animation of the same style change', () => {
  // Chromium puts a CSS animation that the next style change makes above an
  // animation of a script made before it (Web Animations 1 §5.4.2 puts all
  // CSS animations below).
  const under = box('position: absolute; animation: move 1s linear -500ms paused');
  pausedAt(under, [{left: '20px'}], 100);
  return [css(under, 'left'), under.getAnimations().map(a => a.constructor.name)];
});

test('animate: a running transition under an effect', () => {
  const element = box('opacity: 1; transition: opacity 1s linear');
  css(element);
  element.style.opacity = 0;
  css(element);
  const [transition] = element.getAnimations();
  transition.pause();
  transition.currentTime = 500;
  const values = [css(element)];
  const a = pausedAt(element, {opacity: [.1, .1]}, 1000);
  values.push(css(element));
  const b = pausedAt(element, {opacity: [.2, .2]}, {duration: 1000, composite: 'add'});
  values.push(css(element), element.getAnimations().map(x => x.constructor.name));
  a.cancel();
  b.cancel();
  values.push(css(element));
  return values;
});

test('animate: pseudo-elements', () => {
  const element = document.getElementById('pseudo');
  const a = pausedAt(element, {opacity: [0, 1]}, {duration: 100, pseudoElement: ':before'});
  const before = () => getComputedStyle(element, '::before').opacity;
  const values = [a.effect.pseudoElement, before(), css(element), element.getAnimations().length,
    element.getAnimations({subtree: true}).length, document.getAnimations().includes(a)];
  a.cancel();
  values.push(before(), element.getAnimations({subtree: true}).length);
  return values;
});

test('animate: getAnimations() in composite order', () => {
  const parent = box('position: absolute; animation: move 1s; transition: opacity 1s');
  const child = document.createElement('div');
  parent.append(child);
  css(parent);
  parent.style.opacity = 0;
  css(parent);
  const first = child.animate({opacity: [0, 1]}, 1000);
  const second = parent.animate({opacity: [0, 1]}, 1000);
  const third = parent.animate({opacity: [0, 1]}, {duration: 1000, delay: 500});
  const names = list => list.map(x => x.constructor.name +
    ([first, second, third].includes(x) ? [first, second, third].indexOf(x) : ''));
  const values = [names(parent.getAnimations()), names(parent.getAnimations({subtree: true})),
    names(document.getAnimations().filter(x => [parent, child].includes(x.effect.target)))];
  second.finish();
  third.pause();
  values.push(names(parent.getAnimations()));
  return values;
});

test('animate: playback', async () => {
  const log = [];
  const a = box().animate({opacity: [0, 1]}, 1000);
  a.ready.then(() => log.push('ready'));
  a.finished.then(() => log.push('finished'));
  log.push(state(a));
  await a.ready;
  log.push([a.playState, a.pending, a.startTime !== null]);
  a.pause();
  log.push([a.playState, a.pending]);
  await a.ready;
  log.push([a.playState, a.pending]);
  a.currentTime = 250;
  log.push(state(a));
  a.play();
  log.push([a.playState, a.pending]);
  a.finish();
  log.push(state(a));
  await 0;
  await 0;
  log.push('microtasks');
  const b = box().animate({opacity: [0, 1]}, 1000);
  const {ready, finished} = b;
  b.cancel();
  log.push(state(b), ready === b.ready, finished === b.finished);
  await ready.catch(error => log.push('b ready ' + error.name));
  await finished.catch(error => log.push('b finished ' + error.name));
  b.play();
  log.push([b.playState, b.pending]);
  return log;
});

test('animate: the end and the rest', async () => {
  const element = box();
  const a = element.animate({opacity: [0, 1]}, 50);
  const b = element.animate({opacity: [0, .5]}, {duration: 50, fill: 'forwards'});
  await Promise.all([a.finished, b.finished]);
  const values = [state(a), state(b), element.getAnimations().length, css(element)];
  await wait(100);
  values.push(state(a), element.getAnimations().length, css(element));
  a.play();
  values.push([a.playState, a.pending], element.getAnimations().length);
  return values;
});

test('animate: playback rates', async () => {
  const log = [];
  const a = box().animate({opacity: [0, 1]}, 1000);
  a.pause();
  a.currentTime = 200;
  a.playbackRate = 2;
  log.push(state(a));
  a.playbackRate = -1;
  log.push(state(a), a.effect.getComputedTiming().progress);
  a.currentTime = 0;
  log.push(state(a));
  const b = box().animate({opacity: [0, 1]}, 1000);
  b.playbackRate = 0;
  log.push(state(b));
  const c = box().animate({opacity: [0, 1]}, 1000);
  c.playbackRate = -1;
  log.push(state(c));
  await c.ready;
  log.push([c.playState, c.pending, c.currentTime]);
  const d = box().animate({opacity: [0, 1]}, 1000);
  d.finish();
  d.playbackRate = -2;
  log.push(state(d));
  return log;
});

test('animate: the timeline option', () => {
  const element = box();
  const a = element.animate({opacity: [0, 1]}, {duration: 1000, timeline: null});
  const values = [a.timeline, state(a)];
  a.currentTime = 500;
  values.push(state(a), css(element), element.getAnimations().length);
  a.play();
  values.push(state(a));
  const b = element.animate({opacity: [0, 1]}, {duration: 1000, timeline: document.timeline});
  values.push(b.timeline === document.timeline, [b.playState, b.pending]);
  return values;
});
