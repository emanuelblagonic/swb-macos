// `new FormData(form)` of forms outside the document, run by `file_inputs.rs`.
// The answers of Chrome 159 are in `form-entries.txt`.
(() => {
  const out = [];
  const say = (name, f) => { let r; try { r = f(); } catch (e) { r = e.name + ': ' + e.message; } out.push(name + ' = ' + (typeof r === 'string' ? r : JSON.stringify(r))); };
  const all = fd => [...fd].map(([k, v]) => k + '=' + (typeof v === 'string' ? v : 'F:' + v.name + ':' + v.type)).join('&');
  const HTML = `<input name=a value=1><input name=b type=checkbox checked><input name=c type=checkbox><input name=d type=radio value=1 checked><input name=d type=radio value=2 checked>
<select name=e><option>x<option selected>y</select><select name=f multiple><option selected>1<option selected>2<option selected disabled>3</select><textarea name=g>t1</textarea><input type=file name=h><input type=submit name=i value=s><button name=j value=k>b</button><input disabled name=l value=1><fieldset disabled><legend><input name=m value=in></legend><input name=n value=1></fieldset>
<input type=hidden name=_charset_><input name=p value=q form=other><input name=q dirname=qd value=z><output name=r>1</output><input type=image name=s><input type=number name=t value=1x><input type=color name=u><input type=range name=v><x-v name=w></x-v><input value=noname><object name=x></object>`;
  const make = () => { const f = document.createElement('form'); f.innerHTML = HTML; return f; };
  say('detached', () => all(new FormData(make())));
  say('attached', () => { const f = make(); document.body.append(f); const r = all(new FormData(f)); f.remove(); return r; });
  say('after remove', () => { const f = make(); document.body.append(f); f.elements.a.value = 'changed'; f.elements.c.checked = true; f.remove(); f.elements.g.value = 'later'; return all(new FormData(f)); });
  say('changed detached', () => { const f = make(); f.elements.a.value = 'v'; f.elements.b.checked = false; f.elements.e.value = 'x'; f.elements.t.value = '5'; return all(new FormData(f)); });
  say('in a div', () => { const d = document.createElement('div'); d.innerHTML = '<p><form id=k><input name=a value=1></form><input name=z value=2 form=k>'; const f = d.querySelector('form'); return [all(new FormData(f)), f.elements.length, d.querySelector('[name=z]').form === f]; });
  say('fragment', () => { const t = document.createElement('template'); t.innerHTML = '<form><input name=a value=1><select name=s><option>q</select></form>'; return all(new FormData(t.content.firstChild)); });
  say('elements', () => { const f = make(); return [f.elements.length, f.length, f.elements.a.value, f.elements.d.length, f.elements.p === undefined]; });
  say('submitter', () => { const f = make(); return all(new FormData(f, f.elements.j)); });
  say('submitter image', () => { const f = make(); return all(new FormData(f, f.querySelector('[type=image]'))); });
  say('xml doc', () => { const d = document.implementation.createHTMLDocument(''); d.body.innerHTML = '<form><input name=a value=1><input name=b form=y></form><form id=y>'; return [all(new FormData(d.forms[0])), all(new FormData(d.forms[1]))]; });
  say('formdata event', () => { const f = make(); let n = 0; f.addEventListener('formdata', e => { n++; e.formData.set('a', 'ev'); }); return [all(new FormData(f)).slice(0, 5), n]; });
  say('table', () => { const d = document.createElement('div'); d.innerHTML = '<table><form><tr><td><input name=a value=1></table>'; const f = d.querySelector('form'); return [all(new FormData(f)), f.elements.length]; });
  say('shadow', () => { const f = document.createElement('form'); const h = f.appendChild(document.createElement('div')); h.attachShadow({ mode: 'open' }).innerHTML = '<input name=a value=1>'; return all(new FormData(f)); });
  say('radio detached', () => { const f = make(), [a, b] = f.elements.d; const d = () => new FormData(f).getAll('d').join(); const r = [d()]; a.checked = true; r.push(d()); b.checked = true; a.checked = false; r.push(d()); return r; });
  say('control added', () => { const f = document.createElement('form'); const i = document.createElement('input'); i.name = 'x'; i.value = 'y'; f.append(i); const o = new Option('t', 'v', true, true), s = document.createElement('select'); s.name = 's'; s.append(o); f.append(s); return all(new FormData(f)); });
  return out.join('\n');
})()
