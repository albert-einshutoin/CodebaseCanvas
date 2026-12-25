import type { CanvasState } from './canvasState';
import { directMethods, type FilterKind } from './canvasView';
import type { FlowIndex } from './flowView';
import { flowLimits } from './flowView';
import type { GraphNode } from './graph';

export type NavigationScope = { kind: 'overview' | 'shared' | 'unassigned' }
  | { kind: 'module' | 'component' | 'impact'; id: string };
export const componentKinds = new Set(['controller', 'service', 'repository', 'class', 'interface', 'database_model', 'external_dependency']);
const order = (a: GraphNode, b: GraphNode) => a.name < b.name ? -1 : a.name > b.name ? 1 : a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
export const scopeKey = (scope: NavigationScope) => JSON.stringify(scope);
export function scopeLabel(index: FlowIndex, scope: NavigationScope) {
  return 'id' in scope ? `${scope.kind === 'module' ? 'Module' : scope.kind === 'impact' ? 'Direct impact' : 'Component'}: ${index.nodes.get(scope.id)?.name ?? 'missing'}`
    : scope.kind === 'overview' ? 'System overview' : scope.kind === 'shared' ? 'Shared / multiple memberships' : 'Membership not recorded';
}
export function scopeForNode(index: FlowIndex, id: string): NavigationScope {
  const n = index.nodes.get(id)!;
  if (n.kind === 'module') return { kind: 'module', id };
  if ((n.kind === 'method' || n.kind === 'endpoint') && n.parentId) return { kind: 'component', id: n.parentId };
  return { kind: 'component', id };
}
export function navigationGroups(index: FlowIndex) {
  const components = index.graph.nodes.filter(n => componentKinds.has(n.kind));
  return {
    shared: components.filter(n => (index.memberships.get(n.id)?.length ?? 0) > 1),
    unassigned: components.filter(n => !(index.memberships.get(n.id)?.length)),
  };
}
export function scopeCandidates(index: FlowIndex, scope: NavigationScope) {
  const { graph, nodes } = index;
  if (scope.kind === 'overview') return graph.nodes.filter(n => n.kind === 'module').sort(order);
  if (scope.kind === 'shared' || scope.kind === 'unassigned') return navigationGroups(index)[scope.kind].sort(order);
  if (!('id' in scope)) return [];
  const anchor = nodes.get(scope.id);
  if (!anchor) return [];
  if (scope.kind === 'module') {
    const members = new Set((index.adjacent.get(anchor.id) ?? []).filter(e => e.from === anchor.id && e.kind === 'contains').map(e => e.to));
    return [...members].map(id => nodes.get(id)!).filter(n => componentKinds.has(n.kind)).sort(order);
  }
  const related = new Set((index.adjacent.get(anchor.id) ?? []).flatMap(e => [e.from, e.to]));
  related.delete(anchor.id);
  const neighbors = [...related].map(id => nodes.get(id)!);
  if (scope.kind === 'impact') return neighbors.sort(order);
  const ownedMethods = new Set(directMethods(graph, anchor.id).map(n => n.id));
  const endpoints = new Set((index.adjacent.get(anchor.id) ?? []).filter(e => e.kind === 'exposes' && e.from === anchor.id).map(e => e.to));
  return neighbors.filter(n => ownedMethods.has(n.id)
    || (n.kind === 'endpoint' && n.parentId === anchor.id && endpoints.has(n.id))
    || (n.kind !== 'method' && n.kind !== 'endpoint'))
    .sort((a, b) => Number(b.kind === 'endpoint' || b.kind === 'method') - Number(a.kind === 'endpoint' || a.kind === 'method') || order(a, b));
}

/** A bounded view of canonical facts. Buckets never become nodes or synthetic edges. */
export function projectNavigation(index: FlowIndex, state: Pick<CanvasState, 'scope' | 'scopePage' | 'enabledKinds'>, locateId?: string) {
  const { graph, nodes, memberships } = index;
  const anchor = 'id' in state.scope ? nodes.get(state.scope.id) : undefined;
  const all = scopeCandidates(index, state.scope);
  const candidates = all.filter(n => n.kind === 'method'
    ? !!n.parentId && state.enabledKinds.has(nodes.get(n.parentId)!.kind as FilterKind) : state.enabledKinds.has(n.kind));
  const pageSize = flowLimits.nodes - (anchor ? 1 : 0);
  const pages = Math.max(1, Math.ceil(candidates.length / pageSize));
  const position = locateId ? candidates.findIndex(n => n.id === locateId) : -1;
  const page = position >= 0 ? Math.floor(position / pageSize) : Math.min(Math.max(0, state.scopePage), pages - 1);
  const visibleNodes = [...(anchor ? [anchor] : []), ...candidates.slice(page * pageSize, (page + 1) * pageSize)];
  const visibleIds = new Set(visibleNodes.map(n => n.id));
  const origins = state.scope.kind === 'impact' && anchor ? [anchor.id] : visibleIds;
  const candidatesEdges = [...origins].flatMap(id => (index.adjacent.get(id) ?? []).filter(e =>
    (state.scope.kind === 'impact' || e.from === id) && visibleIds.has(e.from) && visibleIds.has(e.to)))
    .sort((a, b) => index.edgeOrder.get(a.id)! - index.edgeOrder.get(b.id)!);
  const edges = candidatesEdges.slice(0, flowLimits.edges);
  const edgeIds = new Set(edges.map(e => e.id));
  const lanes = new Map<string, { key: string; label: string; nodes: GraphNode[] }>();
  for (const n of visibleNodes) {
    const ms = memberships.get(n.id) ?? [];
    const key = state.scope.kind === 'overview' ? 'modules' : n.kind === 'module' ? n.id : ms.length > 1 ? 'shared' : ms[0]?.id ?? 'unassigned';
    const label = key === 'modules' ? 'Modules · explicit relations only' : key === 'shared' ? 'Shared / multiple memberships' : key === 'unassigned' ? 'Membership not recorded' : nodes.get(key)!.name;
    if (!lanes.has(key)) lanes.set(key, { key, label, nodes: [] });
    lanes.get(key)!.nodes.push(n);
  }
  const ancestorIds = new Set(anchor && anchor.kind !== 'method' && !state.enabledKinds.has(anchor.kind) ? [anchor.id] : []);
  return { entry: undefined, nodes: visibleNodes, visibleIds, matchedIds: new Set([...visibleIds].filter(id => !ancestorIds.has(id))), ancestorIds, edges,
    omittedByNode: new Map(visibleNodes.map(n => [n.id, (index.adjacent.get(n.id) ?? []).filter(e => !edgeIds.has(e.id)).length])),
    diagnostics: visibleNodes.flatMap(n => index.diagnostics.get(n.id) ?? []),
    omittedNodes: graph.nodes.length - visibleIds.size, omittedEdges: graph.edges.length - edges.length,
    lanes: [...lanes.values()], capped: candidatesEdges.length > flowLimits.edges || candidates.length > pageSize,
    page, pages, scopeTotal: all.length, matchingTotal: candidates.length };
}
