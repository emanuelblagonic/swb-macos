const linear = 'opacity: 0; transition: opacity 1s linear';
const half = (element, options = {}) =>
  element.animate([{opacity: .5}, {opacity: .5}], {duration: 100000, ...options});
// The value (in motion: only that) and the animations of an element.
const now = element => {
  const value = +css(element);
  return [[0, .5, 1].includes(value) ? value : 'in motion',
    element.getAnimations().map(a => a.constructor.name).join()];
};
const styled = style => {
  const element = box(style);
  css(element);
  return element;
};

test('cancel in the same task', async () => {
  const element = styled(linear);
  const a = half(element);
  const values = [now(element)];
  a.cancel();
  values.push(now(element));
  await wait(300);
  return [...values, now(element)];
});

test('cancel of a fill later', async () => {
  const element = styled(linear);
  const a = half(element, {duration: 1, fill: 'forwards'});
  await wait(200);
  const values = [now(element)];
  a.cancel();
  values.push(now(element));
  await wait(300);
  return [...values, now(element)];
});

test('cancel with another transition', () => {
  const element = styled('transition: color 1s');
  const a = half(element);
  const values = [now(element)];
  a.cancel();
  return [...values, now(element)];
});

test('animate after a DOM change', () => {
  const element = styled(linear);
  const values = [];
  for (const change of [() => box(), () => { element.title = 'x'; }, () => {}]) {
    change();
    const a = half(element);
    values.push(now(element));
    a.cancel();
    values.push(now(element));
  }
  return values;
});

test('a finish without a fill', async () => {
  const element = styled(linear);
  half(element, {duration: 100});
  css(element);
  await wait(300);
  return now(element);
});

test('a base change under an effect', async () => {
  const element = styled(linear);
  const a = half(element);
  css(element);
  await wait(50);
  element.style.opacity = 1;
  const values = [now(element)];
  await wait(100);
  a.cancel();
  return [...values, now(element)];
});

test('a base change with the cancel', async () => {
  const element = styled(linear);
  const a = half(element);
  css(element);
  await wait(50);
  element.style.opacity = 1;
  a.cancel();
  return now(element);
});

test('an effect over a running transition', async () => {
  const element = styled(linear);
  element.style.opacity = 1;
  css(element);
  await wait(100);
  const a = half(element);
  const values = [now(element)];
  await wait(100);
  a.cancel();
  return [...values, now(element)];
});

test('an effect before its start', async () => {
  const element = styled(linear);
  half(element, {delay: 100000});
  css(element);
  element.style.opacity = 1;
  await wait(100);
  return now(element);
});

test('a seek out of the effect', async () => {
  const element = styled(linear);
  const a = half(element, {delay: 1000});
  a.pause();
  a.currentTime = 2000;
  const values = [now(element)];
  a.currentTime = 0;
  values.push(now(element));
  await wait(200);
  return [...values, now(element)];
});

test('a child that inherits', async () => {
  const parent = styled('color: rgb(0, 0, 0)');
  const child = document.createElement('div');
  child.style.transition = 'color 1s linear';
  parent.append(child);
  css(child, 'color');
  const a = parent.animate(
    [{color: 'rgb(100, 100, 100)'}, {color: 'rgb(100, 100, 100)'}], 100000);
  const values = [css(child, 'color')];
  a.cancel();
  values.push(css(child, 'color'), child.getAnimations().length);
  return values;
});

test('a longhand that depends on an animated one', () => {
  const element = styled(
    'color: rgb(0, 0, 0); border: 1px solid; transition: border-color 1s linear');
  const a = element.animate(
    [{color: 'rgb(100, 100, 100)'}, {color: 'rgb(100, 100, 100)'}], 100000);
  const values = [css(element, 'borderLeftColor'), element.getAnimations().length];
  a.cancel();
  return [...values, css(element, 'borderLeftColor'), element.getAnimations().length];
});
