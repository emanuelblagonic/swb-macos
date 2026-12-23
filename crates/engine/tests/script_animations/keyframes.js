const read = keyframes => {
  try {
    return new KeyframeEffect(null, keyframes, 100).getKeyframes().map(k => {
      // Chrome lists the properties of a keyframe in no fixed order.
      const {offset, easing, composite, computedOffset, ...values} = k;
      return [offset, computedOffset, easing, composite,
        Object.entries(values).sort(([a], [b]) => a < b ? -1 : 1)];
    });
  } catch (error) {
    return String(error);
  }
};

test('list of keyframes', () => [
  read([{opacity: 1}]),
  read([{opacity: 0}, {opacity: .5}, {opacity: .7}, {opacity: 1}]),
  read([{opacity: 0}, {opacity: .5, offset: .8}, {opacity: .7}, {opacity: 1}]),
  read([{opacity: 0, offset: .2}, {opacity: 1, offset: .2}, {offset: null}]),
  read([null, undefined, {}]),
  read(new Set([{left: '1px'}, {left: '2px'}])),
  read((function* () { yield {left: '1px'}; yield {left: '2px'} })()),
]);

test('lists of property values', () => [
  read({opacity: 1}),
  read({opacity: [0, 1], width: ['1px', '2px', '3px']}),
  read({opacity: [0, 1, 0], offset: [0, .2]}),
  read({opacity: [0, 1], offset: [.1, .2, .3]}),
  read({opacity: [0, 1, 0], easing: ['ease-in', 'ease-out'], composite: ['add', 'auto']}),
  read({opacity: [], left: '5px'}),
  read({offset: [0, 1], easing: 'ease'}),
  read({opacity: {[Symbol.iterator]: null, toString: () => '.5'}}),
]);

test('names', () => [
  read({backgroundColor: 'red', 'background-color': 'blue'}),
  read({cssFloat: 'left', float: 'right'}),
  read({'--My-x': [' 1', '2px']}),
  read({webkitTransform: 'none', WebkitTransform: 'none', all: 'initial'}),
  read({animationName: 'x', transitionDuration: '1s', direction: 'rtl', writingMode: 'vertical-rl'}),
  read(Object.create({opacity: 1})),
  read(Object.defineProperty({left: '1px'}, 'opacity', {value: 1, enumerable: false})),
]);

test('values', () => [
  read({left: ['calc(1px + 2px)', '5'], opacity: [0, 'x']}),
  read({color: ['red', 'rgb(0 255 0)'], width: ['1px !important', '2px']}),
  read({margin: ['1px', '1px 2px'], inset: '0'}),
  read({width: ['var(--w)', 'calc(1em + var(--w))']}),
  read({opacity: [null, undefined, '.5']}),
]);

test('easings', () => [
  'steps(2)', 'steps(2, start)', 'step-end', 'linear(0, .5, 1)', 'cubic-bezier(.1,.2,.3,.4)',
  'EASE-IN', ' ease ',
].map(easing => {
  const effect = new KeyframeEffect(null, [{easing}, {}], {easing});
  return [effect.getKeyframes()[0].easing, effect.getTiming().easing];
}));

test('order of the reads', () => {
  const log = [];
  const logged = (name, object) => new Proxy(object, {
    get(from, key) { log.push(name + ' ' + String(key)); return from[key] },
    ownKeys(from) { log.push(name + ' keys'); return Reflect.ownKeys(from) },
  });
  const frames = [logged('first', {width: '1px', opacity: 0, foo: 1, '--b': 2, color: 'red'}),
    logged('second', {offset: 1, opacity: 1})];
  document.body.animate(frames, logged('options', {duration: 5}));
  // The two members of scroll timelines are not in swb.
  return log.filter(line => !/range(Start|End)|iterator/.test(line));
});

test('timing', () => {
  const effect = new KeyframeEffect(null, null);
  const first = [effect.getTiming(), effect.getComputedTiming()];
  effect.updateTiming({duration: 100, iterations: 2.5, delay: 10, endDelay: -5, fill: 'both',
    direction: 'alternate', iterationStart: .5, easing: 'ease-in'});
  return [first, effect.getTiming(), effect.getComputedTiming()];
});

test('progress at times', () => {
  const at = (timing, times) => {
    const a = new Animation(new KeyframeEffect(null, null, timing));
    a.pause();
    return times.map(time => {
      a.currentTime = time;
      const {progress, currentIteration} = a.effect.getComputedTiming();
      return [time, progress, currentIteration, a.overallProgress];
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
    at({duration: 100, iterations: 0, iterationStart: 1.4, fill: 'both'}, [0, 1]),
    at({duration: Infinity}, [0, 1e9]),
    at({duration: 0, iterations: Infinity, fill: 'both'}, [0, 1]),
  ];
});

test('getters that change the page', () => {
  const a = box(), b = box();
  a.animate([{get opacity() { a.remove(); return .5 }}], 100);
  const effect = new KeyframeEffect(b, {opacity: [.1, .1]}, 100);
  const animation = new Animation(effect);
  animation.pause();
  effect.setKeyframes([{get opacity() { animation.effect = null; b.remove(); return .3 }},
    {opacity: .3}]);
  document.body.append(b);
  const without = css(b);
  animation.effect = effect;
  return [without, css(b), a.getAnimations().length];
});
