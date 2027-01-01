import type { CycleLayer } from './graph';

// Compare Unicode scalars in wire order (Rust UTF-8 strings). UTF-16 differs
// for supplementary characters. Sorting here would also hide duplicates.
function compare(a: string, b: string) {
  if (a === b) return 0;
  for (let i = 0; i < a.length && i < b.length;) {
    const c = a.codePointAt(i)!;
    const d = b.codePointAt(i)!;
    if (c !== d) return c - d;
    i += c > 0xffff ? 2 : 1;
  }
  return a.length - b.length;
}
function ordered<T>(rows: T[], cmp: (a: T, b: T) => number) {
  return rows.every((v, i) => !i || cmp(rows[i - 1], v) < 0);
}
const numeric = (a: number, b: number) => a - b;

export function validLayers(layers: CycleLayer[], scopes: readonly string[], files: Set<string>) {
  return layers.length === scopes.length && layers.every(({ scope, vertices, links, groups, cuts, gaps }, i) => {
    const n = vertices.length;
    if (scope !== scopes[i] || !ordered(vertices, compare) || vertices.some(key => {
      const sep = key.indexOf('::');
      return scope === 'files' ? sep >= 0 || !files.has(key)
        : sep < 0 || sep + 2 === key.length || !files.has(key.slice(0, sep));
    })) return false;
    if (!ordered(links, (a, b) => a.from - b.from || a.to - b.to || a.line - b.line || compare(a.detail, b.detail))
      || !ordered(gaps, (a, b) => compare(a.file, b.file) || a.line - b.line || compare(a.reason, b.reason))
      || gaps.some(g => !files.has(g.file)) || !ordered(cuts, numeric)
      || !ordered(groups, (a, b) => a[0] - b[0])) return false;
    const adj: number[][] = vertices.map(() => []);
    for (const { from, to } of links) {
      if (from >= n || to >= n) return false;
      adj[from].push(to);
    }
    const owner = new Map<number, number[]>();
    for (const g of groups) {
      if (!ordered(g, numeric)) return false;
      for (const v of g) {
        if (v >= n || owner.has(v)) return false;
        owner.set(v, g);
      }
    }
    if (!verify(adj, owner)) return false;
    for (const { from, to } of links) adj[to].push(from);
    return verify(adj, owner, cuts);
  });
}

// A supplied partition or articulation list is data, not an authority.
// Recheck against the indexed edges without recursion on imported input.
function verify(adj: number[][], owner: Map<number, number[]>, cuts?: number[]) {
  const n = adj.length;
  const seen = new Uint32Array(n);
  const low = new Uint32Array(n);
  const active = new Set<number>();
  const open: number[] = [];
  const cut = new Set<number>();
  let clock = 0;
  for (let root = 0; root < n; root++) {
    if (seen[root]) continue;
    let children = 0;
    const stack = [{ v: root, i: 0 }];
    while (stack.length) {
      const frame = stack[stack.length - 1];
      const { v } = frame;
      const parent = stack.at(-2)?.v;
      if (!frame.i) {
        low[v] = seen[v] = ++clock;
        if (!cuts) { active.add(v); open.push(v); }
      }
      if (frame.i < adj[v].length) {
        const w = adj[v][frame.i++];
        if (!seen[w]) {
          if (v === root) children++;
          stack.push({ v: w, i: 0 });
        } else if (cuts ? w !== parent : active.has(w)) low[v] = Math.min(low[v], seen[w]);
        continue;
      }
      stack.pop();
      if (parent !== undefined) {
        low[parent] = Math.min(low[parent], low[v]);
        if (cuts && parent !== root && low[v] >= seen[parent]) cut.add(parent);
      }
      if (!cuts && low[v] === seen[v]) {
        const group = owner.get(v);
        let size = 0;
        do {
          const w = open.pop()!;
          if (owner.get(w) !== group) return false;
          active.delete(w);
          size++;
        } while (active.has(v));
        if (size > 1 || adj[v].includes(v) ? group?.length !== size : group !== undefined) return false;
      }
    }
    if (children > 1) cut.add(root);
  }
  return !cuts || (cuts.length === cut.size && cuts.every(v => cut.has(v)));
}
