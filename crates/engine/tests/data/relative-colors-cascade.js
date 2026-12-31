// Relative colors in the cascade. Measured in Chrome 159; each line: `case = answer`.
(() => {
  const $ = (id) => document.getElementById(id), out = [];
  const row = (name, value) => out.push(`${name} = ${value}`);
  const computed = (el, prop) => getComputedStyle(el).getPropertyValue(prop);
  const t = (el, prop, css) => {
    el.style.setProperty(prop, css);
    row(`${prop}: ${css}`, `${el.style.getPropertyValue(prop)} | ${computed(el, prop)}`);
    el.style.removeProperty(prop);
  };
  const p = $('p');
  // The color of the element that has the value, also if it is inherited.
  row('inherited background', computed($('inherit'), 'background-color'));
  row('inherited by a child', computed($('child'), 'background-color'));
  // In the property `color` it is the color of the parent.
  for (const v of ['rgb(from currentcolor r g b / 0.5)', 'oklch(from currentcolor calc(l + 0.2) c h)',
    'contrast-color(currentcolor)', 'color-mix(in srgb, rgb(from currentcolor r g b / 0.5), red)']) t(p, 'color', v);
  p.style.color = 'oklch(from currentcolor l c h)';
  t(p, 'background-color', 'rgb(from currentcolor r g b)');
  p.style.color = '';
  // Custom properties.
  row('--soft', computed(p, '--soft'));
  t(p, 'background-color', 'var(--soft)');
  t(p, 'background-color', 'oklch(from var(--brand) var(--l) c h)');
  t(p, 'background-color', 'hsl(from var(--brand) h s calc(l * var(--l)))');
  t(p, 'background-color', 'rgb(from var(--soft) r g b / calc(alpha * 2))');
  row('registered', computed(p, '--reg'));
  row('registered list', computed(p, '--reg2'));
  t(p, '--reg', 'rgb(from currentcolor calc(r + 10) g b)');
  t(p, '--reg', 'color-mix(in srgb, rgb(from red r g b), currentcolor)');
  t(p, '--reg', 'contrast-color(currentcolor)');
  t(p, '--reg', 'alpha(from currentcolor / 0.3)');
  p.style.setProperty('--reg', 'rgb(from currentcolor r g b / 0.5)');
  t(p, 'background-color', 'var(--reg)');
  p.style.removeProperty('--reg');
  // A size of the element in a channel.
  t(p, 'background-color', 'rgb(from red calc(1em / 1px) g b)');
  t(p, 'border-top-color', 'rgb(from red r calc(1lh / 1px) b)');
  // Other properties.
  t(p, 'border-color', 'rgb(from red r g b) rgb(from blue r g b / 0.5)');
  t(p, 'border-top', '1px solid rgb(from red r g b / 0.5)');
  t(p, 'outline-color', 'contrast-color(#123456)');
  t(p, 'text-decoration-color', 'hsl(from currentcolor h s calc(l + 10))');
  t(p, 'box-shadow', 'rgb(from currentcolor r g b / 0.3) 0px 1px 2px');
  t(p, 'text-shadow', 'rgb(from red r g b / 0.3) 0px 1px 2px');
  t(p, 'background', 'rgb(from red r g b / 0.5)');
  t(p, 'background-image', 'linear-gradient(rgb(from red r g b), rgb(from currentcolor r g b / 0))');
  t(p, 'background-image', 'linear-gradient(in oklch, oklch(from red l c h), blue)');
  t(p, 'caret-color', 'rgb(from currentcolor r g b / 0.5)');
  t(p, 'accent-color', 'oklch(from red l c h)');
  t($('r'), 'fill', 'rgb(from currentcolor r g b / 0.5)');
  t($('r'), 'stop-color', 'oklch(from red l c h)');
  t(p, 'filter', 'drop-shadow(0px 1px 2px rgb(from red r g b / 0.5))');
  // Scripts.
  for (const v of ['rgb(from red r g b)', 'RGB(FROM red R G B / 50%)', 'rgb(from red r g)', 'rgb(from red r, g, b)',
    'oklch(from var(--x) l c h)', 'contrast-color(red)', 'contrast-color(red, blue)', 'alpha(from red)',
    'alpha(from red / 0.5)', 'color(from red display-p3-linear r g b)', 'color(from red hsl h s l)']) {
    row(`supports ${v}`, CSS.supports('color', v));
  }
  const ctx = $('c').getContext('2d');
  for (const v of ['rgb(from red g r b)', 'rgb(from red r g b / 0.5)', 'oklch(from red l c h)', 'contrast-color(red)',
    'rgb(from currentcolor r g b)']) {
    ctx.fillStyle = '#123456';
    ctx.fillStyle = v;
    row(`fillStyle ${v}`, ctx.fillStyle);
  }
  // Transitions and animations.
  const at = (from, to) => {
    const a = p.animate({ backgroundColor: [from, to] }, 1000);
    a.pause();
    a.currentTime = 250;
    row(`${from} to ${to}`, computed(p, 'background-color'));
    a.cancel();
  };
  at('rgb(from red r g b)', 'rgb(from blue r g b)');
  at('red', 'rgb(from blue r g b / 0.5)');
  at('oklch(from red l c h)', 'oklch(from blue l c h)');
  at('rgb(from currentcolor r g b)', 'red');
  at('contrast-color(currentcolor)', 'red');
  return out.join('\n');
})()
