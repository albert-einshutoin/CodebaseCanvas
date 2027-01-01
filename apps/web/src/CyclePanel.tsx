import { useMemo, useState } from 'react';
import type { CycleLayer } from './graph';

const labels = {
  files: 'Relative imports · including types',
  modules: 'NestJS module imports',
  tokens: 'Requested injection tokens',
  calls: 'Direct calls',
  typed_calls: 'Calls including declared receiver types',
};
const batch = 25;

export function CyclePanel({ layers }: { layers: CycleLayer[] }) {
  const [index, setIndex] = useState(0);
  const [open, setOpen] = useState(false);
  return <details className="declarations cycle-panel" onToggle={e => setOpen(e.currentTarget.open)}>
    <summary>Dependency cycles · {layers.reduce((n, l) => n + l.groups.length, 0)} groups across {layers.length} layers</summary>
    {open && <>
      <p>Static evidence only. Arrows point to dependencies. Changes can propagate in reverse.
        Written matches show physical files only. Runtime bindings and missing paths remain unknown.</p>
      <label>Dependency layer <select value={index} onChange={e => setIndex(Number(e.target.value))}>
        {layers.map((l, i) => <option key={l.scope} value={i}>{labels[l.scope]} ({l.groups.length})</option>)}
      </select></label>
      <LayerDetails key={index} layer={layers[index]} />
    </>}
  </details>;
}

function LayerDetails({ layer }: { layer: CycleLayer }) {
  const { vertices, links, groups, cuts, gaps } = layer;
  const [query, setQuery] = useState('');
  const [limit, setLimit] = useState(batch);
  const [mode, setMode] = useState('cycles');
  const needle = query.trim().toLowerCase();
  const matches = (s: string) => s.toLowerCase().includes(needle);
  const groupOf = useMemo(() => {
    const ids = new Map<number, number>();
    groups.forEach((g, i) => g.forEach(v => ids.set(v, i)));
    return ids;
  }, [groups]);
  const rows = mode === 'cycles' ? groups.filter(g => g.some(v => matches(vertices[v])))
    : mode === 'cuts' ? cuts.filter(v => matches(vertices[v]))
    : gaps.filter(g => matches(g.file) || matches(g.reason));
  function name(v: number) {
    const group = groupOf.get(v);
    return group === undefined ? vertices[v] : 'Group ' + (group + 1) + ' · ' + vertices[v];
  }
  return <>
    <div className="catalog-controls">
      <label>Show <select value={mode} onChange={e => { setMode(e.target.value); setLimit(batch); }}>
        <option value="cycles">Cyclic groups ({groups.length})</option>
        <option value="cuts">Articulation points ({cuts.length})</option>
        <option value="unknown">Unknown sites ({gaps.length})</option>
      </select></label>
      <label>Find in layer <input type="search" placeholder="File, symbol or reason" value={query}
        onChange={e => { setQuery(e.target.value); setLimit(batch); }} /></label>
      <span role="status">{rows.length} matches · {vertices.length} vertices · {links.length} links</span>
    </div>
    {links.some(e => e.detail.startsWith('written ')) && <p><strong>Candidate layer</strong> · Groups, dependencies and cuts include written matches. Compiler bindings are unknown.</p>}
    {mode === 'cuts' && <p>Removing this vertex splits a connected region when arrow direction is ignored. Runtime impact is unknown.</p>}
    {mode === 'cycles' && <p>Each group is mutually reachable. Expand to inspect its internal links and connections to other groups.</p>}
    {!rows.length && <p>No matches in indexed syntax. An empty result cannot establish absence.</p>}
    {rows.slice(0, limit).map((item, i) => Array.isArray(item)
      ? <Group key={item[0]} members={item} links={links} name={name} />
      : typeof item === 'number' ? <p key={item}>{name(item)}</p>
      : <p key={i}><strong>UNKNOWN</strong> · {item.file}:{item.line} · {item.reason}</p>)}
    {rows.length > limit && <button onClick={() => setLimit(limit + batch)}>Show more matches</button>}
  </>;
}

function Group({ members, links, name }: {
  members: number[]; links: CycleLayer['links']; name: (v: number) => string;
}) {
  const [open, setOpen] = useState(false);
  const [limit, setLimit] = useState(batch);
  const rows = useMemo(() => {
    if (!open) return [];
    const inside = new Set(members);
    return links.flatMap(e => {
      const from = inside.has(e.from), to = inside.has(e.to);
      return from || to ? [{ ...e, role: from && to ? 'Internal' : from ? 'Depends on' : 'Dependent' }] : [];
    });
  }, [members, links, open]);
  return <details onToggle={e => setOpen(e.currentTarget.open)}>
    <summary>{name(members[0])} · {members.length === 1 ? 'Self-loop' : members.length + ' members'}</summary>
    {open && <>
      <ul>{rows.slice(0, limit).map((e, i) => <li key={i}>
        <span>{e.role}</span><code>{name(e.from)}:{e.line}</code><code>→ {name(e.to)}</code><small>{e.detail}</small>
      </li>)}</ul>
      {rows.length > limit && <button onClick={() => setLimit(limit + batch)}>Show more links</button>}
    </>}
  </details>;
}
