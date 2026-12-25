import { flowIndex, type FlowIndex, type FlowProjection } from './flowView';
import { nodeIdentityDetails, type GraphNode, type SystemGraph } from './graph';

export const kindOptions = [
  ['module', 'Module'], ['controller', 'Controller'], ['service', 'Service'],
  ['repository', 'Repository'], ['class', 'Class'], ['interface', 'Interface'],
  ['endpoint', 'Endpoint'], ['database_model', 'Database'], ['external_dependency', 'External dependency'],
] as const;
export type FilterKind = typeof kindOptions[number][0];
export const defaultKinds = (): ReadonlySet<FilterKind> => new Set(kindOptions.map(([kind]) => kind));
const compare = (a: string, b: string) => a < b ? -1 : a > b ? 1 : 0;
const ownerKinds = new Set(['module', 'controller', 'service', 'repository', 'class']);

export function directMethods(graph: SystemGraph, ownerId: string | null) {
  if (!ownerId) return [];
  const { nodes, adjacent, nodeOrder } = flowIndex(graph);
  const owner = nodes.get(ownerId);
  if (!owner || !ownerKinds.has(owner.kind)) return [];
  return (adjacent.get(ownerId) ?? []).filter(e => e.kind === 'contains' && e.from === ownerId)
    .map(e => nodes.get(e.to)!).filter(n => n.kind === 'method' && n.parentId === ownerId)
    .sort((a, b) => nodeOrder.get(a.id)! - nodeOrder.get(b.id)!);
}

export function searchIndex(graph: SystemGraph) {
  return [...graph.nodes].sort((a, b) => compare(a.kind, b.kind) || compare(a.name, b.name) || compare(a.id, b.id)).map(node => {
    const values: unknown[] = [node.name, node.qualifiedName];
    if (node.kind === 'endpoint') {
      values.push(node.metadata?.path);
      if (typeof node.metadata?.httpMethod === 'string' && typeof node.metadata?.path === 'string') values.push(`${node.metadata.httpMethod} ${node.metadata.path}`);
    }
    if (node.kind === 'external_dependency') values.push(nodeIdentityDetails(node).specifier, node.metadata?.package, node.metadata?.symbol);
    return { node, values: values.filter((v): v is string => typeof v === 'string').map(v => v.toLowerCase()) };
  });
}
export function searchNodes(index: ReturnType<typeof searchIndex>, query: string) {
  const term = query.trim().toLowerCase();
  // Keep exact declarations reachable when their matching methods exceed the cap.
  const matches = term ? index.filter(row => row.values.some(value => value.includes(term)))
    .sort((a, b) => Number(b.values.includes(term)) - Number(a.values.includes(term))) : [];
  return { empty: !term, total: matches.length, nodes: matches.slice(0, 50).map(row => row.node) };
}

export type ViewProjection = {
  visibleIds: ReadonlySet<string>;
  matchedIds: ReadonlySet<string>;
  ancestorIds: ReadonlySet<string>;
};

export function directNeighborhood(index: FlowIndex, view: Pick<FlowProjection, 'edges' | 'visibleIds'>, anchorId: string | null) {
  if (!anchorId || !view.visibleIds.has(anchorId)) return null;
  const incident = index.adjacent.get(anchorId) ?? [];
  const onPage = incident.filter(e => view.visibleIds.has(e.from) && view.visibleIds.has(e.to)).length;
  const drawn = view.edges.filter(e => e.from === anchorId || e.to === anchorId);
  return {
    nodeIds: new Set([anchorId, ...drawn.flatMap(e => [e.from, e.to])]),
    edgeIds: new Set(drawn.map(e => e.id)),
    onPage, total: incident.length,
  };
}
export type Neighborhood = ReturnType<typeof directNeighborhood>;

export function navigationLabel(node: GraphNode, visibleIds: ReadonlySet<string>, view: 'module' | 'flow' = 'module') {
  if (view === 'flow') return visibleIds.has(node.id) ? 'Go to node' : 'Include in Flow & go (selection only)';
  return visibleIds.has(node.id) ? 'Go to node' : 'Open target scope & go (breadcrumb keeps return scope)';
}

export function candidateDescription(node: GraphNode, nodes: ReadonlyMap<string, GraphNode>) {
  const identity = nodeIdentityDetails(node);
  const owner = node.parentId ? nodes.get(node.parentId) : undefined;
  const handlerId = node.metadata?.controllerMethodId;
  const handler = typeof handlerId === 'string' ? nodes.get(handlerId) : undefined;
  return [node.file && (node.line ? `${node.file}:${node.line}` : node.file), owner && `owner: ${owner.name}`, identity.methodKind, identity.specifier,
    handler && `handler: ${handler.qualifiedName ?? handler.name}`, node.qualifiedName].filter(Boolean).join(' · ');
}
