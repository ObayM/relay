(async () => {
  const app = document.getElementById('app');
  const h = (tag, attrs, ...kids) => {
    const el = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) if (v != null) el.setAttribute(k, v);
    for (const k of kids.flat()) if (k != null) el.append(k);
    return el;
  };

  let spec;
  try {
    const res = await fetch('/api/docs/openapi.json', { credentials: 'same-origin' });
    if (!res.ok) throw new Error('HTTP ' + res.status);
    spec = await res.json();
  } catch (e) {
    app.replaceChildren(h('p', { class: 'err' }, 'Could not load the spec: ' + e.message));
    return;
  }

  const schemas = (spec.components && spec.components.schemas) || {};
  const refName = (r) => r.split('/').pop();
  const lookup = (s) => (s && s.$ref ? schemas[refName(s.$ref)] || {} : s || {});

  const ty = (s) => {
    if (!s) return 'any';
    if (s.$ref) return refName(s.$ref);
    const alts = s.oneOf || s.anyOf;
    if (alts) return alts.map(ty).join(' | ');
    if (s.allOf) return s.allOf.map(ty).join(' & ');
    if (s.enum) return s.enum.map((v) => JSON.stringify(v)).join(' | ');
    const t = Array.isArray(s.type) ? s.type : [s.type || 'any'];
    return t
      .map((x) => {
        if (x === 'array') return '[' + ty(s.items) + ']';
        if (x === 'string' && s.format) return 'string (' + s.format + ')';
        if (x === 'integer' && s.format) return 'integer (' + s.format + ')';
        return x;
      })
      .join(' | ');
  };

  const refsIn = (s, out = new Set()) => {
    if (!s || typeof s !== 'object') return out;
    if (s.$ref) out.add(refName(s.$ref));
    for (const k of ['items', 'oneOf', 'anyOf', 'allOf']) {
      for (const x of [].concat(s[k] || [])) refsIn(x, out);
    }
    for (const x of Object.values(s.properties || {})) refsIn(x, out);
    if (s.additionalProperties && typeof s.additionalProperties === 'object') refsIn(s.additionalProperties, out);
    return out;
  };

  // One level: the schema itself with $refs resolved once, nested refs shown by name.
  const shape = (s) => {
    const r = lookup(s);
    if (r.properties) {
      const req = new Set(r.required || []);
      const lines = Object.entries(r.properties).map(([k, v]) => {
        const note = [req.has(k) ? 'required' : null, v.description || lookup(v).description].filter(Boolean).join('. ');
        return '  ' + JSON.stringify(k) + ': ' + ty(v) + (note ? '   // ' + note : '');
      });
      return '{\n' + lines.join('\n') + '\n}';
    }
    return ty(s) + (r !== s && r.description ? '   // ' + r.description : '');
  };

  const schemaView = (s, seen = new Set()) => {
    const box = h('div', null, h('pre', null, shape(s)));
    for (const name of refsIn(s)) {
      if (seen.has(name) || !schemas[name]) continue;
      const d = h('details', { class: 'ref' }, h('summary', null, name));
      let done = false;
      d.addEventListener('toggle', () => {
        if (!d.open || done) return;
        done = true;
        d.append(schemaView({ $ref: '#/components/schemas/' + name }, new Set([...seen, name])));
      });
      box.append(d);
    }
    return box;
  };

  const contentViews = (content) =>
    Object.entries(content || {}).map(([type, c]) =>
      h('div', null, h('p', { class: 'muted' }, type), c.schema ? schemaView(c.schema) : null)
    );

  const operation = (method, path, op) => {
    const body = h('div');
    if (op.description) body.append(h('p', { style: 'white-space: pre-wrap' }, op.description));

    const params = (op.parameters || []).map((p) => lookup(p));
    if (params.length) {
      body.append(
        h('h3', null, 'Parameters'),
        h(
          'table',
          null,
          h('tr', null, h('th', null, 'Name'), h('th', null, 'In'), h('th', null, 'Type'), h('th', null, 'Notes')),
          params.map((p) =>
            h(
              'tr',
              null,
              h('td', null, h('code', null, p.name)),
              h('td', null, p.in),
              h('td', null, h('code', null, ty(p.schema))),
              h('td', null, [p.required ? 'required. ' : '', p.description || ''].join(''))
            )
          )
        )
      );
    }

    if (op.requestBody) {
      const rb = lookup(op.requestBody);
      body.append(h('h3', null, 'Request body' + (rb.required ? '' : ' (optional)')));
      if (rb.description) body.append(h('p', null, rb.description));
      body.append(...contentViews(rb.content));
    }

    body.append(h('h3', null, 'Responses'));
    for (const [code, r0] of Object.entries(op.responses || {})) {
      const r = lookup(r0);
      body.append(h('p', null, h('code', null, code), ' ', r.description || ''), ...contentViews(r.content));
    }

    const sec = op.security && op.security.length ? 'Needs a token or a browser session.' : 'No authentication.';
    return h(
      'details',
      { class: 'op', id: method + ' ' + path },
      h('summary', null, h('span', { class: 'method ' + method }, method), h('code', null, path), h('span', { class: 'sum' }, op.summary || '')),
      h('div', null, body, h('p', { class: 'muted' }, sec))
    );
  };

  const methods = ['get', 'post', 'put', 'patch', 'delete', 'head', 'options', 'trace'];
  const groups = new Map((spec.tags || []).map((t) => [t.name, { desc: t.description, ops: [] }]));
  for (const [path, item] of Object.entries(spec.paths || {})) {
    for (const m of methods) {
      const op = item[m];
      if (!op) continue;
      for (const tag of op.tags && op.tags.length ? op.tags : ['other']) {
        if (!groups.has(tag)) groups.set(tag, { desc: '', ops: [] });
        groups.get(tag).ops.push(operation(m, path, op));
      }
    }
  }

  const info = spec.info || {};
  const server = (spec.servers && spec.servers[0] && spec.servers[0].url) || '';
  const auth = Object.values((spec.components && spec.components.securitySchemes) || {})[0];
  const page = [
    h('h1', null, info.title || 'API', ' ', h('span', { class: 'muted' }, info.version ? 'v' + info.version : '')),
    info.description ? h('p', null, info.description) : null,
    h('p', { class: 'muted' }, 'Base URL ', h('code', null, server || '/'), ' · ', h('a', { href: '/api/docs/openapi.json' }, 'openapi.json')),
    auth && auth.description ? h('p', { class: 'muted' }, 'Auth: send ', h('code', null, 'Authorization: Bearer relay_...'), '. ', auth.description) : null,
  ];
  for (const [name, g] of groups) {
    if (!g.ops.length) continue;
    page.push(h('h2', null, name), g.desc ? h('p', { class: 'muted' }, g.desc) : null, ...g.ops);
  }
  document.title = info.title || document.title;
  app.replaceChildren(...page.filter(Boolean));
})();
