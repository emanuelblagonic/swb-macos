const target = document.getElementById('box');
const moving = (options = 1000) => target.animate({opacity: [0, 1]}, options);

test('keyframes argument', () => attempts({
  none: () => target.animate(),
  string: () => target.animate('x'),
  number: () => target.animate(5),
  null: () => target.animate(null, 100),
  undefined: () => target.animate(undefined, 100),
  emptyList: () => target.animate([], 100),
  emptyObject: () => target.animate({}, 100),
  function: () => target.animate(() => 1, 100),
  listOfNumbers: () => target.animate([1], 100),
  listWithNull: () => target.animate([null, undefined, {opacity: 1}], 100),
  offsetAbove1: () => target.animate([{offset: 2}], 1),
  offsetBelow0: () => target.animate([{offset: -1}], 1),
  offsetText: () => target.animate([{offset: 'x'}], 1),
  offsetNumberText: () => target.animate([{offset: '0.5'}], 1),
  offsetPercentage: () => target.animate([{offset: '50%'}], 1),
  offsetOrder: () => target.animate([{offset: .6}, {offset: .5}], 1),
  offsetListOrder: () => target.animate({offset: [.6, .5], opacity: [0, 1]}, 1),
  offsetListAbove1: () => target.animate({offset: [2], opacity: [0, 1]}, 1),
  easing: () => target.animate([{easing: 'x'}], 1),
  easingOfProperties: () => target.animate({easing: 'x', opacity: [0, 1]}, 1),
  easingUnused: () => target.animate({easing: ['linear', 'linear', 'x'], opacity: [0, 1]}, 1),
  composite: () => target.animate([{composite: 'x'}], 1),
  compositeOfProperties: () => target.animate({composite: ['x'], opacity: 1}, 1),
  getterThatThrows: () => target.animate([{get opacity() { throw new RangeError('getter') }}], 1),
}));

test('options', () => attempts({
  negativeDuration: () => target.animate({}, -1),
  nanDuration: () => target.animate({}, NaN),
  textDuration: () => target.animate({}, 'x'),
  autoAsNumber: () => target.animate({}, 'auto'),
  infiniteDuration: () => target.animate({}, Infinity),
  auto: () => target.animate({}, {duration: 'auto'}),
  numberText: () => target.animate({}, {duration: '100'}),
  nullDuration: () => target.animate({}, {duration: null}),
  negativeIterations: () => target.animate({}, {iterations: -1}),
  nanIterations: () => target.animate({}, {iterations: NaN}),
  infiniteIterations: () => target.animate({}, {duration: 1, iterations: Infinity}),
  negativeIterationStart: () => target.animate({}, {iterationStart: -1}),
  nanIterationStart: () => target.animate({}, {iterationStart: NaN}),
  nanDelay: () => target.animate({}, {delay: NaN}),
  infiniteEndDelay: () => target.animate({}, {endDelay: -Infinity}),
  fill: () => target.animate({}, {fill: 'x'}),
  direction: () => target.animate({}, {direction: 'x'}),
  easing: () => target.animate({}, {easing: 'x'}),
  emptyEasing: () => target.animate({}, {easing: ''}),
  composite: () => target.animate({}, {composite: 'x'}),
  null: () => target.animate({}, null),
  list: () => target.animate({}, []),
  pseudoWithoutColons: () => target.animate({}, {pseudoElement: 'before'}),
  pseudoUnknown: () => target.animate({}, {pseudoElement: '::x'}),
  pseudoEmpty: () => target.animate({}, {pseudoElement: ''}),
  pseudoLegacy: () => target.animate({}, {pseudoElement: ':before'}),
  pseudoPlaceholder: () => target.animate({}, {pseudoElement: '::placeholder'}),
  pseudoSelection: () => target.animate({}, {pseudoElement: '::selection'}),
  pseudoNull: () => target.animate({}, {pseudoElement: null}),
  timelineNull: () => target.animate({}, {timeline: null}),
  timelineNumber: () => target.animate({}, {timeline: 5}),
}));

