const paused = (element, keyframes, options, time = 50) => {
  const animation = element.animate(keyframes, options);
  animation.pause();
  animation.currentTime = time;
  return animation;
};

test('values', () => {
  const at = (keyframes, times, options = {duration: 100, fill: 'both'}) => {
    const element = box('position: absolute');
    const a = element.animate(keyframes, options);
    a.pause();
    return times.map(time => {
      a.currentTime = time;
      return css(element);
    });
  };
  return [
    at([{opacity: 0, easing: 'steps(2)'}, {opacity: .5, offset: .5}, {opacity: 1}],
      [0, 20, 30, 60, 100]),
    at([{opacity: .1}, {opacity: .3, offset: .5}, {opacity: .5, offset: .5},
      {opacity: .7, offset: .5}, {opacity: .9}], [0, 25, 49.9, 50, 75]),
    at({opacity: [0, 1]}, [-10, 0, 100, 110], {duration: 100}),
    at({opacity: [0, 1]}, [50], {duration: 100, easing: 'steps(1)'}),
  ];
});

test('composite operations', () => {
  const cases = [
    ['opacity', '.4', ['.1', '.3']],
    ['width', '100px', ['10px', '30px']],
    ['transform', 'translateX(10px)', ['scale(2)', 'scale(3)']],
    ['transform', 'translateX(10px)', ['translateX(2px)', 'translateX(4px)']],
    ['transform', 'scale(2)', ['scale(3)', 'scale(3)']],
    ['transform', 'none', ['rotate(10deg)', 'rotate(30deg)']],
    ['color', 'rgb(10, 20, 30)', ['rgb(1, 2, 3)', 'rgb(3, 4, 5)']],
    ['filter', 'blur(1px)', ['blur(2px)', 'blur(4px)']],
    ['zIndex', '3', ['4', '4']],
    ['display', 'block', ['flex', 'flex']],
  ];
  return cases.map(([property, value, list]) => [property, value,
    ...['replace', 'add', 'accumulate'].map(composite => {
      const element = box('position: absolute');
      element.style[property] = value;
      paused(element, {[property]: list}, {duration: 100, composite});
      const result = css(element, property);
      element.remove();
      return result;
    })]);
});

test('implicit keyframes', () => {
  const element = box('opacity: .5');
  const a = paused(element, {opacity: 1}, 100);
  paused(element, {opacity: 0}, 100);
  const values = [css(element)];
  element.style.opacity = 0;
  values.push(css(element));
  a.cancel();
  values.push(css(element));
  return values;
});

test('custom properties', () => {
  const element = box('--x: 4; width: calc(var(--w, 1) * 1px)');
  const a = paused(element, {'--x': ['1', '3'], '--w': ['10', '20']}, 100, 20);
  const read = () => [getComputedStyle(element).getPropertyValue('--x'), css(element, 'width')];
  const values = [read()];
  a.currentTime = 60;
  values.push(read());
  return values;
});

test('scripts, CSS animations and transitions', () => {
  const element = box('opacity: 1; transition: opacity 1s linear');
  css(element);
  element.style.opacity = 0;
  css(element);
  const [transition] = element.getAnimations();
  transition.pause();
  transition.currentTime = 500;
  const values = [css(element)];
  const a = paused(element, {opacity: [.1, .1]}, 1000);
  values.push(css(element));
  a.effect.composite = 'add';
  values.push(css(element));
  const names = element.getAnimations().map(x => x.constructor.name);
  a.cancel();
  values.push(css(element), names);
  const moving = box('position: absolute; animation: move 1s linear -500ms paused');
  values.push(css(moving, 'left'));
  paused(moving, {left: ['7px', '7px']}, 1000);
  values.push(css(moving, 'left'), moving.getAnimations().map(x => x.constructor.name));
  const important = box();
  important.style.setProperty('opacity', '.3', 'important');
  paused(important, {opacity: [0, 0]}, 1000);
  values.push(css(important));
  return values;
});

test('changes of an effect', () => {
  const element = box(), other = box();
  const a = paused(element, {opacity: [0, 1]}, 1000, 500);
  const values = [css(element)];
  const {effect} = a;
  effect.setKeyframes({opacity: [.2, .4]});
  values.push(css(element));
  effect.setKeyframes(null);
  values.push(css(element), effect.getKeyframes());
  effect.setKeyframes({opacity: [.2, .4]});
  effect.updateTiming({easing: 'step-end'});
  values.push(css(element));
  effect.updateTiming({duration: 250});
  values.push(css(element), a.playState);
  effect.updateTiming({fill: 'forwards'});
  values.push(css(element));
  effect.target = other;
  values.push(css(element), css(other), element.getAnimations().length);
  const b = new Animation(effect);
  values.push(a.effect, a.playState, b.effect === effect, css(other));
  b.currentTime = 100;
  values.push(css(other), other.getAnimations()[0] === b);
  effect.target = null;
  values.push(css(other), other.getAnimations().length);
  return values;
});

