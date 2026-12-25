import type { GraphEdge, GraphNode, SystemGraph, Observation } from './graph';

export const flowLimits = { nodes: 24, edges: 48 } as const;
const byId = <T extends { id: string }>(a: T, b: T) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
export type FlowState = { generation: number; entryId: string | null; expandedIds: ReadonlySet<string> };
export type FlowAction = { type: 'entry' | 'expand'; id: string; generation: number };
export const initialFlowState = (generation: number): FlowState => ({ generation, entryId: null, expandedIds: new Set() });

/** Index the validated snapshot once. Traversal below uses only explicit local origins. */
const indexes = new WeakMap<SystemGraph, ReturnType<typeof buildIndex>>();
export function flowIndex(graph: SystemGraph) {
  let index = indexes.get(graph);
  if (!index) { index = buildIndex(graph); indexes.set(graph, index); }
  return index;
}
function append<T>(map: Map<string, T[]>, id: string, value: T) {
  const rows = map.get(id);
  if (rows) rows.push(value); else map.set(id, [value]);
}
function buildIndex(graph: SystemGraph) {
  const nodes = new Map(graph.nodes.map(n => [n.id, n]));
  const edges = new Map<string, GraphEdge>();
  const edgeOrder = new Map(graph.edges.map((e, i) => [e.id, i]));
  const nodeOrder = new Map(graph.nodes.map((n, i) => [n.id, i]));
  const endpointCounts = new Map<string, number>();
  const observations = new Map<string, Observation[]>();
  for (const site of graph.metadata.sourceIndex?.sites ?? []) append(observations, site.nodeId, site);
  const adjacent = new Map<string, GraphEdge[]>();
  const memberships = new Map<string, GraphNode[]>();
  for (const edge of [...graph.edges].sort(byId)) {
    edges.set(edge.id, edge);
    for (const id of new Set([edge.from, edge.to])) append(adjacent, id, edge);
    if (edge.kind === 'contains' && nodes.get(edge.from)?.kind === 'module') {
      append(memberships, edge.to, nodes.get(edge.from)!);
    }
  }
  for (const n of graph.nodes) {
    if (n.kind === 'endpoint') endpointCounts.set(n.name, (endpointCounts.get(n.name) ?? 0) + 1);
    // Endpoint / method inherit only their validated lexical owner's registrations.
    if ((n.kind === 'endpoint' || n.kind === 'method') && n.parentId) memberships.set(n.id, memberships.get(n.parentId) ?? []);
  }
  const fileNotices = new Map<string, SystemGraph['diagnostics']>();
  const diagnostics = new Map<string, SystemGraph['diagnostics']>();
  const skippedCalls = new Map<string, number>();
  let errorCount = 0;
  for (const d of graph.diagnostics) {
    if (d.severity === 'error') errorCount++;
    if (!d.relatedNodeId) {
      if (d.file) append(fileNotices, d.file, d);
      continue;
    }
    append(diagnostics, d.relatedNodeId, d);
    if (!d.skippedCount) continue;
    // Validation binds each skipped-call row to a method and its lexical owner.
    const method = nodes.get(d.relatedNodeId)!;
    for (const id of [method.id, method.parentId!]) skippedCalls.set(id, (skippedCalls.get(id) ?? 0) + d.skippedCount);
  }
  for (const n of graph.nodes) {
    const handler = n.metadata?.controllerMethodId;
    if (n.kind === 'endpoint' && typeof handler === 'string' && skippedCalls.has(handler)) skippedCalls.set(n.id, skippedCalls.get(handler)!);
  }
  return { graph, nodes, edges, adjacent, observations, fileNotices, endpointCounts, edgeOrder, nodeOrder, memberships, diagnostics, skippedCalls, errorCount, entries: graph.nodes.filter(n => n.kind === 'endpoint').sort((a, b) => a.name.localeCompare(b.name) || byId(a, b)) };
}
export type FlowIndex = ReturnType<typeof flowIndex>;

export function transitionFlowState(index: FlowIndex, state: FlowState, action: FlowAction): FlowState {
  if (action.generation !== state.generation || !index.nodes.has(action.id)) return state;
  if (action.type === 'entry' && (state.entryId ?? index.entries[0]?.id) === action.id) return state;
  if (action.type === 'entry') return index.nodes.get(action.id)?.kind === 'endpoint'
    ? { ...state, entryId: action.id, expandedIds: new Set() } : state;
  const expandedIds = new Set(state.expandedIds);
  if (expandedIds.has(action.id)) expandedIds.delete(action.id);
  else if (expandedIds.size < flowLimits.nodes) expandedIds.add(action.id);
  return { ...state, expandedIds };
}

