import type { SystemGraph } from './graph';
import { defaultKinds, directMethods, type FilterKind } from './canvasView';
import { flowIndex } from './flowView';
import { projectNavigation, scopeForNode, scopeKey, type NavigationScope } from './navigation';
export { directMethods } from './canvasView';

export type CanvasState = {
  scope: NavigationScope;
  scopePage: number;
  trail: NavigationFrame[];
  query: string;
  enabledKinds: ReadonlySet<FilterKind>;
  neighborhoodAnchorId: string | null;
  selectedNodeId: string | null;
  generation: number;
  focusRequest: { id: string; generation: number; sequence: number; restoreViewport?: boolean } | null;
  focusSequence: number;
};
type NavigationFrame = Pick<CanvasState, 'scope' | 'scopePage' | 'selectedNodeId' | 'neighborhoodAnchorId'>;
export type CanvasAction =
  | { type: 'drill'; scope: NavigationScope }
  | { type: 'back'; index: number }
  | { type: 'page'; page: number }
  | { type: 'query'; query: string }
  | { type: 'kinds'; kinds: ReadonlySet<FilterKind> }
  | { type: 'neighbors'; generation: number }
  | { type: 'clear-neighbors' }
  | { type: 'select'; id: string | null }
  | { type: 'navigate'; id: string; generation: number }
  | { type: 'reset'; generation: number };

export function initialCanvasState(generation: number): CanvasState {
  return { scope: { kind: 'overview' }, scopePage: 0, trail: [], query: '', enabledKinds: defaultKinds(), neighborhoodAnchorId: null,
    selectedNodeId: null, generation, focusRequest: null, focusSequence: 0 };
}

function reconcileView(graph: SystemGraph, state: CanvasState): CanvasState {
  const { visibleIds } = projectNavigation(flowIndex(graph), state);
  return { ...state,
    selectedNodeId: state.selectedNodeId && visibleIds.has(state.selectedNodeId) ? state.selectedNodeId : null,
    neighborhoodAnchorId: state.neighborhoodAnchorId && visibleIds.has(state.neighborhoodAnchorId) ? state.neighborhoodAnchorId : null,
    focusRequest: state.focusRequest && visibleIds.has(state.focusRequest.id) ? state.focusRequest : null,
  };
}

export function transitionCanvasState(graph: SystemGraph, state: CanvasState, action: CanvasAction): CanvasState {
  if (action.type === 'reset') return initialCanvasState(action.generation);
  if (action.type === 'query') return { ...state, query: action.query };
  if (action.type === 'kinds') return reconcileView(graph, { ...state, scopePage: 0, enabledKinds: new Set(action.kinds) });
  if (action.type === 'page') return reconcileView(graph, { ...state, scopePage: action.page, focusRequest: null, neighborhoodAnchorId: null });
  if (action.type === 'drill') {
    const requested = action.scope;
    if (scopeKey(requested) === scopeKey(state.scope)) return state;
    if ('id' in requested && !graph.nodes.some(n => n.id === requested.id && (requested.kind !== 'module' || n.kind === 'module'))) return state;
    const { scope, scopePage, selectedNodeId, neighborhoodAnchorId } = state;
    return { ...state, scope: action.scope, scopePage: 0, trail: [...state.trail, { scope, scopePage, selectedNodeId, neighborhoodAnchorId }],
      selectedNodeId: 'id' in action.scope ? action.scope.id : null, neighborhoodAnchorId: null, focusRequest: null };
  }
  if (action.type === 'back') {
    const frame = state.trail[action.index];
    if (!frame) return state;
    const next = reconcileView(graph, { ...state, ...frame, trail: state.trail.slice(0, action.index), focusRequest: null });
    const sequence = state.focusSequence + 1;
    return { ...next, focusSequence: sequence, focusRequest: next.selectedNodeId ? { id: next.selectedNodeId, generation: state.generation, sequence, restoreViewport: true } : null };
  }
  if (action.type === 'clear-neighbors') return { ...state, neighborhoodAnchorId: null };
  if (action.type === 'neighbors') return action.generation === state.generation
    ? reconcileView(graph, { ...state, neighborhoodAnchorId: state.selectedNodeId }) : state;
  if (action.type === 'select') return reconcileView(graph, { ...state, selectedNodeId: action.id, focusRequest: null });
  if (action.type === 'navigate') {
    if (action.generation !== state.generation) return state;
    const node = graph.nodes.find(n => n.id === action.id);
    if (!node) return state;
    if (node.kind === 'method' && !directMethods(graph, node.parentId ?? null).some(n => n.id === node.id)) return state;
    const requiredNode = node.kind === 'method' ? graph.nodes.find(n => n.id === node.parentId)! : node;
    let enabledKinds = state.enabledKinds;
    if (requiredNode.kind !== 'method') enabledKinds = new Set([...state.enabledKinds, requiredNode.kind]);
    const index = flowIndex(graph);
    let next = { ...state, enabledKinds };
    if (!projectNavigation(index, next).visibleIds.has(node.id)) {
      next = transitionCanvasState(graph, next, { type: 'drill', scope: scopeForNode(index, node.id) });
      // Locate a target on its bounded page; selection alone never adds nodes.
      const pages = projectNavigation(index, next).pages;
      for (let page = 0; page < pages; page++) {
        next = { ...next, scopePage: page };
        if (projectNavigation(index, next).visibleIds.has(node.id)) break;
      }
    }
    const sequence = state.focusSequence + 1;
    return { ...next, neighborhoodAnchorId: null, selectedNodeId: node.id,
      focusSequence: sequence, focusRequest: { id: node.id, generation: state.generation, sequence } };
  }
  return state;
}
