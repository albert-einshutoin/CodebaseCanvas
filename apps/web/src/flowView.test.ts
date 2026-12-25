import { defaultKinds, directNeighborhood } from './canvasView';
import { projectNavigation } from './navigation';
import { nodeDetails } from './nodeDetails';
import { expect, it } from 'vitest';
import expected from '../../../examples/nestjs-sample/expected-graph.json';
import { canonicalId, SystemGraphSchema } from './graph';
import { flowIndex, projectFlow, projectRelation, initialFlowState, transitionFlowState, type FlowState } from './flowView';
const graph = SystemGraphSchema.parse(expected);
const node = (name: string) => graph.nodes.find(n => n.name === name)!;

it('separates file errors, direct rows and skipped calls across hidden methods and handlers', () => {
  const index = flowIndex({ ...graph, diagnostics: [...graph.diagnostics, { severity: 'error', file: 'broken.ts', code: 'TS_PARSE_ERROR', message: 'Parse failed' }] });
  expect(index.errorCount).toBe(1);
  expect(index.diagnostics.get(node('UsersService').id)).toBeUndefined();
  expect(index.skippedCalls.get(node('UsersService').id)).toBe(3);
  for (const n of graph.nodes) expect(index.skippedCalls.get(n.id) ?? 0).toBe(nodeDetails(graph, n.id)!.skipped);
});

it('projects one canonical relation and unique endpoints without inventing context edges', () => {
  const before = structuredClone(graph), index = flowIndex(graph);
  for (const edge of graph.edges) {
    const view = projectRelation(index, edge.id);
    expect(view.nodes.map(n => n.id)).toEqual([...new Set([edge.from, edge.to])]);
    expect(view.edges).toEqual([edge]);
    expect(view.omittedNodes).toBe(graph.nodes.length - new Set([edge.from, edge.to]).size);
    expect(view.omittedEdges).toBe(graph.edges.length - 1);
    expect(view.nodes.every(n => graph.nodes.includes(n))).toBe(true);
  }
  for (const method of graph.nodes.filter(n => n.name === 'find' && n.parentId === node('UsersService').id)) {
    const edge = graph.edges.find(e => e.kind === 'contains' && e.to === method.id)!;
    expect(projectRelation(index, edge.id).nodes).toContain(method);
    expect(index.memberships.get(method.id)?.map(n => n.name).sort()).toEqual(['AuthModule', 'UsersModule']);
    expect(projectRelation(index, edge.id).nodes.some(n => n.kind === 'module')).toBe(false);
  }
  expect(() => projectRelation(index, 'missing-edge')).toThrow('not in this snapshot');
  expect(graph).toEqual(before);
});

it('keeps route ownership, membership, requested tokens and canonical edges without mutating the snapshot', () => {
  const before = structuredClone(graph);
  const index = flowIndex(graph);
  const state = { ...initialFlowState(1), entryId: node('POST /auth/login').id };
  const view = projectFlow(index, state, null);
  expect(view.nodes.map(n => n.name)).toEqual(expect.arrayContaining(['POST /auth/login', 'AuthController', 'login', 'AuthModule', 'AuthService']));
  expect(view.edges.some(e => e.kind === 'calls' && e.from === node('login').id && e.to === node('AuthService').id)).toBe(false);
  for (const e of view.edges) expect(graph.edges).toContainEqual(e);
  expect(index.memberships.get(node('UsersService').id)?.map(n => n.name).sort()).toEqual(['AuthModule', 'UsersModule']);
  expect(graph).toEqual(before);
});

it('separates local unknown, recorded relationships omitted from view, and unproven absence', () => {
  const index = flowIndex(graph);
  const view = projectFlow(index, { ...initialFlowState(1), entryId: node('POST /auth/login').id }, null);
  expect(view.diagnostics.some(d => d.code === 'unsupported_call_injected_receiver')).toBe(true);
  expect(view.omittedEdges).toBeGreaterThan(0);
  expect(view.nodes).toHaveLength(view.visibleIds.size);
  expect(view.nodes.some(n => n.kind === 'database_model')).toBe(false);
  expect(view.nodes.every(n => graph.nodes.some(original => original.id === n.id))).toBe(true);
});

it('expands only explicit one-hop origins, keeps sharing once, and bounds dense inputs', () => {
  const index = flowIndex(graph);
  let state: FlowState = { ...initialFlowState(1), entryId: node('GET /users').id };
  state = transitionFlowState(index, state, { type: 'expand', id: node('UsersService').id, generation: 1 });
  const view = projectFlow(index, state, node('UsersService').id);
  expect(view.nodes.filter(n => n.id === node('UsersService').id)).toHaveLength(1);
  expect(view.lanes.find(l => l.key === 'shared')?.nodes.map(n => n.name)).toContain('UsersService');
  expect(view.nodes.length).toBeLessThanOrEqual(24);
  expect(view.edges.length).toBeLessThanOrEqual(48);
  expect(transitionFlowState(index, state, { type: 'expand', id: node('AuthService').id, generation: 0 })).toBe(state);
  const collapsed = transitionFlowState(index, state, { type: 'expand', id: node('UsersService').id, generation: 1 });
  expect(collapsed.expandedIds.size).toBe(0);
  const switched = transitionFlowState(index, state, { type: 'entry', id: node('POST /auth/login').id, generation: 1 });
  expect(switched.expandedIds.size).toBe(0);
  expect(initialFlowState(2)).toMatchObject({ entryId: null, generation: 2 });
});