test('constructors', () => attempts({
  animation: () => new Animation(),
  animationNull: () => new Animation(null, null),
  animationNumber: () => new Animation(5),
  animationTimeline: () => new Animation(null, 5),
  effectNone: () => new KeyframeEffect(),
  effectOneNull: () => new KeyframeEffect(null),
  effectNull: () => new KeyframeEffect(null, null),
  effectNumber: () => new KeyframeEffect(5, null),
  effectDocument: () => new KeyframeEffect(document, null),
  effectDuration: () => new KeyframeEffect(target, null, -5),
  effectCopy: () => new KeyframeEffect(new KeyframeEffect(target, {opacity: 1}, 5)),
  animationEffect: () => new AnimationEffect(),
  animationTimelineBase: () => new AnimationTimeline(),
  timeline: () => new DocumentTimeline(),
  timelineNan: () => new DocumentTimeline({originTime: NaN}),
  timelineNumber: () => new DocumentTimeline(5),
  event: () => new AnimationPlaybackEvent(),
  eventNan: () => new AnimationPlaybackEvent('x', {currentTime: NaN}),
  eventTimes: () => new AnimationPlaybackEvent('x', {currentTime: 5, timelineTime: 6}),
}));

test('members', () => attempts({
  currentTimeNull: () => { moving().currentTime = null },
  currentTimeNan: () => { moving().currentTime = NaN },
  startTimeNan: () => { moving().startTime = NaN },
  finishInfinite: () => moving({duration: 1, iterations: Infinity}).finish(),
  finishRate0: () => {
    const a = moving();
    a.playbackRate = 0;
    a.finish();
  },
  reverseInfinite: () => moving({duration: 1, iterations: Infinity}).reverse(),
  playBackwardsInfinite: () => {
    const a = moving({duration: 1, iterations: Infinity});
    a.cancel();
    a.playbackRate = -1;
    a.play();
  },
  pauseBackwardsInfinite: () => {
    const a = moving({duration: 1, iterations: Infinity});
    a.cancel();
    a.playbackRate = -1;
    a.pause();
  },
  playbackRateNan: () => { moving().playbackRate = NaN },
  updatePlaybackRateNone: () => moving().updatePlaybackRate(),
  effectNumber: () => { moving().effect = 5 },
  timelineNumber: () => { moving().timeline = 5 },
  updateDuration: () => moving().effect.updateTiming({duration: -5}),
  updateEasing: () => moving().effect.updateTiming({easing: 'x'}),
  setKeyframes: () => moving().effect.setKeyframes([{offset: 5}]),
  setKeyframesNone: () => moving().effect.setKeyframes(),
  target: () => { moving().effect.target = 5 },
  pseudo: () => { moving().effect.pseudoElement = '::x' },
  commitWithoutEffect: () => new Animation().commitStyles(),
  commitPseudo: () => moving({duration: 1000, pseudoElement: '::before'}).commitStyles(),
  commitDetached: () =>
    document.createElement('p').animate({opacity: [0, 1]}, 1000).commitStyles(),
  commitNotRendered: () => box('display: none').animate({opacity: [0, 1]}, 1000).commitStyles(),
}));

test('a refused change leaves the timing', () => {
  const {effect} = moving();
  attempt(() => effect.updateTiming({duration: 5, easing: 'x'}));
  attempt(() => effect.setKeyframes([{offset: 5}]));
  effect.composite = 'x';
  return [effect.getTiming(), effect.getKeyframes().length, effect.composite];
});

test('interfaces', () => {
  const kinds = [Animation, KeyframeEffect, AnimationEffect, DocumentTimeline, AnimationTimeline,
    AnimationPlaybackEvent];
  const a = moving();
  return [
    kinds.map(kind => [kind.name, kind.length, Object.getPrototypeOf(kind).name]),
    Element.prototype.animate.length,
    a.updatePlaybackRate.length,
    a.effect.setKeyframes.length,
    a.effect.updateTiming.length,
    Object.prototype.toString.call(a),
    document.timeline.duration,
    'animate' in Document.prototype,
  ];
});