test('pseudo-elements', () => {
  const element = document.getElementById('pseudo');
  const a = paused(element, {opacity: [0, 1]}, {duration: 100, pseudoElement: ':before'});
  const before = () => getComputedStyle(element, '::before').opacity;
  const values = [a.effect.pseudoElement, before(), css(element), element.getAnimations().length,
    element.getAnimations({subtree: true}).length];
  a.effect.pseudoElement = null;
  values.push(before(), css(element), element.getAnimations().length);
  a.cancel();
  return values;
});

test('commitStyles()', () => {
  const element = box('position: absolute; opacity: .5');
  const style = () => element.getAttribute('style').split(/; ?/).filter(Boolean).sort();
  const values = [];
  const a = element.animate({opacity: .2, margin: '3px', width: '50%', '--q': '7',
    transform: 'translateX(10%)'}, 100);
  a.finish();
  a.commitStyles();
  values.push(style());
  const b = paused(element, {opacity: .9}, {duration: 100, composite: 'add'});
  b.commitStyles();
  values.push(style());
  paused(element, {opacity: 0}, 100);
  b.commitStyles();
  values.push(style());
  const c = paused(element, {color: ['var(--none)', 'red'], fontSize: ['2em', '2em']}, 100, 0);
  c.commitStyles();
  values.push(style());
  const past = box();
  paused(past, {opacity: [0, .4]}, 100, 150).commitStyles();
  values.push(past.getAttribute('style'));
  return values;
});

test('a CSS animation changed by a script', () => {
  const element = box('position: absolute; animation: move 1s linear paused');
  const other = box();
  const [a] = element.getAnimations();
  a.currentTime = 500;
  const values = [a.effect.getTiming(), css(element, 'left')];
  a.effect.updateTiming({duration: 2000});
  values.push(css(element, 'left'));
  a.effect.setKeyframes({left: ['0px', '1000px']});
  values.push(css(element, 'left'), a.effect.getKeyframes().length);
  a.pause();
  element.style.animationPlayState = 'running';
  css(element, 'left');
  values.push(a.playState);
  a.effect.target = other;
  values.push(element.getAnimations().length, other.getAnimations().length, a.animationName);
  a.effect = null;
  values.push(a.playState);
  element.style.animationName = 'none';
  css(element, 'left');
  values.push(a.playState);
  return values;
});

test('a transition changed by a script', () => {
  const element = box('opacity: 0; transition: opacity 1s linear');
  css(element);
  element.style.opacity = 1;
  const [a] = element.getAnimations();
  a.pause();
  a.currentTime = 250;
  const values = [css(element), a.effect.getKeyframes(), a.effect.getTiming().fill];
  a.effect.setKeyframes({opacity: [.5, .5]});
  values.push(css(element), a.transitionProperty);
  a.finish();
  values.push(element.getAnimations().length, css(element));
  return values;
});

test('targets that are not rendered', async () => {
  const element = box();
  const a = paused(element, {opacity: [0, 1]}, 100);
  const read = () => [css(element), element.getAnimations().length, a.playState];
  const values = [];
  element.style.display = 'none';
  values.push(read());
  element.remove();
  values.push(read());
  document.body.append(element);
  element.style.display = '';
  values.push(read());
  const detached = document.createElement('p');
  const b = detached.animate({opacity: [0, 1]}, 50);
  await b.finished;
  values.push(detached.getAnimations().length, b.playState);
  return values;
});

test('getAnimations()', () => {
  const element = box('position: absolute; animation: move 1s');
  const effect = () => new KeyframeEffect(element, {opacity: [0, 1]}, {duration: 100, delay: 50});
  const first = new Animation(effect()), second = new Animation(effect());
  second.play();
  first.play();
  const all = element.getAnimations();
  const values = [all.length, all[1] === first, all[2] === second];
  const listed = document.getAnimations();
  values.push(listed.includes(first), listed.indexOf(first) < listed.indexOf(second));
  first.finish();
  second.cancel();
  values.push(element.getAnimations().length);
  return values;
});

test('pseudo-elements that do not exist', () => {
  const element = box();
  const existing = document.getElementById('pseudo');
  return ['::before', '::after', '::marker'].map(pseudoElement => [element, existing].map(e => {
    const a = e.animate({opacity: 0}, {duration: 100, pseudoElement});
    const counts = [e.getAnimations().length, e.getAnimations({subtree: true}).length,
      document.getAnimations().includes(a)];
    a.cancel();
    return counts;
  }));
});
