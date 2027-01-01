// The number of words on each line of 950 paragraphs of random words (in a font whose characters have one width).
(() => {
  let seed = 7;
  const next = (from, to) => {
    seed = (seed * 48271) % 2147483647;
    return from + (seed % (to - from + 1));
  };
  const float = (side, w, h) => `<i style="float:${side};--w:${w}px;--h:${h}px"></i>`;
  const kinds = ['plain', 'left', 'right', 'both', 'stairs', 'padding', 'first', 'two first',
    'middle', 'indent', 'break', 'clamp', 'atomic', 'raised', 'clear',
    'left break', 'raised break', 'break raised', 'break left'];
  const out = [];
  for (let n = 0; n < 950; n++) {
    const kind = kinds[n % kinds.length];
    const style = n % 5 < 3 ? 'balance' : 'pretty';
    const width = [150, 200, 230, 300][next(0, 3)];
    const count = next(0, 3) ? next(4, 16) : next(2, 30);
    const most = [5, 8, 12][next(0, 2)];
    const words = [];
    for (let i = 0; i < count; i++) {
      const space = next(0, 9) / 4;
      words.push(`<s style="letter-spacing:${space}px">${'x'.repeat(next(1, most))}</s>`);
    }
    const narrow = next(2, 7) * 10;
    const height = [18, 20, 36, 40, 54, 90][next(0, 5)];
    let before = '', css = '';
    if (kind === 'left' || kind === 'padding') before = float('left', narrow, height);
    if (kind === 'right') before = float('right', narrow, height);
    if (kind === 'both') before = float('left', narrow, height) + float('right', 20, height);
    if (kind === 'stairs') before = float('left', narrow, height) + float('right', 20, height + 27);
    if (kind === 'padding') css = 'padding-top:12px';
    if (kind === 'first') words[0] = float('left', narrow, height) + words[0];
    if (kind === 'two first') words[0] = float('left', 20, height) + float('right', 20, height) + words[0];
    if (kind === 'middle') words[count >> 1] = float('left', narrow, height) + words[count >> 1];
    if (kind === 'indent') css = `text-indent:${narrow}px`;
    if (kind === 'break') words[count >> 1] = '<br>' + words[count >> 1];
    if (kind === 'atomic' || kind === 'raised' || kind === 'clear') before = float('left', narrow, height);
    if (kind === 'atomic') words[count >> 1] += ' <b style="width:20px"></b>';
    if (kind === 'raised') words[count >> 1] = `<sup>${words[count >> 1]}</sup>`;
    if (kind === 'clear') words[count >> 1] = '<br clear="all">' + words[count >> 1];
    const middle = count >> 1, last = count - 1;
    if (kind.includes(' break') || kind === 'break raised') before = float('left', narrow, height);
    if (kind === 'raised break') words[0] = `<sup>${words[0]}</sup>`;
    if (kind === 'break raised') words[last] = `<sup>${words[last]}</sup>`;
    if (kind === 'break left') words[last] = float('left', narrow, height) + words[last];
    if (kind.includes('break ') || kind.includes(' break')) words[middle] = '<br>' + words[middle];
    if (kind === 'clamp')
      css = 'display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:3;overflow:hidden';
    const box = document.createElement('div');
    box.style.width = width + 'px';
    box.innerHTML = `${before}<p style="text-wrap:${style};${css}">${words.join(' ')}</p>`;
    document.body.append(box);
    const lines = [];
    let top = null;
    for (const word of box.querySelectorAll('s')) {
      const y = word.getBoundingClientRect().top;
      if (top === null || Math.abs(y - top) > 9) lines.push(0);
      top = y;
      lines[lines.length - 1]++;
    }
    box.remove();
    out.push(`${n} ${kind} ${style} ${width} = ${lines.join('+')}`);
  }
  return out.join('\n');
})()
