import { expect, it } from 'vitest';
import expected from '../../../examples/nestjs-sample/expected-graph.json';
import { SystemGraphSchema } from './graph';
import { flowIndex } from './flowView';
import { initialCanvasState, transitionCanvasState } from './canvasState';
import { projectNavigation } from './navigation';

const graph = SystemGraphSchema.parse(expected);
const index = flowIndex(graph);
const node = (name: string) => graph.nodes.find(n => n.name === name)!;

it('starts with bounded canonical Modules; selection never reveals their contents', () => {
  let state = initialCanvasState(1);
  const initial = projectNavigation(index, state);
  expect(initial.nodes.every(n => n.kind === 'module')).toBe(true);
  expect(initial.nodes.length).toBeLessThanOrEqual(24);
  state = transitionCanvasState(graph, state, { type: 'select', id: node('AuthModule').id });
  expect(projectNavigation(index, state).nodes).toEqual(initial.nodes);
  expect(initial.omittedNodes).toBeGreaterThan(0);
});

it('drills by explicit membership and ownership, retains shared identity and returns to the prior selection', () => {
  let state = initialCanvasState(1);
  state = transitionCanvasState(graph, state, { type: 'drill', scope: { kind: 'module', id: node('AuthModule').id } });
  const module = projectNavigation(index, state);
  expect(module.visibleIds.has(node('UsersService').id)).toBe(true);
  expect(module.nodes.some(n => n.kind === 'method')).toBe(false);
  state = transitionCanvasState(graph, state, { type: 'select', id: node('AuthController').id });
  state = transitionCanvasState(graph, state, { type: 'drill', scope: { kind: 'component', id: node('AuthController').id } });
  const component = projectNavigation(index, state);
  expect(component.visibleIds.has(node('POST /auth/login').id)).toBe(true);
  expect(component.nodes.filter(n => n.kind === 'method').every(n => n.parentId === node('AuthController').id)).toBe(true);
  expect(component.edges.every(e => graph.edges.includes(e))).toBe(true);
  state = transitionCanvasState(graph, state, { type: 'back', index: 1 });
  expect(state.scope).toEqual({ kind: 'module', id: node('AuthModule').id });
  expect(state.selectedNodeId).toBe(node('AuthController').id);
  expect(state.neighborhoodAnchorId).toBeNull();
  expect(index.memberships.get(node('UsersService').id)?.map(n => n.name).sort()).toEqual(['AuthModule', 'UsersModule']);
});

it('explicit out-of-scope search navigation records its return scope; filters and reimport cannot retain hidden or stale selection', () => {
  let state = initialCanvasState(4);
  const before = structuredClone(graph);
  const method = graph.nodes.find(n => n.kind === 'method' && n.parentId === node('UsersService').id)!;
  state = transitionCanvasState(graph, state, { type: 'navigate', id: method.id, generation: 4 });
  expect(state.scope).toEqual({ kind: 'component', id: node('UsersService').id });
  expect(state.trail).toHaveLength(1);
  expect(projectNavigation(index, state).visibleIds.has(method.id)).toBe(true);
  expect(transitionCanvasState(graph, state, { type: 'navigate', id: method.id, generation: 3 })).toBe(state);
  state = transitionCanvasState(graph, state, { type: 'kinds', kinds: new Set() });
  expect(projectNavigation(index, state).nodes.map(n => n.id)).toEqual([node('UsersService').id]);
  expect(state.selectedNodeId).toBeNull();
  expect(transitionCanvasState(graph, state, { type: 'reset', generation: 5 })).toEqual(initialCanvasState(5));
  expect(graph).toEqual(before);
});

it('pages a dense component without dropping canonical children or admitting unrelated methods', () => {
  const owner = node('AuthController');
  const methods = Array.from({ length: 60 }, (_, i) => ({ ...node('login'), id: `test-method-${i}`, name: `m${i}`, parentId: owner.id }));
  const dense = { ...graph, nodes: [...graph.nodes, ...methods], edges: [...graph.edges, ...methods.map(n => ({ ...graph.edges[0], id: `test-edge-${n.id}`, kind: 'contains' as const, from: owner.id, to: n.id }))] };
  const denseIndex = flowIndex(dense);
  let state = transitionCanvasState(dense, initialCanvasState(1), { type: 'drill', scope: { kind: 'component', id: owner.id } });
  const seen = new Set<string>();
  const pages = projectNavigation(denseIndex, state).pages;
  for (let page = 0; page < pages; page++) {
    state = transitionCanvasState(dense, state, { type: 'page', page });
    const view = projectNavigation(denseIndex, state);
    expect(view.nodes.length).toBeLessThanOrEqual(24);
    expect(view.edges.length).toBeLessThanOrEqual(48);
    for (const n of view.nodes) seen.add(n.id);
  }
  expect(methods.every(n => seen.has(n.id))).toBe(true);
});
