// The specified and the computed text of math functions with several units, `infinity` and `NaN`.
(() => {
  const el = document.getElementById('a'), out = [];
  const t = (prop, css) => { el.style[prop] = ''; el.style[prop] = css; const s = el.style[prop]; const c = getComputedStyle(el)[prop]; el.style[prop] = ''; out.push(`${prop}: ${css} = ${s} | ${c}`); };
  for (const w of ['calc(1in + 1px)', 'calc(1cm)', 'calc(1in)', 'calc(10mm + 1em)', 'calc(1pt + 1pc)', 'calc(40q)', 'max(1in, 50px)', 'min(1in, 10%)', 'min(1em, 10px)', 'max(1em, 2em)', 'clamp(10px, 20px, 30px)', 'clamp(1px, 1in, 50px)', 'clamp(10px, 5%, 30px)', 'clamp(10px, 1em, 30px)', 'clamp(1em, 2em, 3em)', 'clamp(none, 5px, 10px)', 'clamp(none, 5em, 10px)', 'clamp(1em, 5px, none)', 'clamp(none, 5px, none)', 'clamp(none, none, 5px)', 'clamp(1px, 2px)', 'min(10px)', 'max(10px, 5px + 1in)', 'calc(1px + min(2px, 3px))', 'calc(1px + max(1em, 3px))', 'calc(1px / 0)', 'calc(-1px / 0)', 'calc(0px / 0)', 'calc(1px * infinity)', 'calc(1em / 0)', 'calc(1% / 0)', 'calc(1px * NaN)', 'clamp(none, 5em, none)', 'clamp(none, 10%, none)', 'clamp(none, 1em + 10%, none)', 'clamp(none, min(1em, 10%), none)', 'max(NaN * 1px, 5px)', 'min(5px, NaN * 1px)', 'clamp(1px, NaN * 1px, 5px)', 'clamp(1px, 5px, NaN * 1px)', 'clamp(NaN * 1px, 5px, 9px)', 'clamp(none, NaN * 1px, 5px)', 'max(NaN * 1px, 5em)', 'calc(10px + 1px / 0)', 'calc(1em + 1px / 0)', 'calc(10% + 1px / 0)', 'calc(1em + 0px / 0)', 'calc(1px * pi)', 'calc(1px * e)', 'calc((1px + 1em) / 0)', 'min(1px / 0, 5px)']) t('width', w);
  for (const o of ['calc(1 / 2)', 'min(0.5, 0.25)', 'clamp(0, 0.7, 0.5)', 'calc(1 / 0)', 'calc(10% + 0.1)', 'max(10%, 20%)', 'calc(10% * 3)', 'clamp(none, 80%, 30%)']) t('opacity', o);
  for (const d of ['calc(100ms + 1s)', 'calc(500ms)', 'min(1s, 100ms)', 'clamp(1s, 2s, 500ms)', 'calc(1s / 0)']) t('transitionDuration', d);
  for (const z of ['calc(1 + 2)', 'calc(5 / 2)', 'max(1, 3)', 'clamp(1, 7, 3)', 'calc(1 / 0)']) t('zIndex', z);
  for (const l of ['calc(1in + 1em)', 'calc(1.5 * 2)', 'clamp(1, 2, 1.5)']) t('lineHeight', l);
  for (const r of ['calc(10deg + 1rad)', 'clamp(1deg, 200deg, 0.25turn)', 'calc(1deg / 0)', 'calc(-1turn / 0)', 'calc(1turn * 0 / 0)', '1e30deg', '2.8e15deg']) t('rotate', r);
  for (const r of ['rotate(1e30deg)', 'rotate(calc(-1deg / 0))', 'rotate(calc(NaN * 1deg))']) t('transform', r);
  t('transform', 'translate(calc(1in - 1px), min(1in, 2in))');
  t('margin', 'calc(1in) calc(2.54cm + 4px)');
  t('font', 'calc(1in / 2) Arial');
  t('gridTemplateColumns', 'calc(1in + 1px) minmax(min(1in, 20px), 1fr)');
  return out.join('\n');
})()
