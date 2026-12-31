// The computed values of the rules, without a round trip through text.
(() => R.map(([p, v], i) => `${p}: ${v} = ${getComputedStyle(document.getElementById('r' + i)).getPropertyValue(p)}`).join('\n'))()