export function projectFlow(index: FlowIndex, state: FlowState, selectedId: string | null) {
  const { graph, nodes, adjacent, memberships } = index;
  const entry = nodes.get(state.entryId ?? '') ?? index.entries[0];
  const visibleIds = new Set<string>();
  let capped = false;
  function add(id: string | undefined) {
    if (!id || !nodes.has(id) || visibleIds.has(id)) return;
    if (visibleIds.size < flowLimits.nodes) visibleIds.add(id);
    else capped = true;
  }
  function addMemberships(id: string) { for (const m of memberships.get(id) ?? []) add(m.id); }
  if (entry?.kind === 'endpoint') {
    add(entry.id);
    const routeEdges = adjacent.get(entry.id) ?? [];
    for (const e of routeEdges) if (e.kind === 'exposes' || e.kind === 'depends_on') { add(e.from); add(e.to); }
  }
  // Explicit navigation remains reachable even when the current entry is unrelated.
  add(selectedId ?? undefined);
  const core = [...visibleIds];
  for (const id of core) {
    addMemberships(id);
    for (const e of adjacent.get(id) ?? []) if ((e.from === id && e.kind === 'injects') || (e.from === id && e.kind === 'calls')) { add(e.to); }
  }
  for (const id of state.expandedIds) {
    // Collapsed/hidden origins cannot silently cause recursive expansion.
    if (!visibleIds.has(id)) continue;
    for (const e of adjacent.get(id) ?? []) { add(e.from); add(e.to); }
  }
  for (const id of [...visibleIds]) addMemberships(id);
  const visibleNodes = [...visibleIds].map(id => nodes.get(id)!);
  const localEdges = new Map<string, GraphEdge>();
  for (const id of visibleIds) for (const e of adjacent.get(id) ?? []) localEdges.set(e.id, e);
  const candidates = [...localEdges.values()].filter(e => visibleIds.has(e.from) && visibleIds.has(e.to)).sort(byId);
  const edges = candidates.slice(0, flowLimits.edges);
  const edgeIds = new Set(edges.map(e => e.id));
  const omittedByNode = new Map(visibleNodes.map(n => [n.id, (adjacent.get(n.id) ?? []).filter(e => !edgeIds.has(e.id)).length]));
  const laneMap = new Map<string, { key: string; label: string; nodes: GraphNode[] }>();
  for (const n of visibleNodes) {
    const ms = memberships.get(n.id) ?? [];
    const key = n.kind === 'module' ? n.id : ms.length > 1 ? 'shared' : ms[0]?.id ?? 'unassigned';
    const label = key === 'shared' ? 'Shared / multiple memberships' : key === 'unassigned' ? 'Membership not recorded' : nodes.get(key)!.name;
    if (!laneMap.has(key)) laneMap.set(key, { key, label, nodes: [] });
    laneMap.get(key)!.nodes.push(n);
  }
  const diagnostics = visibleNodes.flatMap(n => index.diagnostics.get(n.id) ?? []);
  return { entry, nodes: visibleNodes, visibleIds, edges, omittedByNode, diagnostics,
    omittedNodes: graph.nodes.length - visibleIds.size, omittedEdges: graph.edges.length - edges.length,
    lanes: [...laneMap.values()], capped: capped || candidates.length > flowLimits.edges };
}
export type FlowProjection = Omit<ReturnType<typeof projectFlow>, 'entry'> & { entry: GraphNode | undefined };

/** Explicit relation drill: no surrounding traversal or inferred context edges. */
export function projectRelation(index: FlowIndex, id: string): FlowProjection {
  const edge = index.edges.get(id);
  if (!edge) throw new Error('Selected relation is not in this snapshot');
  const ids = new Set([edge.from, edge.to]);
  const nodes = [...ids].map(id => index.nodes.get(id)!);
  return { entry: undefined, nodes, visibleIds: ids, edges: [edge], capped: false,
    omittedByNode: new Map(nodes.map(n => [n.id, (index.adjacent.get(n.id) ?? []).filter(e => e.id !== id).length])),
    diagnostics: nodes.flatMap(n => index.diagnostics.get(n.id) ?? []),
    omittedNodes: index.graph.nodes.length - nodes.length, omittedEdges: index.graph.edges.length - 1,
    lanes: [{ key: 'relation', label: 'Selected endpoints', nodes }] };
}