it('keeps the same entry expansion on selection and excludes unsupported kinds from membership inference', () => {
  const index = flowIndex(graph);
  const state = { ...initialFlowState(1), entryId: node('POST /auth/login').id, expandedIds: new Set([node('AuthService').id]) };
  expect(transitionFlowState(index, state, { type: 'entry', id: state.entryId, generation: 1 })).toBe(state);
  const external = graph.nodes.find(n => n.kind === 'external_dependency')!;
  const view = projectFlow(index, initialFlowState(1), external.id);
  expect(view.lanes.find(l => l.key === 'unassigned')?.nodes.map(n => n.id)).toContain(external.id);
});

it('bounds a dense one-hop neighborhood and never uses membership frames as new traversal origins', () => {
  const evidence = [{ source: 'ast' as const, confidence: 'confirmed' as const, file: 'dense.ts', line: 1 }];
  const owner = { id: canonicalId('class', 'dense.ts', 'Owner'), kind: 'service' as const, name: 'Owner', file: 'dense.ts', evidence };
  const targets = Array.from({ length: 40 }, (_, i) => ({ ...owner, name: `Target${i}`, id: canonicalId('class', 'dense.ts', `Target${i}`) }));
  const edges = targets.map(to => ({ id: canonicalId('edge', owner.id, 'injects', to.id), from: owner.id, to: to.id, kind: 'injects' as const, metadata: { semantics: 'requested_token' }, evidence }));
  const dense = SystemGraphSchema.parse({ ...graph, nodes: [owner, ...targets], edges, diagnostics: [], metadata: { ...graph.metadata, callAnalysis: { ...graph.metadata.callAnalysis, examinedCalls: 0, emittedCalls: 0, skippedCalls: 0 } } });
  const view = projectFlow(flowIndex(dense), initialFlowState(1), owner.id);
  expect(view.nodes).toHaveLength(24);
  expect(view.edges).toHaveLength(23);
  expect(view.omittedByNode.get(owner.id)).toBe(17);
  expect(view.capped).toBe(true);
});

it('caps canonical edges separately from nodes without creating summary edges', () => {
  const evidence = [{ source: 'ast' as const, confidence: 'confirmed' as const, file: 'dense.ts' }];
  const nodes = Array.from({ length: 24 }, (_, i) => ({ id: canonicalId('class', 'dense.ts', `C${i}`), kind: 'service' as const, name: `C${i}`, file: 'dense.ts', evidence }));
  const edges = nodes.flatMap(from => nodes.filter(to => to.id !== from.id).map(to => ({ id: canonicalId('edge', from.id, 'imports', to.id), kind: 'imports' as const, from: from.id, to: to.id, evidence })));
  const g = SystemGraphSchema.parse({ ...graph, nodes, edges, diagnostics: [], metadata: { ...graph.metadata, callAnalysis: { ...graph.metadata.callAnalysis, examinedCalls: 0, emittedCalls: 0, skippedCalls: 0 } } });
  const index = flowIndex(g);
  const state = transitionFlowState(index, initialFlowState(1), { type: 'expand', id: nodes[0].id, generation: 1 });
  const view = projectFlow(index, state, nodes[0].id);
  expect(view.nodes).toHaveLength(24);
  expect(view.edges).toHaveLength(48);
  expect(view.omittedEdges).toBe(504);
  const page = projectNavigation(index, { scope: { kind: 'unassigned' }, scopePage: 0, enabledKinds: defaultKinds() });
  expect(page.edges).toHaveLength(48);
  const focus = directNeighborhood(index, page, nodes[23].id)!;
  expect(focus.total).toBe(46);
  expect(focus.onPage).toBe(46);
  expect(focus.edgeIds).toEqual(new Set([edges[22].id, edges[45].id]));
  expect(focus.nodeIds).toEqual(new Set([nodes[0].id, nodes[1].id, nodes[23].id]));
  expect(view.edges.every(e => edges.some(original => original.id === e.id))).toBe(true);
});

it('does not report a truncation when an exactly full local slice fits all requested relations', () => {
  const evidence = [{ source: 'ast' as const, confidence: 'confirmed' as const, file: 'exact.ts' }];
  const nodes = Array.from({ length: 24 }, (_, i) => ({ id: canonicalId('class', 'exact.ts', `C${i}`), kind: 'service' as const, name: `C${i}`, file: 'exact.ts', evidence }));
  const edges = nodes.slice(1).map(to => ({ id: canonicalId('edge', nodes[0].id, 'injects', to.id), kind: 'injects' as const, from: nodes[0].id, to: to.id, evidence, metadata: { semantics: 'requested_token' } }));
  const g = SystemGraphSchema.parse({ ...graph, nodes, edges, diagnostics: [], metadata: { ...graph.metadata, callAnalysis: { ...graph.metadata.callAnalysis, examinedCalls: 0, emittedCalls: 0, skippedCalls: 0 } } });
  const view = projectFlow(flowIndex(g), initialFlowState(1), nodes[0].id);
  expect(view.nodes).toHaveLength(24);
  expect(view.omittedEdges).toBe(0);
  expect(view.capped).toBe(false);
});
